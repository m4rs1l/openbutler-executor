//! `openbutler-executor` — the standalone origin executor binary:
//! a thin entrypoint over the shared lifecycle library.

use std::process::ExitCode;

fn main() -> ExitCode {
    match openbutler_executor::entry::entry_main(std::env::args().skip(1).collect()) {
        0 => ExitCode::SUCCESS,
        2 => ExitCode::from(2),
        _ => ExitCode::FAILURE,
    }
}
