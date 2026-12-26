//! `mock`, the request log, `har`, `tab`, `--cdp` and page-load timeouts
//! against a real headless browser.
//! Skips when none is installed.

#![expect(clippy::unwrap_used, reason = "integration test helpers")]

mod common;

use common::{eval, launch, serve};
use local_common::json::{self, JsonValue};
use std::process::{Command, Stdio};
use webdriver::browser::{self, BrowserInstance};
use webdriver::network::{Mock, MockAction, MockBody};

fn fulfill(pattern: &str, body: &str) -> Mock {
    Mock {
        pattern: pattern.into(),
        action: MockAction::Fulfill {
            status: 200,
            body: MockBody::Text(body.into()),
            content_type: None,
        },
    }
}

#[test]
fn mocks_answer_fetches_and_the_log_records_them() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    let url = serve("<h1>home</h1>");
    cdp.navigate(&url, 10_000).unwrap();

    let mime = cdp.add_mock(fulfill("*/api/data*", r#"{"n":42}"#)).unwrap();
    assert_eq!(mime, "application/json");
    let read = "fetch('/api/data?x=1').then(r => r.json()).then(j => j.n)";
    assert_eq!(eval(&mut cdp, read), "42");
    // A cross-origin fetch can read the answer too.
    cdp.add_mock(fulfill("https://api.example.test/*", "pong"))
        .unwrap();
    assert_eq!(
        eval(
            &mut cdp,
            "fetch('https://api.example.test/ping').then(r => r.text())"
        ),
        r#""pong""#
    );
    cdp.add_mock(Mock {
        pattern: "*/gone".into(),
        action: MockAction::Abort,
    })
    .unwrap();
    assert_eq!(
        eval(&mut cdp, "fetch('/gone').then(() => 'ok', () => 'failed')"),
        r#""failed""#
    );

    // Cleared, the request reaches the server again.
    cdp.clear_mocks().unwrap();
    assert_eq!(
        eval(&mut cdp, "fetch('/api/data').then(r => r.text())"),
        r#""<h1>home</h1>""#
    );

    cdp.drain_events().unwrap();
    let log = cdp.net_log().render(Some("/api/data"));
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 2, "{log}");
    assert!(
        lines[0].starts_with("200 GET") && lines[0].ends_with("mocked)"),
        "{log}"
    );
    assert!(!lines[1].contains("mocked"), "{log}");
    assert!(cdp.net_log().render(Some("/gone")).starts_with("ERR"));

    let har = std::env::temp_dir().join(format!("wd-har-{}.har", std::process::id()));
    let n = cdp.net_log().write_har(har.to_str().unwrap()).unwrap();
    let doc = json::parse(&std::fs::read_to_string(&har).unwrap()).unwrap();
    let log = doc.get("log").unwrap();
    assert_eq!(log.get("version").and_then(JsonValue::as_str), Some("1.2"));
    assert_eq!(
        log.get("entries")
            .and_then(JsonValue::as_array)
            .unwrap()
            .len(),
        n
    );
    assert!(
        n >= 5,
        "page, two mocked fetches, an abort, a real fetch: {n}"
    );
    let _ = std::fs::remove_file(har);
}

#[test]
fn tab_follows_a_popup_and_back() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    let url = serve("<a href='/popup' target='_blank'>Open</a>");
    cdp.navigate(&url, 10_000).unwrap();
    cdp.set_viewport("800x600@2".parse().unwrap()).unwrap();
    cdp.add_mock(fulfill("*/api", "from the mock")).unwrap();
    cdp.click("text=Open", 5_000).unwrap();

    // Chrome is still opening it: `tab` waits.
    let landed = cdp.switch_tab("/popup", 5_000, &[]).unwrap();
    assert!(landed.ends_with("/popup"), "{landed}");
    // The new tab has this run's viewport, and mocks from its next request.
    assert_eq!(
        eval(&mut cdp, "[innerWidth, devicePixelRatio].join()"),
        "\"800,2\""
    );
    assert_eq!(
        eval(&mut cdp, "fetch('/api').then(r => r.text())"),
        r#""from the mock""#
    );
    assert!(cdp
        .tabs()
        .unwrap()
        .lines()
        .any(|l| l.starts_with('*') && l.ends_with("/popup")));

    // Newest first: the opener is tab 2. (Its URL is a prefix of the popup's.)
    let back = cdp.switch_tab("2", 1_000, &[]).unwrap();
    assert_eq!(back, url);
    assert_eq!(eval(&mut cdp, "document.links.length"), "1");

    let miss = cdp.switch_tab("nowhere", 200, &[]).unwrap_err();
    assert!(miss.contains("no tab matches 'nowhere'"), "{miss}");
}

/// `http://127.0.0.1:<port>/`, sending the start of a page and then holding
/// the connection open, so the document never leaves `readyState=loading`.
fn serve_stalled() -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            // Its own thread, so a preconnected idle socket cannot stall the
            // rest; it then holds the socket open past any test timeout.
            std::thread::spawn(move || {
                let _ = sock.read(&mut [0u8; 2048]);
                let _ = sock.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 100000\r\n\r\n<p>partial",
                );
                std::thread::sleep(std::time::Duration::from_secs(60));
            });
        }
    });
    url
}

#[test]
fn goto_fails_when_the_page_never_finishes_loading() {
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    let err = cdp.navigate(&serve_stalled(), 1_000).unwrap_err();
    assert_eq!(err, "page still loading after 1000ms");
    // The session still drives the next page.
    cdp.navigate(&serve("<title>Next</title>"), 10_000).unwrap();
    assert_eq!(cdp.title().unwrap(), "Next");
}

/// `http://127.0.0.1:<port>/`, answering every request with its own request
/// head as plain text, so a test can see the cookies and headers sent.
fn serve_echo() -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        // One thread per connection, as in `common::serve`.
        for mut sock in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let _ = sock.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{head}",
                        head.len()
                    )
                    .as_bytes(),
                );
            });
        }
    });
    url
}

#[test]
fn cookie_header_and_init_script_verbs_reach_the_page() {
    use webdriver::dsl::{CookieOp, HeaderOp};
    let Some((_b, mut cdp)) = launch() else {
        return;
    };
    let url = serve_echo();
    let sent = |cdp: &mut webdriver::cdp::CdpSession| {
        cdp.navigate(&url, 10_000).unwrap();
        eval(cdp, "document.body.innerText")
    };

    let set = |name: &str, url: Option<&str>| CookieOp::Set {
        name: name.into(),
        value: "abc".into(),
        url: url.map(str::to_string),
    };
    assert_eq!(cdp.cookie(&set("sid", Some(&url))).unwrap(), url);
    cdp.header(&HeaderOp::Set {
        name: "X-Belt".into(),
        value: "1".into(),
    })
    .unwrap();
    let script = std::env::temp_dir().join(format!("wd-init-{}.js", std::process::id()));
    std::fs::write(&script, "window.__hooked = 7;").unwrap();
    cdp.add_verb_init_script(std::fs::read_to_string(&script).unwrap())
        .unwrap();
    let _ = std::fs::remove_file(script);

    let head = sent(&mut cdp);
    assert!(head.contains("cookie: sid=abc"), "{head}");
    assert!(head.contains("x-belt: 1"), "{head}");
    assert_eq!(eval(&mut cdp, "window.__hooked"), "7");

    // Without a URL, the cookie is for the current page.
    assert_eq!(cdp.cookie(&set("two", None)).unwrap(), url);
    cdp.header(&HeaderOp::Clear).unwrap();
    let head = sent(&mut cdp);
    assert!(head.contains("two=abc"), "{head}");
    assert!(!head.contains("x-belt"), "{head}");

    cdp.cookie(&CookieOp::Clear).unwrap();
    assert!(!sent(&mut cdp).contains("cookie:"));

    cdp.navigate("about:blank", 10_000).unwrap();
    let err = cdp.cookie(&set("x", None)).unwrap_err();
    assert!(err.contains("needs an http(s) URL"), "{err}");
}

/// `--cdp` from a second process, against a browser it did not launch.
#[test]
fn cdp_drives_a_running_browser_and_leaves_it_running() {
    let dir = std::env::temp_dir().join(format!("belt-attach-{}", std::process::id()));
    if !browser::test_browser_available().unwrap() {
        return;
    }
    let (_owner, mut cdp) = BrowserInstance::launch(None, true, Some(dir.clone()), &[]).unwrap();
    // Chrome writes its port and browser path here.
    let active = std::fs::read_to_string(dir.join("DevToolsActivePort")).unwrap();
    let mut lines = active.lines();
    let (port, path) = (lines.next().unwrap(), lines.next().unwrap());
    let url = serve("<title>Attached</title><main><p>driven remotely</p></main>");

    let run = Command::new(env!("CARGO_BIN_EXE_belt-webdriver"))
        .args([
            "--cdp",
            &format!("ws://127.0.0.1:{port}{path}"),
            url.as_str(),
            "text",
            "tabs",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "{out}{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(out.contains("driven remotely"), "{out}");
    // Its own tab, beside the one this test drives.
    assert!(
        out.contains("Attached") && out.contains("about:blank"),
        "{out}"
    );
    assert!(
        out.lines()
            .any(|l| l.starts_with('*') && l.contains("Attached")),
        "{out}"
    );

    // The browser still answers, and the tab belt opened is gone.
    // Chrome drops a closed tab from its list a moment after `/json/close`.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while cdp.tabs().unwrap().contains("Attached") {
        assert!(
            std::time::Instant::now() < deadline,
            "belt left its tab open"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(eval(&mut cdp, "1 + 1"), "2");
    drop(_owner);
    let _ = std::fs::remove_dir_all(&dir);
}
