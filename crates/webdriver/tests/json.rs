//! `--json` end to end against a real headless browser: one parseable object
//! per step, structured payloads, and the failed step on stdout. Skips when
//! no browser is installed.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration test helpers"
)]

use local_common::json::{self, JsonValue};

fn run(args: &[&str]) -> (i32, Vec<JsonValue>) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let mut out = Vec::new();
    let result = webdriver::run(&args, &mut out);
    let text = String::from_utf8(out).unwrap();
    // A run that stops on a failed step returns Err after printing it; one
    // that printed nothing failed before any step (say, the launch).
    let code = match result {
        Ok(code) => code,
        Err(e) if !text.is_empty() => {
            eprintln!("run stopped: {e}");
            1
        }
        Err(e) => panic!("run failed before any step: {e}"),
    };
    let lines = text
        .lines()
        .map(|l| json::parse(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
        .collect();
    (code, lines)
}

fn field<'a>(v: &'a JsonValue, key: &str) -> &'a JsonValue {
    v.get(key)
        .unwrap_or_else(|| panic!("no {key} in {}", v.to_json_string()))
}

#[test]
fn every_step_is_one_json_object() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (code, lines) = run(&[
        "--json",
        "--keep-going",
        // Long enough for a cold browser's first `goto` on a slow runner;
        // `goto` proceeds after its timeout, so too short a one races `text`.
        "-t",
        "3s",
        "data:text/html,<title>T</title><main><p>Two%0Alines</p><button>Go</button></main>",
        "text",
        "eval",
        "({n: 1, list: [true, null]})",
        "find",
        "Go",
        "click",
        "#missing",
        "title",
    ]);
    assert_eq!(code, 1, "a failed step fails the run");
    let verbs: Vec<_> = lines
        .iter()
        .map(|l| field(l, "verb").as_str().unwrap())
        .collect();
    assert_eq!(verbs, ["goto", "text", "eval", "find", "click", "title"]);
    for (i, l) in lines.iter().enumerate() {
        assert_eq!(field(l, "step").as_f64(), Some((i + 1) as f64));
        assert!(field(l, "ms").as_f64().is_some());
    }

    assert!(field(&lines[1], "value")
        .as_str()
        .unwrap()
        .contains("Two lines"));
    // eval keeps its JSON, unquoted.
    let v = field(&lines[2], "value");
    assert_eq!(field(v, "n").as_f64(), Some(1.0));
    assert_eq!(field(v, "list").as_array().unwrap().len(), 2);
    let hits = field(&lines[3], "value").as_array().unwrap();
    assert_eq!(field(&hits[0], "role").as_str(), Some("button"));
    assert_eq!(field(&hits[0], "name").as_str(), Some("Go"));
    assert!(field(&hits[0], "ref").as_str().unwrap().starts_with('e'));

    assert_eq!(field(&lines[4], "ok"), &JsonValue::Bool(false));
    assert!(field(&lines[4], "error")
        .as_str()
        .unwrap()
        .contains("#missing"));
    assert_eq!(field(&lines[5], "value").as_str(), Some("T"));
}

#[test]
fn a_run_that_stops_still_reports_the_failed_step() {
    if !webdriver::browser::test_browser_available().unwrap() {
        return;
    }
    let (code, lines) = run(&[
        "--json",
        "-q",
        "-t",
        "200ms",
        "about:blank",
        "wait",
        "1ms",
        "click",
        "#nope",
    ]);
    assert_eq!(code, 1);
    // -q drops the bare `wait`; goto carries its URL.
    let verbs: Vec<_> = lines
        .iter()
        .map(|l| field(l, "verb").as_str().unwrap())
        .collect();
    assert_eq!(verbs, ["goto", "click"]);
    assert_eq!(field(&lines[1], "ok"), &JsonValue::Bool(false));
}
