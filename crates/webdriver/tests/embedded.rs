//! Flags for running belt as an embedded browser driver: `--deny-private`
//! against a real headless browser, and `--idle-timeout` on the binary.
//! The browser tests skip when none is installed.

#![expect(clippy::unwrap_used, reason = "integration test helpers")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use webdriver::browser::{test_browser_available, BrowserInstance};

/// A server on 127.0.0.1 that answers every request with `reply` and counts
/// the requests it got. A connection that sends nothing (Chrome on Windows
/// preconnects sockets) is not a request.
fn serve(reply: String) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&hits);
    let reply = Arc::new(reply);
    std::thread::spawn(move || {
        // One thread per connection: Chrome on Windows preconnects sockets
        // it may never use, and a blocking read on one stalls the rest.
        for mut sock in listener.incoming().flatten() {
            let (counted, reply) = (Arc::clone(&counted), Arc::clone(&reply));
            std::thread::spawn(move || {
                if sock.read(&mut [0u8; 4096]).unwrap_or(0) > 0 {
                    counted.fetch_add(1, Ordering::SeqCst);
                    let _ = sock.write_all(reply.as_bytes());
                }
            });
        }
    });
    (port, hits)
}

#[test]
fn deny_private_blocks_a_redirect_to_loopback() {
    if !test_browser_available().unwrap() {
        return;
    }
    let (secret_port, secret_hits) =
        serve("HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret".into());
    let redirect = format!(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{secret_port}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let (front_port, front_hits) = serve(redirect);
    // The browser reaches `public.test` on loopback, but belt's own lookup
    // of that name fails, so it counts as public: only the redirect is private.
    let rules = "--host-resolver-rules=MAP public.test 127.0.0.1".to_string();
    let (_b, mut cdp) = BrowserInstance::launch(None, true, None, &[rules]).unwrap();
    cdp.deny_private().unwrap();

    let err = cdp
        .navigate(&format!("http://public.test:{front_port}/"), 10_000)
        .unwrap_err();
    assert_eq!(err, "blocked: 127.0.0.1 resolves to 127.0.0.1");
    // Windows Chrome may retry the front request; only the secret count matters.
    assert!(front_hits.load(Ordering::SeqCst) >= 1);

    let direct = cdp
        .navigate(&format!("http://127.0.0.1:{secret_port}/"), 10_000)
        .unwrap_err();
    assert!(direct.starts_with("blocked: 127.0.0.1"), "{direct}");
    assert_eq!(secret_hits.load(Ordering::SeqCst), 0);
}

#[test]
fn idle_timeout_exits_cleanly_while_stdin_stays_open() {
    if !test_browser_available().unwrap() {
        return;
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_belt-webdriver"))
        .args(["--repl", "--idle-timeout", "300ms"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "goto data:text/html,hi").unwrap();

    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "still running");
        std::thread::sleep(Duration::from_millis(50));
    };
    drop(stdin);
    assert!(status.success(), "{status}");
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert!(out.starts_with("ok data:text/html,hi"), "{out}");
}
