//! Workspace and task discovery from JavaScript, Turbo, and Cargo manifests.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use local_common::{json, suggest};

use crate::cli::Options;
use crate::config;
use crate::dag::{PipelineRule, TurboPipeline};
use crate::filter;
use crate::history;
use crate::scm;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspacePkg {
    pub name: String,
    pub dir: PathBuf,
    pub scripts: Vec<String>,
    pub internal_deps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskSpec {
    pub name: String,
    pub pkg_name: Option<String>,
    pub script_name: String,
    pub runner_bin: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub color_idx: usize,
    pub estimated_cost: usize,
    /// The declaring target's `fanout.json` `dependsOn` for this script. Kept
    /// on the task so one target's rule never reorders another target's tasks.
    /// Wins over `turbo.json`.
    pub depends_on: Option<Vec<String>>,
}

/// Root scripts a `check` runs when the repo ships no `fanout.json`. Only the
/// ones the root actually declares are run, so this is a superset of several
/// repos' conventions rather than a contract — a repo that wants an exact list
/// (or a gate script named something else entirely) declares `targets` in
/// `fanout.json` instead.
const DEFAULT_ROOT_GATES: &[&str] = &["lint", "typecheck", "fmt:check", "format:check"];

/// Root test scripts tried in order for `check:full`, then for `check`.
const FULL_TEST_SCRIPTS: &[&str] = &["test:all", "test:full", "test"];
const TEST_SCRIPTS: &[&str] = &["test:unit", "test"];

/// Per-package script a `check` runs. `check` wins where packages define one —
/// it is the broader gate — and `typecheck` is the fallback.
const PACKAGE_CHECK_SCRIPTS: &[&str] = &["check", "typecheck"];

/// Simple glob matching supporting `*` wildcards.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p_chars: Vec<char> = pattern.chars().collect();
    let t_chars: Vec<char> = text.chars().collect();
    let (mut p_idx, mut t_idx) = (0, 0);
    let (mut star_idx, mut match_idx) = (None, 0);

    while t_idx < t_chars.len() {
        if p_idx < p_chars.len() && p_chars[p_idx] == t_chars[t_idx] {
            p_idx += 1;
            t_idx += 1;
        } else if p_idx < p_chars.len() && p_chars[p_idx] == '*' {
            star_idx = Some(p_idx);
            p_idx += 1;
            match_idx = t_idx;
        } else if let Some(star) = star_idx {
            p_idx = star + 1;
            match_idx += 1;
            t_idx = match_idx;
        } else {
            return false;
        }
    }

    while p_idx < p_chars.len() && p_chars[p_idx] == '*' {
        p_idx += 1;
    }

    p_idx == p_chars.len()
}

/// Detect the preferred JavaScript package runner binary (`bun`, `pnpm`, `yarn`, `npm`).
pub fn detect_runner_bin(root_dir: &Path) -> String {
    if root_dir.join("bun.lockb").exists() || root_dir.join("bun.lock").exists() {
        "bun".to_string()
    } else if root_dir.join("pnpm-lock.yaml").exists() {
        "pnpm".to_string()
    } else if root_dir.join("yarn.lock").exists() {
        "yarn".to_string()
    } else if root_dir.join("package-lock.json").exists() {
        "npm".to_string()
    } else {
        "bun".to_string()
    }
}

/// Locate the nearest JavaScript or Cargo workspace root.
pub fn find_workspace_root(start_dir: &Path) -> Result<PathBuf, String> {
    let mut curr = start_dir.to_path_buf();
    loop {
        let pkg_path = curr.join("package.json");
        if pkg_path.is_file() {
            if let Ok(content) = fs::read_to_string(&pkg_path) {
                if let Ok(val) = json::parse(&content) {
                    if val.get("workspaces").is_some() {
                        return Ok(curr);
                    }
                }
            }
        }

        let cargo_path = curr.join("Cargo.toml");
        if cargo_path.is_file() && is_cargo_workspace(&cargo_path) {
            return Ok(curr);
        }
        if let Some(parent) = curr.parent() {
            curr = parent.to_path_buf();
        } else {
            break;
        }
    }

    if start_dir.join("package.json").is_file() || start_dir.join("Cargo.toml").is_file() {
        Ok(start_dir.to_path_buf())
    } else {
        Err(format!(
            "could not find a JavaScript or Cargo workspace in '{}' or parent directories",
            start_dir.display()
        ))
    }
}

fn is_cargo_workspace(manifest_path: &Path) -> bool {
    fs::read_to_string(manifest_path)
        .is_ok_and(|content| content.lines().any(|line| line.trim() == "[workspace]"))
}

/// Parse workspace member packages and wire internal dependencies from root `package.json`.
pub fn discover_workspace_packages(root_dir: &Path) -> Result<Vec<WorkspacePkg>, String> {
    let root_pkg_file = root_dir.join("package.json");
    let content = fs::read_to_string(&root_pkg_file)
        .map_err(|e| format!("failed to read '{}': {e}", root_pkg_file.display()))?;
    let root_val = json::parse(&content)
        .map_err(|e| format!("failed to parse '{}': {e}", root_pkg_file.display()))?;

    let mut patterns = Vec::new();
    if let Some(ws) = root_val.get("workspaces") {
        if let Some(arr) = ws.as_array() {
            for item in arr {
                if let Some(s) = item.as_str() {
                    patterns.push(s.to_string());
                }
            }
        } else if let Some(obj) = ws.as_object() {
            if let Some(arr) = obj.get("packages").and_then(|p| p.as_array()) {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        patterns.push(s.to_string());
                    }
                }
            }
        }
    }

    let mut raw_pkgs = Vec::new();
    for pattern in patterns {
        scan_workspace_pattern(root_dir, &pattern, &mut raw_pkgs);
    }

    let pkg_names: HashSet<String> = raw_pkgs.iter().map(|(pkg, _)| pkg.name.clone()).collect();

    let mut pkgs = Vec::new();
    for (mut pkg, raw_declared_deps) in raw_pkgs {
        for dep in raw_declared_deps {
            if pkg_names.contains(&dep) {
                pkg.internal_deps.push(dep);
            }
        }
        pkgs.push(pkg);
    }

    // Overlapping patterns (`packages/*` + `packages/app`) match one package
    // twice; the stable sort keeps the copies adjacent for `dedup_by`.
    pkgs.sort_by(|a, b| a.name.cmp(&b.name));
    pkgs.dedup_by(|a, b| a.name == b.name && a.dir == b.dir);
    Ok(pkgs)
}

fn scan_workspace_pattern(
    root_dir: &Path,
    pattern: &str,
    out: &mut Vec<(WorkspacePkg, Vec<String>)>,
) {
    let clean = pattern.trim_end_matches('/');
    if let Some(prefix) = clean.strip_suffix("/*") {
        let parent_dir = root_dir.join(prefix);
        if let Ok(entries) = fs::read_dir(&parent_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let manifest = path.join("package.json");
                    if manifest.is_file() {
                        if let Some(res) = read_pkg(&manifest, &path) {
                            out.push(res);
                        }
                    }
                }
            }
        }
    } else {
        let direct = root_dir.join(clean);
        let manifest = direct.join("package.json");
        if manifest.is_file() {
            if let Some(res) = read_pkg(&manifest, &direct) {
                out.push(res);
            }
        }
    }
}

fn read_pkg(manifest_path: &Path, dir: &Path) -> Option<(WorkspacePkg, Vec<String>)> {
    let content = fs::read_to_string(manifest_path).ok()?;
    let val = json::parse(&content).ok()?;
    let name = val.get("name")?.as_str()?.to_string();

    let mut scripts = Vec::new();
    if let Some(s_obj) = val.get("scripts").and_then(|s| s.as_object()) {
        for k in s_obj.keys() {
            scripts.push(k.clone());
        }
    }

    let mut raw_deps = Vec::new();
    for section in &[
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        if let Some(dep_obj) = val.get(section).and_then(|d| d.as_object()) {
            for k in dep_obj.keys() {
                raw_deps.push(k.clone());
            }
        }
    }

    Some((
        WorkspacePkg {
            name,
            dir: dir.to_path_buf(),
            scripts,
            internal_deps: Vec::new(),
        },
        raw_deps,
    ))
}

/// Read `turbo.json` task pipeline rules if present in the workspace root.
pub fn read_turbo_pipeline(root_dir: &Path) -> Option<TurboPipeline> {
    let turbo_file = root_dir.join("turbo.json");
    if !turbo_file.is_file() {
        return None;
    }

    let content = fs::read_to_string(&turbo_file).ok()?;
    let val = json::parse(&content).ok()?;

    let tasks_obj = val
        .get("tasks")
        .or_else(|| val.get("pipeline"))
        .and_then(|t| t.as_object())?;

    let mut rules = HashMap::new();
    for (task_name, task_val) in tasks_obj {
        let mut depends_on = Vec::new();
        if let Some(arr) = task_val.get("dependsOn").and_then(|d| d.as_array()) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    depends_on.push(s.to_string());
                }
            }
        }
        rules.insert(task_name.clone(), PipelineRule { depends_on });
    }

    Some(TurboPipeline { task_rules: rules })
}

/// Scheduling cost for a task in rough seconds; higher starts first. A `cost`
/// the target's `fanout.json` entry declares wins, then the measured duration
/// from earlier runs, then the name heuristic.
// shortcut: heuristic units are not seconds, so an unmeasured task ranks low
// next to measured ones until its first passing run.
fn task_cost(
    task_name: &str,
    configured: Option<&config::TargetConfig>,
    measured: &history::Durations,
) -> usize {
    configured
        .and_then(|cfg| cfg.cost.get(task_name).copied())
        .or_else(|| history::cost_secs(measured, task_name))
        .unwrap_or_else(|| estimate_cost(task_name))
}

fn estimate_cost(task_name: &str) -> usize {
    // `test`, `test:full` at the root; `@w/app:test` inside a package.
    if task_name.starts_with("test") || task_name.contains(":test") {
        3
    } else if task_name.contains("dashboard") || task_name.contains("ui") {
        2
    } else {
        usize::from(task_name.ends_with(":typecheck"))
    }
}

/// First script in `candidates` the root declares.
fn first_declared(candidates: &[&str], root_scripts: &[String]) -> Option<String> {
    candidates
        .iter()
        .find(|c| root_scripts.iter().any(|s| s == *c))
        .map(|c| (*c).to_string())
}

/// Root scripts to run for one target: the configured list where the repo ships
/// a `fanout.json`, the conventional gates otherwise. Either way a script the
/// root does not declare is dropped rather than run and failed.
fn root_gates(
    target: &str,
    is_check: bool,
    configured: Option<&config::TargetConfig>,
    root_scripts: &[String],
) -> Vec<String> {
    if let Some(cfg) = configured {
        return cfg
            .root
            .iter()
            .filter(|gate| root_scripts.iter().any(|s| s == *gate))
            .cloned()
            .collect();
    }

    if !is_check {
        return first_declared(&[target], root_scripts)
            .into_iter()
            .collect();
    }

    let mut gates: Vec<String> = DEFAULT_ROOT_GATES
        .iter()
        .filter(|gate| root_scripts.iter().any(|s| s == *gate))
        .map(|gate| (*gate).to_string())
        .collect();

    let test_candidates = if target == "check:full" {
        FULL_TEST_SCRIPTS
    } else {
        TEST_SCRIPTS
    };
    gates.extend(first_declared(test_candidates, root_scripts));
    gates
}

/// The script run inside each workspace package for one target; `None` when
/// the target's `fanout.json` entry turns package tasks off.
fn package_script(
    target: &str,
    is_check: bool,
    configured: Option<&config::TargetConfig>,
    pkgs: &[WorkspacePkg],
) -> Option<String> {
    match configured.map(|cfg| &cfg.package) {
        Some(config::PackageScript::Off) => return None,
        Some(config::PackageScript::Script(script)) => return Some(script.clone()),
        Some(config::PackageScript::Convention) | None => {}
    }
    if !is_check {
        return Some(target.to_string());
    }

    Some(
        PACKAGE_CHECK_SCRIPTS
            .iter()
            .find(|script| {
                pkgs.iter()
                    .any(|pkg| pkg.scripts.iter().any(|s| s == *script))
            })
            .unwrap_or(&"typecheck")
            .to_string(),
    )
}

/// Package scope from `--since` and `--filter`; both narrow, so together they
/// intersect. `None` means unscoped (every package).
pub fn select_packages(
    opts: &Options,
    pkgs: &[WorkspacePkg],
    root_dir: &Path,
) -> Result<Option<HashSet<String>>, String> {
    let since = match &opts.since {
        Some(since_ref) => {
            let changed = scm::find_changed_files(root_dir, since_ref)?;
            Some(
                scm::resolve_affected_packages(pkgs, &changed, root_dir, true)
                    .into_iter()
                    .collect::<HashSet<String>>(),
            )
        }
        None => None,
    };
    let filtered = match &opts.filter {
        Some(f) => Some(filter::select(f, pkgs, root_dir)?),
        None => None,
    };
    Ok(match (since, filtered) {
        (Some(a), Some(b)) => Some(a.intersection(&b).cloned().collect()),
        (a, b) => a.or(b),
    })
}

/// Derive task list from options, workspace structure, and Git affected scope.
/// A Cargo workspace with no root `package.json`, run as one unit.
pub fn is_pure_cargo(root_dir: &Path) -> bool {
    root_dir.join("Cargo.toml").is_file() && !root_dir.join("package.json").is_file()
}

pub fn build_tasks(
    opts: &Options,
    root_dir: &Path,
) -> Result<(Vec<TaskSpec>, Vec<WorkspacePkg>), String> {
    let measured = history::load(root_dir);
    if is_pure_cargo(root_dir) {
        let tasks = build_cargo_tasks(opts, root_dir, &measured)?;
        return Ok((tasks, Vec::new()));
    }

    let runner_bin = detect_runner_bin(root_dir);
    let root_pkg_file = root_dir.join("package.json");
    let root_content = fs::read_to_string(&root_pkg_file)
        .map_err(|e| format!("failed to read '{}': {e}", root_pkg_file.display()))?;
    let root_val = json::parse(&root_content)
        .map_err(|e| format!("failed to parse '{}': {e}", root_pkg_file.display()))?;

    let root_scripts: Vec<String> = root_val
        .get("scripts")
        .and_then(|s| s.as_object())
        .map_or_default(|m| m.keys().cloned().collect());

    let pkgs = discover_workspace_packages(root_dir)?;

    let selected = select_packages(opts, &pkgs, root_dir)?;

    let config = config::read(root_dir)?;

    // A target no package defines is a typo, not "nothing to do": exiting 0
    // would turn a CI gate green without running anything.
    for target in &opts.targets {
        let known = target == "check"
            || target == "check:full"
            || config.as_ref().is_some_and(|c| c.target(target).is_some());
        if !known {
            check_script_exists(target, &root_scripts, &pkgs)?;
        }
    }

    let mut task_specs = Vec::new();

    for target in &opts.targets {
        let is_check = target == "check" || target == "check:full";
        let configured = config.as_ref().and_then(|c| c.target(target));

        // 1. Root-level gates (only when no package filter or git since scoping is active)
        if opts.filter.is_none() && opts.since.is_none() {
            // Skipped, since one config can list gates only some branches have,
            // but said: a typo must not drop a gate in silence.
            for gate in configured.iter().flat_map(|c| &c.root) {
                if !root_scripts.contains(gate) {
                    eprintln!(
                        "fanout: '{gate}' in target '{target}' is not a root script; skipped"
                    );
                }
            }
            for gate in root_gates(target, is_check, configured, &root_scripts) {
                let mut args = vec!["run".to_string(), gate.clone()];
                args.extend(opts.passthrough_args.clone());
                task_specs.push(TaskSpec {
                    name: gate.clone(),
                    pkg_name: None,
                    script_name: gate.clone(),
                    runner_bin: runner_bin.clone(),
                    args,
                    cwd: root_dir.to_path_buf(),
                    color_idx: 0,
                    depends_on: configured.and_then(|c| c.depends_on.get(&gate).cloned()),
                    estimated_cost: task_cost(&gate, configured, &measured),
                });
            }
        }

        // 2. Package tasks
        let Some(script_for_pkgs) = package_script(target, is_check, configured, &pkgs) else {
            continue;
        };

        for pkg in &pkgs {
            if !pkg.scripts.contains(&script_for_pkgs) {
                continue;
            }

            if selected
                .as_ref()
                .is_some_and(|set| !set.contains(&pkg.name))
            {
                continue;
            }

            let task_name = format!("{}:{}", pkg.name, script_for_pkgs);
            let mut args = vec!["run".to_string(), script_for_pkgs.clone()];
            args.extend(opts.passthrough_args.clone());

            task_specs.push(TaskSpec {
                name: task_name.clone(),
                pkg_name: Some(pkg.name.clone()),
                script_name: script_for_pkgs.clone(),
                runner_bin: runner_bin.clone(),
                args,
                cwd: pkg.dir.clone(),
                color_idx: 0,
                depends_on: configured.and_then(|c| c.depends_on.get(&script_for_pkgs).cloned()),
                estimated_cost: task_cost(&task_name, configured, &measured),
            });
        }
    }

    // Assign cyclic palette colors
    for (i, spec) in task_specs.iter_mut().enumerate() {
        spec.color_idx = i % 7;
    }

    Ok((task_specs, pkgs))
}

fn check_script_exists(target: &str, root: &[String], pkgs: &[WorkspacePkg]) -> Result<(), String> {
    let all: BTreeSet<&str> = root
        .iter()
        .chain(pkgs.iter().flat_map(|p| &p.scripts))
        .map(String::as_str)
        .collect();
    if all.contains(target) {
        return Ok(());
    }
    let mut msg = format!("no package has a '{target}' script");
    if let Some(hint) = suggest(target, all.iter().copied()) {
        msg.push_str(&format!(" (did you mean '{hint}'?)"));
    }
    if !all.is_empty() {
        let names: Vec<&str> = all.into_iter().collect();
        msg.push_str(&format!("\navailable: {}", names.join(", ")));
    }
    Err(msg)
}

fn build_cargo_tasks(
    opts: &Options,
    root_dir: &Path,
    measured: &history::Durations,
) -> Result<Vec<TaskSpec>, String> {
    if opts.filter.is_some() {
        return Err(
            "--filter is not supported for pure Cargo workspaces; Cargo runs the workspace as one unit"
                .to_string(),
        );
    }

    let mut task_specs = Vec::new();

    for target in &opts.targets {
        let task_defs: Vec<(&str, Vec<&str>)> = match target.as_str() {
            "check" | "check:full" => vec![
                ("fmt-check", vec!["fmt", "--all", "--", "--check"]),
                (
                    "lint",
                    vec![
                        "clippy",
                        "--workspace",
                        "--all-targets",
                        "--",
                        "-D",
                        "warnings",
                    ],
                ),
                ("test", vec!["test", "--workspace"]),
            ],
            "fmt" | "fmt-check" => vec![("fmt-check", vec!["fmt", "--all", "--", "--check"])],
            "lint" | "clippy" => vec![(
                "lint",
                vec![
                    "clippy",
                    "--workspace",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            )],
            "test" => vec![("test", vec!["test", "--workspace"])],
            "build" => vec![("build", vec!["build", "--workspace"])],
            other => {
                return Err(format!(
                    "unknown Cargo target '{other}'; use check, fmt-check, lint, test, or build"
                ));
            }
        };

        for (name, args) in task_defs {
            let mut full_args: Vec<String> = args.into_iter().map(String::from).collect();
            full_args.extend(opts.passthrough_args.clone());
            task_specs.push(TaskSpec {
                name: name.to_string(),
                pkg_name: None,
                script_name: name.to_string(),
                runner_bin: "cargo".to_string(),
                args: full_args,
                cwd: root_dir.to_path_buf(),
                color_idx: task_specs.len() % 7,
                depends_on: None,
                estimated_cost: task_cost(name, None, measured),
            });
        }
    }

    Ok(task_specs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dag::TaskGraph;

    #[test]
    fn unknown_script_is_an_error_with_a_hint() {
        let pkgs = vec![WorkspacePkg {
            name: "a".into(),
            dir: PathBuf::from("/a"),
            scripts: vec!["test".into(), "lint".into()],
            internal_deps: vec![],
        }];
        let root = vec!["build".to_string()];
        assert!(check_script_exists("test", &root, &pkgs).is_ok());
        assert!(check_script_exists("build", &root, &pkgs).is_ok());
        assert_eq!(
            check_script_exists("tset", &root, &pkgs).unwrap_err(),
            "no package has a 'tset' script (did you mean 'test'?)\navailable: build, lint, test"
        );
    }

    #[test]
    fn test_glob_match() {
        assert!(glob_match("*", "anything"));
        assert!(glob_match("@acme/*", "@acme/ui"));
        assert!(glob_match("@acme/*", "@acme/core"));
        assert!(!glob_match("@acme/*", "@other/ui"));
        assert!(glob_match("*ui*", "@acme/ui"));
        assert!(glob_match("*dashboard*", "apps/dashboard"));
        assert!(glob_match("packages/*", "packages/core"));
    }

    #[test]
    fn cargo_workspace_builds_quality_tasks() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (tasks, _) = build_tasks(&Options::default(), &root).unwrap();

        assert_eq!(
            tasks
                .iter()
                .map(|task| task.name.as_str())
                .collect::<Vec<_>>(),
            vec!["fmt-check", "lint", "test"]
        );
        assert!(tasks.iter().all(|task| task.runner_bin == "cargo"));
    }

    #[test]
    fn cargo_workspace_root_is_found_from_a_member() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let member = root.join("crates/webdriver");
        assert_eq!(find_workspace_root(&member).unwrap(), root);
    }

    /// A JavaScript workspace with `root_scripts` at the root and one member
    /// package declaring `pkg_scripts`, plus an optional `fanout.json`.
    fn js_workspace(
        name: &str,
        root_scripts: &[&str],
        pkg_scripts: &[&str],
        config_json: Option<&str>,
    ) -> PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("packages/app")).unwrap();

        let scripts = |names: &[&str]| {
            names
                .iter()
                .map(|s| format!("\"{s}\": \"true\""))
                .collect::<Vec<_>>()
                .join(", ")
        };
        fs::write(
            dir.join("package.json"),
            format!(
                r#"{{ "name": "root", "workspaces": ["packages/*"], "scripts": {{ {} }} }}"#,
                scripts(root_scripts)
            ),
        )
        .unwrap();
        fs::write(
            dir.join("packages/app/package.json"),
            format!(
                r#"{{ "name": "@w/app", "scripts": {{ {} }} }}"#,
                scripts(pkg_scripts)
            ),
        )
        .unwrap();
        if let Some(json) = config_json {
            fs::write(dir.join(config::CONFIG_FILE), json).unwrap();
        }
        dir
    }

    fn task_names(tasks: &[TaskSpec]) -> Vec<String> {
        tasks.iter().map(|t| t.name.clone()).collect()
    }

    #[test]
    fn check_defaults_cover_every_root_gate_the_repo_declares() {
        let dir = js_workspace(
            "fanout-test-ws-defaults",
            &["lint", "typecheck", "fmt:check", "test", "build"],
            &["check", "typecheck"],
            None,
        );

        let (tasks, _) = build_tasks(&Options::default(), &dir).unwrap();

        // `build` is not a gate; `check` beats `typecheck` inside the package.
        assert_eq!(
            task_names(&tasks),
            vec!["lint", "typecheck", "fmt:check", "test", "@w/app:check"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn package_check_falls_back_to_typecheck() {
        let dir = js_workspace("fanout-test-ws-typecheck", &["lint"], &["typecheck"], None);

        let (tasks, _) = build_tasks(&Options::default(), &dir).unwrap();

        assert_eq!(task_names(&tasks), vec!["lint", "@w/app:typecheck"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_full_picks_the_full_test_script_the_repo_has() {
        let dir = js_workspace(
            "fanout-test-ws-full",
            &["lint", "test", "test:full"],
            &["check"],
            None,
        );

        let opts = Options {
            targets: vec!["check:full".to_string()],
            ..Options::default()
        };
        let (tasks, _) = build_tasks(&opts, &dir).unwrap();

        assert_eq!(
            task_names(&tasks),
            vec!["lint", "test:full", "@w/app:check"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fanout_json_overrides_the_conventional_gates() {
        let dir = js_workspace(
            "fanout-test-ws-config",
            &["lint", "typecheck", "test", "test:full", "seed:check"],
            &["check", "typecheck"],
            Some(
                r#"{
                    "targets": {
                        "check:full": {
                            "root": ["lint", "test:full", "seed:check", "absent:script"],
                            "package": "typecheck"
                        }
                    }
                }"#,
            ),
        );

        let opts = Options {
            targets: vec!["check:full".to_string()],
            ..Options::default()
        };
        let (tasks, _) = build_tasks(&opts, &dir).unwrap();

        // Configured order is kept, `typecheck` is not silently added back, and a
        // script the root does not declare is dropped rather than run and failed.
        assert_eq!(
            task_names(&tasks),
            vec!["lint", "test:full", "seed:check", "@w/app:typecheck"]
        );

        // An unconfigured target still follows the conventions.
        let (check_tasks, _) = build_tasks(&Options::default(), &dir).unwrap();
        assert_eq!(
            task_names(&check_tasks),
            vec!["lint", "typecheck", "test", "@w/app:check"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn configured_cost_outranks_the_name_heuristic() {
        let dir = js_workspace(
            "fanout-test-ws-cost",
            &["lint", "test", "seed:check"],
            &["test"],
            Some(
                r#"{
                    "targets": {
                        "check": {
                            "root": ["lint", "test", "seed:check"],
                            "package": "test",
                            "cost": { "seed:check": 5 }
                        }
                    }
                }"#,
            ),
        );

        let (tasks, _) = build_tasks(&Options::default(), &dir).unwrap();
        let cost = |name: &str| {
            tasks
                .iter()
                .find(|t| t.name == name)
                .map(|t| t.estimated_cost)
                .unwrap()
        };

        assert_eq!(cost("seed:check"), 5);
        assert_eq!(cost("test"), 3);
        // Package test tasks rank as heavy too, not only root `test*`.
        assert_eq!(cost("@w/app:test"), 3);
        assert_eq!(cost("lint"), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn root_only_target_orders_its_tasks_by_depends_on() {
        let dir = js_workspace(
            "fanout-test-ws-graph",
            &["typecheck", "check:lib"],
            &["typecheck"],
            Some(
                r#"{ "targets": { "check": {
                    "root": ["typecheck", "check:lib"],
                    "package": false,
                    "dependsOn": { "check:lib": ["typecheck"] }
                } } }"#,
            ),
        );

        // `package: false` keeps the root's `typecheck` from running twice.
        let (tasks, pkgs) = build_tasks(&Options::default(), &dir).unwrap();
        assert_eq!(task_names(&tasks), vec!["typecheck", "check:lib"]);

        let graph = TaskGraph::build(tasks, &pkgs, None, false).unwrap();
        assert!(graph.nodes[1].depends_on.contains(&0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn depends_on_stays_with_its_target() {
        let dir = js_workspace(
            "fanout-test-ws-graph-scope",
            &["prepare", "build"],
            &["build"],
            Some(
                r#"{ "targets": {
                    "check": { "root": ["prepare", "build"], "package": false,
                               "dependsOn": { "build": ["prepare"] } },
                    "build": { "root": [] }
                } }"#,
            ),
        );
        fs::create_dir_all(dir.join("packages/core")).unwrap();
        fs::write(
            dir.join("packages/core/package.json"),
            r#"{ "name": "@w/core", "scripts": { "build": "true" } }"#,
        )
        .unwrap();
        fs::write(
            dir.join("packages/app/package.json"),
            r#"{ "name": "@w/app", "scripts": { "build": "true" }, "dependencies": { "@w/core": "*" } }"#,
        )
        .unwrap();

        let opts = Options {
            targets: vec!["check".to_string(), "build".to_string()],
            ..Options::default()
        };
        let (tasks, pkgs) = build_tasks(&opts, &dir).unwrap();
        let graph = TaskGraph::build(tasks, &pkgs, None, false).unwrap();
        let id = |name: &str| graph.nodes.iter().find(|n| n.spec.name == name).unwrap().id;

        // The root rule orders the root build only; package builds keep `^build`.
        assert!(graph.nodes[id("build")].depends_on.contains(&id("prepare")));
        assert!(graph.nodes[id("@w/app:build")]
            .depends_on
            .contains(&id("@w/core:build")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_target_keeps_its_own_depends_on_for_a_shared_task() {
        let dir = js_workspace(
            "fanout-test-ws-graph-shared",
            &["clean", "verify", "compile"],
            &[],
            Some(
                r#"{ "targets": {
                    "first": { "root": ["clean", "compile"], "package": false,
                               "dependsOn": { "compile": ["clean"] } },
                    "second": { "root": ["verify", "compile"], "package": false,
                                "dependsOn": { "compile": ["verify"] } }
                } }"#,
            ),
        );

        let opts = Options {
            targets: vec!["first".to_string(), "second".to_string()],
            ..Options::default()
        };
        let (tasks, pkgs) = build_tasks(&opts, &dir).unwrap();
        assert_eq!(
            task_names(&tasks),
            vec!["clean", "compile", "verify", "compile"]
        );
        let graph = TaskGraph::build(tasks, &pkgs, None, false).unwrap();
        assert!(
            graph.nodes[1].depends_on.contains(&0),
            "first: compile after clean"
        );
        assert!(
            graph.nodes[3].depends_on.contains(&2),
            "second: compile after verify"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlapping_workspace_patterns_list_a_package_once() {
        let dir = js_workspace("fanout-test-ws-overlap", &[], &["test"], None);
        fs::write(
            dir.join("package.json"),
            r#"{ "name": "root", "workspaces": ["packages/*", "packages/app", "./packages/app/"] }"#,
        )
        .unwrap();

        let pkgs = discover_workspace_packages(&dir).unwrap();
        assert_eq!(
            pkgs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["@w/app"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_fanout_json_fails_the_run() {
        let dir = js_workspace(
            "fanout-test-ws-bad-config",
            &["lint"],
            &["check"],
            Some("{"),
        );
        assert!(build_tasks(&Options::default(), &dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn parse_turbo_pipeline_rules() {
    let tmp = std::env::temp_dir().join("fanout-test-turbo-json");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let turbo_json = r#"{
            "tasks": {
                "build": {
                    "dependsOn": ["^build"]
                },
                "test": {
                    "dependsOn": ["build"]
                }
            }
        }"#;
    fs::write(tmp.join("turbo.json"), turbo_json).unwrap();

    let pipeline = read_turbo_pipeline(&tmp).expect("should parse turbo.json");
    assert_eq!(
        pipeline.task_rules.get("build").unwrap().depends_on,
        vec!["^build"]
    );
    assert_eq!(
        pipeline.task_rules.get("test").unwrap().depends_on,
        vec!["build"]
    );

    let _ = fs::remove_dir_all(&tmp);
}
