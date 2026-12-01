//! A SIGINT/SIGTERM/SIGHUP to fanout must stop the running task trees too.
//!
//! Tasks live in their own process groups, so the terminal's signal never
//! reaches them; fanout has to relay it.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fanout-abort-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).unwrap();
    dir
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn wait_for(mut done: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn abort_with(signal: &str, tag: &str) {
    let dir = scratch(tag);
    let pidfile = dir.join("sleep.pid");

    fs::write(
        dir.join("package.json"),
        r#"{ "name": "ws", "scripts": { "slow": "x" } }"#,
    )
    .unwrap();
    fs::write(dir.join("package-lock.json"), "{}").unwrap();

    // Stand-in for `npm run slow`: a tree with a grandchild that outlives
    // its parent unless the whole group is killed.
    let npm = dir.join("bin/npm");
    fs::write(
        &npm,
        format!(
            "#!/bin/sh\nsleep 300 &\necho $! > {}\nwait\n",
            pidfile.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&npm, fs::Permissions::from_mode(0o755)).unwrap();

    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut fanout = Command::new(env!("CARGO_BIN_EXE_fanout"))
        .arg("slow")
        .current_dir(&dir)
        .env("PATH", path)
        .env_remove("CI")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    wait_for(|| pid_of(&pidfile).is_some(), "the task to start");
    let sleep_pid = pid_of(&pidfile).unwrap();
    assert!(alive(&sleep_pid));

    Command::new("kill")
        .args([signal, &fanout.id().to_string()])
        .status()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(s) = fanout.try_wait().unwrap() {
            break s;
        }
        if Instant::now() >= deadline {
            let _ = fanout.kill();
            let _ = Command::new("kill").args(["-KILL", &sleep_pid]).status();
            panic!("fanout did not exit after {signal}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // Cleanup before asserting so a failure doesn't leak the sleep.
    let leaked = alive(&sleep_pid);
    if leaked {
        let _ = Command::new("kill").args(["-KILL", &sleep_pid]).status();
    }
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(status.code(), Some(130), "exit status for {signal}");
    assert!(!leaked, "the task's process tree survived {signal}");
}

fn pid_of(pidfile: &Path) -> Option<String> {
    let pid = fs::read_to_string(pidfile).ok()?.trim().to_string();
    (!pid.is_empty()).then_some(pid)
}

#[test]
fn sigint_stops_running_tasks() {
    abort_with("-INT", "int");
}

#[test]
fn sigterm_stops_running_tasks() {
    abort_with("-TERM", "term");
}

#[test]
fn sighup_stops_running_tasks() {
    abort_with("-HUP", "hup");
}
