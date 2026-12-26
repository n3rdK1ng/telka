//! The built-in player: its state, the commands that control it and what the remote's keys do.
//!
//! Like `nav`, it performs no I/O. What the video backend must do is returned as an [`Effect`],
//! and the backend reports back through the `on_…` methods. Everything that controls playback
//! from outside goes through [`Command`] and reads [`State`].

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::input::Action;

/// One press of Left or Right.
const STEP_MS: u64 = 10_000;
/// The steps of a held button, 20 per second. They grow by the first one every half second.
const HELD_STEP_MS: u64 = 2_000;
const MAX_HELD_STEP_MS: u64 = 30_000;
/// Seeking stops this far from the end, so that holding Right does not finish the film.
const END_MARGIN_MS: u64 = 2_000;
/// The bar disappears after this many progress reports without a key press.
const BAR_REPORTS: u32 = 8;

/// What anyone may ask of the player. Times are in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Command {
    Play,
    Pause,
    PlayPause,
    /// Ends playback and goes back to the folder.
    Stop,
    SeekTo(u64),
    SeekBy(i64),
    /// A [`Track::id`] from [`State::audio`].
    Audio(u32),
    /// A [`Track::id`] from [`State::subtitles`], or `None` for no subtitles.
    Subtitles(Option<u32>),
}

/// What the player is doing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct State {
    pub title: String,
    pub path: PathBuf,
    pub position_ms: u64,
    /// 0 until it is known.
    pub duration_ms: u64,
    pub paused: bool,
    /// Opening the file or waiting for data.
    pub loading: bool,
    pub audio: Vec<Track>,
    pub subtitles: Vec<Track>,
    /// Something the user should know, such as sound that cannot be decoded.
    pub warning: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Track {
    pub id: u32,
    pub label: String,
    pub selected: bool,
    /// Whether this device can decode it. If not, it cannot be selected.
    pub supported: bool,
}

/// What the video backend must do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Open the file and play from here.
    Open(u64),
    Play,
    Pause,
    SeekTo(u64),
    /// Select the audio or subtitle track with this id.
    Track(u32),
    SubtitlesOff,
    /// Release everything. The player is finished and must be dropped.
    Close,
}

/// What covers the video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    /// The question whether to resume. Nothing has been opened yet.
    Resume {
        from_ms: u64,
        start_over: bool,
    },
    Hidden,
    /// Title, time and progress.
    Bar,
    Tracks(Menu),
}

/// The track lists side by side: audio, then subtitles, whose first row is "Off".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Menu {
    pub subtitles: bool,
    pub audio_row: usize,
    pub subtitle_row: usize,
}

pub struct Player {
    state: State,
    overlay: Overlay,
    /// Where a held button has got to. The backend only hears about it when it is released.
    pending_seek: Option<u64>,
    /// Repeats of the held seek button.
    held: u32,
    /// Progress reports since the last key press.
    idle: u32,
}

impl Player {
    /// Opens the file at once, or first asks if it was left at `resume_ms`.
    pub fn new(title: String, path: PathBuf, resume_ms: Option<u64>) -> (Self, Option<Effect>) {
        let player = Self {
            state: State {
                title,
                path,
                position_ms: resume_ms.unwrap_or(0),
                loading: true,
                ..State::default()
            },
            overlay: match resume_ms {
                Some(from_ms) => Overlay::Resume {
                    from_ms,
                    start_over: false,
                },
                None => Overlay::Bar,
            },
            pending_seek: None,
            held: 0,
            idle: 0,
        };
        (player, resume_ms.is_none().then_some(Effect::Open(0)))
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn overlay(&self) -> Overlay {
        self.overlay
    }

    /// Whether the video was opened, rather than the question still being shown.
    pub fn is_open(&self) -> bool {
        !matches!(self.overlay, Overlay::Resume { .. })
    }

    /// The position to show: where a seek is going, or where the video is.
    pub fn shown_position_ms(&self) -> u64 {
        self.pending_seek.unwrap_or(self.state.position_ms)
    }

    /// A held seek button has not been released yet. Call [`Self::commit_seek`] once it has.
    pub fn is_seek_pending(&self) -> bool {
        self.pending_seek.is_some()
    }

    #[must_use]
    pub fn key(&mut self, action: Action, repeat: bool) -> Option<Effect> {
        self.idle = 0;
        match (action, self.overlay) {
            (Action::Home | Action::Stop, _) => self.command(Command::Stop),
            (_, Overlay::Resume { .. }) => self.answer_key(action),
            (Action::Play, _) => self.command(Command::Play),
            (Action::Pause, _) => self.command(Command::Pause),
            (Action::PlayPause, _) => self.command(Command::PlayPause),
            (Action::Rewind, _) => self.step(false, repeat),
            (Action::FastForward, _) => self.step(true, repeat),
            (_, Overlay::Tracks(menu)) => self.menu_key(menu, action),
            (Action::Select, _) => self.command(Command::PlayPause),
            (Action::Back, _) => self.command(Command::Stop),
            (Action::Left, _) => self.step(false, repeat),
            (Action::Right, _) => self.step(true, repeat),
            (Action::Up | Action::Down, Overlay::Bar) if !repeat => {
                self.overlay = Overlay::Tracks(self.menu());
                None
            }
            (Action::Up | Action::Down, _) => {
                self.overlay = Overlay::Bar;
                None
            }
        }
    }

    fn answer_key(&mut self, action: Action) -> Option<Effect> {
        match (action, &mut self.overlay) {
            (Action::Back, _) => return Some(Effect::Close),
            (Action::Select | Action::Play | Action::PlayPause, _) => {
                return self.command(Command::Play);
            }
            (Action::Up | Action::Left, Overlay::Resume { start_over, .. }) => *start_over = false,
            (Action::Down | Action::Right, Overlay::Resume { start_over, .. }) => {
                *start_over = true;
            }
            _ => {}
        }
        None
    }

    fn menu(&self) -> Menu {
        let selected = |tracks: &[Track]| tracks.iter().position(|track| track.selected);
        Menu {
            subtitles: self.state.audio.len() < 2,
            audio_row: selected(&self.state.audio).unwrap_or(0),
            subtitle_row: selected(&self.state.subtitles).map_or(0, |row| row + 1),
        }
    }

    fn menu_key(&mut self, mut menu: Menu, action: Action) -> Option<Effect> {
        let (row, last) = if menu.subtitles {
            (&mut menu.subtitle_row, self.state.subtitles.len())
        } else {
            let last = self.state.audio.len().saturating_sub(1);
            (&mut menu.audio_row, last)
        };
        match action {
            Action::Up => *row = row.saturating_sub(1),
            Action::Down => *row = (*row + 1).min(last),
            Action::Left => menu.subtitles = false,
            Action::Right => menu.subtitles = true,
            Action::Select => {
                self.overlay = Overlay::Bar;
                let track = |tracks: &[Track], row: usize| tracks.get(row).map(|track| track.id);
                return if !menu.subtitles {
                    let id = track(&self.state.audio, menu.audio_row)?;
                    self.command(Command::Audio(id))
                } else {
                    let row = menu.subtitle_row.checked_sub(1);
                    let id = row.and_then(|row| track(&self.state.subtitles, row));
                    self.command(Command::Subtitles(id))
                };
            }
            _ => {
                self.overlay = Overlay::Bar;
                return None;
            }
        }
        self.overlay = Overlay::Tracks(menu);
        None
    }

    /// A single press seeks at once. A held button only moves the shown position, because a
    /// decoder cannot follow twenty seeks per second.
    fn step(&mut self, forward: bool, repeat: bool) -> Option<Effect> {
        self.show_bar();
        self.held = if repeat { self.held + 1 } else { 0 };
        let step = match self.held {
            0 => STEP_MS,
            held => (HELD_STEP_MS * (1 + u64::from(held) / 10)).min(MAX_HELD_STEP_MS),
        };
        let from = self.shown_position_ms();
        let target = self.clamp(if forward {
            from.saturating_add(step)
        } else {
            from.saturating_sub(step)
        });
        if repeat {
            self.pending_seek = Some(target);
            None
        } else {
            self.command(Command::SeekTo(target))
        }
    }

    fn clamp(&self, position: u64) -> u64 {
        match self.state.duration_ms {
            0 => position,
            duration => position.min(duration.saturating_sub(END_MARGIN_MS)),
        }
    }

    /// The seek button was released.
    #[must_use]
    pub fn commit_seek(&mut self) -> Option<Effect> {
        let target = self.pending_seek.take()?;
        self.command(Command::SeekTo(target))
    }

    fn show_bar(&mut self) {
        self.idle = 0;
        if self.overlay == Overlay::Hidden {
            self.overlay = Overlay::Bar;
        }
    }

    /// Carries out a command, wherever it comes from.
    #[must_use]
    pub fn command(&mut self, command: Command) -> Option<Effect> {
        if let Overlay::Resume {
            from_ms,
            start_over,
        } = self.overlay
        {
            let from = if start_over { 0 } else { from_ms };
            return match command {
                Command::Stop => Some(Effect::Close),
                Command::Play | Command::PlayPause => {
                    self.overlay = Overlay::Bar;
                    self.state.position_ms = from;
                    Some(Effect::Open(from))
                }
                _ => None,
            };
        }
        match command {
            Command::Play => {
                self.show_bar();
                self.state.paused = false;
                Some(Effect::Play)
            }
            Command::Pause => {
                self.show_bar();
                self.state.paused = true;
                Some(Effect::Pause)
            }
            Command::PlayPause if self.state.paused => self.command(Command::Play),
            Command::PlayPause => self.command(Command::Pause),
            Command::Stop => Some(Effect::Close),
            Command::SeekTo(position) => {
                self.show_bar();
                self.pending_seek = None;
                self.state.position_ms = self.clamp(position);
                Some(Effect::SeekTo(self.state.position_ms))
            }
            Command::SeekBy(offset) => {
                let position = self.shown_position_ms().saturating_add_signed(offset);
                self.command(Command::SeekTo(position))
            }
            Command::Audio(id) => select(&mut self.state.audio, id).then_some(Effect::Track(id)),
            Command::Subtitles(Some(id)) => {
                select(&mut self.state.subtitles, id).then_some(Effect::Track(id))
            }
            Command::Subtitles(None) => {
                for track in &mut self.state.subtitles {
                    track.selected = false;
                }
                Some(Effect::SubtitlesOff)
            }
        }
    }

    /// The backend's regular report. It comes about twice a second while playing, and at every
    /// change.
    pub fn on_progress(&mut self, position_ms: u64, duration_ms: u64, paused: bool, loading: bool) {
        self.state.position_ms = position_ms;
        self.state.duration_ms = duration_ms;
        self.state.loading = loading;
        if paused != self.state.paused {
            // Not asked for here: another app took the sound, for example.
            self.state.paused = paused;
            self.show_bar();
        }
        let keep = paused || loading || self.is_seek_pending();
        self.idle = if keep { 0 } else { self.idle + 1 };
        if self.overlay == Overlay::Bar && self.idle > BAR_REPORTS {
            self.overlay = Overlay::Hidden;
        }
    }

    pub fn on_tracks(&mut self, audio: Vec<Track>, subtitles: Vec<Track>, warning: String) {
        if !warning.is_empty() {
            self.show_bar();
        }
        self.state.audio = audio;
        self.state.subtitles = subtitles;
        self.state.warning = warning;
        if let Overlay::Tracks(_) = self.overlay {
            self.overlay = Overlay::Tracks(self.menu());
        }
    }
}

/// Marks one track as selected. False if that is impossible.
fn select(tracks: &mut [Track], id: u32) -> bool {
    let found = tracks.iter().any(|track| track.id == id && track.supported);
    if found {
        for track in tracks {
            track.selected = track.id == id;
        }
    }
    found
}

/// "4:05" or "1:02:03".
pub fn time_text(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600_000;

    fn track(id: u32, label: &str, selected: bool) -> Track {
        Track {
            id,
            label: label.into(),
            selected,
            supported: true,
        }
    }

    /// Ten minutes into a film of one hour, with two audio and two subtitle tracks.
    fn playing() -> Player {
        let (mut player, effect) = Player::new("Film".into(), "/film.mkv".into(), None);
        assert_eq!(effect, Some(Effect::Open(0)));
        player.on_tracks(
            vec![track(0, "Czech", true), track(1, "English", false)],
            vec![track(2, "Czech", false), track(3, "English", true)],
            String::new(),
        );
        report(&mut player, 600_000, BAR_REPORTS + 1);
        assert_eq!(player.overlay(), Overlay::Hidden);
        player
    }

    fn report(player: &mut Player, position: u64, times: u32) {
        for _ in 0..times {
            let paused = player.state().paused;
            player.on_progress(position, HOUR, paused, false);
        }
    }

    fn press(player: &mut Player, action: Action) -> Option<Effect> {
        player.key(action, false)
    }

    #[test]
    fn select_pauses_and_plays_and_the_bar_stays_while_paused() {
        let mut player = playing();
        assert_eq!(press(&mut player, Action::Select), Some(Effect::Pause));
        report(&mut player, 600_000, 100);
        assert_eq!(player.overlay(), Overlay::Bar);
        assert!(player.state().paused);
        assert_eq!(press(&mut player, Action::Select), Some(Effect::Play));
        report(&mut player, 600_000, BAR_REPORTS);
        assert_eq!(player.overlay(), Overlay::Bar);
        report(&mut player, 600_000, 1);
        assert_eq!(player.overlay(), Overlay::Hidden);
    }

    #[test]
    fn the_bar_stays_while_the_file_opens() {
        let (mut player, _) = Player::new("Film".into(), "/film.mkv".into(), None);
        for _ in 0..100 {
            player.on_progress(0, 0, false, true);
        }
        report(&mut player, 0, BAR_REPORTS);
        assert_eq!(player.overlay(), Overlay::Bar);
    }

    #[test]
    fn a_press_seeks_at_once_and_stays_inside_the_film() {
        let mut player = playing();
        assert_eq!(
            press(&mut player, Action::Right),
            Some(Effect::SeekTo(610_000))
        );
        assert_eq!(
            press(&mut player, Action::Left),
            Some(Effect::SeekTo(600_000))
        );
        report(&mut player, 4_000, 1);
        assert_eq!(press(&mut player, Action::Rewind), Some(Effect::SeekTo(0)));
        report(&mut player, HOUR - 3_000, 1);
        assert_eq!(
            press(&mut player, Action::FastForward),
            Some(Effect::SeekTo(HOUR - END_MARGIN_MS))
        );
    }

    #[test]
    fn a_held_button_accelerates_and_seeks_once_when_released() {
        let mut player = playing();
        assert!(press(&mut player, Action::Right).is_some());
        let mut steps = vec![];
        for _ in 0..150 {
            let before = player.shown_position_ms();
            assert_eq!(player.key(Action::Right, true), None);
            steps.push(player.shown_position_ms() - before);
            // Reports about the old position do not move the shown one.
            report(&mut player, 610_000, 1);
        }
        assert_eq!(steps[0], HELD_STEP_MS);
        assert_eq!(steps[149], MAX_HELD_STEP_MS);
        assert!(steps.is_sorted());
        let target = player.shown_position_ms();
        assert!(player.is_seek_pending());
        assert_eq!(player.commit_seek(), Some(Effect::SeekTo(target)));
        assert_eq!(player.commit_seek(), None);
        assert_eq!(player.state().position_ms, target);
    }

    #[test]
    fn up_or_down_shows_the_bar_and_then_the_tracks() {
        let mut player = playing();
        assert_eq!(press(&mut player, Action::Down), None);
        assert_eq!(player.overlay(), Overlay::Bar);
        assert_eq!(press(&mut player, Action::Up), None);
        let menu = Menu {
            subtitles: false,
            audio_row: 0,
            subtitle_row: 2,
        };
        assert_eq!(player.overlay(), Overlay::Tracks(menu));
        // The menu stays open however long it takes to choose.
        report(&mut player, 600_000, 100);
        assert_eq!(player.overlay(), Overlay::Tracks(menu));
        assert_eq!(press(&mut player, Action::Back), None);
        assert_eq!(player.overlay(), Overlay::Bar);
    }

    #[test]
    fn the_menu_selects_audio_and_subtitles() {
        let mut player = playing();
        for action in [Action::Down, Action::Down, Action::Down, Action::Down] {
            assert_eq!(press(&mut player, action), None);
        }
        assert_eq!(press(&mut player, Action::Select), Some(Effect::Track(1)));
        assert!(player.state().audio[1].selected && !player.state().audio[0].selected);

        // From English to Czech subtitles, and then to none.
        for action in [Action::Down, Action::Right, Action::Up] {
            assert_eq!(press(&mut player, action), None);
        }
        assert_eq!(press(&mut player, Action::Select), Some(Effect::Track(2)));
        for action in [Action::Down, Action::Right, Action::Up] {
            assert_eq!(press(&mut player, action), None);
        }
        assert_eq!(
            press(&mut player, Action::Select),
            Some(Effect::SubtitlesOff)
        );
        assert!(player.state().subtitles.iter().all(|t| !t.selected));
    }

    #[test]
    fn menu_keys_are_harmless_without_tracks() {
        let (mut player, _) = Player::new("Film".into(), "/film.mkv".into(), None);
        for action in [Action::Down, Action::Down, Action::Left, Action::Down] {
            assert_eq!(press(&mut player, action), None);
        }
        assert_eq!(press(&mut player, Action::Select), None);
        assert_eq!(player.overlay(), Overlay::Bar);
    }

    #[test]
    fn back_stop_and_home_close_the_player() {
        for action in [Action::Back, Action::Stop, Action::Home] {
            assert_eq!(press(&mut playing(), action), Some(Effect::Close));
        }
    }

    #[test]
    fn asks_whether_to_resume() {
        let ask = || Player::new("Film".into(), "/film.mkv".into(), Some(90_000));
        let (mut player, effect) = ask();
        assert_eq!(effect, None);
        assert!(!player.is_open());
        assert_eq!(press(&mut player, Action::Rewind), None);
        assert_eq!(player.command(Command::Pause), None);
        assert_eq!(
            press(&mut player, Action::Select),
            Some(Effect::Open(90_000))
        );
        assert!(player.is_open());

        let (mut player, _) = ask();
        assert_eq!(press(&mut player, Action::Down), None);
        assert_eq!(press(&mut player, Action::Select), Some(Effect::Open(0)));
        assert_eq!(player.state().position_ms, 0);

        let (mut player, _) = ask();
        assert_eq!(press(&mut player, Action::Back), Some(Effect::Close));
    }

    #[test]
    fn commands_from_outside_do_the_same_as_keys() {
        let mut player = playing();
        assert_eq!(
            player.command(Command::SeekBy(-700_000)),
            Some(Effect::SeekTo(0))
        );
        assert_eq!(
            player.command(Command::SeekTo(HOUR * 2)),
            Some(Effect::SeekTo(HOUR - END_MARGIN_MS))
        );
        assert_eq!(player.command(Command::Pause), Some(Effect::Pause));
        assert_eq!(player.command(Command::PlayPause), Some(Effect::Play));
        assert_eq!(player.command(Command::Audio(9)), None);
        player.state.audio[1].supported = false;
        assert_eq!(player.command(Command::Audio(1)), None);
        assert!(player.state().audio[0].selected);
        assert_eq!(player.command(Command::Stop), Some(Effect::Close));
    }

    #[test]
    fn a_pause_from_elsewhere_shows_the_bar() {
        let mut player = playing();
        player.on_progress(600_000, HOUR, true, false);
        assert_eq!(player.overlay(), Overlay::Bar);
        assert_eq!(press(&mut player, Action::Select), Some(Effect::Play));
    }

    #[test]
    fn formats_times() {
        assert_eq!(time_text(0), "0:00");
        assert_eq!(time_text(245_999), "4:05");
        assert_eq!(time_text(3_723_000), "1:02:03");
    }
}
