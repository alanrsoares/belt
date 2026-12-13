//! Task history, kept per workspace: measured durations, so the scheduler
//! ranks tasks by how long they really take, and the inputs of each task's
//! last pass, for the pass cache.
//!
//! The store is one `<ms>\t<task name>` or `<ms>\t<inputs>\t<task name>` line
//! per task, under
//! `~/.local/share/belt/fanout/durations/<hash of the workspace root>`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

/// What the store keeps for one task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// Smoothed duration of passing runs, in milliseconds.
    pub ms: u64,
    /// Cache key of the inputs of the last run, when that run passed.
    pub pass: Option<u128>,
}

/// Task name to its entry.
pub type Durations = HashMap<String, Entry>;

/// One task's outcome, as the store records it.
#[derive(Debug)]
pub enum Sample<'a> {
    /// Passed in `took`; `inputs` is the cache key of what it saw, if known.
    Passed {
        name: &'a str,
        took: Duration,
        inputs: Option<u128>,
    },
    /// Failed or timed out: not a full-length run, and no longer a pass.
    Failed { name: &'a str },
}

impl Sample<'_> {
    fn name(&self) -> &str {
        match self {
            Self::Passed { name, .. } | Self::Failed { name } => name,
        }
    }
}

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
            let (ms, rest) = line.split_once('\t')?;
            let (pass, name) = match rest.split_once('\t') {
                Some((key, name)) => (Some(u128::from_str_radix(key, 16).ok()?), name),
                None => (None, rest),
            };
            let ms = ms.parse().ok()?;
            Some((name.to_string(), Entry { ms, pass }))
        })
        .collect()
}

fn render(durations: &Durations) -> String {
    let mut lines: Vec<String> = durations
        .iter()
        .map(|(name, e)| match e.pass {
            Some(key) => format!("{}\t{key:032x}\t{name}\n", e.ms),
            None => format!("{}\t{name}\n", e.ms),
        })
        .collect();
    lines.sort();
    lines.concat()
}

/// Durations recorded for `root_dir`; empty when none were recorded or the
/// store cannot be read. History only tunes the order, so it never fails a run.
pub fn load(root_dir: &Path) -> Durations {
    store_path(root_dir).map_or_default(|p| load_at(&p))
}

fn load_at(path: &Path) -> Durations {
    fs::read_to_string(path).map_or_default(|t| parse(&t))
}

/// Folds `sample` into the previous value: the mean of the two, so one slow or
/// fast run moves the estimate halfway, not all the way.
fn smooth(previous: Option<u64>, sample: Duration) -> u64 {
    let ms = u64::try_from(sample.as_millis()).unwrap_or(u64::MAX);
    previous.map_or(ms, |p| p / 2 + ms / 2)
}

/// Merges task outcomes into the store for `root_dir`. Errors are ignored: a
/// lost sample only costs a less exact order, or a cache miss, next run.
pub fn record<'a>(root_dir: &Path, samples: impl IntoIterator<Item = Sample<'a>>) {
    if let Some(path) = store_path(root_dir) {
        record_at(&path, samples);
    }
}

fn record_at<'a>(path: &Path, samples: impl IntoIterator<Item = Sample<'a>>) {
    let samples: Vec<_> = samples
        .into_iter()
        // The store is line- and tab-separated, and `lines()` also eats a `\r`.
        .filter(|s| !s.name().contains(['\t', '\n', '\r']))
        .collect();
    if samples.is_empty() {
        return;
    }
    let Some(dir) = path.parent() else {
        return;
    };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    // Held across reload, merge and rename, so a concurrent run's samples are
    // merged, not overwritten.
    let Some(_lock) = lock(&path.with_extension("lock")) else {
        return;
    };
    let mut durations = load_at(path);
    for sample in samples {
        match sample {
            Sample::Passed { name, took, inputs } => {
                let ms = smooth(durations.get(name).map(|e| e.ms), took);
                durations.insert(name.to_string(), Entry { ms, pass: inputs });
            }
            Sample::Failed { name } => {
                if let Some(e) = durations.get_mut(name) {
                    e.pass = None;
                }
            }
        }
    }
    // Write then rename, so a reader never sees a half-written file.
    let tmp = path.with_extension("tmp");
    let _ = fs::write(&tmp, render(&durations)).and_then(|()| fs::rename(&tmp, path));
}

/// An exclusive lock on `path`, released on drop. Gives up after about 1 s:
/// history must never hold up the end of a run.
fn lock(path: &Path) -> Option<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()?;
    for _ in 0..20 {
        if file.try_lock().is_ok() {
            return Some(file);
        }
        thread::sleep(Duration::from_millis(50));
    }
    None
}

/// Scheduling cost in seconds, the unit the name heuristic and `fanout.json`
/// `cost` use.
pub fn cost_secs(durations: &Durations, task_name: &str) -> Option<usize> {
    durations
        .get(task_name)
        .map(|e| usize::try_from(e.ms / 1000).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_round_trips_and_skips_bad_lines() {
        let mut d = Durations::new();
        d.insert("@w/app:test".into(), entry(41_000, None));
        d.insert("lint".into(), entry(900, Some(u128::MAX)));
        let mut text = render(&d);
        text.push_str("garbage\nnot-a-number\tx\n1\tnot-hex\ty\n");
        assert_eq!(parse(&text), d);
    }

    #[test]
    fn smoothing_moves_halfway_to_the_new_sample() {
        assert_eq!(smooth(None, Duration::from_secs(10)), 10_000);
        assert_eq!(smooth(Some(10_000), Duration::from_secs(20)), 15_000);
    }

    #[test]
    fn cost_is_whole_seconds() {
        let d: Durations = [("test".to_string(), entry(41_999, None))].into();
        assert_eq!(cost_secs(&d, "test"), Some(41));
        assert_eq!(cost_secs(&d, "lint"), None);
    }

    fn entry(ms: u64, pass: Option<u128>) -> Entry {
        Entry { ms, pass }
    }

    fn passed(name: &str, secs: u64, inputs: Option<u128>) -> Sample<'_> {
        Sample::Passed {
            name,
            took: Duration::from_secs(secs),
            inputs,
        }
    }

    #[test]
    fn a_failure_clears_the_pass_but_keeps_the_duration() {
        let path = temp_store("failure");
        record_at(&path, [passed("test", 4, Some(7))]);
        assert_eq!(load_at(&path)["test"], entry(4000, Some(7)));
        record_at(&path, [Sample::Failed { name: "test" }]);
        assert_eq!(load_at(&path)["test"], entry(4000, None));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    fn temp_store(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fanout-history-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("store")
    }

    #[test]
    fn names_the_store_cannot_hold_are_skipped() {
        let path = temp_store("names");
        record_at(&path, [passed("test\r", 1, None), passed("ok", 2, None)]);
        let d = load_at(&path);
        assert_eq!(d.get("ok"), Some(&entry(2000, None)));
        assert_eq!(d.len(), 1);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn concurrent_records_keep_every_sample() {
        let path = temp_store("concurrent");
        let names: Vec<String> = (0..16).map(|i| format!("task{i}")).collect();
        thread::scope(|s| {
            for name in &names {
                let path = &path;
                s.spawn(move || record_at(path, [passed(name, 1, None)]));
            }
        });
        assert_eq!(load_at(&path).len(), names.len());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn workspace_key_is_stable() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
