// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use remeow::packet::{
    Exclusion, MAX_EXCERPT_BYTES, MAX_JSON_BYTES, OmissionReason, PacketContent, PathComponent,
    RepoPath, ReviewPacket, SCHEMA, SCHEMA_VERSION, Section, Selection,
};
use serde_json::{Value, json};

const TASK: &str = include_str!("../examples/packets/task.json");
const REVISION: &str = include_str!("../examples/packets/revision.json");

fn task() -> PacketContent {
    ReviewPacket::read_json(TASK.as_bytes())
        .unwrap()
        .content()
        .clone()
}

#[test]
fn fixtures_round_trip_and_match_their_markdown() {
    for (input, markdown) in [
        (TASK, include_str!("../examples/packets/task.md")),
        (REVISION, include_str!("../examples/packets/revision.md")),
    ] {
        let packet = ReviewPacket::read_json(input.as_bytes()).unwrap();
        let exported = packet.to_json().unwrap();
        let round_trip = ReviewPacket::read_json(exported.as_slice()).unwrap();
        assert_eq!(round_trip, packet);
        assert_eq!(round_trip.to_json().unwrap(), exported);
        assert_eq!(packet.to_markdown(), markdown);

        let consumer: Value = serde_json::from_slice(&exported).unwrap();
        let original: Value = serde_json::from_str(input).unwrap();
        assert_eq!(consumer["schema_version"], SCHEMA_VERSION);
        assert_eq!(
            consumer["content"]["workspace"],
            original["content"]["workspace"]
        );
        assert_eq!(
            consumer["content"]["comparison"],
            original["content"]["comparison"]
        );
        assert_eq!(
            consumer["content"]["exclusions"],
            original["content"]["exclusions"]
        );
    }
    let revision = ReviewPacket::read_json(REVISION.as_bytes()).unwrap();
    let export: Value = serde_json::from_slice(&revision.to_json().unwrap()).unwrap();
    let content = &export["content"];
    assert_eq!(
        content["comparison"]["baseline"]["id"],
        "immutable:change/27"
    );
    assert_eq!(content["directives"][0]["location"]["side"], "baseline");
    assert_eq!(
        content["directives"][0]["location"]["excerpt"],
        "assert!(results.is_empty());\n"
    );
    assert_eq!(
        content["accepted"][0]["location"]["path"][1]["value"],
        "71756572792dff2e7273"
    );
}

#[test]
fn exclusions_preserve_useful_context_and_hide_opted_out_metadata() {
    let mut draft = task();
    draft.pins[0].location.excerpt = Some("é".repeat(MAX_EXCERPT_BYTES / 2 + 1));
    let packet = ReviewPacket::build(draft.clone(), Selection::default()).unwrap();
    assert_eq!(packet.content().pins.len(), 2);
    assert_eq!(packet.content().pins[0].location.excerpt, None);
    assert_eq!(
        packet.content().exclusions.last(),
        Some(&Exclusion::Item {
            section: Section::Pins,
            reason: OmissionReason::ExcerptTooLarge,
            id: "pin-query".into(),
            path: Some(draft.pins[0].location.path.clone()),
        })
    );
    assert!(packet.to_markdown().contains("excerpt exceeds byte limit"));

    let packet = ReviewPacket::build(
        draft,
        Selection {
            instruction: false,
            pins: false,
            directives: false,
            accepted: false,
        },
    )
    .unwrap();
    assert!(packet.content().pins.is_empty());
    assert_eq!(packet.content().instruction, None);
    assert_eq!(packet.content().exclusions.len(), 4);
    assert!(
        packet
            .content()
            .exclusions
            .contains(&Exclusion::SectionDisabled {
                section: Section::Pins,
                omitted: 2,
            })
    );
    let json = String::from_utf8(packet.to_json().unwrap()).unwrap();
    for hidden in [
        "pin-query",
        "pin-cache",
        "archive.jsonl",
        "Добавь",
        "query.rs",
    ] {
        assert!(!json.contains(hidden), "{hidden} escaped opt-out");
    }
}

#[test]
fn invalid_packets_fail_with_diagnostics() {
    let fixture: Value = serde_json::from_str(REVISION).unwrap();
    for (pointer, value, diagnostic) in [
        (
            "/schema_version",
            json!(u32::MAX),
            "unsupported packet schema version 4294967295",
        ),
        (
            "/schema_version",
            json!(2),
            "legacy accepted instructions require packet schema version 1",
        ),
        (
            "/content/comparison/baseline/backend",
            json!("git"),
            "baseline backend differs",
        ),
        (
            "/content/comparison/baseline",
            Value::Null,
            "baseline location needs a revision",
        ),
        (
            "/content/directives/0/location/range/end",
            json!(18),
            "invalid inclusive",
        ),
        (
            "/content/directives/0/location/path/0/value",
            json!(".."),
            "invalid UTF-8 path component",
        ),
        (
            "/content/directives/0/location/path/0/value",
            json!("src/absolute"),
            "invalid UTF-8 path component",
        ),
        (
            "/content/accepted/0/location/path/1/value",
            json!("2fFF"),
            "lowercase hexadecimal",
        ),
        (
            "/content/directives/0/location/excerpt",
            json!("x".repeat(MAX_EXCERPT_BYTES + 1)),
            "excerpt exceeds",
        ),
        (
            "/content/exclusions/0/section",
            json!("accepted"),
            "disabled section Accepted contains data",
        ),
    ] {
        let mut input = fixture.clone();
        *input.pointer_mut(pointer).unwrap() = value;
        let error = ReviewPacket::read_json(input.to_string().as_bytes()).unwrap_err();
        assert!(format!("{error:#}").contains(diagnostic), "{error:#}");
    }
    let mut future = fixture;
    future["adapter_api_version"] = json!(1);
    let error = ReviewPacket::read_json(future.to_string().as_bytes()).unwrap_err();
    assert!(format!("{error:#}").contains("unknown field"));
    let error = ReviewPacket::read_json(vec![b' '; MAX_JSON_BYTES + 1].as_slice()).unwrap_err();
    assert!(error.to_string().contains("packet input exceeds"));
}

#[test]
fn aggregate_limits_fail_without_truncating_selected_entries() {
    let mut draft = task();
    let template = draft.pins.remove(0);
    for index in 0..40 {
        let mut pin = template.clone();
        pin.id = format!("pin-{index}");
        pin.location.excerpt = Some("x".repeat(MAX_EXCERPT_BYTES));
        draft.pins.push(pin);
    }
    let error = ReviewPacket::build(draft, Selection::default()).unwrap_err();
    assert!(error.to_string().contains("encoded JSON bytes"));
    let mut duplicate = task();
    duplicate.pins.push(duplicate.pins[0].clone());
    let error = ReviewPacket::build(duplicate, Selection::default()).unwrap_err();
    assert!(error.to_string().contains("duplicate item ID"));
}

#[test]
fn markdown_keeps_source_boundaries_and_escapes_control_characters() {
    let mut draft = task();
    let source = "```\n## Impostor\n\u{1b}[2J";
    draft.pins[0].location.excerpt = Some(source.into());
    let packet = ReviewPacket::build(draft, Selection::default()).unwrap();
    assert!(
        packet
            .to_markdown()
            .contains("Source excerpt:\n\n````\n```\n## Impostor\n\\u{1b}[2J\n````")
    );
    assert_eq!(
        packet.content().pins[0].location.excerpt.as_deref(),
        Some(source)
    );
    assert!(packet.to_markdown().contains(r"résultats\t検索.rs"));
}

#[test]
fn path_encodings_preserve_identity_across_consumers() {
    assert!(RepoPath::from_relative(Path::new("../a")).is_err());
    let normal = RepoPath::from_relative(Path::new("dir/résumé.rs")).unwrap();
    assert_eq!(normal.display(), "dir/résumé.rs");
    let mut draft = task();
    let windows = PathComponent::WindowsUtf16Hex("0061d800".into());
    draft.pins[0].location.path = RepoPath(vec![windows]);
    let packet = ReviewPacket::build(draft, Selection::default()).unwrap();
    assert_eq!(
        packet.content().pins[0].location.path.display(),
        r"\w{0061d800}"
    );
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let native = Path::new(OsStr::from_bytes(b"src/query-\xff.rs"));
        let path = RepoPath::from_relative(native).unwrap();
        assert_eq!(
            path.0[1],
            PathComponent::UnixHex("71756572792dff2e7273".into())
        );
        assert_eq!(path.display(), r"src/query-\xff.rs");
    }
}

#[test]
fn cli_exposes_schema_and_reads_a_packet_without_config_or_tty() {
    let schema = Command::new(env!("CARGO_BIN_EXE_remeow"))
        .args(["--config", "nonexistent.star", "packet", "schema"])
        .output()
        .unwrap();
    assert!(schema.status.success());
    assert_eq!(schema.stdout, SCHEMA.as_bytes());
    let value: Value = serde_json::from_slice(&schema.stdout).unwrap();
    assert_eq!(
        value["properties"]["schema_version"]["const"],
        SCHEMA_VERSION
    );

    let checked = Command::new(env!("CARGO_BIN_EXE_remeow"))
        .args(["packet", "check", "examples/packets/revision.json"])
        .output()
        .unwrap();
    assert!(checked.status.success());
    let mut markdown = Command::new(env!("CARGO_BIN_EXE_remeow"))
        .args(["packet", "markdown", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    markdown
        .stdin
        .take()
        .unwrap()
        .write_all(TASK.as_bytes())
        .unwrap();
    let output = markdown.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, include_bytes!("../examples/packets/task.md"));
}

#[test]
fn explicit_protection_has_its_own_version_and_preserves_legacy_imports() {
    use remeow::packet::{LineRange, PROTECTION_SCHEMA, ProtectedRegion, Side};

    let legacy = ReviewPacket::read_json(REVISION.as_bytes()).unwrap();
    assert!(!legacy.content().accepted.is_empty());
    assert!(legacy.content().protected.is_empty());
    assert!(
        legacy
            .to_markdown()
            .contains("Please leave these reviewed regions unchanged.")
    );

    let mut content = legacy.content().clone();
    let mut location = content.accepted.remove(0).location;
    content.accepted.clear();
    content.exclusions.retain(|entry| match entry {
        Exclusion::SectionDisabled { section, .. } | Exclusion::Item { section, .. } => {
            *section != Section::Accepted
        }
    });
    location.side = Side::Current;
    location.range = Some(LineRange { start: 4, end: 5 });
    content.protected = vec![ProtectedRegion {
        id: "p-1".into(),
        location,
    }];
    let packet = ReviewPacket::build(content, Selection::default()).unwrap();
    let json = packet.to_json().unwrap();
    let mut value: Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(value["schema_version"], 2);
    assert_eq!(ReviewPacket::read_json(json.as_slice()).unwrap(), packet);
    value["schema_version"] = json!(1);
    assert!(ReviewPacket::read_json(value.to_string().as_bytes()).is_err());
    let schema: Value = serde_json::from_str(PROTECTION_SCHEMA).unwrap();
    assert_eq!(schema["properties"]["schema_version"]["const"], 2);
}

#[test]
fn workflow_references_round_trip_without_changing_legacy_packet_versions() {
    use remeow::packet::{CheckOutcome, CheckedInput, REFERENCE_SCHEMA, Reference, ReferenceKind};

    let mut content = task();
    assert!(content.references.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(
            &ReviewPacket::build(content.clone(), Selection::default())
                .unwrap()
                .to_json()
                .unwrap()
        )
        .unwrap()["schema_version"],
        1,
    );
    content.references.push(Reference {
        kind: ReferenceKind::Check,
        id: "local-5".into(),
        label: "Design approval".into(),
        version: Some("2".into()),
        path: None,
        url: Some("https://example.com/checks/5".into()),
        checked_input: Some(CheckedInput::Checkpoint { id: 8 }),
        outcome: Some(CheckOutcome::Passed),
        note: None,
    });
    let packet = ReviewPacket::build(content, Selection::default()).unwrap();
    let raw = packet.to_json().unwrap();
    let mut wire: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(wire["schema_version"], 3);
    assert_eq!(ReviewPacket::read_json(raw.as_slice()).unwrap(), packet);
    assert!(
        packet
            .to_markdown()
            .contains("Checked input: checkpoint #8")
    );
    assert!(packet.to_markdown().contains("Result: passed"));
    wire["schema_version"] = json!(2);
    assert!(ReviewPacket::read_json(wire.to_string().as_bytes()).is_err());
    let schema: Value = serde_json::from_str(REFERENCE_SCHEMA).unwrap();
    assert_eq!(schema["properties"]["schema_version"]["const"], 3);
}
