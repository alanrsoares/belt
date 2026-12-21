//! #121: a signal to belt must not leave its headless browser or temporary
//! profile behind, and a launch cleans up after a belt that got `SIGKILL`.
//! Skipped when no browser is installed.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "integration test helpers")]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use webdriver::browser::test_browser_available;

/// A private temp folder, so a sweep here sees only this test's profiles.
/// Under `/tmp`: Chrome's socket path has a length limit.
fn scratch(tag: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/wd-sig-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A `--repl` belt with its browser up and `first` run.
fn repl(tmp: &Path, args: &[&str], first: &str) -> Child {
    let mut child = Command::new(env!("CARGO_BIN_EXE_belt-webdriver"))
        .args(["--repl", "--end-marker", "---"])
        .args(args)
        .env("TMPDIR", tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.as_ref().unwrap();
    writeln!(stdin, "{first}").unwrap();
    let mut lines = BufReader::new(child.stdout.as_mut().unwrap()).lines();
    assert!(lines.any(|l| l.unwrap() == "---"), "belt did not start");
    child
}

fn signal(child: &Child, sig: &str) {
    let pid = child.id().to_string();
    assert!(Command::new("kill")
        .args([sig, pid.as_str()])
        .status()
        .unwrap()
        .success());
}

/// The browser processes on a profile under `dir`.
fn browsers(dir: &Path) -> usize {
    let out = Command::new("ps")
        .args(["-A", "-ww", "-o", "stat=", "-o", "args="])
        .output()
        .unwrap();
    let flag = format!("--user-data-dir={}", dir.display());
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim_start().starts_with('Z') && l.contains(&flag))
        .count()
}

/// Belt's temporary profiles in `tmp`.
fn profiles(tmp: &Path) -> Vec<PathBuf> {
    fs::read_dir(tmp)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("belt-webdriver-")
        })
        .map(|e| e.path())
        .collect()
}

fn wait_until_gone(dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while browsers(dir) > 0 {
        assert!(
            Instant::now() < deadline,
            "browser left on {}",
            dir.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn closes_on(sig: &str) {
    if !test_browser_available().unwrap() {
        return;
    }
    let tmp = scratch(sig);
    let mut belt = repl(&tmp, &[], "goto about:blank");
    assert_eq!(profiles(&tmp).len(), 1);
    assert!(browsers(&tmp) > 0);

    signal(&belt, &format!("-{sig}"));
    assert_eq!(belt.wait().unwrap().code(), Some(130));
    wait_until_gone(&tmp);
    assert_eq!(profiles(&tmp), Vec::<PathBuf>::new());
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn sigint_closes_the_browser() {
    closes_on("INT");
}

#[test]
fn sigterm_closes_the_browser() {
    closes_on("TERM");
}

#[test]
fn sighup_closes_the_browser() {
    closes_on("HUP");
}

#[test]
fn a_signal_lets_a_kept_profile_save_its_cookies() {
    if !test_browser_available().unwrap() {
        return;
    }
    let tmp = scratch("keep");
    let profile = tmp.join("profile");
    let args = ["--user-data-dir", profile.to_str().unwrap()];
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = std::io::Read::read(&mut sock, &mut [0u8; 2048]);
                let _ = sock.write_all(
                    b"HTTP/1.1 200 OK\r\nSet-Cookie: kept=yes; Max-Age=9999\r\nContent-Type: text/html\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi",
                );
            });
        }
    });
    let mut belt = repl(&tmp, &args, &format!("goto {url}"));
    signal(&belt, "-TERM");
    assert_eq!(belt.wait().unwrap().code(), Some(130));
    wait_until_gone(&profile);

    // `Cookies` is an SQLite file; the name is stored in the clear.
    let db = ["Default/Cookies", "Default/Network/Cookies"]
        .iter()
        .find_map(|p| fs::read(profile.join(p)).ok())
        .unwrap();
    assert!(db.windows(4).any(|w| w == b"kept"), "cookie not saved");
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn a_launch_sweeps_up_after_a_killed_belt_only() {
    if !test_browser_available().unwrap() {
        return;
    }
    let tmp = scratch("kill");
    let mut live = repl(&tmp, &[], "goto about:blank");
    let kept = profiles(&tmp);
    let mut dead = repl(&tmp, &[], "goto about:blank");
    let orphan = profiles(&tmp)
        .into_iter()
        .find(|p| !kept.contains(p))
        .unwrap();
    signal(&dead, "-KILL");
    dead.wait().unwrap();
    assert!(browsers(&orphan) > 0, "SIGKILL leaves the browser");

    // Named like an orphan, but not made by belt: a profile someone keeps.
    let named = tmp.join(format!("belt-webdriver-{}-0-1", dead.id()));
    fs::create_dir(&named).unwrap();

    let mut next = repl(&tmp, &[], "goto about:blank");
    wait_until_gone(&orphan);
    assert!(!orphan.exists());
    assert!(named.exists(), "a profile without the marker stays");
    fs::remove_dir(&named).unwrap();
    assert!(browsers(&kept[0]) > 0, "a running belt keeps its browser");

    for belt in [&mut live, &mut next] {
        drop(belt.stdin.take());
        assert!(belt.wait().unwrap().success());
    }
    assert_eq!(profiles(&tmp), Vec::<PathBuf>::new());
    let _ = fs::remove_dir_all(&tmp);
}
