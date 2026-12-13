//! RFC 8259 conformance for `local_common::json`: the `JSONTestSuite` cases
//! (`y_` must parse, `n_` must fail, `i_` must not panic), a round trip of
//! every accepted case, and the nesting limit.

#![expect(clippy::expect_used, reason = "integration test helpers")]

use local_common::json::{parse, MAX_DEPTH};
use std::path::Path;

/// `(file name, parse result)` for every vendored case. Input that is not
/// UTF-8 cannot reach `parse(&str)`, so it counts as rejected.
fn cases() -> Vec<(String, Option<local_common::json::JsonValue>)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/jsontestsuite");
    let mut out: Vec<_> = std::fs::read_dir(&dir)
        .expect("read jsontestsuite dir")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let bytes = std::fs::read(&p).expect("read case");
            let name = p.file_name().expect("name").to_string_lossy().into_owned();
            let parsed = std::str::from_utf8(&bytes).ok().and_then(|s| parse(s).ok());
            (name, parsed)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(out.len() > 300, "suite missing: found {} cases", out.len());
    out
}

#[test]
fn accepts_every_y_case_and_rejects_every_n_case() {
    let wrong: Vec<String> = cases()
        .into_iter()
        .filter_map(|(name, parsed)| match (&name[..2], parsed) {
            ("y_", None) => Some(format!("rejected {name}")),
            ("n_", Some(_)) => Some(format!("accepted {name}")),
            _ => None,
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_accepted_value_round_trips() {
    for (name, parsed) in cases() {
        let Some(value) = parsed else { continue };
        let text = value.to_json_string();
        let back = parse(&text).unwrap_or_else(|e| panic!("{name}: {text} fails: {e}"));
        assert_eq!(back, value, "{name}: {text}");
    }
}

#[test]
fn nesting_stops_at_the_limit_without_overflowing_the_stack() {
    let nest = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert!(parse(&nest(MAX_DEPTH)).is_ok());
    let err = parse(&nest(MAX_DEPTH + 1)).expect_err("one past the limit");
    assert!(err.contains("nested deeper"), "{err}");
    // The two cases left out of the vendored suite.
    assert!(parse(&"[".repeat(100_000)).is_err());
    assert!(parse(&"[{\"\":".repeat(50_000)).is_err());
}
