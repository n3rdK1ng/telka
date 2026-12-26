//! The seam between the phone remote and hearth's own video player.
//!
//! There is no such player yet, so [`Unavailable`] stands in. To connect one: implement
//! [`PlayerControl`], pass it to `remote::start` in `android.rs`, and call `remote::changed()`
//! when its state changes in a way other than time passing. The API and the page need no change.

use serde::{Deserialize, Serialize};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
// Nothing makes tracks until there is a player.
#[cfg_attr(not(test), allow(dead_code))]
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

/// Used until hearth has a player.
pub struct Unavailable;

impl PlayerControl for Unavailable {
    fn state(&self) -> Option<PlayerState> {
        None
    }

    fn command(&self, _: PlayerCommand) -> Result<(), String> {
        Err("hearth has no player of its own yet.".into())
    }
}
