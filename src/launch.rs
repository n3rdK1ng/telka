//! Running the player and other programs, and waiting for them to exit.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use crate::config::Player;
use crate::nav::Job;

const MPV_KEYS: &str = include_str!("../deploy/mpv-input.conf");

/// Runs programs one at a time. Owns a private directory for the mpv socket and key bindings.
pub struct Launcher {
    player: Player,
    runtime_dir: tempfile::TempDir,
}

impl Launcher {
    pub fn new(player: Player) -> std::io::Result<Self> {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
        let runtime_dir = tempfile::Builder::new()
            .prefix("hearth-")
            .tempdir_in(base)?;
        std::fs::write(runtime_dir.path().join("input.conf"), MPV_KEYS)?;
        Ok(Self {
            player,
            runtime_dir,
        })
    }

    /// Blocks until the program exits. Returns a message for the user if something went wrong.
    pub fn run(&self, job: &Job) -> Result<(), String> {
        let Some((program, args)) = command_line(job, &self.player, self.runtime_dir.path()) else {
            return Err(format!("{} only opens on Android TV.", job.title()));
        };
        let status = Command::new(program)
            .args(args)
            .status()
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => format!("{program} is not installed, or not in PATH."),
                _ => format!("Cannot start {program}: {e}"),
            })?;
        match status.code() {
            Some(code) if code != 0 => Err(format!("{program} failed with exit code {code}.")),
            // No code means a signal, so somebody stopped it on purpose.
            _ => Ok(()),
        }
    }
}

/// `None` for a job that is not a program.
fn command_line<'a>(
    job: &'a Job,
    player: &'a Player,
    dir: &Path,
) -> Option<(&'a str, Vec<OsString>)> {
    match job {
        Job::App { .. } | Job::Input { .. } | Job::Settings { .. } => None,
        Job::Command { command, args, .. } => {
            Some((command, args.iter().map(Into::into).collect()))
        }
        Job::Play { path, .. } => {
            let option = |name: &str, file: &str| {
                let mut arg = OsString::from(name);
                arg.push(dir.join(file));
                arg
            };
            let mut args = vec![
                "--fullscreen".into(),
                option("--input-ipc-server=", "mpv.sock"),
                option("--input-conf=", "input.conf"),
            ];
            args.extend(player.args.iter().map(OsString::from));
            // A file name may start with a dash.
            args.extend(["--".into(), path.into()]);
            Some((&player.command, args))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Job {
        Job::Command {
            title: "Test".into(),
            command: "sh".into(),
            args: vec!["-c".into(), script.into()],
        }
    }

    #[test]
    fn builds_the_mpv_command_line() {
        let player = Player {
            command: "mpv".into(),
            args: vec!["--hwdec=auto".into()],
            ..Player::default()
        };
        let job = Job::Play {
            title: "x".into(),
            path: "/films/-x.mkv".into(),
        };
        let (program, args) = command_line(&job, &player, Path::new("/run/hearth")).unwrap();
        assert_eq!(program, "mpv");
        assert_eq!(
            args,
            [
                "--fullscreen",
                "--input-ipc-server=/run/hearth/mpv.sock",
                "--input-conf=/run/hearth/input.conf",
                "--hwdec=auto",
                "--",
                "/films/-x.mkv",
            ]
        );
    }

    #[test]
    fn reports_failures_but_not_signals() {
        let launcher = Launcher::new(Player::default()).unwrap();
        assert_eq!(launcher.run(&shell("exit 0")), Ok(()));
        assert_eq!(
            launcher.run(&shell("exit 3")),
            Err("sh failed with exit code 3.".into())
        );
        assert_eq!(launcher.run(&shell("kill -TERM $$")), Ok(()));
    }

    #[test]
    fn a_missing_player_is_an_error_message() {
        let player = Player {
            command: "hearth-no-such-player".into(),
            ..Player::default()
        };
        let launcher = Launcher::new(player).unwrap();
        let job = Job::Play {
            title: "x".into(),
            path: "/x.mkv".into(),
        };
        assert!(launcher.run(&job).unwrap_err().contains("not installed"));
    }
}
