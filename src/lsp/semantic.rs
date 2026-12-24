// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, ops::Range};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::source::{Encoding, Source};
use crate::syntax::Role;

const MAX_TOKENS: usize = 32_768;
const TYPES: &[&str] = &[
    "namespace",
    "type",
    "class",
    "enum",
    "interface",
    "struct",
    "typeParameter",
    "parameter",
    "variable",
    "property",
    "enumMember",
    "event",
    "function",
    "method",
    "macro",
    "keyword",
    "modifier",
    "comment",
    "string",
    "number",
    "regexp",
    "operator",
    "decorator",
];
const MODIFIERS: &[&str] = &[
    "declaration",
    "definition",
    "readonly",
    "static",
    "deprecated",
    "abstract",
    "async",
    "modification",
    "documentation",
    "defaultLibrary",
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Token {
    pub bytes: Range<usize>,
    pub role: Role,
    pub deprecated: bool,
    pub declaration: bool,
    pub readonly: bool,
}

pub(super) fn capability() -> Value {
    json!({"dynamicRegistration":false,"requests":{"full":true},"tokenTypes":TYPES,"tokenModifiers":MODIFIERS,"formats":["relative"],"overlappingTokenSupport":false,"multilineTokenSupport":false,"augmentsSyntaxTokens":true})
}

pub(super) fn supported(provider: &Value) -> bool {
    provider
        .get("full")
        .is_some_and(|full| full == true || full.is_object())
        && provider
            .pointer("/legend/tokenTypes")
            .is_some_and(Value::is_array)
        && provider
            .pointer("/legend/tokenModifiers")
            .is_some_and(Value::is_array)
}

fn role(name: &str) -> Option<Role> {
    Some(match name {
        "namespace" => Role::Namespace,
        "type" | "class" | "enum" | "interface" | "struct" | "typeParameter" => Role::Type,
        "parameter" => Role::Parameter,
        "variable" => Role::Variable,
        "property" | "event" => Role::Property,
        "enumMember" | "number" => Role::Constant,
        "function" | "method" => Role::Function,
        "macro" | "decorator" => Role::Macro,
        "keyword" | "modifier" => Role::Keyword,
        "comment" => Role::Comment,
        "string" | "regexp" => Role::String,
        "operator" => Role::Operator,
        _ => return None,
    })
}

pub(super) fn decode(
    source: &Source,
    encoding: Encoding,
    provider: &Value,
    result: &Value,
) -> io::Result<Vec<Token>> {
    let invalid = || io::Error::other("Invalid semantic token response");
    if result.is_null() {
        return Ok(Vec::new());
    }
    let data = result
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if data.len() % 5 != 0 || data.len() / 5 > MAX_TOKENS {
        return Err(invalid());
    }
    let types = provider
        .pointer("/legend/tokenTypes")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let modifiers = provider
        .pointer("/legend/tokenModifiers")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut tokens = Vec::new();
    let mut line = 0u32;
    let mut start = 0u32;
    let mut byte = 0;
    let mut units = 0;
    for chunk in data.as_chunks::<5>().0 {
        let number = |index: usize| {
            chunk[index]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(invalid)
        };
        let (delta, offset, length, kind, bits) =
            (number(0)?, number(1)?, number(2)?, number(3)?, number(4)?);
        line = line.checked_add(delta).ok_or_else(invalid)?;
        start = if delta == 0 {
            start.checked_add(offset).ok_or_else(invalid)?
        } else {
            byte = 0;
            units = 0;
            offset
        };
        let end = start
            .checked_add(length)
            .filter(|end| *end > start)
            .ok_or_else(invalid)?;
        let text = source.line(line as usize).ok_or_else(invalid)?;
        let line_start = source.line_start(line as usize).ok_or_else(invalid)?;
        let mut advance = |target: u32| -> io::Result<usize> {
            if target < units {
                return Err(invalid());
            }
            for ch in text[byte..].chars() {
                if units == target {
                    break;
                }
                units += encoding.width(ch) as u32;
                byte += ch.len_utf8();
                if units > target {
                    return Err(invalid());
                }
            }
            if units != target {
                return Err(invalid());
            }
            Ok(line_start + byte)
        };
        let left = advance(start)?;
        let right = advance(end)?;
        let name = types
            .get(kind as usize)
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let Some(role) = role(name) else {
            continue;
        };
        let modifier = |name| {
            modifiers
                .iter()
                .take(32)
                .enumerate()
                .any(|(index, item)| bits & (1 << index) != 0 && item.as_str() == Some(name))
        };
        tokens.push(Token {
            bytes: left..right,
            role,
            deprecated: modifier("deprecated"),
            declaration: modifier("declaration") || modifier("definition"),
            readonly: modifier("readonly"),
        });
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn relative_tokens_use_exact_utf16_coordinates_and_legend() {
        let source = Source::new("demo.rs".into(), Arc::from("😀abc\r\nhello"));
        let provider = json!({"full":true,"legend":{"tokenTypes":["function","variable"],"tokenModifiers":["readonly","deprecated"]}});
        let tokens = decode(
            &source,
            Encoding::Utf16,
            &provider,
            &json!({"data":[0,2,3,0,2,1,1,3,1,1]}),
        )
        .unwrap();
        assert_eq!(tokens[0].bytes, 4..7);
        assert_eq!(tokens[0].role, Role::Function);
        assert!(tokens[0].deprecated);
        assert_eq!(tokens[1].bytes, 10..13);
        assert!(tokens[1].readonly);
        for (encoding, start) in [(Encoding::Utf8, 4), (Encoding::Utf32, 1)] {
            let token = decode(
                &source,
                encoding,
                &provider,
                &json!({"data":[0,start,3,0,0]}),
            )
            .unwrap();
            assert_eq!(token[0].bytes, 4..7);
        }
        for data in [
            json!([0, 1, 1, 0, 0]),
            json!([0, 2, 4, 0, 0]),
            json!([0, 2, 2, 0, 0, 0, 1, 1, 0, 0]),
            json!([0, 2, 3, 9, 0]),
            json!([0, 2, 0, 0, 0]),
            json!([0, 2, 3, 0]),
        ] {
            assert!(decode(&source, Encoding::Utf16, &provider, &json!({"data":data})).is_err());
        }
    }
}
