//! Turning the TV on and off. With "Fast Boot" or a similar setting, a TV that is off only sleeps,
//! and telka still answers.
//!
//! Off is the power key of the TV's remote service, since no app may do it by itself. That key
//! toggles, so this must never press it twice for one wish. On has two more ways, which need no
//! remote service.

use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::system::PATIENCE;
use super::{Server, lock};

/// Just after a change, a wish for the opposite is a double tap or comes from a page that has not
/// heard of it yet. The page waits a little longer than this.
const PAUSE: Duration = Duration::from_secs(2);
/// How long to wait for the remote service. It may have dropped the connection when the TV fell
/// asleep, and someone who wants to watch TV is waiting.
const RECONNECT: Duration = Duration::from_secs(2);
const FALL_ASLEEP: Duration = Duration::from_secs(3);

/// How telka itself can turn the screen on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// A wake lock, as alarm clocks use. Immediate, and depends on nothing that is on screen.
    Lock,
    /// A window that turns the screen on. For Android 14 and later, where the lock may do nothing.
    Activity,
}

impl Wake {
    /// How long to wait for it to work.
    fn patience(self) -> Duration {
        Duration::from_millis(match self {
            Self::Lock => 1500,
            Self::Activity => 2500,
        })
    }
}

impl Server {
    /// "on" or "asleep".
    pub(super) fn power(&self) -> &'static str {
        if self.host.awake() { "on" } else { "asleep" }
    }

    /// Answers with the state that this led to, and what did it: "system", "lock" or "activity".
    pub(super) fn switch(&self, on: bool) -> Result<Value, String> {
        // Whoever comes second waits here, and then finds the work done.
        let mut switched = lock(&self.switched);
        let mut via = None;
        let mut ignored = false;
        if self.host.awake() != on {
            ignored = switched.is_some_and(|at| at.elapsed() < PAUSE);
            if !ignored {
                via = if on {
                    self.host.stay_running(true);
                    let result = self.turn_on();
                    self.host.stay_running(false);
                    Some(result?)
                } else {
                    self.turn_off()?
                };
                *switched = Some(Instant::now());
                // Not every Android tells right away.
                self.changed();
            }
        }
        Ok(json!({ "state": self.power(), "via": via, "ignored": ignored }))
    }

    fn turn_off(&self) -> Result<Option<&'static str>, String> {
        let pressed = self.system.press_power(false, PATIENCE)?;
        self.becomes(false, FALL_ASLEEP);
        Ok(pressed.then_some("system"))
    }

    fn turn_on(&self) -> Result<&'static str, String> {
        match self.system.press_power(true, RECONNECT) {
            Ok(true) if self.becomes(true, Duration::from_millis(2500)) => return Ok("system"),
            Ok(_) => eprintln!("telka: the remote service did not wake the TV"),
            Err(error) => eprintln!("telka: cannot wake the TV by the remote service: {error}"),
        }
        for (how, name) in [(Wake::Lock, "lock"), (Wake::Activity, "activity")] {
            match self.host.wake(how) {
                Ok(()) if self.becomes(true, how.patience()) => {
                    println!("telka: woke the TV by the {name}");
                    return Ok(name);
                }
                Ok(()) => eprintln!("telka: the {name} did not wake the TV"),
                Err(error) => eprintln!("telka: cannot wake the TV by the {name}: {error}"),
            }
        }
        Err("The TV did not wake up. Turn it on with its own remote.".into())
    }

    /// Waits for the TV to be on or asleep.
    fn becomes(&self, on: bool, patience: Duration) -> bool {
        let end = Instant::now() + patience;
        while self.host.awake() != on {
            if Instant::now() >= end {
                return false;
            }
            thread::sleep(Duration::from_millis(50));
        }
        true
    }
}
