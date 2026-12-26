//! Connects the player to `VideoPlayer` in Java, which decodes the video, and to the window.

use std::path::{Path, PathBuf};
use std::time::Duration;

use jni::EnvUnowned;
use jni::errors::LogErrorAndDefault;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jfloat, jint, jlong};
use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel};

use crate::history::{History, Mark};
use crate::input::{self, Action};
use crate::player::{Command, Effect, Overlay, Player, Track, time_text};
use crate::remote::{self, player::Shared};
use crate::subtitles;
use crate::ui::{self, PlayerData, Shell, SubtitlePicture, TrackData, in_background, with_shell};

/// Android repeats a held key every 50 ms, so after this time it has been released.
const RELEASE: Duration = Duration::from_millis(250);
/// Progress reports, two per second, between saves to storage.
const SAVE_EVERY: u32 = 60;

/// What the phone remote sees of the player, and how it controls it.
pub static SHARED: Shared = Shared::new(command);

#[derive(Default)]
pub struct Playback {
    /// Another app is in front, and the decoders are released. The remote is about that app then.
    pub behind: bool,
    player: Option<Player>,
    /// Grows with every video, so that late reports about an earlier one can be told apart.
    session: jint,
    history: History,
    history_file: PathBuf,
    reports: u32,
    /// Width by height of the picture, 0 until it is known.
    aspect: f32,
    seek_timer: Timer,
    /// The subtitles on screen: at the top, at the bottom, and as pictures.
    top: String,
    bottom: String,
    pictures: Vec<SubtitlePicture>,
}

impl Playback {
    pub fn new(history_file: PathBuf) -> Self {
        Self {
            history: History::load(&history_file),
            history_file,
            ..Self::default()
        }
    }

    pub fn mark(&self, path: &Path) -> Mark {
        self.history.mark(path)
    }

    /// Remembers where the open video is.
    pub fn save(&mut self) {
        let Some(player) = self.player.as_ref().filter(|player| player.is_open()) else {
            return;
        };
        let state = player.state();
        self.history
            .record(&state.path, state.position_ms, state.duration_ms);
        if let Err(error) = self.history.save(&self.history_file) {
            eprintln!(
                "hearth: cannot save {}: {error}",
                self.history_file.display()
            );
        }
    }
}

/// Controls the player from any thread. Does nothing while no video is open.
pub fn command(command: Command) {
    let run = move || {
        with_shell(|shell| {
            let player = shell.playback.player.as_mut();
            let effect = player.and_then(|player| player.command(command));
            shell.drive(effect);
        });
    };
    // Fails only when the UI has already quit.
    let _ = slint::invoke_from_event_loop(run);
}

impl Shell {
    pub fn play(&mut self, title: &str, path: PathBuf) {
        let title = Path::new(title).file_stem().unwrap_or_default();
        let title = title.to_string_lossy().into_owned();
        let resume = self.playback.history.resume_ms(&path);
        let (player, effect) = Player::new(title, path, resume);
        self.playback.session += 1;
        self.playback.reports = 0;
        self.playback.aspect = 0.0;
        self.playback.player = Some(player);
        self.drive(effect);
    }

    /// Gives a key to the player. False if there is none, and the key is for the launcher.
    pub fn player_key(&mut self, action: Action, repeat: bool) -> bool {
        let Some(player) = &mut self.playback.player else {
            return false;
        };
        let effect = player.key(action, repeat);
        if player.is_seek_pending() {
            self.playback
                .seek_timer
                .start(TimerMode::SingleShot, RELEASE, || {
                    with_shell(|shell| {
                        let player = shell.playback.player.as_mut();
                        let effect = player.and_then(Player::commit_seek);
                        shell.drive(effect);
                    });
                });
        }
        self.drive(effect);
        // Home closes the player, and then does what it always does.
        action != Action::Home
    }

    fn drive(&mut self, effect: Option<Effect>) {
        let Some(effect) = effect else { return };
        let session = self.playback.session;
        let result = match effect {
            Effect::Open(from) => {
                self.open(from);
                Ok(())
            }
            Effect::Close => {
                self.close();
                Ok(())
            }
            Effect::Play => self.runner.set_playing(session, true),
            Effect::Pause => self.runner.set_playing(session, false),
            Effect::SeekTo(position) => self.runner.seek(session, position),
            Effect::Track(id) => self.runner.select_track(session, Some(id)),
            Effect::SubtitlesOff => self.runner.select_track(session, None),
        };
        if let Err(error) = result {
            self.fail(error);
        }
    }

    fn open(&mut self, from: u64) {
        let Some(player) = &self.playback.player else {
            return;
        };
        let session = self.playback.session;
        let path = player.state().path.clone();
        let title = player.state().title.clone();
        let video = path.clone();
        in_background(
            move || subtitles::find(&video),
            move |shell, subtitles| {
                // The user may have gone back meanwhile.
                if shell.playback.session != session || shell.playback.player.is_none() {
                    return;
                }
                let opened = shell.runner.open(session, &path, &title, from, &subtitles);
                if let Err(error) = opened {
                    shell.fail(error);
                }
            },
        );
    }

    fn close(&mut self) {
        self.playback.save();
        self.playback.player = None;
        self.playback.seek_timer.stop();
        self.playback.top.clear();
        self.playback.bottom.clear();
        self.playback.pictures.clear();
        self.show_subtitle_pictures();
        if let Err(error) = self.runner.close_video() {
            eprintln!("hearth: {error}");
        }
        // The folder shows how far the video was played.
        self.refresh_listing();
    }

    fn fail(&mut self, message: String) {
        self.close();
        self.nav.show_notice(message);
    }

    pub fn render_player(&self) {
        let player = self.playback.player.as_ref();
        let shared = player.filter(|player| player.is_open() && !self.playback.behind);
        if SHARED.update(shared.map(Player::state)) {
            remote::changed();
        }
        let window = self.window();
        window.set_playing(player.is_some_and(Player::is_open));
        let mut data = PlayerData::default();
        if let Some(player) = player {
            let state = player.state();
            let position = player.shown_position_ms();
            data.title = state.title.as_str().into();
            data.position = time_text(position).into();
            data.paused = state.paused;
            data.warning = state.warning.as_str().into();
            data.loading = state.loading;
            if state.duration_ms > 0 {
                data.duration = time_text(state.duration_ms).into();
                data.progress = position as f32 / state.duration_ms as f32;
            }
            match player.overlay() {
                Overlay::Hidden => {}
                Overlay::Bar => data.bar = true,
                Overlay::Resume {
                    from_ms,
                    start_over,
                } => {
                    data.resume = format!("Resume from {}", time_text(from_ms)).into();
                    data.start_over = start_over;
                }
                Overlay::Tracks(menu) => {
                    data.tracks = true;
                    data.in_subtitles = menu.subtitles;
                    data.audio_row = ui::index(menu.audio_row);
                    data.subtitle_row = ui::index(menu.subtitle_row);
                    data.audio = track_model(state.audio.iter().map(track_data));
                    let off = TrackData {
                        label: "Off".into(),
                        selected: state.subtitles.iter().all(|track| !track.selected),
                    };
                    data.subtitles = track_model(
                        std::iter::once(off).chain(state.subtitles.iter().map(track_data)),
                    );
                }
            }
        }
        window.set_video_aspect(self.playback.aspect);
        window.set_player(data);
        window.set_subtitles_top(self.playback.top.as_str().into());
        window.set_subtitles_bottom(self.playback.bottom.as_str().into());
    }
}

fn track_data(track: &Track) -> TrackData {
    TrackData {
        label: if track.supported {
            track.label.as_str().into()
        } else {
            format!("{} (not supported)", track.label).into()
        },
        selected: track.selected,
    }
}

fn track_model(tracks: impl Iterator<Item = TrackData>) -> ModelRc<TrackData> {
    ModelRc::new(tracks.collect::<VecModel<_>>())
}

/// Runs `f` on the UI thread if the report is about the video that is open now.
fn report(session: jint, f: impl FnOnce(&mut Shell, &mut Player) + Send + 'static) {
    let run = move || {
        with_shell(|shell| {
            if shell.playback.session != session {
                return;
            }
            // Taken out so that `f` can use both.
            if let Some(mut player) = shell.playback.player.take() {
                f(shell, &mut player);
                shell.playback.player = Some(player);
            }
        });
    };
    let _ = slint::invoke_from_event_loop(run);
}

/// Like [`report`], for the last report about a video.
fn finish(session: jint, f: impl FnOnce(&mut Shell) + Send + 'static) {
    let run = move || {
        with_shell(|shell| {
            if shell.playback.session == session && shell.playback.player.is_some() {
                f(shell);
            }
        });
    };
    let _ = slint::invoke_from_event_loop(run);
}

fn texts(mut env: EnvUnowned<'_>, first: &JString<'_>, second: &JString<'_>) -> (String, String) {
    env.with_env(|env| -> jni::errors::Result<_> {
        Ok((first.try_to_string(env)?, second.try_to_string(env)?))
    })
    .resolve::<LogErrorAndDefault>()
}

// `VideoPlayer` calls these on Android's main thread.

#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_progress(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    session: jint,
    position: jlong,
    duration: jlong,
    paused: jboolean,
    loading: jboolean,
) {
    let position = position.max(0).cast_unsigned();
    let duration = duration.max(0).cast_unsigned();
    report(session, move |shell, player| {
        player.on_progress(position, duration, paused, loading);
        shell.playback.reports += 1;
    });
    finish(session, |shell| {
        if shell.playback.reports.is_multiple_of(SAVE_EVERY) {
            shell.playback.save();
        }
    });
}

/// The shape of the picture, once it is known.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_shape(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    session: jint,
    aspect: jfloat,
) {
    report(session, move |shell, _| shell.playback.aspect = aspect);
}

/// One line per track: "a" or "s", its id, "+" if selected or "-" if not supported, and its label,
/// separated by tabs.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_tracks<'l>(
    env: EnvUnowned<'l>,
    _: JClass<'l>,
    session: jint,
    tracks: JString<'l>,
    warning: JString<'l>,
) {
    let (tracks, warning) = texts(env, &tracks, &warning);
    let (mut audio, mut subtitles) = (vec![], vec![]);
    for line in tracks.lines() {
        let mut fields = line.splitn(4, '\t');
        let (Some(kind), Some(Ok(id)), Some(status), Some(label)) = (
            fields.next(),
            fields.next().map(str::parse),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        let list = if kind == "a" {
            &mut audio
        } else {
            &mut subtitles
        };
        list.push(Track {
            id,
            label: label.into(),
            selected: status == "+",
            supported: status != "-",
        });
    }
    report(session, |_, player| {
        player.on_tracks(audio, subtitles, warning)
    });
}

/// Replaces the subtitles on screen. Pictures follow one by one.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_subtitles<'l>(
    env: EnvUnowned<'l>,
    _: JClass<'l>,
    session: jint,
    top: JString<'l>,
    bottom: JString<'l>,
) {
    let (top, bottom) = texts(env, &top, &bottom);
    report(session, |shell, _| {
        shell.playback.top = top;
        shell.playback.bottom = bottom;
        if !shell.playback.pictures.is_empty() {
            shell.playback.pictures.clear();
            shell.show_subtitle_pictures();
        }
    });
}

/// `x`, `y`, `width` and `height` are fractions of the screen; the pixels are premultiplied RGBA.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_subtitlePicture<'l>(
    mut env: EnvUnowned<'l>,
    _: JClass<'l>,
    session: jint,
    x: jfloat,
    y: jfloat,
    width: jfloat,
    height: jfloat,
    pixel_width: jint,
    pixels: JByteArray<'l>,
) {
    let pixels: Vec<u8> = env
        .with_env(|env| env.convert_byte_array(&pixels))
        .resolve::<LogErrorAndDefault>();
    let pixel_width = pixel_width.max(1).cast_unsigned();
    let pixel_height = pixels.len() as u32 / 4 / pixel_width;
    if pixels.is_empty() || pixels.len() != (pixel_width * pixel_height * 4) as usize {
        return;
    }
    let buffer =
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&pixels, pixel_width, pixel_height);
    report(session, move |shell, _| {
        shell.playback.pictures.push(SubtitlePicture {
            picture: Image::from_rgba8_premultiplied(buffer),
            x,
            y,
            width,
            height,
        });
        shell.show_subtitle_pictures();
    });
}

impl Shell {
    fn show_subtitle_pictures(&self) {
        let pictures = VecModel::from(self.playback.pictures.clone());
        self.window().set_subtitle_pictures(ModelRc::new(pictures));
    }
}

/// The video ended by itself.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_ended(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    session: jint,
) {
    report(session, |_, player| {
        let duration = player.state().duration_ms;
        player.on_progress(duration, duration, false, false);
    });
    finish(session, Shell::close);
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_failed<'l>(
    mut env: EnvUnowned<'l>,
    _: JClass<'l>,
    session: jint,
    message: JString<'l>,
) {
    let message = env
        .with_env(|env| message.try_to_string(env))
        .resolve::<LogErrorAndDefault>();
    finish(session, |shell| shell.fail(message));
}

/// Returns whether the key controls the player.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_mediaKey(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    key_code: jint,
    repeat: jboolean,
) -> jboolean {
    let Some(action) = input::media_action(key_code) else {
        return false;
    };
    let seeks = matches!(action, Action::Rewind | Action::FastForward);
    if seeks || !repeat {
        let _ = slint::invoke_from_event_loop(move || ui::press(action, repeat));
    }
    true
}

/// Another app or device asked for a position through the media session.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_VideoPlayer_seekRequested(
    _: EnvUnowned<'_>,
    _: JClass<'_>,
    position: jlong,
) {
    command(Command::SeekTo(position.max(0).cast_unsigned()));
}
