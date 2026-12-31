//! The `ringframe` binary: what Eval's judges call, and the commands that
//! inspect the record.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::too_many_lines))]

use std::io::Write;

fn main() -> std::process::ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let run = ringframe::cli::run(&argv);
    let _ = std::io::stdout().write_all(run.out.as_bytes());
    let _ = std::io::stderr().write_all(run.err.as_bytes());
    std::process::ExitCode::from(run.code as u8)
}
