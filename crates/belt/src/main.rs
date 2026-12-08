use std::io::{self, BufRead, Write};
use std::process::{Command, ExitCode};

use belt::{find_tool, handle, resolve_bin, usage};

fn serve() -> ExitCode {
    let stdout = io::stdout();
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else {
            return ExitCode::FAILURE;
        };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle(&line, &resolve_bin) {
            let mut out = stdout.lock();
            if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("mcp") => serve(),
        None | Some("-h" | "--help") => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        Some("-V" | "--version") => {
            println!("belt {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("update") => belt::update::run(&args.collect::<Vec<_>>()),
        Some(name) => {
            let Some(tool) = find_tool(name) else {
                eprintln!("belt: unknown tool '{name}'\n\n{}", usage());
                return ExitCode::from(2);
            };
            let bin = resolve_bin(tool.name);
            match Command::new(&bin).args(args).status() {
                Ok(status) => ExitCode::from(
                    u8::try_from(status.code().unwrap_or(1).clamp(0, 255)).unwrap_or(u8::MAX),
                ),
                Err(err) => {
                    eprintln!("belt: failed to run {}: {err}", bin.display());
                    ExitCode::FAILURE
                }
            }
        }
    }
}
