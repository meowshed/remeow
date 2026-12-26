// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    io,
    path::Path,
    process::{Command, Output},
};

fn daemon(state: &Path, command: &str) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_remeow"))
        .env("XDG_STATE_HOME", state)
        .args(["daemon", command])
        .output()
}

#[test]
fn concurrent_starts_share_one_lifecycle_and_stop_removes_the_endpoint() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let state = area.path().join("state");
    struct Cleanup<'a>(&'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = daemon(self.0, "stop");
        }
    }
    let _cleanup = Cleanup(&state);
    let (a, b) = std::thread::scope(|scope| {
        let first = scope.spawn(|| daemon(&state, "start"));
        let second = daemon(&state, "start");
        (first.join().unwrap(), second)
    });
    let (a, b) = (a?, b?);
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
    assert_eq!(a.stdout, b.stdout);
    let status = daemon(&state, "status")?;
    assert_eq!(status.stdout, a.stdout);
    assert!(String::from_utf8_lossy(&status.stdout).contains("0 subscriptions"));
    assert!(daemon(&state, "stop")?.status.success());
    assert!(!state.join("remeow/daemon/endpoint.json").exists());
    assert!(!daemon(&state, "status")?.status.success());
    Ok(())
}

#[test]
fn a_stopped_daemon_can_start_again_at_once() -> io::Result<()> {
    let area = tempfile::tempdir()?;
    let state = area.path().join("state");
    for _ in 0..10 {
        let start = daemon(&state, "start")?;
        let stop = daemon(&state, "stop")?;
        for output in [start, stop] {
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{error}");
        }
        assert!(!state.join("remeow/daemon/endpoint.json").exists());
    }
    Ok(())
}
