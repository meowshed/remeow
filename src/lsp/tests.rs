// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{fs, sync::Arc};

use super::*;

async fn event(receiver: &mut mpsc::Receiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(10), receiver.recv())
        .await
        .expect("LSP event deadline")
        .expect("LSP event channel")
}

fn document(text: &str) -> Document {
    Document {
        source: Source::new("source.c".into(), Arc::from(text)),
        language: "c".into(),
        semantic_tokens: false,
    }
}

fn request(id: u64, action: Action, document: Document, byte: usize, query: &str) -> Intent {
    Intent::Query(Box::new(Query {
        id,
        action,
        document,
        line: 0,
        byte,
        text: query.into(),
        hierarchy_item: None,
    }))
}

fn mock_plan(encoding: &str) -> (tempfile::TempDir, PathBuf, Plan) {
    let area = tempfile::tempdir().unwrap();
    let root = area.path().canonicalize().unwrap();
    let workspace = crate::vcs::discover_workspace(&root, Some(&root)).unwrap();
    let log = root.join("messages.jsonl");
    let code = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_server.py");
    let mut entry = Entry {
        origin: crate::config::Origin {
            layer: "test",
            source: None,
            location: None,
            guard: None,
        },
        value: serde_json::from_value::<LanguageServer>(
            json!({"argv":["python3", code, log, encoding],"filetypes":["c"]}),
        )
        .unwrap(),
    };
    let cancel = CancellationToken::new();
    assert!(
        Plan::prepare(
            workspace.clone(),
            "fixture".into(),
            entry.clone(),
            Path::new("source.c"),
            &cancel
        )
        .is_err()
    );
    entry.value.workspace_opt_in.push(root);
    let plan = Plan::prepare(
        workspace,
        "fixture".into(),
        entry,
        Path::new("source.c"),
        &cancel,
    )
    .unwrap();
    (area, log, plan)
}

fn records(log: &Path) -> Vec<Value> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn a_changed_project_configuration_does_not_start_a_server() {
    let (_area, _log, mut plan) = mock_plan("utf-8");
    let root = plan.workspace.root.clone();
    fs::create_dir(root.join(".remeow")).unwrap();
    let config = root.join(".remeow/config.star");
    fs::write(&config, "settings = config()\n").unwrap();
    plan.declaration.origin.guard = Some(crate::config::trust::Guard::current(&root));
    let cancel = CancellationToken::new();
    assert!(plan.command(&cancel).is_ok());
    fs::write(&config, "settings = config() # other\n").unwrap();
    let error = plan.command(&cancel).unwrap_err().to_string();
    assert!(error.contains("changed after it was trusted"), "{error}");
}

#[test]
fn an_approval_covers_the_names_of_the_environment_and_not_their_values() {
    let (_area, _log, mut plan) = mock_plan("utf-8");
    plan.environment.insert("TAB".into(), Some("one".into()));
    let approved = plan.approval_digest().unwrap();
    plan.environment.insert("TAB".into(), Some("two".into()));
    assert_eq!(plan.approval_digest().unwrap(), approved);
    plan.environment.insert("OTHER".into(), None);
    assert_ne!(plan.approval_digest().unwrap(), approved);
}

#[tokio::test]
async fn approved_server_negotiates_utf8_and_utf16_and_closes_cleanly() {
    for (encoding, expected) in [("utf-8", 5), ("utf-16", 3)] {
        let (_area, log, plan) = mock_plan(encoding);
        let source = plan.workspace.root.join("source.c");
        let text = "x💡target\r\n";
        fs::write(&source, text).unwrap();
        let (sender, mut receiver) = mpsc::channel(16);
        let client = Client::start(1, plan, sender);
        assert!(matches!(event(&mut receiver).await, Event::Ready(1)));
        client
            .send(request(11, Action::Definition, document(text), 5, ""))
            .unwrap();
        assert!(
            matches!(event(&mut receiver).await, Event::Diagnostics { items, .. } if items[0].text == "MOCK_DIAGNOSTIC_1")
        );
        match event(&mut receiver).await {
            Event::Reply {
                query: 11,
                result:
                    Ok(Answer::Locations(Locations {
                        items,
                        partial: false,
                    })),
                ..
            } => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].path, Path::new("source.c"));
                assert_eq!(items[0].identity, Some(blake3::hash(text.as_bytes())));
            }
            _ => panic!("expected one verified in-workspace location"),
        }
        client.stop().await;
        let events = records(&log);
        assert!(events.contains(&json!({"definition":{"line":0,"character":expected}})));
        assert!(events.contains(&json!({"edit_error":-32601})));
        assert!(events.contains(&json!({"shutdown":true})));
    }
}

#[tokio::test]
async fn stale_diagnostics_and_superseded_replies_do_not_reach_the_app() {
    let (_area, log, plan) = mock_plan("utf-16");
    let source = plan.workspace.root.join("source.c");
    let text = "first\n";
    fs::write(&source, text).unwrap();
    let (sender, mut receiver) = mpsc::channel(16);
    let client = Client::start(2, plan, sender);
    assert!(matches!(event(&mut receiver).await, Event::Ready(2)));
    client.send(Intent::Sync(document(text))).unwrap();
    assert!(
        matches!(event(&mut receiver).await, Event::Diagnostics { items, .. } if items[0].text == "MOCK_DIAGNOSTIC_1")
    );
    let newer = "second\n";
    fs::write(&source, newer).unwrap();
    client.send(Intent::Sync(document(newer))).unwrap();
    assert!(
        matches!(event(&mut receiver).await, Event::Diagnostics { items, identity, .. } if items[0].text == "MOCK_DIAGNOSTIC_2" && identity == blake3::hash(newer.as_bytes()))
    );
    // A second reviewer may still hold the old document. Its delayed sync
    // must not replace the version already observed from disk.
    client.send(Intent::Sync(document(text))).unwrap();
    client
        .send(request(12, Action::Definition, document(text), 0, ""))
        .unwrap();
    assert!(
        matches!(event(&mut receiver).await, Event::Reply { query: 12, result: Err(error), .. } if error.to_string().contains("changed on disk"))
    );
    client
        .send(request(13, Action::References, document(newer), 0, ""))
        .unwrap();
    assert!(
        matches!(event(&mut receiver).await, Event::Reply { query: 13, result: Err(error), .. } if error.to_string().contains("does not support"))
    );
    client
        .send(request(14, Action::Symbols, document(newer), 0, "hold"))
        .unwrap();
    client
        .send(request(15, Action::Hover, document(newer), 0, ""))
        .unwrap();
    assert!(
        matches!(event(&mut receiver).await, Event::Reply { query: 15, result: Ok(Answer::Hover(text)), .. } if text == "MOCK_HOVER")
    );
    assert!(records(&log).contains(&json!({"cancel":14})));
    assert!(records(&log).contains(
        &json!({"change":{"start":{"line":0,"character":0},"end":{"line":1,"character":0}}})
    ));
    client
        .send(request(16, Action::Symbols, document(newer), 0, "crash"))
        .unwrap();
    assert!(
        matches!(event(&mut receiver).await, Event::Error(2, text) if text.contains("closed its output"))
    );
    client.stop().await;
}

#[tokio::test]
async fn full_semantic_tokens_follow_synchronized_source_without_consuming_navigation() {
    let (area, _, mut plan) = mock_plan("utf-16");
    plan.declaration.value.initialization_options = json!({"testSemantic": true});
    let text = "first();\n";
    fs::write(area.path().join("source.c"), text).unwrap();
    let (send, mut receive) = mpsc::channel(24);
    let client = Client::start(4, plan, send);
    assert!(matches!(event(&mut receive).await, Event::Ready(4)));
    let mut source = document(text);
    source.semantic_tokens = true;
    client.send(Intent::Sync(source.clone())).unwrap();
    loop {
        if let Event::SemanticTokens {
            identity, items, ..
        } = event(&mut receive).await
        {
            assert_eq!(identity, source.source.identity);
            assert_eq!(items[0].bytes, 0..5);
            assert_eq!(items[0].role, crate::syntax::Role::Parameter);
            assert!(items[0].declaration);
            break;
        }
    }
    client
        .send(request(11, Action::Hover, source, 0, ""))
        .unwrap();
    assert!(matches!(
        event(&mut receive).await,
        Event::Reply {
            query: 11,
            result: Ok(Answer::Hover(_)),
            ..
        }
    ));
    client.stop().await;
}

#[tokio::test]
async fn implementations_return_verified_single_and_multiple_destinations() {
    let (area, _, plan) = mock_plan("utf-16");
    let text = "first();\n";
    fs::write(area.path().join("source.c"), text).unwrap();
    let (sender, mut receiver) = mpsc::channel(16);
    let client = Client::start(8, plan, sender);
    assert!(matches!(event(&mut receiver).await, Event::Ready(8)));
    for (id, expected) in [(12, 1), (13, 2)] {
        if expected == 2 {
            fs::write(area.path().join("extra.c"), "extra();\n").unwrap();
        }
        client
            .send(request(id, Action::Implementations, document(text), 0, ""))
            .unwrap();
        loop {
            if let Event::Reply {
                query,
                result: Ok(Answer::Locations(locations)),
                ..
            } = event(&mut receiver).await
            {
                assert_eq!(query, id);
                assert_eq!(locations.items.len(), expected);
                assert!(
                    locations
                        .items
                        .iter()
                        .all(|location| location.identity.is_some())
                );
                break;
            }
        }
    }
    client.stop().await;
}

#[tokio::test]
async fn server_refresh_retries_semantic_tokens_after_initial_empty_index() {
    let (area, log, mut plan) = mock_plan("utf-16");
    plan.declaration.value.initialization_options =
        json!({"testSemantic": true, "testRefreshSemantic": true});
    let text = "first();\n";
    fs::write(area.path().join("source.c"), text).unwrap();
    let (sender, mut receiver) = mpsc::channel(24);
    let client = Client::start(9, plan, sender);
    assert!(matches!(event(&mut receiver).await, Event::Ready(9)));
    let mut source = document(text);
    source.semantic_tokens = true;
    client.send(Intent::Sync(source.clone())).unwrap();
    let mut responses = 0;
    loop {
        if let Event::SemanticTokens {
            identity, items, ..
        } = event(&mut receiver).await
        {
            assert_eq!(identity, source.source.identity);
            responses += 1;
            if !items.is_empty() {
                assert_eq!(items[0].bytes, 0..5);
                break;
            }
        }
    }
    assert_eq!(responses, 2);
    assert!(records(&log).contains(&json!({"refresh_ack":true})));
    client.stop().await;
}

#[tokio::test]
#[ignore = "requires a locally installed rust-analyzer and Rust toolchain"]
async fn real_rust_analyzer_produces_semantic_parameter_tokens() {
    let area = tempfile::tempdir().unwrap();
    let root = area.path().canonicalize().unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"semantic-smoke\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    let path = PathBuf::from("src/main.rs");
    let text = "fn example(value: i32) -> i32 { value + 1 }\nfn main() { let _ = example(2); }\n";
    fs::write(root.join(&path), text).unwrap();
    let workspace = crate::vcs::discover_workspace(&root, Some(&root)).unwrap();
    let entry = Entry { origin: crate::config::Origin { layer: "test", source: None, location: None, guard: None }, value: serde_json::from_value::<LanguageServer>(json!({"argv":["rust-analyzer"],"filetypes":["rust"],"root_markers":["Cargo.toml"],"workspace_opt_in":[root],"env_allow":["PATH","HOME","RUSTUP_HOME","CARGO_HOME","RUSTUP_TOOLCHAIN"]})).unwrap() };
    let plan = Plan::prepare(
        workspace,
        "rust-analyzer".into(),
        entry,
        &path,
        &CancellationToken::new(),
    )
    .unwrap();
    let (sender, mut receiver) = mpsc::channel(24);
    let client = Client::start(10, plan, sender);
    assert!(matches!(event(&mut receiver).await, Event::Ready(10)));
    let source = Source::new(path, Arc::from(text));
    client
        .send(Intent::Sync(Document {
            source,
            language: "rust".into(),
            semantic_tokens: true,
        }))
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            match receiver.recv().await.expect("LSP client event") {
                Event::SemanticTokens { items, .. }
                    if items.iter().any(|token| {
                        token.role == crate::syntax::Role::Parameter
                            && &text[token.bytes.clone()] == "value"
                    }) =>
                {
                    break;
                }
                Event::Error(_, error) => panic!("rust-analyzer: {error}"),
                _ => {}
            }
        }
    })
    .await;
    client.stop().await;
    result.expect("rust-analyzer produces parameter tokens after indexing");
}

#[tokio::test]
async fn hierarchy_preserves_multiple_roots_opaque_items_and_call_site_sides() {
    use hierarchy::Direction;
    let (area, _, plan) = mock_plan("utf-16");
    let text = "first();\nsecond();\n";
    fs::write(area.path().join("source.c"), text).unwrap();
    let (sender, mut receiver) = mpsc::channel(24);
    let client = Client::start(11, plan, sender);
    assert!(matches!(event(&mut receiver).await, Event::Ready(11)));
    async fn result(receiver: &mut mpsc::Receiver<Event>, id: u64) -> hierarchy::ResultSet {
        loop {
            if let Event::Reply { query, result, .. } = event(receiver).await {
                assert_eq!(query, id);
                let Answer::Hierarchy(result) = result.unwrap() else {
                    panic!("expected hierarchy result")
                };
                return result;
            }
        }
    }
    let send = |id, action, item| {
        client
            .send(Intent::Query(Box::new(Query {
                id,
                action,
                document: document(text),
                line: 0,
                byte: 0,
                text: String::new(),
                hierarchy_item: item,
            })))
            .unwrap()
    };
    send(1, Action::HierarchyPrepare(Direction::Callers), None);
    let roots = result(&mut receiver, 1).await;
    assert_eq!(roots.items.len(), 2);
    let root = roots.items[0].clone();
    assert_eq!(root.name, "first");
    assert!(root.definition.is_some());
    send(
        2,
        Action::HierarchyChildren(Direction::Callers),
        Some(Box::new(root.clone())),
    );
    let children = result(&mut receiver, 2).await;
    assert_eq!(children.items.len(), 3);
    assert_eq!(children.items[0].name, "caller");
    assert_eq!(children.items[0].call_sites.len(), 2);
    assert_eq!(children.items[0].call_sites[0].line, 1);
    assert_eq!(children.items[0].call_sites[0].byte, 1);
    assert_eq!(children.items[1].key, root.key);
    assert!(children.items[2].definition.is_none());
    assert!(children.items[2].path_label.starts_with("external/"));
    send(
        3,
        Action::HierarchyChildren(Direction::Callees),
        Some(Box::new(root)),
    );
    let outgoing = result(&mut receiver, 3).await;
    assert_eq!(outgoing.items[0].definition.as_ref().unwrap().line, 1);
    assert_eq!(outgoing.items[0].call_sites[0].line, 0);
    send(4, Action::HierarchyPrepare(Direction::Subtypes), None);
    let types = result(&mut receiver, 4).await;
    send(
        5,
        Action::HierarchyChildren(Direction::Supertypes),
        Some(Box::new(types.items[0].clone())),
    );
    assert_eq!(result(&mut receiver, 5).await.items[0].name, "BaseType");
    client.stop().await;
}

#[tokio::test]
async fn declaration_type_definition_document_symbols_and_occurrences_use_negotiated_source() {
    let (_area, _log, mut plan) = mock_plan("utf-16");
    plan.declaration.value.initialization_options = json!({"testNavigation":true});
    let text = "first();\nfirst();\n";
    fs::write(plan.workspace.root.join("source.c"), text).unwrap();
    let (sender, mut receiver) = mpsc::channel(16);
    let client = Client::start(1, plan, sender);
    assert!(matches!(event(&mut receiver).await, Event::Ready(1)));
    for (id, action, query, expected) in [
        (11, Action::Declaration, "", 1),
        (12, Action::TypeDefinition, "", 2),
        (13, Action::DocumentSymbols, "", 3),
        (14, Action::DocumentSymbols, "outer::inner", 1),
    ] {
        client
            .send(request(id, action, document(text), 0, query))
            .unwrap();
        loop {
            if let Event::Reply { query, result, .. } = event(&mut receiver).await {
                assert_eq!(query, id);
                let Answer::Locations(locations) = result.unwrap() else {
                    panic!("expected locations")
                };
                assert_eq!(locations.items.len(), expected);
                assert!(
                    locations
                        .items
                        .iter()
                        .all(|item| item.identity == Some(blake3::hash(text.as_bytes())))
                );
                if id == 14 {
                    assert!(locations.items[0].label.contains("Outer::inner"));
                }
                break;
            }
        }
    }
    client
        .send(request(15, Action::Highlights, document(text), 0, ""))
        .unwrap();
    loop {
        if let Event::Reply { result, .. } = event(&mut receiver).await {
            let Answer::Highlights(items) = result.unwrap() else {
                panic!("expected occurrences")
            };
            assert_eq!(items[0].bytes, 0..5);
            assert_eq!(items[1].bytes, 9..14);
            assert_eq!(items[0].kind, 2);
            assert_eq!(items[1].kind, 3);
            break;
        }
    }
    client.stop().await;
    let source = Source::new("source.c".into(), Arc::from("a💡b\n"));
    let items = parse_highlights(
        &source,
        Encoding::Utf16,
        &json!([
            {"range":{"start":{"line":0,"character":1},"end":{"line":0,"character":3}},"kind":3},
            {"range":{"start":{"line":0,"character":2},"end":{"line":0,"character":3}}}
        ]),
    );
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].bytes, 1..5);
}
