//! `fanout` — concurrent quality gate & task matrix runner (inspired by Turborepo).

pub mod cli;
pub mod config;
pub mod dag;
pub mod filter;
pub mod report;
pub mod runner;
pub mod scm;
pub mod ui;
pub mod workspace;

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

            let pipeline = match workspace::read_pipeline(&root_dir, &opts.targets) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("fanout: {e}");
                    return 1;
                }
            };

            runner::execute_tasks(&tasks, &pkgs, pipeline.as_ref(), &opts)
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
