mod config;
mod handoff;
mod input;
mod launch;
mod library;
mod nav;
mod ui;

use std::process::ExitCode;

fn main() -> ExitCode {
    let result = if let Some(file) = handoff::file_from_env() {
        ui::run(Some(file)).map(|()| ExitCode::SUCCESS)
    } else if needs_handoff() {
        handoff::supervise()
    } else {
        ui::run(None).map(|()| ExitCode::SUCCESS)
    };
    result.unwrap_or_else(|error| {
        eprintln!("hearth: {error}");
        ExitCode::FAILURE
    })
}

/// True when the UI will hold the display through KMS. `HEARTH_HANDOFF=1` forces it for testing.
fn needs_handoff() -> bool {
    ui::uses_kms() || std::env::var_os("HEARTH_HANDOFF").is_some_and(|value| value == "1")
}
