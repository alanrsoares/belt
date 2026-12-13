//! `mock`, the request log, `har`, `tab` and `--cdp` against a real headless
//! browser.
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
    cdp.set_viewport(800, 600).unwrap();
    cdp.add_mock(fulfill("*/api", "from the mock")).unwrap();
    cdp.click("text=Open", 5_000).unwrap();

    // Chrome is still opening it: `tab` waits.
    let landed = cdp.switch_tab("/popup", 5_000, &[]).unwrap();
    assert!(landed.ends_with("/popup"), "{landed}");
    // The new tab has this run's viewport, and mocks from its next request.
    assert_eq!(eval(&mut cdp, "innerWidth"), "800");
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
        assert!(std::time::Instant::now() < deadline, "belt left its tab open");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(eval(&mut cdp, "1 + 1"), "2");
    drop(_owner);
    let _ = std::fs::remove_dir_all(&dir);
}
