//! A run that ends early still saves the recording it started. A signal is the
//! exception: it exits without a video.
//! Skipped when no browser is installed.
#![expect(clippy::unwrap_used, reason = "integration test helpers")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use webdriver::browser::test_browser_available;

/// An empty folder for one test, or `None` with no browser to drive.
fn scratch(tag: &str) -> Option<PathBuf> {
    if !test_browser_available().unwrap() {
        return None;
    }
    let dir = std::env::temp_dir().join(format!("wd-end-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Some(dir)
}

fn belt(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_belt-webdriver"));
    cmd.args(args).current_dir(dir);
    cmd
}

fn feed(mut cmd: Command, stdin: &[u8]) -> Output {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

/// `record rec` has no video extension, so it needs no ffmpeg: the list of
/// frames is written only when the recording is finished.
fn assert_saved(dir: &Path, out: &Output) {
    assert!(
        dir.join("rec.frames/frames.ffconcat").exists(),
        "recording lost: {out:?}"
    );
}

const BAD_LINE: &[u8] = b"record rec\ngoto data:text/html,hi\nbad \xff\nwait 200ms\neval 40+2\n";

#[test]
fn a_stdin_line_that_is_not_utf8_is_one_failed_line() {
    let Some(dir) = scratch("utf8") else { return };
    let args = ["--repl", "--keep-going", "--end-marker", "---"];
    let out = feed(belt(&dir, &args), BAD_LINE);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("err line is not valid UTF-8\n---\n"),
        "{text}"
    );
    assert!(text.contains("ok 42\n---\n"), "{text}");
    assert_eq!(text.matches("---").count(), 5, "{text}");
    assert_eq!(out.status.code(), Some(1));
    assert_saved(&dir, &out);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_stdin_line_ends_the_run_and_keeps_the_recording() {
    let Some(dir) = scratch("stop") else { return };
    let out = feed(belt(&dir, &["--repl"]), BAD_LINE);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("err line is not valid UTF-8"), "{text}");
    assert!(!text.contains("ok 42"), "{text}");
    assert_eq!(out.status.code(), Some(1));
    assert_saved(&dir, &out);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Reading a folder fails with `EISDIR`: input that is gone, not one bad line.
#[cfg(unix)]
#[test]
fn a_stdin_read_error_keeps_the_recording() {
    let Some(dir) = scratch("read") else { return };
    let args = ["--repl", "record", "rec", "goto", "data:text/html,hi"];
    let out = belt(&dir, &args)
        .stdin(std::fs::File::open(&dir).unwrap())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("failed to read stdin"), "{out:?}");
    assert_eq!(out.status.code(), Some(1));
    assert_saved(&dir, &out);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_recording_after_the_takes_is_saved() {
    let Some(dir) = scratch("takes") else { return };
    let script = "record all takes\nscene \"One\"\ngoto data:text/html,one\nrecord stop\n\
                  record rec\ngoto data:text/html,two\n";
    std::fs::write(dir.join("t.wd"), script).unwrap();
    let out = belt(&dir, &["-f", "t.wd"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_saved(&dir, &out);
    let _ = std::fs::remove_dir_all(&dir);
}
