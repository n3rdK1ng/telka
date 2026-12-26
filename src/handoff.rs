//! Giving the whole screen to another program under DRM/KMS.
//!
//! Only one process can drive the display, and Slint's linuxkms backend keeps it until the
//! process ends. So there the UI runs as a child process: to launch something it writes a
//! [`Handoff`] file and exits, the supervisor runs the program, then starts the UI again,
//! which restores the screen and focus from the same file.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::launch::Launcher;
use crate::nav::{Job, Snapshot};

/// Set for the UI process to the path of the handoff file.
const FILE_ENV: &str = "HEARTH_HANDOFF_FILE";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Handoff {
    /// What to run. `None` once it has run.
    pub job: Option<Job>,
    pub notice: Option<String>,
    pub snapshot: Snapshot,
}

impl Handoff {
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    }

    /// Reads and removes the file, so that it is acted on once.
    pub fn take(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        std::fs::remove_file(path).ok()?;
        toml::from_str(&text)
            .inspect_err(|e| eprintln!("hearth: bad handoff file: {e}"))
            .ok()
    }
}

/// The handoff file, if this process is a supervised UI.
pub fn file_from_env() -> Option<PathBuf> {
    std::env::var_os(FILE_ENV).map(PathBuf::from)
}

/// Runs the UI process and, whenever it asks for one, a job in between.
pub fn supervise() -> Result<ExitCode, String> {
    let dir = tempfile::Builder::new()
        .prefix("hearth-ui-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let file = dir.path().join("handoff.toml");
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    loop {
        let status = Command::new(&program)
            .env(FILE_ENV, &file)
            .status()
            .map_err(|e| format!("cannot start the UI: {e}"))?;
        let Some(Handoff {
            job: Some(job),
            snapshot,
            ..
        }) = Handoff::take(&file)
        else {
            let code = status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(1);
            return Ok(ExitCode::from(code));
        };
        // Loaded each time, so the UI and the launcher always agree on the config.
        let notice = Launcher::new(Config::load().0.player)
            .map_err(|e| format!("Cannot create a runtime directory: {e}"))
            .and_then(|launcher| launcher.run(&job))
            .err();
        Handoff {
            job: None,
            notice,
            snapshot,
        }
        .write(&file)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.toml");
        for job in [
            Job::Play {
                title: "A \"b\"".into(),
                path: "/films/a b.mkv".into(),
            },
            Job::Command {
                title: "Web".into(),
                command: "cage".into(),
                args: vec!["--".into()],
            },
        ] {
            let handoff = Handoff {
                job: Some(job),
                notice: Some("Line 1\nLine 2".into()),
                snapshot: crate::nav::tests::nested_snapshot(),
            };
            assert_ne!(handoff.snapshot, Snapshot::default());
            handoff.write(&path).unwrap();
            assert_eq!(Handoff::take(&path), Some(handoff));
            assert_eq!(Handoff::take(&path), None);
        }
    }
}
