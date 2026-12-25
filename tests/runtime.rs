// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{io, time::Duration};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use futures_util::stream;
use remeow::{
    app::{
        App, Update,
        runtime::{Runtime, RuntimeEvent},
        workers::{Lane, ReadKind, Workers},
    },
    domain::WorkspaceVersion,
};
use tokio::{sync::oneshot, time::timeout};

#[tokio::test]
async fn keyboard_input_reaches_the_reducer_while_blocking_work_is_running() {
    let (started_tx, started_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let mut runtime = Runtime::new(Workers::new(WorkspaceVersion::default()));
    let ticket = runtime.workers.read_blocking(ReadKind::Refresh, move |_| {
        started_tx.send(()).unwrap();
        release_rx.blocking_recv().unwrap();
        Ok("updated")
    });
    timeout(Duration::from_secs(2), started_rx)
        .await
        .unwrap()
        .unwrap();
    let mut idle = stream::pending();
    assert!(matches!(
        runtime.next(&mut idle).await.unwrap(),
        RuntimeEvent::Render
    ));

    let key = Event::Key(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE));
    let mut input = stream::iter([Ok(key)]);
    let event = timeout(Duration::from_secs(2), runtime.next(&mut input))
        .await
        .unwrap()
        .unwrap();
    let RuntimeEvent::Input(event) = event else {
        panic!("input must be delivered while refresh is blocked");
    };
    let mut app = App::new("workspace", 90, 24);
    app.use_keys(remeow::config::KeySet::Vim);
    assert_eq!(app.handle(event), Update::Redraw);
    release_tx.send(()).unwrap();
    let RuntimeEvent::Worker(result) = runtime.next(&mut idle).await.unwrap() else {
        panic!("refresh did not return");
    };
    assert_eq!(result.ticket, ticket);
    assert_eq!(result.result.unwrap(), "updated");
}

#[tokio::test]
async fn search_discards_running_old_sessions_and_superseded_pending_requests() {
    let mut workers = Workers::new(WorkspaceVersion::default());
    let (cancelled_tx, cancelled_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    workers.read(ReadKind::Search, |cancel| async move {
        cancel.cancelled().await;
        cancelled_tx.send(()).unwrap();
        release_rx.await.unwrap();
        Ok("obsolete result")
    });
    workers.set_workspace(WorkspaceVersion {
        session: 1,
        generation: 1,
    });
    workers.read(ReadKind::Search, |_| async {
        panic!("superseded pending requests must not run");
    });
    let latest = workers.read(ReadKind::Search, |_| async { Ok("latest result") });
    timeout(Duration::from_secs(2), cancelled_rx)
        .await
        .unwrap()
        .unwrap();
    release_tx.send(()).unwrap();

    let completion = workers.next_completion().await.unwrap();
    assert_eq!(completion.ticket, latest);
    assert_eq!(completion.result.unwrap(), "latest result");
    assert!(workers.next_completion().await.is_none());
}

#[tokio::test]
async fn shutdown_drains_accepted_effects_in_order_across_a_workspace_switch() {
    let mut workers = Workers::new(WorkspaceVersion::default());
    let mut accepted = Vec::new();
    loop {
        let value = accepted.len();
        match workers.effect(move |_| async move { Ok(value) }) {
            Ok(ticket) => accepted.push(ticket),
            Err(error) => {
                assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
                break;
            }
        }
        assert!(accepted.len() < 32, "the effect lane must be bounded");
    }
    assert!(accepted.len() > 1);
    workers.set_workspace(WorkspaceVersion {
        session: 2,
        generation: 1,
    });
    let completed = workers.shutdown().await;
    assert_eq!(completed.len(), accepted.len());
    for (index, (completion, ticket)) in completed.into_iter().zip(accepted).enumerate() {
        assert_eq!(completion.ticket, ticket);
        assert_eq!(completion.lane, Lane::Effect);
        assert_eq!(completion.result.unwrap(), index);
    }
}

#[tokio::test(start_paused = true)]
async fn frame_invalidation_coalesces_until_the_next_frame_slot() {
    let mut runtime = Runtime::new(Workers::<()>::new(WorkspaceVersion::default()));
    let mut input = stream::pending();
    assert!(matches!(
        runtime.next(&mut input).await.unwrap(),
        RuntimeEvent::Render
    ));
    assert!(
        timeout(Duration::from_secs(1), runtime.next(&mut input))
            .await
            .is_err()
    );

    runtime.invalidate();
    assert!(matches!(
        runtime.next(&mut input).await.unwrap(),
        RuntimeEvent::Render
    ));
    runtime.invalidate();
    runtime.invalidate();
    assert!(
        timeout(Duration::from_millis(5), runtime.next(&mut input))
            .await
            .is_err()
    );
    assert!(matches!(
        runtime.next(&mut input).await.unwrap(),
        RuntimeEvent::Render
    ));
    assert!(
        timeout(Duration::from_secs(1), runtime.next(&mut input))
            .await
            .is_err()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn timed_out_and_cancelled_children_are_reaped() {
    use std::{fs, process::Stdio};

    use remeow::app::workers::run_child;
    use tokio::{process::Command, time::sleep};
    use tokio_util::sync::CancellationToken;

    // The child writes its real PID before exec, allowing the test to check
    // process lifetime independently of the result reported by the worker.
    for (name, expected) in [
        ("timeout", io::ErrorKind::TimedOut),
        ("cancel", io::ErrorKind::Interrupted),
    ] {
        let path =
            std::env::temp_dir().join(format!("remeow-runtime-{}-{name}", std::process::id()));
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", r#"printf '%s' "$$" > "$1"; exec sleep 30"#, "test"])
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let cancel = CancellationToken::new();
        let deadline = if name == "timeout" {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(5)
        };
        let child = tokio::spawn(run_child(command, cancel.clone(), deadline));
        let pid = timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(pid) = fs::read_to_string(&path)
                    && !pid.is_empty()
                {
                    break pid;
                }
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        if name == "cancel" {
            cancel.cancel();
        }
        assert_eq!(child.await.unwrap().unwrap_err().kind(), expected);
        let exists = Command::new("/bin/kill")
            .args(["-0", &pid])
            .stderr(Stdio::null())
            .status()
            .await
            .unwrap()
            .success();
        fs::remove_file(path).unwrap();
        assert!(!exists, "the {name} case left its child running");
    }
    // No child is started if the token is already cancelled.
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        run_child(
            Command::new("a command that does not exist"),
            cancel,
            Duration::ZERO
        )
        .await
        .unwrap_err()
        .kind(),
        io::ErrorKind::Interrupted
    );
}

#[tokio::test]
async fn workspace_switch_cancels_running_status_and_check_reads() {
    let mut workers = Workers::<()>::new(WorkspaceVersion::default());
    let mut acknowledgements = Vec::new();
    for kind in [ReadKind::LiveStatus, ReadKind::Checks] {
        let (cancelled_tx, cancelled_rx) = oneshot::channel();
        workers.read(kind, move |cancel| async move {
            cancel.cancelled().await;
            cancelled_tx.send(()).unwrap();
            Ok(())
        });
        acknowledgements.push(cancelled_rx);
    }
    workers.set_workspace(WorkspaceVersion {
        session: 1,
        generation: 1,
    });
    for acknowledgement in acknowledgements {
        timeout(Duration::from_secs(2), acknowledgement)
            .await
            .unwrap()
            .unwrap();
    }
    assert!(workers.next_completion().await.is_none());
}
