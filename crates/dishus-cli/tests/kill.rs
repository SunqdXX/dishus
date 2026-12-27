//! `dishus kill` when the daemon doesn't answer. `systemctl` is a stand-in, the only thing on
//! PATH, so the real service is never touched.
#![cfg(target_os = "linux")]

use std::os::unix::{fs::PermissionsExt, net::UnixListener};
use std::path::Path;
use std::process::{Command, Output};

fn kill(home: &Path, state: &str, systemctl: &str) -> Output {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ctl = bin.join("systemctl");
    std::fs::write(&ctl, format!("#!/bin/sh\n{systemctl}\n")).unwrap();
    std::fs::set_permissions(&ctl, std::fs::Permissions::from_mode(0o755)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_dishus"))
        .arg("kill")
        .current_dir(home)
        .env_clear()
        .env("PATH", &bin)
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home.join("run"))
        .env("XDG_STATE_HOME", state)
        .output()
        .unwrap()
}

#[test]
fn stopped_and_locked_is_a_success() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let out = kill(dir.path(), state.to_str().unwrap(), "exit 0");
    assert!(out.status.success(), "{out:?}");
    assert!(state.join("dishus/lockdown").exists());
}

/// Stopping the service does nothing to a daemon started by hand: say so, never "stopped".
#[test]
fn a_daemon_that_survives_is_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run/dishus");
    std::fs::create_dir_all(&run).unwrap();
    let _hung = UnixListener::bind(run.join("control.sock")).unwrap();
    let state = dir.path().join("state");
    let out = kill(dir.path(), state.to_str().unwrap(), "exit 0");
    assert!(!out.status.success(), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("still running"), "{err}");
}

#[test]
fn a_failed_stop_is_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let out = kill(dir.path(), state.to_str().unwrap(), "exit 1");
    assert!(!out.status.success(), "{out:?}");
}

/// The daemon ignores a relative XDG path, so the lock must not go there either.
#[test]
fn relative_state_dir_is_ignored_like_the_daemon_does() {
    let dir = tempfile::tempdir().unwrap();
    kill(dir.path(), "rel-state", "exit 0");
    assert!(dir.path().join(".local/state/dishus/lockdown").exists());
}
