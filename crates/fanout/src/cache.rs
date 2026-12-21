//! Pass cache: a task whose inputs match those of a recent passing run is
//! skipped. Inputs are git's view of the files the task can see, its command,
//! and the environment variables `fanout.json` lists, so the cache needs a git
//! work tree. Gitignored files are not inputs.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::cli::VERSION;
use crate::config::Config;
use crate::dag::{TaskGraph, TurboPipeline};
use crate::filter;
use crate::history::Durations;
use crate::workspace::{glob_match, TaskSpec, WorkspacePkg};

/// Task name to the cache key of its inputs.
pub type Keys = HashMap<String, u128>;

/// File path, relative to the workspace root with `/` separators, to an id
/// that changes when its content does.
type Files = BTreeMap<String, String>;

/// Cache keys for `tasks`; empty when `root_dir` is not in a git work tree.
/// `cfg` lists the extra inputs: environment variables and files.
pub fn keys(root_dir: &Path, tasks: &[TaskSpec], pkgs: &[WorkspacePkg], cfg: &Config) -> Keys {
    let Some(files) = files(root_dir) else {
        return Keys::new();
    };
    let vars = env_inputs(
        &cfg.env,
        env::vars_os().map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        }),
    );
    tasks
        .iter()
        .map(|t| {
            let scope = scope_dirs(t, root_dir, pkgs);
            (
                t.name.clone(),
                task_key(t, scope.as_deref(), &cfg.inputs, &files, &vars),
            )
        })
        .collect()
}

/// The variables `patterns` select, by name. A plain name is listed even when
/// unset, so setting or unsetting it changes the key.
fn env_inputs(
    patterns: &[String],
    vars: impl Iterator<Item = (String, String)>,
) -> BTreeMap<String, Option<String>> {
    let mut out: BTreeMap<String, Option<String>> = patterns
        .iter()
        .filter(|p| !p.contains('*'))
        .map(|p| (p.clone(), None))
        .collect();
    for (name, value) in vars {
        if patterns.iter().any(|p| glob_match(p, &name)) {
            out.insert(name, Some(value));
        }
    }
    out
}

/// Indices of the tasks to skip: their key matches a recent pass, and no
/// task that runs depends on them. A skipped task restores no output, so a
/// task that may read its output must not run without it.
pub fn hits(
    tasks: &[TaskSpec],
    pkgs: &[WorkspacePkg],
    pipeline: Option<&TurboPipeline>,
    topological: bool,
    keys: &Keys,
    history: &Durations,
) -> HashSet<usize> {
    // A cycle is reported when the tasks run; here it only means no hits.
    let Ok(graph) = TaskGraph::build(tasks.to_vec(), pkgs, pipeline, topological) else {
        return HashSet::new();
    };
    let mut hit: HashSet<usize> = graph
        .nodes
        .iter()
        .filter(|n| {
            let name = &n.spec.name;
            keys.get(name)
                .is_some_and(|k| history.get(name).is_some_and(|e| e.passes.contains(k)))
        })
        .map(|n| n.id)
        .collect();
    loop {
        let needed: Vec<usize> = hit
            .iter()
            .copied()
            .filter(|&i| graph.nodes[i].dependents.iter().any(|d| !hit.contains(d)))
            .collect();
        if needed.is_empty() {
            return hit;
        }
        for i in needed {
            hit.remove(&i);
        }
    }
}

/// Directories a package task can read, each ending in `/`: its package and
/// every workspace package it depends on. `None` means the whole workspace.
fn scope_dirs(task: &TaskSpec, root_dir: &Path, pkgs: &[WorkspacePkg]) -> Option<Vec<String>> {
    let pkg = task.pkg_name.as_ref()?;
    let names = filter::closure(&HashSet::from([pkg.clone()]), &filter::forward_edges(pkgs));
    let mut dirs = Vec::new();
    for p in pkgs.iter().filter(|p| names.contains(&p.name)) {
        let rel = p.dir.strip_prefix(root_dir).ok()?.to_string_lossy();
        if rel.is_empty() {
            return None;
        }
        dirs.push(format!("{}/", rel.replace('\\', "/")));
    }
    Some(dirs)
}

/// Hash of what `task` runs and every file it can see. Files at the workspace
/// root (lockfiles, shared config) and those matching `inputs` are always
/// visible.
fn task_key(
    task: &TaskSpec,
    scope: Option<&[String]>,
    inputs: &[String],
    files: &Files,
    vars: &BTreeMap<String, Option<String>>,
) -> u128 {
    let mut h = Fnv::default();
    for part in [
        VERSION,
        &task.name,
        &task.runner_bin,
        &task.cwd.to_string_lossy(),
    ] {
        h.feed(part);
    }
    for arg in &task.args {
        h.feed(arg);
    }
    h.feed("\0env");
    for (name, value) in vars {
        h.feed(name);
        h.feed(value.as_deref().unwrap_or("\0unset"));
    }
    h.feed("\0files");
    for (path, id) in files {
        let visible = scope.is_none_or(|dirs| {
            !path.contains('/')
                || dirs.iter().any(|d| path.starts_with(d.as_str()))
                || inputs.iter().any(|p| glob_match(p, path))
        });
        if visible {
            h.feed(path);
            h.feed(id);
        }
    }
    h.0
}

/// Every file git sees under `root_dir`: tracked ones by their index entry,
/// and changed or untracked ones by a hash of their content now.
fn files(root_dir: &Path) -> Option<Files> {
    let staged = git(root_dir, &["ls-files", "-s", "-z"])?;
    let dirty = git(
        root_dir,
        &["ls-files", "-z", "-m", "-o", "--exclude-standard"],
    )?;
    let mut files = Files::new();
    for entry in split_nul(&staged) {
        // `<mode> <blob> <stage>\t<path>`
        if let Some((meta, path)) = entry.split_once('\t') {
            files.insert(path.to_string(), meta.to_string());
        }
    }
    for path in split_nul(&dirty) {
        let id = fs::read(root_dir.join(&path)).map_or_else(
            |_| "deleted".to_string(),
            |bytes| {
                let mut h = Fnv::default();
                h.feed_bytes(&bytes);
                format!("{:032x}", h.0)
            },
        );
        files.insert(path, id);
    }
    Some(files)
}

fn git(root_dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .args(args)
        .current_dir(root_dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn split_nul(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect()
}

/// FNV-1a, 128-bit: stable across Rust releases, and wide enough that two
/// different input sets sharing a key is not a practical risk.
struct Fnv(u128);

impl Default for Fnv {
    fn default() -> Self {
        Self(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d)
    }
}

impl Fnv {
    fn feed_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 =
                (self.0 ^ u128::from(b)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
        }
    }

    /// Feeds `part` and a separator, so `["ab", "c"]` and `["a", "bc"]` differ.
    fn feed(&mut self, part: &str) {
        self.feed_bytes(part.as_bytes());
        self.feed_bytes(&[0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Entry;
    use std::path::PathBuf;

    fn pkg(name: &str, dir: &str, deps: &[&str]) -> WorkspacePkg {
        WorkspacePkg {
            name: name.into(),
            dir: PathBuf::from("/ws").join(dir),
            scripts: vec!["check".into(), "build".into()],
            internal_deps: deps.iter().map(|d| (*d).to_string()).collect(),
        }
    }

    fn task(name: &str, pkg_name: Option<&str>, script: &str) -> TaskSpec {
        TaskSpec {
            name: name.into(),
            pkg_name: pkg_name.map(Into::into),
            script_name: script.into(),
            runner_bin: "bun".into(),
            args: vec!["run".into(), script.into()],
            cwd: PathBuf::from("/ws"),
            color_idx: 0,
            depends_on: None,
            estimated_cost: 0,
        }
    }

    fn pkgs() -> Vec<WorkspacePkg> {
        vec![
            pkg("core", "packages/core", &[]),
            pkg("app", "packages/app", &["core"]),
            pkg("other", "packages/other", &[]),
        ]
    }

    fn key_after(change: Option<(&str, &str)>) -> u128 {
        let mut files: Files = [
            ("bun.lock", "1"),
            ("packages/core/a.ts", "1"),
            ("packages/app/a.ts", "1"),
            ("packages/other/a.ts", "1"),
            ("packages/core-extra/a.ts", "1"),
            ("scripts/lib/gen.ts", "1"),
            ("docs/a.md", "1"),
        ]
        .into_iter()
        .map(|(p, id)| (p.to_string(), id.to_string()))
        .collect();
        if let Some((path, id)) = change {
            files.insert(path.into(), id.into());
        }
        let t = task("app:check", Some("app"), "check");
        let scope = scope_dirs(&t, Path::new("/ws"), &pkgs());
        let inputs = ["scripts/**".to_string()];
        task_key(&t, scope.as_deref(), &inputs, &files, &BTreeMap::new())
    }

    #[test]
    fn a_package_task_sees_its_package_its_dependencies_and_root_files() {
        let base = key_after(None);
        assert_ne!(base, key_after(Some(("packages/app/a.ts", "2"))));
        assert_ne!(base, key_after(Some(("packages/core/a.ts", "2"))));
        assert_ne!(base, key_after(Some(("bun.lock", "2"))));
        assert_eq!(base, key_after(Some(("packages/other/a.ts", "2"))));
        // `packages/core/` must not match `packages/core-extra/`.
        assert_eq!(base, key_after(Some(("packages/core-extra/a.ts", "2"))));
        // `inputs` adds `scripts/**`, nested files included, and nothing else.
        assert_ne!(base, key_after(Some(("scripts/lib/gen.ts", "2"))));
        assert_eq!(base, key_after(Some(("docs/a.md", "2"))));
    }

    #[test]
    fn env_inputs_list_named_and_matching_variables() {
        let patterns = [
            "NODE_ENV".to_string(),
            "VITE_*".to_string(),
            "UNSET".to_string(),
        ];
        let vars = [("NODE_ENV", "test"), ("VITE_URL", "x"), ("HOME", "/h")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()));
        let got = env_inputs(&patterns, vars);
        let want: BTreeMap<String, Option<String>> = [
            ("NODE_ENV", Some("test")),
            ("UNSET", None),
            ("VITE_URL", Some("x")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.map(String::from)))
        .collect();
        assert_eq!(got, want);

        let t = task("lint", None, "lint");
        let key =
            |vars: &BTreeMap<String, Option<String>>| task_key(&t, None, &[], &Files::new(), vars);
        let mut changed = want.clone();
        changed.insert("UNSET".into(), Some(String::new()));
        assert_ne!(key(&want), key(&changed));
    }

    #[test]
    fn a_dependency_is_not_skipped_when_its_dependent_runs() {
        let tasks = vec![
            task("core:build", Some("core"), "build"),
            task("app:build", Some("app"), "build"),
        ];
        let keys: Keys = [("core:build".into(), 1), ("app:build".into(), 2)].into();
        let pass = |k| Entry {
            ms: 0,
            passes: vec![k],
        };
        // Both passed with these inputs: both skip.
        let history: Durations = [
            ("core:build".into(), pass(1)),
            ("app:build".into(), pass(2)),
        ]
        .into();
        assert_eq!(
            hits(&tasks, &pkgs(), None, false, &keys, &history),
            HashSet::from([0, 1])
        );
        // app's inputs changed: it runs, so core:build, which it waits on, runs too.
        let history: Durations = [
            ("core:build".into(), pass(1)),
            ("app:build".into(), pass(9)),
        ]
        .into();
        assert!(hits(&tasks, &pkgs(), None, false, &keys, &history).is_empty());
    }

    #[test]
    fn files_track_index_dirty_and_untracked_but_not_ignored() {
        let dir = env::temp_dir().join(format!("fanout-cache-git-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            let ok = Command::new("git")
                .args(args)
                .current_dir(&dir)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        run(&["init", "-q"]);
        fs::write(dir.join(".gitignore"), "ignored.txt\n").unwrap();
        fs::write(dir.join("a.txt"), "one").unwrap();
        run(&["add", "."]);

        let before = files(&dir).unwrap();
        assert!(before.contains_key("a.txt"));

        fs::write(dir.join("a.txt"), "two").unwrap();
        fs::write(dir.join("new.txt"), "x").unwrap();
        fs::write(dir.join("ignored.txt"), "x").unwrap();
        let after = files(&dir).unwrap();
        assert_ne!(before["a.txt"], after["a.txt"]);
        assert!(after.contains_key("new.txt"));
        assert!(!after.contains_key("ignored.txt"));

        let _ = fs::remove_dir_all(&dir);
    }
}
