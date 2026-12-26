; SPDX-FileCopyrightText: 2026 ReMeow contributors
; SPDX-License-Identifier: Apache-2.0

; The grammar crate has no query of its own.

(identifier) @variable

((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]+$"))

(user_type (identifier) @type)
(class_declaration name: (identifier) @type)
(object_declaration name: (identifier) @type)
(type_alias (identifier) @type)
(type_parameter (identifier) @type)
(enum_entry (identifier) @constant)

(parameter (identifier) @variable.parameter)
(class_parameter (identifier) @property)
(navigation_expression (_) (identifier) @property)

(function_declaration name: (identifier) @function)
(call_expression . (identifier) @function)
(call_expression . (navigation_expression (_) (identifier) @function .))

((call_expression . (identifier) @type)
  (#match? @type "^[A-Z]"))

(package_header (qualified_identifier (identifier) @namespace))
(import (qualified_identifier (identifier) @namespace))

(annotation) @attribute
(file_annotation) @attribute
(label) @label

[(line_comment) (block_comment) (shebang)] @comment
[(string_literal) (multiline_string_literal) (character_literal)] @string
(escape_sequence) @string.escape
[(number_literal) (float_literal)] @number
[(this_expression) (super_expression)] @keyword

[
  "abstract" "actual" "annotation" "as" "as?" "by" "catch" "class"
  "companion" "const" "constructor" "crossinline" "data" "do" "else" "enum"
  "expect" "external" "final" "finally" "for" "fun" "get" "if" "import" "in"
  "!in" "infix" "init" "inline" "inner" "interface" "internal" "is" "!is"
  "lateinit" "noinline" "object" "open" "operator" "out" "override" "package"
  "private" "protected" "public" "return" "return@" "sealed" "set" "suspend"
  "tailrec" "throw" "try" "typealias" "val" "value" "var" "vararg" "when"
  "where" "while"
] @keyword

[
  "!" "!!" "!=" "!==" "%" "%=" "&&" "*" "*=" "+" "++" "+=" "-" "--" "-="
  "->" ".." "..<" "/" "/=" "<" "<=" "=" "==" "===" ">" ">=" "?:" "||"
] @operator
