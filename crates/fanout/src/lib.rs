//! `fanout` — concurrent quality gate & task matrix runner (inspired by Turborepo).

pub mod cache;
pub mod cli;
pub mod config;
pub mod dag;
pub mod filter;
pub mod history;
pub mod report;
pub mod runner;
pub mod scm;
pub mod ui;
pub mod workspace;

use std::collections::HashSet;
use std::env;
use std::path::Path;

use local_common::json::escape_str;

use cli::Action;

/// Main entrypoint called from `main.rs`.
pub fn run<I: IntoIterator<Item = String>>(args: I) -> i32 {
    let opts = match cli::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("fanout: {e}");
            eprintln!("run `fanout --help` for usage.");
            return 2;
        }
    };

    match opts.action {
        Action::Help => {
            print!("{}", cli::HELP);
            0
        }
        Action::Version => {
            println!("belt-fanout {}", cli::VERSION);
            0
        }
        Action::Affected => match env::current_dir()
            .map_err(|e| format!("failed to get current working directory: {e}"))
            .and_then(|cwd| workspace::find_workspace_root(&cwd))
            .and_then(|root| print_affected(&opts, &root))
        {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("fanout: {e}");
                1
            }
        },
        Action::Run => {
            let cwd = match env::current_dir() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("fanout: failed to get current working directory: {e}");
                    return 1;
                }
            };

            let root_dir = match workspace::find_workspace_root(&cwd) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("fanout: {e}");
                    return 1;
                }
            };

            let (tasks, pkgs) = match workspace::build_tasks(&opts, &root_dir) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("fanout: {e}");
                    return 1;
                }
            };

            if opts.dry_run {
                for task in &tasks {
                    let where_ = task.cwd.strip_prefix(&root_dir).unwrap_or(&task.cwd);
                    let cwd = where_.to_string_lossy();
                    let cwd = if cwd.is_empty() { "." } else { &cwd };
                    println!(
                        "{}\t{} {}\t({cwd})",
                        task.name,
                        task.runner_bin,
                        task.args.join(" ")
                    );
                }
                return 0;
            }

            let pipeline = workspace::read_turbo_pipeline(&root_dir);
            // Only gates are cached: a script such as `build` can write files,
            // and a skipped task restores none.
            let gates_only = opts
                .targets
                .iter()
                .all(|t| t == "check" || t == "check:full");
            let keys = if gates_only {
                // A Cargo workspace reads fanout.json only here, so its errors
                // surface here: a dropped `env` would let the cache skip wrongly.
                let env = match config::read(&root_dir) {
                    Ok(cfg) => cfg.map_or_default(|c| c.env),
                    Err(e) => {
                        eprintln!("fanout: {e}");
                        return 1;
                    }
                };
                cache::keys(&root_dir, &tasks, &pkgs, &env)
            } else {
                cache::Keys::new()
            };
            let hits = if opts.force {
                HashSet::new()
            } else {
                cache::hits(
                    &tasks,
                    &pkgs,
                    pipeline.as_ref(),
                    opts.topological,
                    &keys,
                    &history::load(&root_dir),
                )
            };
            let (cached, tasks): (Vec<_>, Vec<_>) = tasks
                .into_iter()
                .enumerate()
                .partition(|(i, _)| hits.contains(i));
            let tasks: Vec<_> = tasks.into_iter().map(|(_, t)| t).collect();
            if !opts.compact {
                for (_, task) in &cached {
                    println!("cached {}", task.name);
                }
            }
            if tasks.is_empty() && !cached.is_empty() {
                if !opts.compact {
                    let n = cached.len();
                    let s = if n == 1 { "" } else { "s" };
                    println!("{n} task{s} cached, nothing to run");
                }
                return 0;
            }
            runner::execute_tasks(&root_dir, &tasks, &pkgs, pipeline.as_ref(), &opts, &keys)
        }
    }
}

/// `affected`: the selected workspace packages, as `name<TAB>dir` lines or a
/// JSON array of `{name, dir}` (dirs relative to the workspace root).
fn print_affected(opts: &cli::Options, root_dir: &Path) -> Result<(), String> {
    if workspace::is_pure_cargo(root_dir) {
        return Err(
            "`affected` is not supported for pure Cargo workspaces; it lists JavaScript workspace packages"
                .to_string(),
        );
    }
    let pkgs = workspace::discover_workspace_packages(root_dir)?;
    let selected = workspace::select_packages(opts, &pkgs, root_dir)?;
    let rows: Vec<(&str, String)> = pkgs
        .iter()
        .filter(|p| selected.as_ref().is_none_or(|set| set.contains(&p.name)))
        .map(|p| {
            let dir = p.dir.strip_prefix(root_dir).unwrap_or(&p.dir);
            (p.name.as_str(), dir.to_string_lossy().into_owned())
        })
        .collect();

    if opts.json {
        let items: Vec<String> = rows
            .iter()
            .map(|(name, dir)| {
                format!(
                    "{{\"name\":\"{}\",\"dir\":\"{}\"}}",
                    escape_str(name),
                    escape_str(dir)
                )
            })
            .collect();
        println!("[{}]", items.join(","));
    } else {
        for (name, dir) in rows {
            println!("{name}\t{dir}");
        }
    }
    Ok(())
}
