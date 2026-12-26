//! The seam between the phone remote and hearth's own video player.
//!
//! The player lives on the UI thread. [`Shared`] holds a copy of its state for the server's threads,
//! and passes their commands on.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::lock;
use crate::player::{self, Command, State};

/// Methods are called from the server's threads and must not block for long.
pub trait PlayerControl: Send + Sync {
    /// `None` when nothing is open in the player.
    fn state(&self) -> Option<PlayerState>;
    /// An error is shown to the user.
    fn command(&self, command: PlayerCommand) -> Result<(), String>;
}

/// Times are in milliseconds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerState {
    pub title: String,
    pub playing: bool,
    /// Waiting for data. The position stands still although `playing` is true.
    pub loading: bool,
    pub position: u64,
    pub duration: u64,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Track {
    /// Unique among all tracks of the video.
    pub id: String,
    pub kind: TrackKind,
    pub name: String,
    pub selected: bool,
    /// Whether the TV can decode it. If not, it cannot be selected.
    pub supported: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    Audio,
    Subtitle,
}

/// As JSON: `{"action": "seek", "position": 90000}` or `{"action": "track", "id": "a1"}`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum PlayerCommand {
    Play,
    Pause,
    Toggle,
    Stop,
    Seek {
        position: u64,
    },
    /// Selects a track. Selecting the current subtitle again turns subtitles off.
    Track {
        id: String,
    },
}

/// Reported positions may be this far from the expected one before phones are told. They work out
/// the position by themselves in between.
const TOLERANCE_MS: u64 = 1000;

/// Connects the player on the UI thread with the server's threads.
pub struct Shared {
    /// What the player did, and when. `None` while no video is on screen.
    state: Mutex<Option<(State, Instant)>>,
    send: fn(Command),
}

impl Shared {
    pub const fn new(send: fn(Command)) -> Self {
        Self {
            state: Mutex::new(None),
            send,
        }
    }

    /// Takes the player's present state. True if more than the time has changed, so that the
    /// phones must be told.
    #[must_use]
    pub fn update(&self, new: Option<&State>) -> bool {
        let mut state = lock(&self.state);
        let same = match (&*state, new) {
            (None, None) => true,
            (Some((old, since)), Some(new)) => {
                position(old, since.elapsed()).abs_diff(new.position_ms) < TOLERANCE_MS
                    && same_but_position(old, new)
            }
            _ => false,
        };
        if !same {
            *state = new.map(|new| (new.clone(), Instant::now()));
        }
        !same
    }
}

fn position(state: &State, elapsed: Duration) -> u64 {
    if state.paused || state.loading {
        return state.position_ms;
    }
    let position = state.position_ms + elapsed.as_millis() as u64;
    match state.duration_ms {
        0 => position,
        duration => position.min(duration),
    }
}

fn same_but_position(a: &State, b: &State) -> bool {
    a.path == b.path
        && a.title == b.title
        && a.duration_ms == b.duration_ms
        && a.paused == b.paused
        && a.loading == b.loading
        && a.audio == b.audio
        && a.subtitles == b.subtitles
}

fn tracks(state: &State) -> Vec<Track> {
    let track = |kind| {
        move |track: &player::Track| Track {
            id: track.id.to_string(),
            kind,
            name: track.label.clone(),
            selected: track.selected,
            supported: track.supported,
        }
    };
    let audio = state.audio.iter().map(track(TrackKind::Audio));
    let subtitles = state.subtitles.iter().map(track(TrackKind::Subtitle));
    audio.chain(subtitles).collect()
}

impl PlayerControl for &'static Shared {
    fn state(&self) -> Option<PlayerState> {
        let state = lock(&self.state);
        let (state, since) = state.as_ref()?;
        Some(PlayerState {
            title: state.title.clone(),
            playing: !state.paused,
            loading: state.loading,
            position: position(state, since.elapsed()),
            duration: state.duration_ms,
            tracks: tracks(state),
        })
    }

    fn command(&self, command: PlayerCommand) -> Result<(), String> {
        let command = {
            let state = lock(&self.state);
            let Some((state, _)) = &*state else {
                return Err("No video is open in hearth.".into());
            };
            match command {
                PlayerCommand::Play => Command::Play,
                PlayerCommand::Pause => Command::Pause,
                PlayerCommand::Toggle => Command::PlayPause,
                PlayerCommand::Stop => Command::Stop,
                PlayerCommand::Seek { position } => Command::SeekTo(position),
                PlayerCommand::Track { id } => select(state, &id)?,
            }
        };
        (self.send)(command);
        Ok(())
    }
}

fn select(state: &State, id: &str) -> Result<Command, String> {
    let find = |tracks: &[player::Track]| {
        let track = tracks.iter().find(|track| track.id.to_string() == id)?;
        Some((track.id, track.selected, track.supported))
    };
    let (audio, subtitle) = (find(&state.audio), find(&state.subtitles));
    match (audio, subtitle) {
        (Some((id, _, true)), _) => Ok(Command::Audio(id)),
        (_, Some((_, true, _))) => Ok(Command::Subtitles(None)),
        (_, Some((id, _, true))) => Ok(Command::Subtitles(Some(id))),
        (None, None) => Err("The video has no such track.".into()),
        _ => Err("The TV cannot decode this track.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static SENT: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    fn track(id: u32, selected: bool, supported: bool) -> player::Track {
        player::Track {
            id,
            label: format!("Track {id}"),
            selected,
            supported,
        }
    }

    fn film() -> State {
        State {
            title: "Film".into(),
            path: "/film.mkv".into(),
            position_ms: 60_000,
            duration_ms: 3_600_000,
            paused: true,
            audio: vec![track(0, true, true), track(1, false, false)],
            subtitles: vec![track(2, false, true), track(3, true, true)],
            ..State::default()
        }
    }

    #[test]
    fn phones_hear_about_everything_but_the_passing_time() {
        static SHARED: Shared = Shared::new(|_| {});
        let mut film = film();
        assert!(!SHARED.update(None));
        assert!(SHARED.update(Some(&film)));
        assert!(!SHARED.update(Some(&film)));
        film.paused = false;
        assert!(SHARED.update(Some(&film)));
        film.position_ms += 500;
        assert!(!SHARED.update(Some(&film)));
        film.position_ms += 600_000;
        assert!(SHARED.update(Some(&film)));
        film.audio[0].selected = false;
        assert!(SHARED.update(Some(&film)));
        assert!(SHARED.update(None));
        assert!((&SHARED).state().is_none());
    }

    #[test]
    fn the_position_moves_only_while_playing() {
        let mut film = film();
        let second = Duration::from_secs(1);
        assert_eq!(position(&film, second), 60_000);
        film.paused = false;
        assert_eq!(position(&film, second), 61_000);
        assert_eq!(position(&film, second * 7200), film.duration_ms);
        film.loading = true;
        assert_eq!(position(&film, second), 60_000);
    }

    #[test]
    fn commands_reach_the_player() {
        static SHARED: Shared = Shared::new(|command| lock(&SENT).push(command));
        let player = &SHARED;
        let select = |id: &str| player.command(PlayerCommand::Track { id: id.into() });
        assert!(player.command(PlayerCommand::Play).is_err());
        assert!(SHARED.update(Some(&film())));
        assert_eq!(player.state().unwrap().tracks.len(), 4);
        player.command(PlayerCommand::Toggle).unwrap();
        player.command(PlayerCommand::Seek { position: 5 }).unwrap();
        select("0").unwrap();
        assert!(select("1").unwrap_err().contains("decode"));
        select("2").unwrap();
        // The current one again: no subtitles.
        select("3").unwrap();
        assert!(select("9").is_err());
        assert_eq!(
            *lock(&SENT),
            [
                Command::PlayPause,
                Command::SeekTo(5),
                Command::Audio(0),
                Command::Subtitles(Some(2)),
                Command::Subtitles(None),
            ]
        );
    }
}
