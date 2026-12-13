//! RFC 8259 conformance for `local_common::json`: the `JSONTestSuite` cases
//! (`y_` must parse, `n_` must fail, `i_` must not panic), a round trip of
//! every accepted case, and the nesting limit.

#![expect(clippy::expect_used, reason = "integration test helpers")]

use local_common::json::{parse, JsonValue, MAX_DEPTH};
use std::path::Path;

/// `(file name, parse result)` for every vendored case. Input that is not
/// UTF-8 cannot reach `parse(&str)`, so it counts as rejected.
fn cases() -> Vec<(String, Option<JsonValue>)> {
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

/// xorshift64*: a fixed seed keeps failures reproducible without a dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn string(&mut self) -> String {
        (0..self.below(12))
            .filter_map(|_| match self.below(4) {
                0 => char::from_u32(u32::try_from(self.below(0x80)).ok()?),
                1 => ['"', '\\', '\n', '\u{0}', '\u{1f}', '/']
                    .get(usize::try_from(self.below(6)).ok()?)
                    .copied(),
                _ => char::from_u32(u32::try_from(self.below(0x11_0000)).ok()?),
            })
            .collect()
    }

    fn value(&mut self, depth: u32) -> JsonValue {
        let kinds = if depth == 0 { 4 } else { 6 };
        match self.below(kinds) {
            0 => JsonValue::Null,
            1 => JsonValue::Bool(self.below(2) == 1),
            2 => {
                let n = f64::from_bits(self.next());
                JsonValue::Number(if n.is_finite() { n } else { 0.5 })
            }
            3 => JsonValue::String(self.string()),
            4 => JsonValue::Array((0..self.below(5)).map(|_| self.value(depth - 1)).collect()),
            _ => JsonValue::Object(
                (0..self.below(5))
                    .map(|_| (self.string(), self.value(depth - 1)))
                    .collect(),
            ),
        }
    }
}

#[test]
fn random_values_round_trip() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..2_000 {
        let value = rng.value(4);
        let text = value.to_json_string();
        let back = parse(&text).unwrap_or_else(|e| panic!("{text} fails: {e}"));
        assert_eq!(back, value, "{text}");
    }
}

/// Bytes the grammar cares about, so mutations hit parser branches often.
const INTERESTING: &[u8] = b"[]{}\",:\\-+0123456789.eEu \t\n\x00\x1f\xc3\xa9truefalsenull";

impl Rng {
    /// A position in `0..=len`.
    fn pos(&mut self, len: usize) -> usize {
        usize::try_from(self.below(len as u64 + 1)).unwrap_or_default()
    }

    fn byte(&mut self) -> u8 {
        match self.below(3) {
            0 => INTERESTING[self.pos(INTERESTING.len() - 1)],
            _ => self.next().to_le_bytes()[0],
        }
    }

    /// One random edit of `input`: flip, insert, delete, duplicate or truncate.
    fn mutate(&mut self, input: &mut Vec<u8>) {
        match self.below(5) {
            0 if !input.is_empty() => {
                let at = self.pos(input.len() - 1);
                input[at] = self.byte();
            }
            1 => {
                let at = self.pos(input.len());
                let b = self.byte();
                input.insert(at, b);
            }
            2 if !input.is_empty() => {
                let at = self.pos(input.len() - 1);
                input.remove(at);
            }
            3 => {
                let (a, b) = (self.pos(input.len()), self.pos(input.len()));
                let chunk = input[a.min(b)..a.max(b)].to_vec();
                let at = self.pos(input.len());
                input.splice(at..at, chunk);
            }
            _ => {
                let at = self.pos(input.len());
                input.truncate(at);
            }
        }
    }
}

/// Stable-toolchain fuzzing: mutate the suite and random values and check
/// that `parse` never panics and that whatever it accepts round-trips.
#[test]
fn mutated_input_never_panics_and_accepted_input_round_trips() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/jsontestsuite");
    let mut seeds: Vec<Vec<u8>> = std::fs::read_dir(dir)
        .expect("read jsontestsuite dir")
        .map(|e| std::fs::read(e.expect("dir entry").path()).expect("read case"))
        .collect();
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    seeds.extend((0..64).map(|_| rng.value(4).to_json_string().into_bytes()));

    for i in 0..20_000 {
        let mut input = seeds[i % seeds.len()].clone();
        for _ in 0..=rng.below(4) {
            rng.mutate(&mut input);
        }
        let text = String::from_utf8_lossy(&input);
        if let Ok(value) = parse(&text) {
            let again = value.to_json_string();
            assert_eq!(parse(&again).as_ref(), Ok(&value), "{text:?}");
        }
    }
}
