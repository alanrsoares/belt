//! Optional per-repo task configuration read from `fanout.json`.
//!
//! Without a config, targets are derived by convention (see `workspace.rs`),
//! which covers repos whose root scripts are named the usual way. A repo whose
//! gate is a specific list — say `check:full` also running a coverage script and
//! two bootstrap north-stars — declares it instead:
//!
//! ```json
//! {
//!   "targets": {
//!     "check":      { "root": ["lint", "typecheck", "fmt:check", "test"], "package": "check" },
//!     "check:full": { "root": ["lint", "typecheck", "test:full", "seed:check"], "package": "check" }
//!   }
//! }
//! ```
//!
//! `root` names scripts in the root `package.json`, run in the order given; a
//! name the root does not declare is skipped, so one config can list gates that
//! only some branches have. `package` names the script run in every workspace
//! package that declares it.
//!
//! `cost` ranks tasks the name heuristic cannot see as long, so they start
//! first instead of setting the wall clock from behind short tasks. Keys are
//! task names as fanout prints them (`seed:check`, `@w/app:test`); values are
//! compared against the built-in ranking, where `test*` scores 3:
//!
//! ```json
//! { "targets": { "check:full": { "root": ["…"], "cost": { "seed:check": 5 } } } }
//! ```
//!
//! `"package": false` runs the root scripts alone, for a root script that
//! already covers the packages (`tsc -b` over project references).
//!
//! `dependsOn` orders tasks of the target, as turbo.json's does: a root task
//! name, `<script>` in the same package or `^<script>` in its dependencies.
//! It wins over a turbo.json rule for the same script.
//!
//! ```json
//! { "targets": { "check": { "root": ["…"], "dependsOn": { "check:lib": ["typecheck"] } } } }
//! ```
//!
//! A top-level `env` lists environment variables the pass cache treats as
//! inputs: names, or patterns with `*`. A top-level `inputs` lists files every
//! package task may read outside its own dependencies, as paths from the
//! workspace root with `*` (which also matches `/`). With either, `targets` is
//! optional.
//!
//! ```json
//! { "env": ["NODE_ENV", "VITE_*"], "inputs": ["scripts/**"] }
//! ```
//!
//! `"cache": true` lets a target use the pass cache, for a gate not named
//! `check` or `check:full`; `false` turns it off for those two.
//!
//! ```json
//! { "targets": { "qa": { "root": ["lint", "test"], "cache": true } } }
//! ```

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use local_common::json;

pub const CONFIG_FILE: &str = "fanout.json";

/// What a target runs inside each workspace package.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PackageScript {
    /// No `package` key: the convention for the target.
    #[default]
    Convention,
    Script(String),
    /// `"package": false`: root scripts only.
    Off,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetConfig {
    pub root: Vec<String>,
    pub package: PackageScript,
    pub cost: HashMap<String, usize>,
    pub depends_on: HashMap<String, Vec<String>>,
    /// Whether the pass cache may skip its tasks; `None` is the convention.
    pub cache: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub targets: HashMap<String, TargetConfig>,
    /// Environment variable names or `*` patterns that are cache inputs.
    pub env: Vec<String>,
    /// File path patterns that are cache inputs of every package task.
    pub inputs: Vec<String>,
}

impl Config {
    pub fn target(&self, name: &str) -> Option<&TargetConfig> {
        self.targets.get(name)
    }

    /// Whether the pass cache may skip tasks of target `name`. By default only
    /// gates: a script such as `build` can write files, and a skipped task
    /// restores none.
    pub fn caches(&self, name: &str) -> bool {
        self.target(name)
            .and_then(|t| t.cache)
            .unwrap_or(name == "check" || name == "check:full")
    }
}

/// Read `fanout.json` from the workspace root. A missing file is not an error —
/// it means "use the conventions". A malformed one is: silently falling back to
/// convention would run a different gate than the repo asked for.
pub fn read(root_dir: &Path) -> Result<Option<Config>, String> {
    let path = root_dir.join(CONFIG_FILE);
    let Ok(content) = fs::read_to_string(&path) else {
        return Ok(None);
    };

    let val =
        json::parse(&content).map_err(|e| format!("failed to parse '{}': {e}", path.display()))?;

    let list = |key: &str, item: &str| match val.get(key) {
        None => Ok(None),
        Some(v) => read_strings(v).map(Some).ok_or_else(|| {
            format!(
                "'{}' has a malformed '{key}'; expected [\"<{item}>\", …]",
                path.display()
            )
        }),
    };
    let env = list("env", "NAME or PATTERN_*")?;
    let inputs = list("inputs", "path or pattern/**")?;

    let empty = HashMap::new();
    let targets = val.get("targets");
    let targets_obj = match targets.and_then(|t| t.as_object()) {
        Some(t) => t,
        None if targets.is_none() && (env.is_some() || inputs.is_some()) => &empty,
        None => {
            return Err(format!(
                "'{}' has no 'targets' object; expected {{ \"targets\": {{ \"check\": {{ … }} }} }}",
                path.display()
            ));
        }
    };

    let mut targets = HashMap::new();
    for (name, spec) in targets_obj {
        let root = spec
            .get("root")
            .and_then(|r| r.as_array())
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(String::from))
                    .collect()
            });

        let package = match spec.get("package") {
            None => PackageScript::Convention,
            Some(json::JsonValue::String(script)) => PackageScript::Script(script.clone()),
            Some(json::JsonValue::Bool(false)) => PackageScript::Off,
            Some(_) => {
                return Err(format!(
                    "'{}': target '{name}' has a malformed 'package'; expected a script name or false",
                    path.display()
                ));
            }
        };

        let depends_on = match spec.get("dependsOn") {
            None => HashMap::new(),
            Some(d) => read_depends_on(d).ok_or_else(|| {
                format!(
                    "'{}': target '{name}' has a malformed 'dependsOn'; expected {{ \"<task>\": [\"<task>\", …] }}",
                    path.display()
                )
            })?,
        };

        let cost = match spec.get("cost") {
            None => HashMap::new(),
            Some(c) => read_cost(c).ok_or_else(|| {
                format!(
                    "'{}': target '{name}' has a malformed 'cost'; expected {{ \"<task>\": <non-negative integer> }}",
                    path.display()
                )
            })?,
        };

        let cache = match spec.get("cache") {
            None => None,
            Some(json::JsonValue::Bool(b)) => Some(*b),
            Some(_) => {
                return Err(format!(
                    "'{}': target '{name}' has a malformed 'cache'; expected true or false",
                    path.display()
                ));
            }
        };

        targets.insert(
            name.clone(),
            TargetConfig {
                root,
                package,
                cost,
                depends_on,
                cache,
            },
        );
    }

    Ok(Some(Config {
        targets,
        env: env.unwrap_or_default(),
        inputs: inputs.unwrap_or_default(),
    }))
}

/// `{ "<task>": <integer> }`, or `None` if any value is not a non-negative
/// integer — a typo'd cost should not quietly schedule as zero.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "guarded to a non-negative integer; `as` saturates a huge cost"
)]
fn read_cost(val: &json::JsonValue) -> Option<HashMap<String, usize>> {
    val.as_object()?
        .iter()
        .map(|(task, v)| match v {
            json::JsonValue::Number(n) if *n >= 0.0 && n.fract() == 0.0 => {
                Some((task.clone(), *n as usize))
            }
            _ => None,
        })
        .collect()
}

/// `["<string>", …]`, or `None` on any other shape.
fn read_strings(val: &json::JsonValue) -> Option<Vec<String>> {
    val.as_array()?
        .iter()
        .map(|v| v.as_str().map(String::from))
        .collect()
}

/// `{ "<task>": ["<task>", …] }`, or `None` on any other shape: a dropped edge
/// would let two tasks race that the repo said must not.
fn read_depends_on(val: &json::JsonValue) -> Option<HashMap<String, Vec<String>>> {
    val.as_object()?
        .iter()
        .map(|(task, deps)| {
            let deps = deps
                .as_array()?
                .iter()
                .map(|d| d.as_str().map(String::from))
                .collect::<Option<Vec<_>>>()?;
            Some((task.clone(), deps))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_config_is_not_an_error() {
        let dir = tmp_dir("fanout-test-config-missing");
        assert_eq!(read(&dir).unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_root_gates_and_package_script() {
        let dir = tmp_dir("fanout-test-config-read");
        fs::write(
            dir.join(CONFIG_FILE),
            r#"{
                "targets": {
                    "check": { "root": ["lint", "typecheck", "test"], "package": "check" },
                    "check:full": { "root": ["lint", "test:full", "seed:check"] }
                }
            }"#,
        )
        .unwrap();

        let cfg = read(&dir).unwrap().expect("config should parse");
        let check = cfg.target("check").unwrap();
        assert_eq!(check.root, vec!["lint", "typecheck", "test"]);
        assert_eq!(check.package, PackageScript::Script("check".into()));

        // `package` is optional — the convention default applies.
        let full = cfg.target("check:full").unwrap();
        assert_eq!(full.root, vec!["lint", "test:full", "seed:check"]);
        assert_eq!(full.package, PackageScript::Convention);

        assert!(cfg.target("lint").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_task_costs() {
        let dir = tmp_dir("fanout-test-config-cost");
        fs::write(
            dir.join(CONFIG_FILE),
            r#"{ "targets": { "check": { "root": ["seed:check"], "cost": { "seed:check": 5 } } } }"#,
        )
        .unwrap();

        let cfg = read(&dir).unwrap().expect("config should parse");
        assert_eq!(
            cfg.target("check").unwrap().cost.get("seed:check"),
            Some(&5)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn env_alone_is_a_valid_config_and_a_bad_env_is_an_error() {
        let dir = tmp_dir("fanout-test-config-env");
        fs::write(
            dir.join(CONFIG_FILE),
            r#"{ "env": ["NODE_ENV", "VITE_*"] }"#,
        )
        .unwrap();
        let cfg = read(&dir).unwrap().unwrap();
        assert_eq!(cfg.env, ["NODE_ENV", "VITE_*"]);
        assert!(cfg.targets.is_empty());
        for env in [r#""NODE_ENV""#, r#"["NODE_ENV", 1]"#] {
            fs::write(dir.join(CONFIG_FILE), format!(r#"{{ "env": {env} }}"#)).unwrap();
            assert!(read(&dir).is_err(), "env {env} should be rejected");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_is_opt_in_except_for_the_check_targets() {
        let dir = tmp_dir("fanout-test-config-cache");
        fs::write(
            dir.join(CONFIG_FILE),
            r#"{ "targets": { "qa": { "cache": true }, "e2e": {}, "check:full": { "cache": false } } }"#,
        )
        .unwrap();
        let cfg = read(&dir).unwrap().unwrap();
        assert!(cfg.caches("qa"));
        assert!(cfg.caches("check"));
        assert!(!cfg.caches("e2e"));
        assert!(!cfg.caches("check:full"));

        fs::write(
            dir.join(CONFIG_FILE),
            r#"{ "targets": { "qa": { "cache": "yes" } } }"#,
        )
        .unwrap();
        assert!(read(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inputs_alone_is_a_valid_config_and_a_bad_one_is_an_error() {
        let dir = tmp_dir("fanout-test-config-inputs");
        fs::write(dir.join(CONFIG_FILE), r#"{ "inputs": ["scripts/**"] }"#).unwrap();
        assert_eq!(read(&dir).unwrap().unwrap().inputs, ["scripts/**"]);
        for bad in [
            r#"{ "inputs": "scripts/**" }"#,
            r#"{ "inputs": [], "targets": [] }"#,
        ] {
            fs::write(dir.join(CONFIG_FILE), bad).unwrap();
            assert!(read(&dir).is_err(), "{bad} should be rejected");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_cost_is_an_error() {
        let dir = tmp_dir("fanout-test-config-bad-cost");
        for cost in [
            r#""high""#,
            r#"{ "seed:check": "high" }"#,
            r#"{ "seed:check": -1 }"#,
        ] {
            fs::write(
                dir.join(CONFIG_FILE),
                format!(r#"{{ "targets": {{ "check": {{ "cost": {cost} }} }} }}"#),
            )
            .unwrap();
            assert!(read(&dir).is_err(), "cost {cost} should be rejected");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_root_only_target_and_depends_on() {
        let dir = tmp_dir("fanout-test-config-graph");
        fs::write(
            dir.join(CONFIG_FILE),
            r#"{ "targets": { "check": {
                "root": ["typecheck", "check:lib"],
                "package": false,
                "dependsOn": { "check:lib": ["typecheck"] }
            } } }"#,
        )
        .unwrap();

        let cfg = read(&dir).unwrap().expect("config should parse");
        let check = cfg.target("check").unwrap();
        assert_eq!(check.package, PackageScript::Off);
        assert_eq!(
            check.depends_on.get("check:lib"),
            Some(&vec!["typecheck".to_string()])
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_package_or_depends_on_is_an_error() {
        let dir = tmp_dir("fanout-test-config-bad-graph");
        for field in [
            r#""package": true"#,
            r#""package": 1"#,
            r#""dependsOn": ["typecheck"]"#,
            r#""dependsOn": { "check:lib": "typecheck" }"#,
            r#""dependsOn": { "check:lib": [1] }"#,
        ] {
            fs::write(
                dir.join(CONFIG_FILE),
                format!(r#"{{ "targets": {{ "check": {{ {field} }} }} }}"#),
            )
            .unwrap();
            assert!(read(&dir).is_err(), "{field} should be rejected");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_config_is_an_error() {
        let dir = tmp_dir("fanout-test-config-bad");
        fs::write(dir.join(CONFIG_FILE), "{ not json").unwrap();
        assert!(read(&dir).is_err());

        fs::write(dir.join(CONFIG_FILE), r#"{ "tasks": {} }"#).unwrap();
        assert!(read(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
