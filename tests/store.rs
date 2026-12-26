// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    io::Write,
    os::unix::{
        ffi::OsStrExt,
        fs::{PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::{self, Command, Output, Stdio},
    sync::{Arc, Barrier},
};

use remeow::{
    adapter::Target,
    agent::{Observation, TARGET_VERSION},
    packet::{PacketContent, ReviewPacket, Selection},
    store::{
        DeliveryOutcome, DeliveryState, DirectiveStatus, GENERAL_THREAD, MessageDraft,
        MutationState, Retention, ReviewMark, ReviewState, Store, StoredDirective, ThreadState,
    },
    vcs::{
        BackendId, Baseline, VcsBackend, Workspace,
        git::GitBackend,
        snapshot::{CaptureLimits, CaptureRequest, Manifest, SnapshotChange, SnapshotFile, delta},
    },
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

struct Fixture {
    area: TempDir,
    root: PathBuf,
    workspace: Workspace,
}

impl Fixture {
    fn new() -> Self {
        let area = TempDir::new().unwrap();
        let root = area.path().canonicalize().unwrap().join("repo");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "--initial-branch=main"]);
        let workspace = GitBackend.discover(&root).unwrap().unwrap();
        Self {
            area,
            root,
            workspace,
        }
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.root, args)
    }

    fn write(&self, path: impl AsRef<Path>, data: &[u8]) {
        let path = self.root.join(path);
        fs::write(path, data).unwrap();
    }

    fn commit_all(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "-m", "fixture"]);
    }

    fn store(&self, budget: Retention) -> Store {
        Store::open_in(&self.area.path().join("state"), &self.workspace, budget).unwrap()
    }

    fn baseline(&self) -> Baseline {
        GitBackend.resolve_base(&self.workspace, "HEAD").unwrap()
    }

    fn cli(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_remeow"));
        command
            .current_dir(&self.root)
            .env("XDG_STATE_HOME", self.area.path().join("cli-state"))
            .args(args);
        command
    }
}

fn git_command(root: &Path) -> Command {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(name);
        }
    }
    command
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Remeow Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ]);
    command
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = git_command(root).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn bytes(value: &[u8]) -> SnapshotFile {
    SnapshotFile::Regular {
        permissions: 0o644,
        bytes: Arc::from(value),
    }
}

fn manifest(content: &[u8]) -> Manifest {
    [(PathBuf::from("src.rs"), bytes(content))].into()
}

fn pending_content(store: &Store, id: &str, previous: Option<i64>) -> PacketContent {
    let fixture =
        ReviewPacket::read_json(include_bytes!("../examples/packets/revision.json").as_slice())
            .unwrap();
    let mut packet = fixture.content().clone();
    packet.packet_id = id.into();
    packet.session_id = "review".into();
    packet.workspace = store.packet_workspace();
    packet.comparison.baseline = store.session("review").unwrap().unwrap().baseline.revision;
    packet.comparison.previous_snapshot_id = previous.map(|id| id.to_string());
    packet.pins.clear();
    packet.directives.clear();
    packet.accepted.clear();
    packet.exclusions.clear();
    packet
}

fn make_packet(mut content: PacketContent, snapshot_id: i64) -> anyhow::Result<ReviewPacket> {
    content.comparison.snapshot_id = Some(snapshot_id.to_string());
    ReviewPacket::build(content, Selection::default())
}

fn observation(root: &Path, instance: &str) -> Observation {
    Observation {
        version: TARGET_VERSION,
        adapter: "fixture".into(),
        provider: "tmux".into(),
        instance: instance.into(),
        label: "Agent pane".into(),
        workspace: root.into(),
        target: Target {
            id: "agent-pane".into(),
            kind: "pane".into(),
            fields: [
                ("server".into(), "fixture".into()),
                ("pane".into(), "%2".into()),
            ]
            .into(),
        },
    }
}

#[test]
fn agent_replacement_preserves_queued_recipients_and_scopes_acknowledgements() {
    let fixture = Fixture::new();
    let mut store = fixture.store(Retention::default());
    store.open_session("review", &fixture.baseline()).unwrap();
    let first_observation = observation(&fixture.root, "agent-1");
    let replacement_observation = observation(&fixture.root, "agent-2");
    let first = store.connect_agent("review", &first_observation).unwrap();
    assert_eq!(
        store.connect_agent("review", &first_observation).unwrap(),
        first
    );
    let content = pending_content(&store, "pkt-first", None);
    let first_packet = store
        .stage_bound_handoff("review", &first, &manifest(b"first"), |id| {
            make_packet(content, id)
        })
        .unwrap();
    assert_eq!(first_packet.binding.as_ref(), Some(&first));
    let latest = store
        .connect_agent("review", &replacement_observation)
        .unwrap();
    assert_ne!(first.id, latest.id);
    assert!(store.disconnect_agent("review", first.id).is_err());
    assert!(
        store
            .verify_active_agent("review", first.id, &first_observation)
            .is_err()
    );
    assert!(
        store
            .verify_active_agent("review", latest.id, &first_observation)
            .is_err()
    );
    assert!(
        store
            .stage_bound_handoff("review", &first, &manifest(b"stale"), |_| unreachable!())
            .is_err()
    );
    assert!(
        store
            .stage_handoff("review", &manifest(b"unaddressed"), |_| unreachable!())
            .is_err()
    );
    let content = pending_content(&store, "pkt-latest", None);
    store
        .stage_bound_handoff("review", &latest, &manifest(b"latest"), |id| {
            make_packet(content, id)
        })
        .unwrap();
    drop(store);

    let mut store = fixture.store(Retention::default());
    assert_eq!(store.active_agent("review").unwrap(), Some(latest.clone()));
    assert_eq!(
        store.pending_packets("review").unwrap()[0].binding.as_ref(),
        Some(&first)
    );
    assert!(
        store
            .begin_delivery("review", "pkt-first", "agent-pane")
            .is_err()
    );
    assert!(
        store
            .begin_bound_delivery("review", "pkt-first", latest.id, &replacement_observation)
            .is_err()
    );
    let old = store
        .begin_bound_delivery("review", "pkt-first", first.id, &first_observation)
        .unwrap();
    let current = store
        .begin_bound_delivery("review", "pkt-latest", latest.id, &replacement_observation)
        .unwrap();
    let success = DeliveryOutcome::Succeeded {
        detail: "observed receiver".into(),
    };
    assert!(
        store
            .finish_bound_delivery(
                "review",
                current,
                first.id,
                &first_observation,
                success.clone()
            )
            .is_err()
    );
    assert!(
        store
            .finish_delivery("review", current, success.clone())
            .is_err()
    );
    store
        .finish_bound_delivery("review", old, first.id, &first_observation, success.clone())
        .unwrap();
    store
        .finish_bound_delivery(
            "review",
            current,
            latest.id,
            &replacement_observation,
            success,
        )
        .unwrap();
    assert!(store.pending_packets("review").unwrap().is_empty());
}

#[test]
fn agent_cli_scopes_saved_targets_to_existing_worktrees() {
    let fixture = Fixture::new();
    fixture.write("base", b"baseline");
    fixture.commit_all();
    let linked = fixture.area.path().canonicalize().unwrap().join("linked");
    fixture.git(&[
        "worktree",
        "add",
        "-b",
        "agent-branch",
        linked.to_str().unwrap(),
    ]);
    let first = fixture.area.path().join("main-target.json");
    let second = fixture.area.path().join("linked-target.json");
    fs::write(
        &first,
        serde_json::to_vec(&observation(&fixture.root, "main-agent")).unwrap(),
    )
    .unwrap();
    fs::write(
        &second,
        serde_json::to_vec(&observation(&linked, "linked-agent")).unwrap(),
    )
    .unwrap();
    let linked_arg = linked.to_str().unwrap();
    let first = first.to_str().unwrap();
    let second = second.to_str().unwrap();
    let output = fixture.cli(&["agent", "connect", second]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("another worktree"));
    let output = fixture.cli(&["agent", "connect", first]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = fixture.cli(&["agent", "connect", second, "--worktree", linked_arg]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (args, instance) in [
        (vec!["agent", "status", "--json"], "main-agent"),
        (
            vec!["agent", "status", "--json", "--worktree", linked_arg],
            "linked-agent",
        ),
    ] {
        let output = fixture.cli(&args);
        assert!(output.status.success());
        let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(reply["availability"], "unknown");
        assert_eq!(reply["binding"]["observation"]["instance"], instance);
    }
    let output = fixture.cli(&["agent", "verify", "1", "--observed", second]);
    assert!(!output.status.success());
    let output = fixture.cli(&[
        "agent",
        "verify",
        "1",
        "--observed",
        second,
        "--worktree",
        linked_arg,
        "--json",
    ]);
    assert!(output.status.success());
    let reply: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["availability"], "matched");
}

#[test]
fn agent_binding_schema_upgrade_keeps_earlier_review_state() {
    let fixture = Fixture::new();
    let mut store = fixture.store(Retention::default());
    store.open_session("review", &fixture.baseline()).unwrap();
    let content = pending_content(&store, "pkt-legacy", None);
    let legacy = store
        .stage_handoff("review", &manifest(b"legacy"), |id| {
            make_packet(content, id)
        })
        .unwrap();
    let database = fixture
        .area
        .path()
        .join("state")
        .join(store.packet_workspace().workspace_id)
        .join("state.sqlite3");
    drop(store);
    let old = rusqlite::Connection::open(database).unwrap();
    old.execute_batch(
        "DROP TABLE language_choice;
         DROP TABLE pending_launch;
         DROP TABLE review_round;
         DROP TABLE receiver_notification;
         DROP TABLE workspace_session;
         DROP TABLE tui_named_navigation;
         DROP TABLE tui_navigation;
         DROP TABLE tracker_cache;
         DROP TABLE linked_task;
         DROP TABLE provider_reply;
         DROP TABLE provider_activity;
         DROP TABLE conversation_delivery;
         DROP TABLE editor_window;
         ALTER TABLE snapshot DROP COLUMN editor_image;
         DROP TABLE checkpoint_metadata;
         DROP TABLE queued_handoff;
         DROP TABLE comment_consumer;
         DROP TABLE comment_request;
         DROP TABLE comment_event;
         DROP TABLE thread_read;
         DROP TABLE thread_publication;
         DROP TABLE thread_artifact;
         DROP TABLE thread_message;
         DROP TABLE review_thread;
         DROP TABLE outbox_binding;
         DROP TABLE active_agent;
         DROP TABLE agent_binding;
         PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(old);

    let mut store = fixture.store(Retention::default());
    let binding = store
        .connect_agent("review", &observation(&fixture.root, "new-agent"))
        .unwrap();
    assert_eq!(store.active_agent("review").unwrap(), Some(binding));
    assert_eq!(store.pending_packets("review").unwrap(), vec![legacy]);
    store
        .begin_delivery("review", "pkt-legacy", "original-target")
        .unwrap();
}

fn message(body: &str, reply_to: Option<i64>) -> MessageDraft {
    MessageDraft {
        body: body.into(),
        reply_to,
        delivery_id: None,
    }
}

fn json_response(output: Output) -> serde_json::Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["version"], 1);
    response
}

#[test]
fn handoff_cli_queues_once_and_acknowledges_original_binding_out_of_order() {
    let fixture = Fixture::new();
    fixture.write("review.txt", b"before delivery\n");
    fixture.commit_all();
    let mut store = Store::open_in(
        &fixture.area.path().join("cli-state/remeow"),
        &fixture.workspace,
        Retention::default(),
    )
    .unwrap();
    store.open_session("review", &fixture.baseline()).unwrap();
    let original = observation(&fixture.root, "old-receiver");
    let first = store.connect_agent("review", &original).unwrap();
    let plan = json_response(fixture.cli(&[
        "handoff",
        "--session",
        "review",
        "preview",
        "--goal",
        "Preserve the existing rule",
        "--json",
    ]));
    let approve = plan["approval"].as_str().unwrap();
    assert!(store.snapshots("review").unwrap().is_empty());
    assert!(store.queued_handoffs("review").unwrap().is_empty());
    let changed = fixture.cli(&[
        "handoff",
        "--session",
        "review",
        "send",
        "--goal",
        "A different task",
        "--approve",
        approve,
        "--json",
    ]);
    assert!(!changed.status.success());
    assert!(store.snapshots("review").unwrap().is_empty());
    let send = [
        "handoff",
        "--session",
        "review",
        "send",
        "--goal",
        "Preserve the existing rule",
        "--approve",
        approve,
        "--json",
    ];
    let first_result = json_response(fixture.cli(&send));
    let replayed = json_response(fixture.cli(&send));
    assert_eq!(first_result, replayed);
    let first_receipt = &first_result["receipt"];
    assert_eq!(first_receipt["iteration"], 1);
    assert_eq!(
        store.previous_iteration("review").unwrap(),
        first_receipt["snapshot_id"].as_i64()
    );
    let packet = first_receipt["packet_id"].as_str().unwrap();
    assert_eq!(
        store
            .receiver_queue("review", first.id, &original)
            .unwrap()
            .len(),
        1
    );

    fixture.write("review.txt", b"after delivery\n");
    fixture.commit_all();
    let delta = fixture.cli(&["state", "--session", "review", "diff"]);
    assert!(delta.status.success());
    assert_eq!(delta.stdout, b"M review.txt\n");

    let replacement = observation(&fixture.root, "new-receiver");
    let second = store.connect_agent("review", &replacement).unwrap();
    assert!(
        store
            .receiver_queue("review", second.id, &replacement)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .claim_handoff("review", second.id, &replacement, packet, "runner")
            .is_err()
    );
    assert!(
        store
            .acknowledge_handoff("review", first.id, &original, packet, "runner")
            .is_err()
    );
    let new_plan = json_response(fixture.cli(&[
        "handoff",
        "--session",
        "review",
        "preview",
        "--goal",
        "Verify current text",
        "--json",
    ]));
    let second_result = json_response(fixture.cli(&[
        "handoff",
        "--session",
        "review",
        "send",
        "--goal",
        "Verify current text",
        "--approve",
        new_plan["approval"].as_str().unwrap(),
        "--json",
    ]));
    assert_eq!(second_result["receipt"]["iteration"], 2);
    let new_packet = second_result["receipt"]["packet_id"].as_str().unwrap();
    store
        .claim_handoff("review", second.id, &replacement, new_packet, "new-runner")
        .unwrap();
    store
        .acknowledge_handoff("review", second.id, &replacement, new_packet, "new-runner")
        .unwrap();

    let contenders = std::thread::scope(|scope| {
        let claim = |reader: &str| {
            let mut store = Store::open_in(
                &fixture.area.path().join("cli-state/remeow"),
                &fixture.workspace,
                Retention::default(),
            )
            .unwrap();
            store.claim_handoff("review", first.id, &original, packet, reader)
        };
        let one = scope.spawn(move || claim("running-wrapper"));
        let two = scope.spawn(move || claim("second-wrapper"));
        [one.join().unwrap(), two.join().unwrap()]
    });
    let [claim] = contenders
        .into_iter()
        .filter_map(Result::ok)
        .collect::<Vec<_>>()
        .try_into()
        .expect("exactly one distinct consumer wins");
    let consumer = claim.receipt.consumer.as_deref().unwrap();
    assert!(!claim.replayed);
    assert_eq!(
        claim.packet.content().instruction.as_deref(),
        Some("Preserve the existing rule")
    );
    let again = store
        .claim_handoff("review", first.id, &original, packet, consumer)
        .unwrap();
    assert!(again.replayed);
    assert_eq!(again.packet, claim.packet);
    assert!(
        store
            .claim_handoff("review", first.id, &original, packet, "another-wrapper")
            .is_err()
    );
    let ack = store
        .acknowledge_handoff("review", first.id, &original, packet, consumer)
        .unwrap();
    assert!(ack.acknowledged);
    assert_eq!(
        store
            .acknowledge_handoff("review", first.id, &original, packet, consumer)
            .unwrap(),
        ack
    );
    assert_eq!(
        store.previous_iteration("review").unwrap(),
        second_result["receipt"]["snapshot_id"].as_i64()
    );
}

#[test]
fn old_received_reviews_make_room_and_unreceived_ones_stay() {
    let fixture = Fixture::new();
    fixture.write("review.txt", b"text\n");
    fixture.commit_all();
    let mut store = Store::open_in(
        &fixture.area.path().join("cli-state/remeow"),
        &fixture.workspace,
        Retention::default(),
    )
    .unwrap();
    store.open_session("review", &fixture.baseline()).unwrap();
    let agent = observation(&fixture.root, "receiver");
    let binding = store.connect_agent("review", &agent).unwrap();
    let config = fixture.area.path().join("two.star");
    fs::write(
        &config,
        "settings = config(storage = storage(retained_snapshots = 2))",
    )
    .unwrap();
    let handoff = |arguments: &[&str]| {
        let mut all = vec!["--config", config.to_str().unwrap()];
        all.extend(["handoff", "--session", "review", "--json"]);
        all.extend(arguments);
        fixture.cli(&all)
    };
    let send = |goal: &str| {
        let plan = json_response(handoff(&["preview", "--goal", goal]));
        let approval = plan["approval"].as_str().unwrap();
        handoff(&["send", "--goal", goal, "--approve", approval])
    };
    let sent = |store: &Store| {
        let queue = store.queued_handoffs("review").unwrap();
        let mut iterations: Vec<_> = queue.iter().map(|review| review.iteration).collect();
        iterations.sort_unstable();
        iterations
    };
    json_response(send("one"));
    let second = json_response(send("two"));
    // Neither has arrived, so neither may go.
    let refused = send("three");
    assert!(!refused.status.success());
    let message = String::from_utf8_lossy(&refused.stderr).into_owned()
        + &String::from_utf8_lossy(&refused.stdout);
    assert!(message.contains("full of protected history"), "{message}");
    assert_eq!(sent(&store), [1, 2]);

    let packet = second["receipt"]["packet_id"].as_str().unwrap();
    store
        .claim_handoff("review", binding.id, &agent, packet, "runner")
        .unwrap();
    store
        .acknowledge_handoff("review", binding.id, &agent, packet, "runner")
        .unwrap();
    // The first one is older than what the agent has.
    json_response(send("three"));
    assert_eq!(sent(&store), [2, 3]);
    json_response(send("four"));
    assert_eq!(sent(&store), [3, 4]);
}

#[test]
fn cli_lists_and_compares_a_snapshot_without_recorded_scope() {
    let fixture = Fixture::new();
    fixture.write("spec.md", b"original\n");
    fixture.commit_all();
    let data = fixture.area.path().join("cli-state/remeow");
    let mut store = Store::open_in(&data, &fixture.workspace, Retention::default()).unwrap();
    store.open_session("default", &fixture.baseline()).unwrap();
    let legacy = store
        .capture(
            &GitBackend,
            "default",
            CaptureLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
        .snapshot;
    drop(store);

    let id = legacy.id.to_string();
    let status = fixture.cli(&["state", "status"]);
    assert!(status.status.success(), "{status:?}");
    assert!(String::from_utf8_lossy(&status.stdout).contains(&format!("Checkpoint {id}\n")));

    fixture.write("spec.md", b"updated\n");
    let diff = fixture.cli(&["state", "diff", &id]);
    assert!(diff.status.success(), "{diff:?}");
    assert_eq!(diff.stdout, b"M spec.md\n");

    let scope = fixture.cli(&["state", "scope", &id]);
    assert!(!scope.status.success());
    assert!(
        String::from_utf8_lossy(&scope.stderr).contains("does not say which files it includes")
    );
}

#[test]
fn editor_images_remain_file_scoped_after_migration_and_retention() {
    let fixture = Fixture::new();
    fixture.write("edited.rs", b"before\n");
    fixture.write("other.rs", b"unchanged\n");
    fixture.commit_all();
    let mut store = fixture.store(Retention::default());
    store.open_session("review", &fixture.baseline()).unwrap();
    let checkpoint = store
        .capture(
            &GitBackend,
            "review",
            CaptureLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
        .snapshot;
    fixture.write("edited.rs", b"after\n");
    let window = store
        .record_editor_window(
            "review",
            Path::new("edited.rs"),
            bytes(b"before\n"),
            bytes(b"after\n"),
        )
        .unwrap()
        .unwrap();
    let database = fixture
        .area
        .path()
        .join("state")
        .join(store.packet_workspace().workspace_id)
        .join("state.sqlite3");
    drop(store);
    let old = rusqlite::Connection::open(database).unwrap();
    old.execute_batch(
        "DROP TABLE language_choice;
         DROP TABLE pending_launch;
         DROP TABLE review_round;
         DROP TABLE receiver_notification;
         DROP TABLE tui_named_navigation;
         ALTER TABLE snapshot DROP COLUMN editor_image;
         PRAGMA user_version = 12;",
    )
    .unwrap();
    drop(old);

    let mut store = fixture.store(Retention::default());
    assert_eq!(
        store.checkpoint_snapshots("review").unwrap(),
        vec![checkpoint.clone()]
    );
    fixture.write("other.rs", b"changed independently\n");
    let compare = |store: &Store, id| {
        store
            .compare_checkpoint(
                "review",
                id,
                &Default::default(),
                CaptureLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap()
    };
    let before = compare(&store, window.before);
    assert_eq!(before.coverage.included, 1);
    assert_eq!(before.comparison.changes.len(), 1);
    assert_eq!(before.comparison.changes[0].path, Path::new("edited.rs"));
    assert!(compare(&store, window.after).comparison.changes.is_empty());
    assert_eq!(compare(&store, checkpoint.id).comparison.changes.len(), 2);

    // Keep an after-image while its before-image is pruned. Its role must
    // survive the cascading deletion of the editor_window record.
    store.set_pinned("review", checkpoint.id, true).unwrap();
    store.set_pinned("review", window.after, true).unwrap();
    drop(store);
    let mut store = fixture.store(Retention {
        snapshots: 2,
        ..Retention::default()
    });
    assert!(store.prune().unwrap().contains(&window.before));
    assert!(store.editor_windows("review").unwrap().is_empty());
    assert_eq!(store.checkpoint_snapshots("review").unwrap().len(), 1);
    assert!(compare(&store, window.after).comparison.changes.is_empty());

    // A later complete capture still knows about paths in the last
    // workspace image, even after an agent commits their deletion.
    drop(store);
    fs::remove_file(fixture.root.join("other.rs")).unwrap();
    fixture.commit_all();
    let mut store = fixture.store(Retention::default());
    let captured = store
        .capture(
            &GitBackend,
            "review",
            CaptureLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(
        store
            .snapshot("review", captured.snapshot.id)
            .unwrap()
            .manifest[Path::new("other.rs")],
        SnapshotFile::Absent
    );
}

#[test]
fn checkpoint_scope_and_delta_survive_index_head_and_config_changes() {
    let fixture = Fixture::new();
    fixture.write(".gitignore", b"private.md\nskip.log\n");
    fixture.write("review.md", b"existing\n");
    fixture.write("move.txt", b"identical moved text\n");
    fixture.write("remove.txt", b"will be removed\n");
    fixture.commit_all();
    let original = fixture.git(&["rev-parse", "HEAD"]);
    fixture.write("private.md", b"explicitly included\n");
    fs::create_dir(fixture.root.join("build")).unwrap();
    fixture.write("build/result.bin", &vec![0; 128 * 1024]);
    let config = fixture.area.path().join("scope.star");
    fs::write(&config, "settings = config(storage = storage(include = [\"private.md\"], exclude = [\"build\"], file_bytes = 16384))").unwrap();
    let config_path = config.to_str().unwrap();
    let result = fixture.cli(&[
        "--config",
        config_path,
        "state",
        "capture",
        "--name",
        "Spec draft",
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let scope = fixture.cli(&["state", "scope", "1"]);
    assert!(scope.status.success());
    let scope = String::from_utf8(scope.stdout).unwrap();
    assert!(scope.contains("Spec draft"));
    assert!(scope.contains("Include private.md"));
    assert!(scope.contains("Exclude build"));

    fixture.write("review.md", b"revised\n");
    fixture.write("private.md", b"revised ignored source\n");
    fixture.write("skip.log", b"artifact\n");
    fixture.write("new.txt", b"new file\n");
    fs::rename(
        fixture.root.join("move.txt"),
        fixture.root.join("moved.txt"),
    )
    .unwrap();
    fs::remove_file(fixture.root.join("remove.txt")).unwrap();
    fixture.write(".gitignore", b"private.md\nnew.txt\n");
    fs::write(
        &config,
        "settings = config(storage = storage(exclude = [\"private.md\"]))",
    )
    .unwrap();
    let expected = "M .gitignore\nR move.txt → moved.txt\nA new.txt\nM private.md\nD remove.txt\nM review.md\n";
    let compare = || {
        let output = fixture.cli(&["--config", config_path, "state", "diff", "1"]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(compare(), expected);
    fixture.git(&["add", "--all"]);
    fixture.git(&["add", "-f", "--", "skip.log"]);
    assert_eq!(compare(), expected);
    fixture.git(&["commit", "-m", "agent changes"]);
    assert_eq!(compare(), expected);
    fixture.git(&["update-ref", "HEAD", &original]);
    assert_eq!(compare(), expected);
    nix::unistd::mkfifo(
        &fixture.root.join("unavailable.pipe"),
        nix::sys::stat::Mode::S_IRWXU,
    )
    .unwrap();
    assert_eq!(compare(), format!("{expected}? unavailable.pipe\n"));
}

#[test]
fn comments_cli_consumes_deltas_and_keeps_reviewer_read_state_separate() {
    let fixture = Fixture::new();
    let mut store = Store::open_in(
        &fixture.area.path().join("cli-state/remeow"),
        &fixture.workspace,
        Retention::default(),
    )
    .unwrap();
    let mut session = store.open_session("review", &fixture.baseline()).unwrap();
    let observed = observation(&fixture.root, "fixture-comments");
    let binding = store.connect_agent("review", &observed).unwrap();
    let target = fixture.area.path().join("target.json");
    fs::write(&target, serde_json::to_vec(&observed).unwrap()).unwrap();
    let binding_id = binding.id.to_string();
    let cli = |args: &[&str]| {
        let mut command = fixture.command(&[
            "comments",
            "--session",
            "review",
            "--binding",
            &binding_id,
            "--observed",
            target.to_str().unwrap(),
            "--json",
        ]);
        command.args(args);
        command
    };
    let run = |args: &[&str]| json_response(cli(args).output().unwrap());
    session.state.directives.push(saved_directive());
    session.version = store.save_state(&session).unwrap();
    let directive = session.state.directives[0].directive.id.clone();
    let thread = store.directive_thread("review", &directive).unwrap();
    let thread_id = thread.id.to_string();
    let first_id = store.thread_messages("review", thread.id, 0, 20).unwrap()[0].id;
    let general_id = store
        .post_reviewer_message(
            "review",
            GENERAL_THREAD,
            &message("General round-one context", None),
        )
        .unwrap();
    let empty = run(&["list"]);
    assert_eq!(empty["events"].as_array().unwrap().len(), 0);
    store
        .publish_messages("review", binding.id, &[general_id, first_id])
        .unwrap();
    let first_page = run(&["list", "--limit", "1"]);
    assert_eq!(first_page["events"][0]["message"]["id"], general_id);
    assert_eq!(first_page["more"], true);
    let next_page = run(&[
        "list",
        "--after",
        first_page["next_cursor"].as_str().unwrap(),
    ]);
    assert_eq!(next_page["events"][0]["message"]["id"], first_id);
    let initial = run(&["show", "--thread", &thread_id]);
    assert_eq!(initial["thread"]["id"], thread.id);
    let checkpoint = initial["next_cursor"].as_str().unwrap();
    let input = "The change uses \"quotes\".\nLiteral $(echo nothing) and `x`.";
    let mut child = cli(&[
        "post",
        "--thread",
        &thread_id,
        "--id",
        "stable-reply",
        "--stdin",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let posted = json_response(child.wait_with_output().unwrap());
    assert_eq!(posted["replayed"], false);
    let delta = run(&["show", "--thread", &thread_id, "--after", checkpoint]);
    assert_eq!(delta["events"][0]["message"]["body"], input);
    assert_eq!(delta["events"][0]["message"]["id"], posted["message_id"]);
    assert_eq!(
        store.reviewer_read_position("review", thread.id).unwrap(),
        None
    );
    assert_eq!(
        store.thread("review", thread.id).unwrap().state,
        ThreadState::Open
    );

    let cursor = delta["next_cursor"].as_str().unwrap();
    assert_eq!(
        run(&["show", "--thread", &thread_id, "--consumer", "fixture"])["events"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    run(&[
        "checkpoint",
        "--thread",
        &thread_id,
        "--consumer",
        "fixture",
        "--cursor",
        cursor,
    ]);
    assert_eq!(
        run(&["show", "--thread", &thread_id, "--consumer", "fixture"])["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        run(&["show", "--thread", &thread_id, "--after", checkpoint])["events"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for bad in [("general", cursor), (thread_id.as_str(), "v0.expired")] {
        let error = cli(&["show", "--thread", bad.0, "--after", bad.1])
            .output()
            .unwrap();
        assert_eq!(
            error.status.code(),
            Some(3),
            "{}",
            String::from_utf8_lossy(&error.stderr)
        );
        let envelope: serde_json::Value = serde_json::from_slice(&error.stdout).unwrap();
        assert_eq!(envelope["code"], "cursor_reset");
    }
    let malformed = fixture.cli(&["comments", "list", "--json"]);
    assert_eq!(malformed.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&malformed.stderr).contains("provide --binding ID"));

    session.state.directives[0].directive.instruction = "Edited requirement".into();
    session.version = store.save_state(&session).unwrap();
    let draft = store
        .latest_thread_messages("review", thread.id, 1)
        .unwrap()[0]
        .id;
    assert_eq!(
        run(&["show", "--thread", &thread_id, "--after", cursor])["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    store
        .publish_messages("review", binding.id, &[draft])
        .unwrap();
    session.state.directives[0].status = DirectiveStatus::Resolved;
    store.save_state(&session).unwrap();
    let changes = run(&["show", "--thread", &thread_id, "--after", cursor]);
    assert_eq!(
        changes["events"][0]["message"]["body"],
        "Edited requirement"
    );
    assert_eq!(changes["events"][1]["state"], "resolved");
    let last = changes["next_cursor"].as_str().unwrap();
    assert_eq!(
        run(&["show", "--thread", &thread_id, "--after", last])["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    let new = observation(&fixture.root, "replacement");
    let replacement = store.connect_agent("review", &new).unwrap();
    fs::write(&target, serde_json::to_vec(&new).unwrap()).unwrap();
    let replaced = fixture.cli(&[
        "comments",
        "list",
        "--session",
        "review",
        "--json",
        "--binding",
        &replacement.id.to_string(),
        "--observed",
        target.to_str().unwrap(),
        "--after",
        next_page["next_cursor"].as_str().unwrap(),
    ]);
    assert_eq!(replaced.status.code(), Some(3));
}

#[test]
fn comments_cli_concurrent_retry_creates_one_anchored_message() {
    let fixture = Fixture::new();
    fixture.write("context.md", b"# Spec\nPreserve the existing rule.\n");
    fixture.commit_all();
    let mut store = Store::open_in(
        &fixture.area.path().join("cli-state/remeow"),
        &fixture.workspace,
        Retention::default(),
    )
    .unwrap();
    store.open_session("review", &fixture.baseline()).unwrap();
    let observed = observation(&fixture.root, "fixture-comments");
    let binding = store.connect_agent("review", &observed).unwrap();
    let target = fixture.area.path().join("target.json");
    fs::write(&target, serde_json::to_vec(&observed).unwrap()).unwrap();
    let binding = binding.id.to_string();
    let cli = |args: &[&str]| {
        let mut command = fixture.command(&[
            "comments",
            "--session",
            "review",
            "--binding",
            &binding,
            "--observed",
            target.to_str().unwrap(),
            "--json",
        ]);
        command.args(args).output().unwrap()
    };
    let source = json_response(cli(&["source", "context.md"]));
    let request = fixture.area.path().join("post.json");
    let mut post = serde_json::json!({
        "id": "request-14",
        "target": {
            "kind": "code",
            "path": "context.md",
            "start": 2,
            "source_version": source["source_version"]
        },
        "body": "Is the existing rule mandatory?"
    });
    fs::write(&request, serde_json::to_vec(&post).unwrap()).unwrap();
    let request_name = request.to_str().unwrap();
    let results = std::thread::scope(|scope| {
        let post = || json_response(cli(&["post", "--input", request_name]));
        let first = scope.spawn(post);
        let second = scope.spawn(post);
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_eq!(results.0["thread_id"], results.1["thread_id"]);
    assert_eq!(results.0["message_id"], results.1["message_id"]);
    assert_ne!(results.0["replayed"], results.1["replayed"]);
    let thread = results.0["thread_id"].as_i64().unwrap();
    fixture.write("context.md", b"# Rewritten\n");
    assert_eq!(
        json_response(cli(&["post", "--input", request_name]))["replayed"],
        true
    );
    post["body"] = "A conflicting reuse".into();
    fs::write(&request, serde_json::to_vec(&post).unwrap()).unwrap();
    let conflict = cli(&["post", "--input", request_name]);
    assert_eq!(conflict.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("different message"));
    let view = json_response(cli(&["show", "--thread", &thread.to_string()]));
    assert_eq!(view["events"].as_array().unwrap().len(), 1);
    assert_eq!(
        view["events"][0]["anchor"]["excerpt"],
        "Preserve the existing rule.\n"
    );
    assert_eq!(
        store
            .thread_messages("review", thread, 0, 20)
            .unwrap()
            .len(),
        1
    );
}

fn saved_directive() -> StoredDirective {
    let packet =
        ReviewPacket::read_json(include_bytes!("../examples/packets/revision.json").as_slice())
            .unwrap();
    StoredDirective {
        directive: packet.content().directives[0].clone(),
        status: DirectiveStatus::Open,
        evidence: None,
        original_location: None,
        delivery_version: 0,
    }
}

#[test]
fn accessible_review_summary_reports_exact_source_and_unread_threads_without_acknowledging() {
    let fixture = Fixture::new();
    fixture.write("source.rs", b"old line\n");
    fixture.commit_all();
    fixture.write("source.rs", b"new line\n");
    let mut store = Store::open_in(
        &fixture.area.path().join("cli-state/remeow"),
        &fixture.workspace,
        Retention::default(),
    )
    .unwrap();
    let mut session = store.open_session("default", &fixture.baseline()).unwrap();
    let mut directive = saved_directive();
    directive.directive.location.path =
        remeow::packet::RepoPath::from_relative(Path::new("source.rs")).unwrap();
    directive.directive.location.side = remeow::packet::Side::Current;
    directive.directive.location.range = Some(remeow::packet::LineRange { start: 1, end: 1 });
    directive.directive.location.excerpt = Some("new line\n".into());
    let id = directive.directive.id.clone();
    session.state.directives.push(directive);
    store.save_state(&session).unwrap();
    let thread = store.directive_thread("default", &id).unwrap();
    let target = observation(&fixture.root, "accessible-agent");
    let binding = store.connect_agent("default", &target).unwrap();
    store
        .post_agent_message(
            "default",
            binding.id,
            &target,
            GENERAL_THREAD,
            &message("Agent needs clarification", None),
        )
        .unwrap();
    let before = store
        .reviewer_read_position("default", GENERAL_THREAD)
        .unwrap();
    let output = fixture.cli(&["state", "review"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("new line"));
    assert!(text.contains("1 unread"));
    let output = fixture.cli(&["state", "review", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["data"]["summary"]["files"][0]["reviewed"], false);
    assert_eq!(
        value["data"]["summary"]["directives"][0]["anchor"]["excerpt"],
        "new line\n"
    );
    let output = fixture.cli(&["state", "review", "--thread", &thread.id.to_string()]);
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("new line")
    );
    let output = fixture.cli(&["state", "review", "--thread", "1"]);
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("Agent needs clarification")
    );
    assert_eq!(
        store
            .reviewer_read_position("default", GENERAL_THREAD)
            .unwrap(),
        before
    );
}

#[test]
fn shared_threads_preserve_drafts_publication_and_history_across_rewrites() {
    let fixture = Fixture::new();
    let mut store = fixture.store(Retention::default());
    let mut session = store.open_session("review", &fixture.baseline()).unwrap();
    store
        .open_session("follow-up", &fixture.baseline())
        .unwrap();
    let target = observation(&fixture.root, "thread-agent");
    let binding = store.connect_agent("review", &target).unwrap();
    let directive = saved_directive();
    let directive_id = directive.directive.id.clone();
    let original = directive.directive.location.clone();
    session.state.directives.push(directive);
    session.version = store.save_state(&session).unwrap();
    store
        .post_reviewer_message("review", GENERAL_THREAD, &message("General draft", None))
        .unwrap();
    assert_eq!(
        store.thread("follow-up", GENERAL_THREAD).unwrap().session,
        None
    );
    assert_eq!(
        store
            .thread_messages("follow-up", GENERAL_THREAD, 0, 20)
            .unwrap()[0]
            .body,
        "General draft"
    );

    let thread = store.directive_thread("review", &directive_id).unwrap();
    let draft = store
        .thread_messages("review", thread.id, 0, 20)
        .unwrap()
        .remove(0);
    assert!(store.thread("follow-up", thread.id).is_err());
    assert!(
        store
            .published_messages("review", binding.id, &target, 0, 20)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .post_agent_message(
                "review",
                binding.id,
                &target,
                thread.id,
                &message("Hidden", None)
            )
            .is_err()
    );
    store
        .publish_messages("review", binding.id, &[draft.id, draft.id])
        .unwrap();
    let published = store
        .published_messages("review", binding.id, &target, 0, 20)
        .unwrap();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].message, draft);
    assert_eq!(
        store.reviewer_read_position("review", thread.id).unwrap(),
        None
    );

    let reply = store
        .post_agent_message(
            "review",
            binding.id,
            &target,
            thread.id,
            &message("Agent reply", Some(draft.id)),
        )
        .unwrap();
    assert_eq!(
        store.thread("review", thread.id).unwrap().state,
        ThreadState::Open
    );
    store.mark_thread_read("review", thread.id, reply).unwrap();
    store
        .mark_thread_read("review", thread.id, draft.id)
        .unwrap();
    assert_eq!(
        store.reviewer_read_position("review", thread.id).unwrap(),
        Some(reply)
    );
    let after = store
        .published_messages("review", binding.id, &target, published[0].sequence, 20)
        .unwrap();
    assert_eq!(
        after
            .iter()
            .map(|message| message.message.id)
            .collect::<Vec<_>>(),
        vec![reply]
    );

    let entry = &mut session.state.directives[0];
    entry.status = DirectiveStatus::Resolved;
    entry.directive.instruction = "Revised directive".into();
    entry.directive.location.excerpt = Some("Rewritten section\n".into());
    let current = entry.directive.location.clone();
    store.save_state(&session).unwrap();
    drop(store);

    let store = fixture.store(Retention::default());
    let reopened = store.directive_thread("review", &directive_id).unwrap();
    assert_eq!(reopened.id, thread.id);
    assert_eq!(reopened.state, ThreadState::Resolved);
    assert_eq!(reopened.original_anchor.unwrap().location, original);
    assert_eq!(reopened.confirmed_anchor.unwrap().location, current);
    let messages = store.thread_messages("review", thread.id, 0, 20).unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0], draft);
    assert_eq!(messages[1].body, "Agent reply");
    assert_eq!(messages[2].body, "Revised directive");
}

#[test]
fn migrating_review_state_creates_one_thread_per_existing_directive() {
    let fixture = Fixture::new();
    let mut store = fixture.store(Retention::default());
    let mut session = store.open_session("review", &fixture.baseline()).unwrap();
    let mut directive = saved_directive();
    let original = directive.directive.location.clone();
    directive.original_location = Some(original.clone());
    directive.directive.location.excerpt = Some("New contents\n".into());
    directive.status = DirectiveStatus::Resolved;
    let id = directive.directive.id.clone();
    session.state.directives.push(directive);
    store.save_state(&session).unwrap();
    let database = fixture
        .area
        .path()
        .join("state")
        .join(store.packet_workspace().workspace_id)
        .join("state.sqlite3");
    drop(store);
    let old = rusqlite::Connection::open(database).unwrap();
    old.execute_batch(
        "DROP TABLE language_choice;
         DROP TABLE pending_launch;
         DROP TABLE review_round;
         DROP TABLE receiver_notification;
         DROP TABLE workspace_session;
         DROP TABLE tui_named_navigation;
         DROP TABLE tui_navigation;
         DROP TABLE tracker_cache;
         DROP TABLE linked_task;
         DROP TABLE provider_reply;
         DROP TABLE provider_activity;
         DROP TABLE conversation_delivery;
         DROP TABLE editor_window;
         ALTER TABLE snapshot DROP COLUMN editor_image;
         DROP TABLE checkpoint_metadata;
         DROP TABLE queued_handoff;
         DROP TABLE comment_consumer;
         DROP TABLE comment_request;
         DROP TABLE comment_event;
         DROP TABLE thread_read;
         DROP TABLE thread_publication;
         DROP TABLE thread_artifact;
         DROP TABLE thread_message;
         DROP TABLE review_thread;
         PRAGMA user_version = 2;",
    )
    .unwrap();
    drop(old);
    let store = fixture.store(Retention::default());
    let migrated = store.directive_thread("review", &id).unwrap();
    assert_eq!(migrated.original_anchor.unwrap().location, original);
    assert_eq!(migrated.state, ThreadState::Resolved);
    assert_eq!(
        store
            .thread_messages("review", migrated.id, 0, 20)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(store.threads("review", 0, 20).unwrap().len(), 2);
}

#[test]
fn shared_threads_publish_atomically_across_processes_with_wal() {
    let fixture = Fixture::new();
    let mut store = fixture.store(Retention::default());
    store.open_session("review", &fixture.baseline()).unwrap();
    let observed = observation(&fixture.root, "thread-agent");
    let binding = store.connect_agent("review", &observed).unwrap();
    let message = store
        .post_reviewer_message("review", GENERAL_THREAD, &message("Published draft", None))
        .unwrap();
    store
        .publish_messages("review", binding.id, &[message])
        .unwrap();
    let data = fixture.area.path().join("state");
    let database = data
        .join(store.packet_workspace().workspace_id)
        .join("state.sqlite3");
    let mut writer = rusqlite::Connection::open(&database).unwrap();
    let journal: String = writer
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    let pending = writer.transaction().unwrap();
    pending.execute(
        "INSERT INTO thread_message (thread_id, session_id, body) VALUES (1, 'review', 'Uncommitted')",
        [],
    ).unwrap();
    let child = |mode: &str| {
        Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "thread_process_fixture"])
            .env("REMEOW_THREAD_MODE", mode)
            .env("REMEOW_THREAD_ROOT", &fixture.root)
            .env("REMEOW_THREAD_DATA", &data)
            .env("REMEOW_THREAD_DATABASE", &database)
            .output()
            .unwrap()
    };
    let reader = child("read");
    assert!(
        reader.status.success(),
        "{}",
        String::from_utf8_lossy(&reader.stdout)
    );
    drop(pending);

    for mode in ["before", "after"] {
        let output = child(mode);
        assert_eq!(
            output.status.code(),
            Some(73),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let restarted = fixture.store(Retention::default());
        let visible = restarted
            .thread_messages("review", GENERAL_THREAD, 0, 20)
            .unwrap();
        assert_eq!(visible.len(), if mode == "before" { 1 } else { 2 });
        if mode == "after" {
            assert_eq!(visible[1].body, "Committed agent reply");
        }
    }
}

#[test]
#[ignore = "subprocess fixture for concurrent thread access"]
fn thread_process_fixture() {
    let mode = std::env::var("REMEOW_THREAD_MODE").unwrap();
    let root = PathBuf::from(std::env::var_os("REMEOW_THREAD_ROOT").unwrap());
    let data = PathBuf::from(std::env::var_os("REMEOW_THREAD_DATA").unwrap());
    let workspace = GitBackend.discover(&root).unwrap().unwrap();
    let mut store = Store::open_in(&data, &workspace, Retention::default()).unwrap();
    let observed = observation(&workspace.root, "thread-agent");
    let binding = store.active_agent("review").unwrap().unwrap();
    match mode.as_str() {
        "read" => {
            let visible = store
                .thread_messages("review", GENERAL_THREAD, 0, 20)
                .unwrap();
            assert_eq!(visible.len(), 1);
            assert_eq!(visible[0].body, "Published draft");
            let messages = store
                .published_messages("review", binding.id, &observed, 0, 20)
                .unwrap();
            assert_eq!(messages.len(), 1);
        }
        "before" => {
            let path = PathBuf::from(std::env::var_os("REMEOW_THREAD_DATABASE").unwrap());
            let mut connection = rusqlite::Connection::open(path).unwrap();
            let pending = connection.transaction().unwrap();
            pending.execute(
                "INSERT INTO thread_message (thread_id, session_id, body) VALUES (1, 'review', 'Uncommitted')",
                [],
            ).unwrap();
            process::exit(73);
        }
        "after" => {
            store
                .post_agent_message(
                    "review",
                    binding.id,
                    &observed,
                    GENERAL_THREAD,
                    &message("Committed agent reply", None),
                )
                .unwrap();
            process::exit(73);
        }
        _ => unreachable!("fixture mode"),
    }
}

#[test]
fn restores_session_marks_order_pins_and_directives_and_keeps_backends_separate() {
    let fixture = Fixture::new();
    fixture.write("readme", b"fixture");
    fixture.commit_all();
    let base = fixture.baseline();
    let mut first = fixture.store(Retention::default());
    let mut original = first.open_session("review", &base).unwrap();
    let old_instance = original.clone();
    let task = ReviewPacket::read_json(include_bytes!("../examples/packets/task.json").as_slice())
        .unwrap();
    let revision =
        ReviewPacket::read_json(include_bytes!("../examples/packets/revision.json").as_slice())
            .unwrap();
    original.state.review_order = vec!["hunk-b".into(), "hunk-a".into()];
    original.state.marks = vec![ReviewMark {
        hunk_id: "hunk-b".into(),
        state: ReviewState::Accepted,
    }];
    original.state.pins = task.content().pins.clone();
    original.state.directives = vec![StoredDirective {
        directive: revision.content().directives[0].clone(),
        status: DirectiveStatus::Sent,
        evidence: None,
        original_location: None,
        delivery_version: 0,
    }];
    original.version = first.save_state(&original).unwrap();
    assert!(first.save_state(&old_instance).is_err());
    drop(first);
    let mut reopened = fixture.store(Retention::default());
    assert_eq!(reopened.session("review").unwrap(), Some(original.clone()));
    let mut wrong = base.clone();
    wrong.revision.as_mut().unwrap().id = "another-revision".into();
    assert!(reopened.open_session("review", &wrong).is_err());
    let mut colocated = fixture.workspace.clone();
    colocated.id.backend = BackendId("jj".into());
    let mut other = Store::open_in(
        &fixture.area.path().join("state"),
        &colocated,
        Retention::default(),
    )
    .unwrap();
    assert!(other.session("review").unwrap().is_none());
    assert!(other.open_session("review", &base).is_err());
    assert!(other.save_state(&original).is_err());
    let linked = fixture.area.path().join("linked");
    fixture.git(&["worktree", "add", "-b", "linked", linked.to_str().unwrap()]);
    let linked = GitBackend.discover(&linked).unwrap().unwrap();
    let linked_store = Store::open_in(
        &fixture.area.path().join("state"),
        &linked,
        Retention::default(),
    )
    .unwrap();
    assert!(linked_store.session("review").unwrap().is_none());

    let odd = PathBuf::from(OsStr::from_bytes(b"file-\xff"));
    let bytes = [(odd.clone(), bytes(b"binary name"))].into();
    let info = reopened.retain_snapshot("review", &bytes, false).unwrap();
    drop(reopened);
    let reopened = fixture.store(Retention::default());
    assert_eq!(
        reopened.snapshot("review", info.id).unwrap().manifest[&odd],
        bytes[&odd]
    );

    let invalid = Store::open_in(
        &fixture.root.join("state"),
        &fixture.workspace,
        Retention::default(),
    );
    assert!(invalid.is_err());
    assert!(!fixture.root.join("state").exists());
    symlink(&fixture.root, fixture.area.path().join("alias")).unwrap();
    assert!(
        Store::open_in(
            &fixture.area.path().join("alias/inside"),
            &fixture.workspace,
            Retention::default()
        )
        .is_err()
    );
    let metadata = fs::metadata(fixture.area.path().join("state")).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o777, 0o700);
}

#[test]
fn retains_complete_git_snapshot_after_reflog_expiry_and_gc() {
    let fixture = Fixture::new();
    fixture.write("same", b"baseline bytes");
    fixture.write("gone", b"will be deleted");
    fixture.write("mode", b"same content, changed permissions");
    fixture.write(".gitignore", b"ignored\n");
    fixture.commit_all();
    let base = fixture.baseline();
    let old_commit = base.revision.as_ref().unwrap().id.clone();
    fs::remove_file(fixture.root.join("gone")).unwrap();
    fs::set_permissions(fixture.root.join("mode"), fs::Permissions::from_mode(0o751)).unwrap();
    fixture.write("fresh", b"untracked");
    fixture.write("ignored", b"ignored");
    let odd = OsStr::new("référence\t検索");
    fixture.write(odd, b"odd path");
    symlink("target-outside", fixture.root.join("link")).unwrap();

    let mut store = fixture.store(Retention::default());
    store.open_session("review", &base).unwrap();
    let info = store
        .capture(
            &GitBackend,
            "review",
            CaptureLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    let saved = store.snapshot("review", info.snapshot.id).unwrap();
    assert!(
        matches!(saved.manifest[Path::new("same")], SnapshotFile::Regular { ref bytes, .. } if bytes.as_ref() == b"baseline bytes")
    );
    assert_eq!(saved.manifest[Path::new("gone")], SnapshotFile::Absent);
    assert_eq!(
        saved.manifest[Path::new("mode")],
        SnapshotFile::Regular {
            permissions: 0o751,
            bytes: Arc::from(b"same content, changed permissions".as_slice())
        }
    );
    assert!(saved.manifest.contains_key(Path::new(odd)));
    assert_eq!(
        saved.manifest[Path::new("link")],
        SnapshotFile::Symlink {
            target: "target-outside".into()
        }
    );
    assert!(!saved.manifest.contains_key(Path::new("ignored")));
    assert_eq!(store.previous_iteration("review").unwrap(), None);
    drop(store);

    let tree = fixture.git(&["mktree"]);
    let replacement = fixture.git(&["commit-tree", &tree, "-m", "unrelated replacement"]);
    fixture.git(&["update-ref", "refs/heads/main", &replacement]);
    fixture.git(&["reset", "--mixed", &replacement]);
    fixture.git(&["reflog", "expire", "--expire=now", "--all"]);
    fixture.git(&["gc", "--prune=now"]);
    assert!(
        !git_command(&fixture.root)
            .args(["cat-file", "-e", &old_commit])
            .output()
            .unwrap()
            .status
            .success()
    );
    fixture.write("same", b"new bytes");
    fs::remove_file(fixture.root.join("fresh")).unwrap();

    let mut restarted = fixture.store(Retention::default());
    assert_eq!(
        restarted.open_session("review", &base).unwrap().baseline,
        base
    );
    let reloaded = restarted.snapshot("review", info.snapshot.id).unwrap();
    assert_eq!(reloaded, saved);
    let latest = restarted
        .capture(
            &GitBackend,
            "review",
            CaptureLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    let current = restarted.snapshot("review", latest.snapshot.id).unwrap();
    let changes = delta(&reloaded.manifest, &current.manifest);
    assert_eq!(changes[Path::new("same")], SnapshotChange::Modified);
    assert_eq!(changes[Path::new("fresh")], SnapshotChange::Deleted);
    assert_eq!(changes.len(), 2);

    let tiny = CaptureLimits {
        file_bytes: 3,
        ..CaptureLimits::default()
    };
    assert!(
        restarted
            .capture(&GitBackend, "review", tiny, &CancellationToken::new())
            .is_err()
    );
    assert_eq!(restarted.snapshots("review").unwrap().len(), 2);
}

#[test]
fn captures_stable_file_directory_transitions_without_following_symlinks() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.root.join("directory")).unwrap();
    fixture.write("directory/child", b"was tracked");
    fixture.write("file", b"was a file");
    fixture.commit_all();
    fs::remove_file(fixture.root.join("directory/child")).unwrap();
    fs::remove_dir(fixture.root.join("directory")).unwrap();
    symlink(fixture.area.path(), fixture.root.join("directory")).unwrap();
    fs::remove_file(fixture.root.join("file")).unwrap();
    fs::create_dir(fixture.root.join("file")).unwrap();
    fixture.write("file/new", b"new child");
    let nested = fixture.root.join("nested");
    fs::create_dir(&nested).unwrap();
    git(&nested, &["init"]);
    fs::write(nested.join("private"), b"nested contents").unwrap();

    let base = fixture.baseline();
    let result = GitBackend
        .capture_snapshot(
            &fixture.workspace,
            &CaptureRequest {
                baseline: base.revision.as_ref(),
                retained_paths: &BTreeSet::new(),
                limits: CaptureLimits::default(),
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(result[Path::new("directory/child")], SnapshotFile::Absent);
    assert!(matches!(
        result[Path::new("directory")],
        SnapshotFile::Symlink { .. }
    ));
    assert_eq!(result[Path::new("file")], SnapshotFile::Absent);
    assert!(matches!(
        result[Path::new("file/new")],
        SnapshotFile::Regular { .. }
    ));
    assert!(matches!(
        result[Path::new("nested")],
        SnapshotFile::Opaque {
            kind: remeow::vcs::snapshot::OpaqueKind::NestedRepository,
            revision: None
        }
    ));
    assert!(!result.contains_key(Path::new("nested/private")));
}

#[test]
fn pending_attempts_do_not_advance_the_iteration_and_successes_protect_snapshots() {
    let fixture = Fixture::new();
    let mut store = fixture.store(Retention {
        snapshots: 2,
        ..Retention::default()
    });
    store.open_session("review", &fixture.baseline()).unwrap();
    let first = store
        .retain_snapshot("review", &manifest(b"identical"), false)
        .unwrap();
    let second = store
        .retain_snapshot("review", &manifest(b"identical"), true)
        .unwrap();
    assert_eq!(store.stats().unwrap().unique_blobs, 1);
    let packet = pending_content(&store, "pkt-1", None);
    let pending = store
        .stage_handoff("review", &manifest(b"later"), |id| make_packet(packet, id))
        .unwrap();
    assert!(store.snapshot("review", first.id).is_err());
    assert_eq!(
        store.snapshot("review", second.id).unwrap().manifest,
        manifest(b"identical")
    );
    assert_eq!(store.stats().unwrap().unique_blobs, 2);
    let barrier = std::sync::Barrier::new(2);
    let contenders = std::thread::scope(|scope| {
        let start = || {
            let mut connection = fixture.store(Retention::default());
            barrier.wait();
            connection.begin_delivery("review", "pkt-1", "tmux:%2")
        };
        let one = scope.spawn(start);
        let two = scope.spawn(start);
        [one.join().unwrap(), two.join().unwrap()]
    });
    let successful: Vec<_> = contenders.into_iter().filter_map(Result::ok).collect();
    assert_eq!(successful.len(), 1);
    let attempt = successful[0];
    drop(store);

    let mut restarted = fixture.store(Retention {
        snapshots: 2,
        ..Retention::default()
    });
    let persisted = restarted.pending_packets("review").unwrap().remove(0);
    assert_eq!(persisted.packet, pending.packet);
    assert_eq!(
        persisted.latest_attempt.unwrap().state,
        DeliveryState::InProgress
    );
    assert!(
        restarted
            .begin_delivery("review", "pkt-1", "tmux:%2")
            .is_err()
    );
    assert!(restarted.discard_pending("review", "pkt-1").is_err());
    assert_eq!(restarted.previous_iteration("review").unwrap(), None);
    restarted
        .finish_delivery(
            "review",
            attempt,
            DeliveryOutcome::Interrupted {
                detail: "worker gone".into(),
            },
        )
        .unwrap();
    let retry = restarted
        .begin_delivery("review", "pkt-1", "tmux:%2")
        .unwrap();
    restarted
        .finish_delivery(
            "review",
            retry,
            DeliveryOutcome::Succeeded {
                detail: "written to pane".into(),
            },
        )
        .unwrap();
    assert_eq!(
        restarted.previous_iteration("review").unwrap(),
        Some(pending.snapshot_id)
    );
    assert!(restarted.pending_packets("review").unwrap().is_empty());
    assert!(
        restarted
            .begin_delivery("review", "pkt-1", "tmux:%2")
            .is_err()
    );
    assert!(
        restarted
            .retain_snapshot("review", &manifest(b"too many protected"), false)
            .is_err()
    );
    restarted.set_pinned("review", second.id, false).unwrap();
    restarted
        .retain_snapshot("review", &manifest(b"third"), false)
        .unwrap();
    assert!(restarted.snapshot("review", second.id).is_err());
    assert!(restarted.snapshot("review", pending.snapshot_id).is_ok());
}

#[test]
fn mutation_reconciliation_uses_retained_pre_and_post_images() {
    let fixture = Fixture::new();
    let mut store = fixture.store(Retention::default());
    store.open_session("review", &fixture.baseline()).unwrap();
    let mut before = manifest(b"old");
    before.insert("another".into(), bytes(b"second old"));
    let mut after = manifest(b"new");
    after.insert("another".into(), SnapshotFile::Absent);
    let before_id = store.retain_snapshot("review", &before, false).unwrap().id;
    let after_id = store.retain_snapshot("review", &after, false).unwrap().id;
    let guard = store
        .plan_mutation("review", "mutation", before_id, after_id)
        .unwrap();
    let mut observer = fixture.store(Retention::default());
    assert!(
        observer
            .reconcile_mutation("review", "mutation", |_| unreachable!())
            .is_err()
    );
    drop(guard);
    assert!(
        store
            .plan_mutation("review", "another", before_id, after_id)
            .is_err()
    );
    drop(store);
    let mut restarted = fixture.store(Retention {
        snapshots: 1,
        ..Retention::default()
    });
    assert!(restarted.prune().is_err());
    assert_eq!(
        restarted.mutations("review").unwrap()[0].state,
        MutationState::Pending
    );
    let mut mixed = before.clone();
    mixed.insert("src.rs".into(), bytes(b"new"));
    assert_eq!(
        restarted
            .reconcile_mutation("review", "mutation", |_| Ok(mixed))
            .unwrap(),
        MutationState::NeedsAttention
    );
    assert!(restarted.release_mutation("review", "mutation").is_err());
    after.insert("unrelated".into(), bytes(b"edited externally"));
    assert_eq!(
        restarted
            .reconcile_mutation("review", "mutation", |_| Ok(after))
            .unwrap(),
        MutationState::Applied
    );
    restarted.release_mutation("review", "mutation").unwrap();
    assert_eq!(restarted.prune().unwrap(), vec![before_id]);
    assert!(restarted.snapshot("review", after_id).is_ok());
}

#[test]
fn process_exit_around_commit_does_not_publish_partial_snapshots() {
    let fixture = Fixture::new();
    let mut store = fixture.store(Retention::default());
    store.open_session("review", &fixture.baseline()).unwrap();
    let original = store
        .retain_snapshot("review", &manifest(b"existing"), false)
        .unwrap();
    drop(store);

    for mode in ["before", "after"] {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "abrupt_store_fixture"])
            .env("REMEOW_STORE_CHILD_MODE", mode)
            .env("REMEOW_STORE_CHILD_ROOT", &fixture.root)
            .env("REMEOW_STORE_CHILD_DATA", fixture.area.path().join("state"))
            .output()
            .unwrap();
        assert_eq!(
            child.status.code(),
            Some(73),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        let restarted = fixture.store(Retention::default());
        let published = usize::from(mode == "after");
        assert_eq!(restarted.snapshots("review").unwrap().len(), 1 + published);
        assert_eq!(
            restarted.pending_packets("review").unwrap().len(),
            published
        );
        assert_eq!(restarted.mutations("review").unwrap().len(), published);
        assert_eq!(
            restarted.snapshot("review", original.id).unwrap().manifest,
            manifest(b"existing")
        );
    }
}

#[test]
#[ignore = "subprocess fixture for abrupt store exit"]
fn abrupt_store_fixture() {
    let root = PathBuf::from(std::env::var_os("REMEOW_STORE_CHILD_ROOT").unwrap());
    let data = PathBuf::from(std::env::var_os("REMEOW_STORE_CHILD_DATA").unwrap());
    let workspace = GitBackend.discover(&root).unwrap().unwrap();
    let mut store = Store::open_in(&data, &workspace, Retention::default()).unwrap();
    let packet = pending_content(&store, "after-crash-packet", None);
    let existing = store.latest_snapshot("review").unwrap().unwrap().id;
    let mode = std::env::var("REMEOW_STORE_CHILD_MODE").unwrap();
    let contents = if mode == "before" {
        vec![b'x'; 4 * 1024 * 1024]
    } else {
        b"new snapshot".to_vec()
    };
    let pending = store
        .stage_handoff("review", &manifest(&contents), |id| {
            if mode == "before" {
                process::exit(73);
            }
            make_packet(packet, id)
        })
        .unwrap();
    let _guard = store
        .plan_mutation(
            "review",
            "recover-after-restart",
            existing,
            pending.snapshot_id,
        )
        .unwrap();
    process::exit(73);
}

#[test]
fn state_cli_can_open_a_new_worktree_store_concurrently() {
    let fixture = Fixture::new();
    let gate = Barrier::new(8);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    json_response(fixture.cli(&["state", "--json", "status"]))
                })
            })
            .collect();
        for worker in workers {
            let status = worker.join().unwrap();
            assert_eq!(status["result"], "status");
            assert_eq!(status["data"]["saved"], false);
        }
    });
}

#[test]
fn cli_captures_reports_and_compares_in_separate_processes() {
    let fixture = Fixture::new();
    fixture.write("test-file", b"first");
    fixture.commit_all();
    let capture = fixture.cli(&["state", "capture"]);
    assert!(
        capture.status.success(),
        "{}",
        String::from_utf8_lossy(&capture.stderr)
    );
    fixture.write("test-file", b"next");
    let diff = fixture.cli(&["state", "diff", "1"]);
    assert!(diff.status.success());
    assert_eq!(diff.stdout, b"M test-file\n");
    let no_handoff = fixture.cli(&["state", "diff"]);
    assert!(String::from_utf8_lossy(&no_handoff.stdout).contains("No review sent yet"));
    let status = fixture.cli(&["state", "status"]);
    assert!(String::from_utf8_lossy(&status.stdout).contains("Checkpoint 1"));
    let prune = fixture.cli(&["state", "prune", "--snapshots", "0"]);
    assert!(prune.status.success());
    assert!(String::from_utf8_lossy(&prune.stdout).contains("Removed checkpoint 1"));
}

#[test]
fn state_cli_json_keeps_its_field_names() {
    let fixture = Fixture::new();
    fixture.write("test-file", b"first");
    fixture.commit_all();
    fixture.write("test-file", b"next");
    let capture = json_response(fixture.cli(&["state", "capture", "--json"]));
    assert_eq!(capture["data"]["snapshot"]["id"], 1);
    let keys = |args: &[&str], path: &str| -> Vec<String> {
        json_response(fixture.cli(args))
            .pointer(path)
            .unwrap_or_else(|| panic!("no {path} in {args:?}"))
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    };
    assert_eq!(
        keys(&["state", "status", "--json"], ""),
        ["data", "result", "session_id", "version", "workspace"]
    );
    assert_eq!(
        keys(&["state", "status", "--json"], "/data"),
        [
            "baseline",
            "handoffs",
            "previous_iteration",
            "saved",
            "snapshots",
            "storage"
        ]
    );
    let review = keys(&["state", "review", "--json"], "/data/summary");
    for name in ["directives", "hunks", "reviewed_hunks", "threads"] {
        assert!(review.iter().any(|key| key == name), "{name} in {review:?}");
    }
    assert_eq!(
        keys(&["state", "diff", "1", "--json"], "/data"),
        ["changes", "coverage", "snapshot_id"]
    );
    let sent = json_response(fixture.cli(&["handoff", "status", "--json"]));
    assert_eq!(
        sent,
        serde_json::json!({"version": 1, "result": "status", "queue": []})
    );
}

#[test]
fn state_cli_retention_scope_and_editor_history_survive_independent_invocations() {
    let fixture = Fixture::new();
    fixture.write("review.md", b"before\n");
    fixture.write("unchanged.md", b"stable\n");
    fixture.commit_all();
    let run = |args: &[&str]| json_response(fixture.cli(args))["data"].clone();
    assert_eq!(
        run(&["state", "--json", "diff"])["snapshot_id"],
        serde_json::Value::Null
    );
    let first = run(&["state", "--json", "capture", "--name", "First review"]);
    let id = first["snapshot"]["id"].as_i64().unwrap().to_string();
    let scope = run(&["state", "--json", "scope", &id]);
    assert_eq!(scope["metadata"]["label"], "First review");
    assert_eq!(scope["metadata"]["coverage"]["included"], 2);
    assert_eq!(run(&["state", "--json", "pin", &id])["pinned"], true);

    fixture.write("review.md", b"after\n");
    let data = fixture.area.path().join("cli-state/remeow");
    let mut store = Store::open_in(&data, &fixture.workspace, Retention::default()).unwrap();
    let window = store
        .record_editor_window(
            "default",
            Path::new("review.md"),
            bytes(b"before\n"),
            bytes(b"after\n"),
        )
        .unwrap()
        .unwrap();
    drop(store);
    assert_eq!(
        run(&["state", "--json", "editor-windows"])[0]["after"],
        window.after
    );
    let status = run(&["state", "--json", "status"]);
    assert_eq!(status["snapshots"][1]["editor_image"], true);
    assert_eq!(status["snapshots"][2]["editor_image"], true);
    let status = fixture.cli(&["state", "status"]);
    assert!(String::from_utf8_lossy(&status.stdout).contains("saved by an editor"));
    let scope = fixture.cli(&["state", "scope", &window.after.to_string()]);
    assert!(!scope.status.success());
    assert!(String::from_utf8_lossy(&scope.stderr).contains("one file, saved by an editor"));
    let windows = fixture.cli(&["state", "editor-windows"]);
    assert!(windows.status.success());
    assert!(
        String::from_utf8_lossy(&windows.stdout)
            .contains("review.md changed while an editor was open")
    );
    let changes = run(&["state", "--json", "diff", &window.before.to_string()]);
    assert_eq!(changes["changes"].as_array().unwrap().len(), 1);
    assert_eq!(changes["changes"][0]["kind"], "modified");
    assert_eq!(
        run(&["state", "--json", "diff", &window.after.to_string()])["changes"],
        serde_json::json!([])
    );
    let unchanged = fixture.cli(&["state", "diff", &window.after.to_string()]);
    assert!(unchanged.status.success());
    assert!(String::from_utf8_lossy(&unchanged.stdout).contains("No changes since checkpoint"));

    let pruned = run(&["state", "--json", "prune", "--snapshots", "1"]);
    assert_eq!(
        pruned["pruned"],
        serde_json::json!([window.before, window.after])
    );
    let status = run(&["state", "--json", "status"]);
    assert_eq!(status["snapshots"].as_array().unwrap().len(), 1);
    assert_eq!(status["snapshots"][0]["pinned"], true);
    assert_eq!(run(&["state", "--json", "unpin", &id])["pinned"], false);
    assert_eq!(
        run(&["state", "--json", "prune", "--snapshots", "0"])["pruned"],
        serde_json::json!([id.parse::<i64>().unwrap()])
    );
    assert!(!fixture.cli(&["state", "scope", &id]).status.success());
}

#[test]
fn reference_cli_reports_validated_updates_and_preserves_state_on_failure() {
    let fixture = Fixture::new();
    fixture.write("spec.md", b"# Spec\n");
    fixture.commit_all();
    assert!(fixture.cli(&["state", "capture"]).status.success());
    let reference = fixture.area.path().join("reference.json");
    fs::write(
        &reference,
        br#"{"kind":"specification","id":"SPC-1","label":"Original specification","path":[{"encoding":"utf8","value":"spec.md"}]}"#,
    )
    .unwrap();
    let put = || fixture.cli(&["state", "references", "put", reference.to_str().unwrap()]);
    let saved = put();
    assert!(saved.status.success(), "{saved:?}");
    assert!(String::from_utf8_lossy(&saved.stdout).contains("Specification SPC-1"));
    fs::write(&reference, vec![b'x'; 32 * 1024 + 1]).unwrap();
    let oversized = put();
    assert!(!oversized.status.success());
    assert!(String::from_utf8_lossy(&oversized.stderr).contains("larger than 32 KiB"));
    fs::write(&reference, b"invalid JSON").unwrap();
    assert!(!put().status.success());
    let invalid = fixture.cli(&["state", "references", "remove", "invalid", "SPC-1"]);
    assert!(!invalid.status.success());
    let listed = json_response(fixture.cli(&["state", "--json", "references", "list"]));
    assert_eq!(listed["data"].as_array().unwrap().len(), 1);
    assert_eq!(listed["data"][0]["label"], "Original specification");
    let removed = json_response(fixture.cli(&[
        "state",
        "--json",
        "references",
        "remove",
        "specification",
        "SPC-1",
    ]));
    assert_eq!(removed["data"], serde_json::json!([]));
}

#[test]
fn starlark_budgets_are_used_by_the_state_cli() {
    let fixture = Fixture::new();
    fixture.write("track", b"many bytes");
    fixture.commit_all();
    let config = fixture.area.path().join("settings.star");
    let config_path = config.to_str().unwrap();
    fs::write(
        &config,
        "settings = config(storage = storage(file_bytes = 2))\n",
    )
    .unwrap();
    let denied = fixture.cli(&["--config", config_path, "state", "capture"]);
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("exceeds capture budget"));
    fs::write(
        &config,
        "settings = config(storage = storage(retained_snapshots = 1))\n",
    )
    .unwrap();
    for _ in 0..2 {
        let captured = fixture.cli(&["--config", config_path, "state", "capture"]);
        assert!(
            captured.status.success(),
            "{}",
            String::from_utf8_lossy(&captured.stderr)
        );
        if captured.stdout.starts_with(b"Saved checkpoint 2") {
            assert!(String::from_utf8_lossy(&captured.stdout).contains("Removed checkpoint 1"));
            return;
        }
    }
    panic!("second capture did not report automatic pruning");
}

#[test]
fn conversation_cli_acknowledges_original_target_and_imports_fallback_once() {
    use remeow::store::{Activity, ActivityReport, CommentAccess};
    use std::time::{SystemTime, UNIX_EPOCH};

    let fixture = Fixture::new();
    fixture.write("spec.md", b"# Spec\n");
    fixture.commit_all();
    let target = observation(&fixture.root, "conversation-target");
    let target_path = fixture.area.path().join("observed.json");
    fs::write(&target_path, serde_json::to_vec(&target).unwrap()).unwrap();
    let data = fixture.area.path().join("cli-state/remeow");
    let mut store = Store::open_in(&data, &fixture.workspace, Retention::default()).unwrap();
    store.open_session("default", &fixture.baseline()).unwrap();
    let binding = store.connect_agent("default", &target).unwrap();
    let access = CommentAccess {
        session: "default",
        binding: binding.id,
        observed: &target,
    };
    let id = binding.id.to_string();
    let command = |args: &[&str], json: bool| {
        let mut command = fixture.command(&[]);
        command.arg("comments");
        if json {
            command.arg("--json");
        }
        command
            .args(["--binding", &id, "--observed"])
            .arg(&target_path)
            .args(args);
        command
    };
    let cli = |args: &[&str]| command(args, true);
    let plain = |args: &[&str]| {
        let output = command(args, false).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let before = store.session("default").unwrap().unwrap().state;
    let first = store
        .send_message(
            "default",
            &binding,
            GENERAL_THREAD,
            &message("First question", None),
        )
        .unwrap();
    let second = store
        .send_message(
            "default",
            &binding,
            GENERAL_THREAD,
            &message("Second question", None),
        )
        .unwrap();
    let page = json_response(cli(&["list"]).output().unwrap());
    assert_eq!(
        page["events"][0]["message"]["delivery_id"],
        first.delivery_id
    );
    assert_eq!(
        page["events"][1]["message"]["delivery_id"],
        second.delivery_id
    );
    let read = |delivery: &str| json_response(cli(&["delivery", delivery]).output().unwrap());
    assert_eq!(
        read(&second.delivery_id)["message"]["body"],
        "Second question"
    );
    assert_eq!(read(&second.delivery_id)["receipt"]["acknowledged"], false);
    let plain_delivery = plain(&["delivery", &second.delivery_id]);
    assert!(plain_delivery.contains(&second.delivery_id));
    assert!(plain_delivery.contains("Not received yet"));
    assert!(plain_delivery.contains("Second question"));
    assert!(!plain_delivery.contains("First question"));
    let page_text = plain(&["list", "--limit", "1"]);
    assert!(page_text.contains("First question"));
    assert!(!page_text.contains("Second question"));
    assert!(page_text.lines().last().unwrap().ends_with(" more"));
    let list = || {
        json_response(
            cli(&["list", "--consumer", "chat-reader"])
                .output()
                .unwrap(),
        )
    };
    assert_eq!(list()["events"], page["events"]);
    json_response(
        cli(&[
            "checkpoint",
            "--consumer",
            "chat-reader",
            "--cursor",
            page["next_cursor"].as_str().unwrap(),
        ])
        .output()
        .unwrap(),
    );
    assert_eq!(
        read(&first.delivery_id)["message"]["body"],
        "First question"
    );
    assert_eq!(list()["events"], serde_json::json!([]));
    assert_eq!(store.unread_messages("default").unwrap(), 0);
    let response_path = fixture.area.path().join("reply.txt");
    fs::write(&response_path, "FALLBACK_REPLY").unwrap();
    let imported = |delivery: &str, event: &str| {
        json_response(
            cli(&[
                "import-reply",
                "--delivery-id",
                delivery,
                "--event-id",
                event,
                "--input",
            ])
            .arg(&response_path)
            .output()
            .unwrap(),
        )
    };
    let first_import = imported(&first.delivery_id, "turn-1");
    assert!(first_import["message_id"].is_number());
    assert_eq!(imported(&first.delivery_id, "turn-1")["replayed"], true);
    let post_path = fixture.area.path().join("post.json");
    fs::write(
        &post_path,
        serde_json::to_vec(&serde_json::json!({
            "id": "structured-2", "target": {"kind":"general"}, "body":"STRUCTURED_REPLY",
            "delivery_id": second.delivery_id
        }))
        .unwrap(),
    )
    .unwrap();
    json_response(cli(&["post", "--input"]).arg(&post_path).output().unwrap());
    assert!(imported(&second.delivery_id, "turn-2")["message_id"].is_null());
    let current = store.conversation("default", GENERAL_THREAD).unwrap();
    assert_eq!(current.lines.len(), 4);
    assert_eq!(
        current
            .lines
            .iter()
            .filter(|line| line.unstructured)
            .count(),
        1
    );
    assert_eq!(store.unread_messages("default").unwrap(), 2);
    assert_eq!(store.session("default").unwrap().unwrap().state, before);

    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap();
    let report = ActivityReport {
        sequence: 10,
        state: Activity::NeedsAttention,
        observed_at: now,
        ttl: 30,
    };
    assert_eq!(store.agent_activity("default").unwrap(), Activity::Unknown);
    store.report_agent_activity(&access, report).unwrap();
    store.report_agent_activity(&access, report).unwrap();
    assert_eq!(
        store.agent_activity("default").unwrap(),
        Activity::NeedsAttention
    );
    assert!(
        store
            .report_agent_activity(
                &access,
                ActivityReport {
                    state: Activity::Idle,
                    ..report
                }
            )
            .is_err()
    );
    assert!(
        store
            .report_agent_activity(
                &access,
                ActivityReport {
                    sequence: 9,
                    ..report
                }
            )
            .is_err()
    );

    let replacement = observation(&fixture.root, "replacement");
    let new_id = store.connect_agent("default", &replacement).unwrap().id;
    let new_access = CommentAccess {
        session: "default",
        binding: new_id,
        observed: &replacement,
    };
    assert_eq!(store.agent_activity("default").unwrap(), Activity::Unknown);
    assert!(
        store
            .delivered_message(&new_access, &first.delivery_id)
            .is_err()
    );
    assert!(store.delivered_message(&access, "chat-999999").is_err());
    assert!(
        store
            .report_agent_activity(
                &access,
                ActivityReport {
                    observed_at: now - 60,
                    ..report
                }
            )
            .is_err()
    );
    assert!(
        store
            .acknowledge_message(&new_access, &first.delivery_id)
            .is_err()
    );
    assert!(
        !store
            .retry_message("default", first.message_id)
            .unwrap()
            .acknowledged
    );
    let ack = json_response(cli(&["ack", &first.delivery_id]).output().unwrap());
    assert_eq!(ack["receipt"]["acknowledged"], true);
    assert_eq!(
        plain(&["ack", &first.delivery_id]),
        format!("Received {}\n", first.delivery_id)
    );
    assert!(plain(&["delivery", &first.delivery_id]).contains("Received"));
    assert_eq!(read(&first.delivery_id)["receipt"]["acknowledged"], true);
    assert_eq!(
        json_response(cli(&["ack", &first.delivery_id]).output().unwrap()),
        ack
    );
    assert!(
        store
            .retry_message("default", first.message_id)
            .unwrap()
            .acknowledged
    );
    assert!(
        store
            .import_unstructured_reply(&access, &second.delivery_id, "turn-late", "late completion")
            .is_err()
    );
}

#[test]
fn plain_directory_shares_agent_binding_comments_and_handoff_across_processes() {
    let area = TempDir::new().unwrap();
    let root = area.path().canonicalize().unwrap().join("folder");
    let state = area.path().join("state");
    let target_file = area.path().join("target.json");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("design.md"), "# initial\n").unwrap();
    let target = observation(&root, "plain-folder-agent");
    fs::write(&target_file, serde_json::to_vec(&target).unwrap()).unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_remeow"))
            .current_dir(area.path())
            .env("XDG_STATE_HOME", &state)
            .env("XDG_CONFIG_HOME", area.path().join("config"))
            .arg("--directory")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
    };
    let agent = json_response(cli(&[
        "agent",
        "--json",
        "connect",
        target_file.to_str().unwrap(),
    ]));
    let id = agent["binding"]["id"].as_i64().unwrap().to_string();
    let preview = json_response(cli(&[
        "handoff",
        "--json",
        "preview",
        "--task",
        "--goal",
        "Edit design",
    ]));
    let receipt = json_response(cli(&[
        "handoff",
        "--json",
        "send",
        "--task",
        "--goal",
        "Edit design",
        "--approve",
        preview["approval"].as_str().unwrap(),
    ]));
    let delivery = receipt["receipt"]["packet_id"].as_str().unwrap();
    let claim = json_response(cli(&[
        "handoff",
        "--json",
        "claim",
        delivery,
        "--binding",
        &id,
        "--observed",
        target_file.to_str().unwrap(),
        "--consumer",
        "folder-fixture",
    ]));
    assert_eq!(
        claim["packet"]["content"]["workspace"]["backend"],
        "directory"
    );
    let source = json_response(cli(&[
        "comments",
        "--json",
        "--binding",
        &id,
        "--observed",
        target_file.to_str().unwrap(),
        "source",
        "design.md",
    ]));
    fs::write(root.join("design.md"), "# edited\n").unwrap();
    let replacement = json_response(cli(&[
        "comments",
        "--json",
        "--binding",
        &id,
        "--observed",
        target_file.to_str().unwrap(),
        "source",
        "design.md",
    ]));
    assert_ne!(source["source_version"], replacement["source_version"]);
    let post = area.path().join("post.json");
    fs::write(
        &post,
        serde_json::to_vec(&serde_json::json!({
            "id":"plain-reply", "target":{"kind":"general"}, "body":"Updated plain folder",
            "delivery_id":delivery,
        }))
        .unwrap(),
    )
    .unwrap();
    json_response(cli(&[
        "comments",
        "--json",
        "--binding",
        &id,
        "--observed",
        target_file.to_str().unwrap(),
        "post",
        "--input",
        post.to_str().unwrap(),
    ]));
    let listed = json_response(cli(&[
        "comments",
        "--json",
        "--binding",
        &id,
        "--observed",
        target_file.to_str().unwrap(),
        "list",
    ]));
    assert!(
        listed["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["message"]["body"] == "Updated plain folder")
    );
    let diff = cli(&["state", "diff"]);
    assert!(diff.status.success());
    assert_eq!(String::from_utf8_lossy(&diff.stdout), "M design.md\n");
    assert!(!root.join(".git").exists());
}

#[test]
fn standalone_thread_resolution_and_reattachment_preserve_original_evidence() {
    use remeow::{
        packet::{LineRange, Location, RepoPath, Side},
        store::{DirectiveEvidence, ThreadAnchor},
    };
    let fixture = Fixture::new();
    fixture.write("spec.md", b"# Spec\nNew section\n");
    fixture.commit_all();
    let mut store = fixture.store(Retention::default());
    store.open_session("default", &fixture.baseline()).unwrap();
    let original = ThreadAnchor {
        location: Location {
            path: RepoPath::from_relative(Path::new("spec.md")).unwrap(),
            range: Some(LineRange { start: 1, end: 1 }),
            side: Side::Current,
            symbol: None,
            source_generation: "fixture".into(),
            excerpt: Some("# Spec".into()),
            provenance: None,
        },
        evidence: Some(DirectiveEvidence {
            document: "fixture".into(),
            before: String::new(),
            after: String::new(),
            syntax_key: None,
        }),
    };
    let id = store
        .open_code_thread("default", &original, &message("Original question", None))
        .unwrap();
    let mut moved = original.clone();
    moved.location.range = Some(LineRange { start: 2, end: 2 });
    moved.location.excerpt = Some("New section".into());
    store
        .reattach_code_thread("default", id, &original, &moved)
        .unwrap();
    assert!(
        store
            .reattach_code_thread("default", id, &original, &moved)
            .is_err()
    );
    store
        .set_code_thread_state("default", id, ThreadState::Open, true)
        .unwrap();
    assert!(
        store
            .set_code_thread_state("default", id, ThreadState::Open, true)
            .is_err()
    );
    let room = store.conversation("default", id).unwrap();
    assert_eq!(room.thread.original_anchor, Some(original));
    assert_eq!(room.thread.confirmed_anchor, Some(moved));
    assert_eq!(room.thread.state, ThreadState::Resolved);
    assert_eq!(room.lines[0].message.body, "Original question");
    store
        .set_code_thread_state("default", id, ThreadState::Resolved, false)
        .unwrap();
    assert_eq!(
        store.conversation("default", id).unwrap().thread.state,
        ThreadState::Open
    );
    assert!(
        store
            .set_code_thread_state("default", GENERAL_THREAD, ThreadState::Open, true)
            .is_err()
    );
}
