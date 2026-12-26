use std::process::ExitCode;

use crate::{handoff, ui};

pub fn main() -> ExitCode {
    let result = if let Some(file) = handoff::file_from_env() {
        ui::run(Some(file)).map(|()| ExitCode::SUCCESS)
    } else if needs_handoff() {
        handoff::supervise()
    } else {
        ui::run(None).map(|()| ExitCode::SUCCESS)
    };
    result.unwrap_or_else(|error| {
        eprintln!("telka: {error}");
        ExitCode::FAILURE
    })
}

/// True when the UI will hold the display through KMS. `TELKA_HANDOFF=1` forces it for testing.
fn needs_handoff() -> bool {
    ui::uses_kms() || std::env::var_os("TELKA_HANDOFF").is_some_and(|value| value == "1")
}
