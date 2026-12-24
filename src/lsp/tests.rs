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
