//! `dishus setup-input` (Linux): lets the person at this PC's screen use `/dev/uinput`, so the
//! phone can type and click. Without it DiShus is view-only.
//!
//! It shows a short shell script, asks once, and runs exactly that script with one `sudo`:
//! the udev rule (`uaccess`: the user at the local seat, not everyone), `uinput` in
//! modules-load.d, a udev reload, `modprobe uinput` and a re-trigger of the uinput device only.
//! `--print` only shows the script. Nothing else runs as root. The daemon notices the access by
//! itself (it retries `/dev/uinput` while in use), so no restart is needed.
//!
//! Tests only: `DISHUS_SETUP_ROOT` puts the two files under that folder instead of `/` and
//! `DISHUS_UINPUT` names the device to check.

use std::{
    io::{BufRead, IsTerminal, Write},
    path::PathBuf,
    process::Command,
};

use anyhow::{Context, Result, bail};

const RULE: &str = include_str!("../../../packaging/udev/70-dishus-uinput.rules");
const RULE_PATH: &str = "/etc/udev/rules.d/70-dishus-uinput.rules";
const MODULE_PATH: &str = "/etc/modules-load.d/uinput.conf";

fn uinput() -> PathBuf {
    std::env::var_os("DISHUS_UINPUT").map_or_else(|| PathBuf::from("/dev/uinput"), PathBuf::from)
}

fn writable() -> bool {
    std::fs::OpenOptions::new()
        .write(true)
        .open(uinput())
        .is_ok()
}

/// Single-quoted for sh.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The script run as root (and shown first). `root` prefixes the two file paths (tests).
pub fn script(root: &str) -> String {
    let rule: String = RULE
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| format!("{l}\n"))
        .collect();
    let rule_path = format!("{root}{RULE_PATH}");
    let module_path = format!("{root}{MODULE_PATH}");
    format!(
        "set -e\n\
         mkdir -p {rdir} {mdir}\n\
         printf '%s' {rule} > {rp}\n\
         chmod 644 {rp}\n\
         echo uinput > {mp}\n\
         chmod 644 {mp}\n\
         udevadm control --reload\n\
         modprobe uinput\n\
         udevadm trigger --action=change --subsystem-match=misc --sysname-match=uinput\n\
         udevadm settle\n",
        rdir = quote(&format!("{root}/etc/udev/rules.d")),
        mdir = quote(&format!("{root}/etc/modules-load.d")),
        rule = quote(&rule),
        rp = quote(&rule_path),
        mp = quote(&module_path),
    )
}

fn running_as_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("Uid:"))
                .and_then(|v| v.split_whitespace().nth(1).map(|e| e == "0"))
        })
        .unwrap_or(false)
}

pub fn run(print_only: bool, yes: bool) -> Result<()> {
    let root = std::env::var("DISHUS_SETUP_ROOT").unwrap_or_default();
    let script = script(&root);
    if print_only {
        println!("# Run once, as root (for example: sudo sh -c '…' or paste into a root shell):");
        print!("{script}");
        return Ok(());
    }
    if writable() {
        println!(
            "Keyboard and mouse access is already set up ({} is writable).",
            uinput().display()
        );
        return Ok(());
    }
    if running_as_root() {
        bail!(
            "run this as your normal user, not with sudo: it asks for root itself, only for the \
             steps below, and checks the result for you"
        );
    }
    println!(
        "The phone can watch this PC but not type or click: DiShus needs /dev/uinput (a virtual \
         keyboard and mouse).\n\n\
         This runs once, as root (sudo asks for your password):\n"
    );
    for l in script.lines().skip(1) {
        println!("    {l}");
    }
    println!(
        "\nThe rule lets whoever sits at this PC's screen create virtual input devices. On a PC \
         that several people use, that lets one of them type into another's session.\n"
    );
    if !yes {
        if !std::io::stdin().is_terminal() {
            bail!("not a terminal: run it in one, or pass --yes (or --print to do it by hand)");
        }
        print!("Continue? [y/N] ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().lock().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            println!("Nothing changed.");
            return Ok(());
        }
    }
    let status = Command::new("sudo")
        .args(["sh", "-c", &script])
        .status()
        .context("running sudo (is it installed? `dishus setup-input --print` shows the steps)")?;
    if !status.success() {
        bail!("the setup didn't finish ({status}); nothing else was changed by DiShus");
    }
    if writable() {
        println!(
            "\nDone: keyboard and mouse work now. The phone can type within a second or two; \
             no restart needed."
        );
    } else {
        println!(
            "\nThe rule is installed, but this login doesn't have the access yet. Log out and \
             back in (or restart the PC), then check with `dishus doctor`."
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_writes_the_rule_and_module_and_retriggers_only_uinput() {
        let s = script("");
        assert!(s.contains(
            r#"KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput""#
        ));
        assert!(s.contains("> '/etc/udev/rules.d/70-dishus-uinput.rules'"));
        assert!(s.contains("echo uinput > '/etc/modules-load.d/uinput.conf'"));
        assert!(s.contains("--sysname-match=uinput"));
        assert!(!s.contains('#'), "comments stay out of the installed rule");
        assert!(s.starts_with("set -e\n"));
    }

    #[test]
    fn quoting_survives_single_quotes() {
        assert_eq!(quote("a'b"), r"'a'\''b'");
    }
}
