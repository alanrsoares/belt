//! Measured task durations, kept per workspace so the scheduler ranks tasks
//! by how long they really take instead of by a guess from their name.
//!
//! The store is one `<ms>\t<task name>` line per task, under
//! `~/.local/share/belt/fanout/durations/<hash of the workspace root>`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Task name to smoothed duration in milliseconds.
pub type Durations = HashMap<String, u64>;

/// The store for `root_dir`, or `None` when there is no home directory.
fn store_path(root_dir: &Path) -> Option<PathBuf> {
    let dir = local_common::tool_data_dir("fanout")?.join("durations");
    Some(dir.join(format!(
        "{:016x}",
        fnv1a(root_dir.to_string_lossy().as_bytes())
    )))
}

/// FNV-1a: stable across Rust releases, unlike `DefaultHasher`.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn parse(text: &str) -> Durations {
    text.lines()
        .filter_map(|line| {
            let (ms, name) = line.split_once('\t')?;
            Some((name.to_string(), ms.parse().ok()?))
        })
        .collect()
}

fn render(durations: &Durations) -> String {
    let mut lines: Vec<String> = durations
        .iter()
        .map(|(name, ms)| format!("{ms}\t{name}\n"))
        .collect();
    lines.sort();
    lines.concat()
}

/// Durations recorded for `root_dir`; empty when none were recorded or the
/// store cannot be read. History only tunes the order, so it never fails a run.
pub fn load(root_dir: &Path) -> Durations {
    store_path(root_dir)
        .and_then(|p| fs::read_to_string(p).ok())
        .map_or_default(|t| parse(&t))
}

/// Folds `sample` into the previous value: the mean of the two, so one slow or
/// fast run moves the estimate halfway, not all the way.
fn smooth(previous: Option<u64>, sample: Duration) -> u64 {
    let ms = u64::try_from(sample.as_millis()).unwrap_or(u64::MAX);
    previous.map_or(ms, |p| p / 2 + ms / 2)
}

/// Merges passed tasks' durations into the store for `root_dir`. Errors are
/// ignored: a lost sample only costs a less exact order on the next run.
pub fn record<'a>(root_dir: &Path, samples: impl IntoIterator<Item = (&'a str, Duration)>) {
    let Some(path) = store_path(root_dir) else {
        return;
    };
    // Reload so samples from a concurrent run on the same workspace survive.
    let mut durations = load(root_dir);
    let mut changed = false;
    for (name, took) in samples {
        // The store is line- and tab-separated.
        if name.contains(['\t', '\n']) {
            continue;
        }
        let next = smooth(durations.get(name).copied(), took);
        durations.insert(name.to_string(), next);
        changed = true;
    }
    if !changed {
        return;
    }
    let Some(dir) = path.parent() else {
        return;
    };
    // Write then rename, so a reader never sees a half-written file.
    let tmp = dir.join(format!(".{}.tmp", std::process::id()));
    let _ = fs::create_dir_all(dir)
        .and_then(|()| fs::write(&tmp, render(&durations)))
        .and_then(|()| fs::rename(&tmp, &path));
}

/// Scheduling cost in seconds, the unit the name heuristic and `fanout.json`
/// `cost` use.
pub fn cost_secs(durations: &Durations, task_name: &str) -> Option<usize> {
    durations
        .get(task_name)
        .map(|&ms| usize::try_from(ms / 1000).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_round_trips_and_skips_bad_lines() {
        let mut d = Durations::new();
        d.insert("@w/app:test".into(), 41_000);
        d.insert("lint".into(), 900);
        let mut text = render(&d);
        text.push_str("garbage\nnot-a-number\tx\n");
        assert_eq!(parse(&text), d);
    }

    #[test]
    fn smoothing_moves_halfway_to_the_new_sample() {
        assert_eq!(smooth(None, Duration::from_secs(10)), 10_000);
        assert_eq!(smooth(Some(10_000), Duration::from_secs(20)), 15_000);
    }

    #[test]
    fn cost_is_whole_seconds() {
        let d: Durations = [("test".to_string(), 41_999)].into();
        assert_eq!(cost_secs(&d, "test"), Some(41));
        assert_eq!(cost_secs(&d, "lint"), None);
    }

    #[test]
    fn workspace_key_is_stable() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
