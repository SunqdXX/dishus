//! `dishus setup-input` end to end, without root: `sudo`, `udevadm` and `modprobe` are stand-ins
//! on PATH, the files go under a temp root (DISHUS_SETUP_ROOT) and the device checked is a temp
//! file (DISHUS_UINPUT) that the fake `modprobe` creates.
#![cfg(target_os = "linux")]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("dishus-setup-{tag}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    d
}

fn script(dir: &Path, name: &str, body: &str) {
    let p = dir.join(name);
    fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A fake system: returns (root, device, log, PATH).
fn fake(tag: &str) -> (PathBuf, PathBuf, PathBuf, String) {
    let d = tmp(tag);
    let bin = d.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let dev = d.join("uinput");
    let log = d.join("calls.log");
    let l = log.display();
    script(
        &bin,
        "sudo",
        &format!("echo \"sudo $1 $2\" >> {l}; exec \"$@\""),
    );
    script(&bin, "udevadm", &format!("echo \"udevadm $*\" >> {l}"));
    script(
        &bin,
        "modprobe",
        &format!("echo \"modprobe $*\" >> {l}; touch {}", dev.display()),
    );
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    (d.join("root"), dev, log, path)
}

fn dishus(root: &Path, dev: &Path, path: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dishus"))
        .arg("setup-input")
        .args(args)
        .env("DISHUS_SETUP_ROOT", root)
        .env("DISHUS_UINPUT", dev)
        .env("PATH", path)
        .output()
        .unwrap()
}

#[test]
fn sets_up_uinput_with_one_sudo_and_checks_the_result() {
    let (root, dev, log, path) = fake("run");
    let out = dishus(&root, &dev, &path, &["--yes"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("Done: keyboard and mouse work now"),
        "{stdout}"
    );

    let rule = fs::read_to_string(root.join("etc/udev/rules.d/70-dishus-uinput.rules")).unwrap();
    assert_eq!(
        rule,
        "KERNEL==\"uinput\", SUBSYSTEM==\"misc\", TAG+=\"uaccess\", OPTIONS+=\"static_node=uinput\"\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("etc/modules-load.d/uinput.conf")).unwrap(),
        "uinput\n"
    );
    let mode = fs::metadata(root.join("etc/udev/rules.d/70-dishus-uinput.rules"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o644);

    let calls = fs::read_to_string(&log).unwrap();
    assert_eq!(calls.matches("sudo ").count(), 1, "one sudo: {calls}");
    assert!(calls.starts_with("sudo sh -c"), "{calls}");
    assert!(calls.contains("udevadm control --reload"));
    assert!(calls.contains("modprobe uinput"));
    assert!(
        calls.contains(
            "udevadm trigger --action=change --subsystem-match=misc --sysname-match=uinput"
        )
    );
    cleanup(&root);
}

#[test]
fn says_when_a_new_login_is_needed() {
    let (root, dev, _log, path) = fake("relogin");
    // modprobe "works" but the device stays unwritable for this login
    let bin = Path::new(path.split(':').next().unwrap());
    script(bin, "modprobe", "true");
    let out = dishus(&root, &dev, &path, &["--yes"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success());
    assert!(stdout.contains("Log out and back in"), "{stdout}");
    cleanup(&root);
}

#[test]
fn already_set_up_changes_nothing() {
    let (root, dev, log, path) = fake("done");
    fs::write(&dev, "").unwrap();
    let out = dishus(&root, &dev, &path, &[]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("already set up"));
    assert!(!log.exists(), "no sudo when nothing is needed");
    assert!(!root.exists());
    cleanup(&root);
}

#[test]
fn print_only_prints_and_asking_needs_a_terminal() {
    let (root, dev, log, path) = fake("print");
    let out = dishus(&root, &dev, &path, &["--print"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("modprobe uinput") && stdout.contains("70-dishus-uinput.rules"));

    // no --yes and stdin is not a terminal: refuse rather than guess
    let out = dishus(&root, &dev, &path, &[]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a terminal"));
    assert!(!log.exists() && !root.exists(), "nothing ran");
    cleanup(&root);
}

fn cleanup(root: &Path) {
    let _ = fs::remove_dir_all(root.parent().unwrap());
}
