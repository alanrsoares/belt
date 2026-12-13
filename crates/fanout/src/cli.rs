//! CLI argument parsing for `fanout`.

use std::thread;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const HELP: &str = r"belt-fanout — concurrent quality gate & task matrix runner (inspired by Turborepo)

Also available via `belt fanout`.

USAGE:
    belt-fanout [TARGETS...] [FLAGS] [OPTIONS] [-- <ARGS>...]
    belt-fanout affected (--since <ref> | --filter <filter>) [--json]

TARGETS:
    check              Run workspace quality gates (default)
    check:full         Run the full workspace quality gate set
    <script>...        Run one or more scripts across workspace (e.g. lint typecheck test)
    affected           Print the selected packages (name<TAB>dir) and exit;
                       needs --since or --filter. Shadows a script named `affected`.
                       JavaScript workspaces only.

FLAGS:
    --bail             Abort remaining tasks on first failure
    --compact          CI report, but silent until a task fails
                       (the report is the default off a TTY or with CI=true)
    --force            Run every task, even ones the pass cache would skip
    --dry-run, --list  Print the resolved task list and exit without running it
    --topological      Enforce topological package dependency order (^build)
                       (alias: --deps)
    --json             With `affected`: print a JSON array of {name, dir}
    --color            Force ANSI color output
    --no-color         Disable ANSI color output
    -h, --help         Print this help message
    -V, --version      Print version information

OPTIONS:
    -s, --since <ref>  Run tasks only for packages changed since <ref> (e.g. main, HEAD~1),
                       plus their dependents (same as --filter '...[<ref>]')
    --filter <filter>  Scope to packages matching a Turborepo-style filter:
                         name | glob   packages whose name matches (`*` wildcards)
                         [ref]         packages with files changed since <ref>
                         ...X          X plus its dependents
                         X...          X plus its dependencies
    --timeout <ms>     Timeout per task in milliseconds (default: 900000 = 15m)
    --tail <n>         Lines of output to retain on failure (default: 40, 0 = unlimited)
    -j, --jobs <n>     Concurrency ceiling (default: hardware threads, min 2)
    -- <args>...       Forward trailing arguments directly to each task command
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Help,
    Version,
    Run,
    /// Print the selected package set instead of running tasks.
    Affected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub action: Action,
    pub targets: Vec<String>,
    pub filter: Option<Filter>,
    pub since: Option<String>,
    pub topological: bool,
    pub passthrough_args: Vec<String>,
    pub bail: bool,
    pub timeout_ms: u64,
    pub compact: bool,
    pub dry_run: bool,
    pub force: bool,
    pub json: bool,
    pub tail_lines: usize,
    pub jobs: usize,
    pub color: bool,
    pub no_color: bool,
}

impl Default for Options {
    fn default() -> Self {
        let default_jobs = thread::available_parallelism()
            .map_or(4, std::num::NonZero::get)
            .max(2);

        Self {
            action: Action::Run,
            targets: vec!["check".to_string()],
            filter: None,
            since: None,
            topological: false,
            passthrough_args: Vec::new(),
            bail: false,
            timeout_ms: 15 * 60 * 1000,
            compact: false,
            dry_run: false,
            force: false,
            json: false,
            tail_lines: 40,
            jobs: default_jobs,
            color: false,
            no_color: false,
        }
    }
}

use local_common::{split_flag, suggest, ArgCursor};

use crate::filter::{self, Filter};

/// Every long flag `parse` accepts, for "did you mean" hints.
const LONG_FLAGS: &[&str] = &[
    "--help",
    "--version",
    "--bail",
    "--compact",
    "--dry-run",
    "--force",
    "--list",
    "--json",
    "--topological",
    "--deps",
    "--color",
    "--no-color",
    "--since",
    "--filter",
    "--timeout",
    "--tail",
    "--jobs",
];

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut cursor = ArgCursor::new(args.into_iter());
    let mut positional_set = false;

    while let Some(arg) = cursor.next() {
        if arg == "--" {
            // Trailing passthrough args: collect all remaining tokens
            opts.passthrough_args.extend(cursor);
            break;
        }

        let (flag, inline) = split_flag(&arg);

        match flag {
            "-h" | "--help" => {
                opts.action = Action::Help;
                return Ok(opts);
            }
            "-V" | "--version" => {
                opts.action = Action::Version;
                return Ok(opts);
            }
            "--bail" => opts.bail = true,
            "--compact" => opts.compact = true,
            "--force" => opts.force = true,
            "--dry-run" | "--list" => opts.dry_run = true,
            "--json" => opts.json = true,
            "--topological" | "--deps" => opts.topological = true,
            "--color" => opts.color = true,
            "--no-color" => opts.no_color = true,
            "-s" | "--since" => {
                let val = cursor.require_value("--since", inline)?;
                opts.since = Some(val);
            }
            "--filter" => {
                let val = cursor.require_value("--filter", inline)?;
                opts.filter = Some(filter::parse(&val)?);
            }
            "--timeout" => {
                let val = cursor.require_value("--timeout", inline)?;
                let ms: u64 = val.parse().map_err(|_| {
                    format!("invalid --timeout value '{val}', expected integer milliseconds")
                })?;
                if ms > 0 {
                    opts.timeout_ms = ms;
                }
            }
            "--tail" => {
                let val = cursor.require_value("--tail", inline)?;
                let lines: usize = val
                    .parse()
                    .map_err(|_| format!("invalid --tail value '{val}', expected integer"))?;
                opts.tail_lines = lines;
            }
            "-j" | "--jobs" => {
                let val = cursor.require_value("--jobs", inline)?;
                let jobs: usize = val
                    .parse()
                    .map_err(|_| format!("invalid --jobs value '{val}', expected integer >= 1"))?;
                if jobs >= 1 {
                    opts.jobs = jobs;
                }
            }
            other if other.starts_with('-') => {
                return Err(match suggest(other, LONG_FLAGS.iter().copied()) {
                    Some(hint) => format!("unknown option '{other}' (did you mean '{hint}'?)"),
                    None => format!("unknown option '{other}'"),
                });
            }
            pos => {
                if !positional_set {
                    opts.targets.clear();
                    positional_set = true;
                }
                opts.targets.push(pos.to_string());
            }
        }
    }

    if opts.targets == ["affected"] {
        if opts.since.is_none() && opts.filter.is_none() {
            return Err("`affected` needs --since <ref> or --filter <filter>".to_string());
        }
        opts.action = Action::Affected;
    }

    Ok(opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults() {
        let opts = parse(vec![]).unwrap();
        assert_eq!(opts.targets, vec!["check"]);
        assert!(!opts.bail);
        assert!(!opts.compact);
        assert_eq!(opts.tail_lines, 40);
        assert_eq!(opts.timeout_ms, 900_000);
        assert!(opts.jobs >= 2);
    }

    #[test]
    fn parses_custom_targets_and_flags() {
        let args = vec![
            "lint".into(),
            "typecheck".into(),
            "test".into(),
            "--bail".into(),
            "--compact".into(),
            "--topological".into(),
            "--tail".into(),
            "100".into(),
            "--jobs".into(),
            "8".into(),
            "--filter".into(),
            "@acme/*".into(),
            "-s".into(),
            "main".into(),
            "--timeout".into(),
            "60000".into(),
            "--".into(),
            "--coverage".into(),
            "-u".into(),
        ];
        let opts = parse(args).unwrap();
        assert_eq!(opts.targets, vec!["lint", "typecheck", "test"]);
        assert!(opts.bail);
        assert!(opts.compact);
        assert!(opts.topological);
        assert_eq!(opts.tail_lines, 100);
        assert_eq!(opts.jobs, 8);
        assert_eq!(opts.filter, Some(filter::parse("@acme/*").unwrap()));
        assert_eq!(opts.since.as_deref(), Some("main"));
        assert_eq!(opts.timeout_ms, 60_000);
        assert_eq!(opts.passthrough_args, vec!["--coverage", "-u"]);
    }

    #[test]
    fn parses_dry_run() {
        assert!(parse(vec!["--dry-run".to_string()]).unwrap().dry_run);
        assert!(parse(vec!["--list".to_string()]).unwrap().dry_run);
        assert!(!parse(vec![]).unwrap().dry_run);
    }

    #[test]
    fn unknown_flag_suggests_the_closest() {
        let err = parse(vec!["--jbos".to_string()]).unwrap_err();
        assert_eq!(err, "unknown option '--jbos' (did you mean '--jobs'?)");
        let err = parse(vec!["--wat".to_string()]).unwrap_err();
        assert_eq!(err, "unknown option '--wat'");
    }

    #[test]
    fn parses_turborepo_git_filter() {
        let opts = parse(vec!["--filter=...[HEAD~1]".into()]).unwrap();
        let f = opts.filter.unwrap();
        assert_eq!(f.selector, filter::Selector::Changed("HEAD~1".into()));
        assert!(f.dependents);
        assert!(opts.since.is_none());
    }

    #[test]
    fn affected_requires_a_scope() {
        let err = parse(vec!["affected".into()]).unwrap_err();
        assert!(err.contains("needs --since"));
        let opts = parse(vec![
            "affected".into(),
            "-s".into(),
            "main".into(),
            "--json".into(),
        ])
        .unwrap();
        assert_eq!(opts.action, Action::Affected);
        assert!(opts.json);
        // `affected` alongside other targets stays a script name.
        let opts = parse(vec!["affected".into(), "lint".into()]).unwrap();
        assert_eq!(opts.action, Action::Run);
    }

    #[test]
    fn parses_equals_syntax() {
        let args = vec![
            "--filter=*ui*".into(),
            "--since=origin/main".into(),
            "--jobs=4".into(),
            "--tail=20".into(),
            "--timeout=30000".into(),
        ];
        let opts = parse(args).unwrap();
        assert_eq!(opts.filter, Some(filter::parse("*ui*").unwrap()));
        assert_eq!(opts.since.as_deref(), Some("origin/main"));
        assert_eq!(opts.jobs, 4);
        assert_eq!(opts.tail_lines, 20);
        assert_eq!(opts.timeout_ms, 30_000);
    }
}
