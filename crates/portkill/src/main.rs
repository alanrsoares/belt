//! `portkill` binary entrypoint.

use std::process::ExitCode;

fn main() -> ExitCode {
    let code = portkill::run(std::env::args().skip(1));
    // An out-of-range code must not wrap to 0 (success).
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
