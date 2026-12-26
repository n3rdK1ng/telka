//! Android: the entry point, and calls to `TelkaActivity`, which does what needs the framework.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use jni::objects::{JByteArray, JString};
use jni::refs::Global;
use jni::sys::jint;
use jni::{Env, EnvUnowned, JavaVM, bind_java_type};
use serde::{Deserialize, Serialize};
use slint::android::AndroidApp;
use slint::android::android_activity::{MainEvent, PollEvent};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::brand;
use crate::catalog::{Catalog, Prefs};
use crate::config::{self, Config, Section, Tile};
use crate::input::Action;
use crate::library;
use crate::nav::{Job, Nav, Screen, Snapshot};
use crate::playback::{self, Playback};
use crate::remote::{self, lock};
use crate::subtitles::Subtitles;
use crate::tv_input::{self, Input};
use crate::ui::{self, Glyph, Shell, in_background, with_shell};

/// Twice the size on screen would only cost memory.
const ICON: u32 = 48;

/// `~` in a library path.
const HOME: &str = "/storage/emulated/0";

bind_java_type! {
    pub TelkaActivity => "dev.telka.TelkaActivity",
    methods {
        fn apps() -> JString,
        fn launch(package: JString) -> JString,
        fn play(path: JString) -> JString,
        fn icon(package: JString, size: jint) -> jbyte[],
        fn release_apks(),
        fn storage_allowed() -> jboolean,
        fn inputs() -> JString,
        fn open_input(id: JString, preferred_app: JString) -> JString,
        fn open_settings() -> JString,
        fn add_subtitles(tag: JString, text: JString),
        fn open_video(session: jint, path: JString, title: JString, from: jlong),
        fn set_playing(session: jint, playing: jboolean),
        fn seek(session: jint, position: jlong),
        fn select_track(session: jint, id: jint),
        fn close_video(),
    },
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    if let Err(error) = run(app) {
        // Goes to logcat.
        eprintln!("telka: {error}");
    }
}

fn run(app: AndroidApp) -> Result<(), String> {
    let data_dir = app.internal_data_path().ok_or("no data directory")?;
    let state_file = data_dir.join("state.toml");
    let config_file = app
        .external_data_path()
        .unwrap_or_default()
        .join("config.toml");

    let (mut config, config_error) = Config::load_from(&config_file, Some(Path::new(HOME)));
    config.add_system_tiles();
    let remote_config = config.remote.clone();
    let input_app = config.remote.input_app.as_deref();
    let activity = Activity::new(&app, input_app).map_err(|e| e.to_string())?;

    let listener = {
        let activity = activity.clone();
        let state_file = state_file.clone();
        move |event: &PollEvent<'_>| match event {
            PollEvent::Main(MainEvent::Resume { .. }) => {
                with_shell(|shell| {
                    shell.start_clock();
                    shell.playback.behind = false;
                });
                refresh_apps(&activity);
                with_shell(|shell| shell.show_remote_hint(&remote_config));
            }
            // Another app is in front, and Android may kill the process soon.
            PollEvent::Main(MainEvent::Pause) => with_shell(|shell| {
                shell.playback.save();
                shell.save(&state_file);
            }),
            PollEvent::Main(MainEvent::Stop) => with_shell(|shell| {
                shell.stop_clock();
                shell.playback.behind = true;
            }),
            _ => {}
        }
    };
    slint::android::init_with_event_listener(app, listener).map_err(|e| e.to_string())?;

    // The apps of last time are shown at once; `refresh_apps` corrects them.
    let state = State::load(&state_file);
    let prefs = Prefs::load(&data_dir.join("apps.toml"));
    let catalog = Catalog::new(state.apps, &config.sections, config.hidden.clone(), prefs);
    let catalog = Arc::new(Mutex::new(catalog));
    let player = Box::new(&playback::SHARED);
    let remote_error = remote::start(&activity, &config, &data_dir, catalog.clone(), player).err();
    let apps = Apps {
        configured: config.sections,
        hide_missing: config.hide_missing,
        catalog,
        inputs: state.inputs,
        ..Apps::default()
    };
    let mut nav = Nav::new(apps.sections());
    nav.set_apps(apps.grid());
    let mut shell = Shell::new(nav, activity)?;
    shell.apps = apps;
    shell.playback = Playback::new(data_dir.join("history.toml"));
    shell.external_player = config.player.external;
    shell.show_rows();
    let effect = shell.nav.restore(state.snapshot);
    shell.apply(effect);
    if let Some(error) = config_error.or(remote_error) {
        shell.nav.show_notice(error);
    }
    ui::show(shell)
}

/// `TelkaActivity` calls this on Android's main thread.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_telka_TelkaActivity_homePressed(_: EnvUnowned<'_>) {
    let _ = slint::invoke_from_event_loop(|| ui::press(Action::Home, false));
}

/// Kept for the case that Android kills the process behind another app.
#[derive(Default, Serialize, Deserialize)]
struct State {
    snapshot: Snapshot,
    apps: Vec<Tile>,
    #[serde(default)]
    inputs: Vec<Input>,
}

impl State {
    fn load(file: &Path) -> Self {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        toml::from_str(&text).unwrap_or_default()
    }
}

/// The installed apps, and the icons of those in the grid that have no glyph.
#[derive(Default)]
pub struct Apps {
    configured: Vec<Section>,
    hide_missing: bool,
    /// Shared with the phone remote.
    catalog: Arc<Mutex<Catalog>>,
    inputs: Vec<Input>,
    /// By package.
    pictures: HashMap<String, Image>,
    /// Packages whose picture was asked for, so that each is drawn once.
    requested: HashSet<String>,
}

impl Apps {
    /// The rows of the home screen.
    fn sections(&self) -> Vec<Section> {
        let mut sections = self.configured.clone();
        if self.hide_missing {
            for section in &mut sections {
                section.tiles.retain(|tile| !self.is_missing(tile));
            }
            sections.retain(|section| !section.tiles.is_empty());
        }
        sections
    }

    fn grid(&self) -> Vec<Tile> {
        lock(&self.catalog).grid()
    }

    /// Whether the TV lacks the app or input. Nothing is missing before the apps are known.
    pub fn is_missing(&self, tile: &Tile) -> bool {
        let catalog = lock(&self.catalog);
        if catalog.installed().is_empty() {
            return false;
        }
        match tile {
            Tile::App { package, .. } => !catalog.contains(package),
            Tile::Input { title, input, port } => {
                tv_input::choose(&self.inputs, input.as_deref(), title, *port).is_none()
            }
            _ => false,
        }
    }

    pub fn picture(&self, tile: &Tile) -> Image {
        match tile {
            Tile::App { package, .. } if brand::of(tile).glyph == Glyph::Letter => {
                self.pictures.get(package).cloned().unwrap_or_default()
            }
            _ => Image::default(),
        }
    }
}

fn refresh_apps(activity: &Activity) {
    let lister = activity.clone();
    let activity = activity.clone();
    in_background(
        move || lister.apps().and_then(|apps| Ok((apps, lister.inputs()?))),
        move |shell, found| match found {
            Ok((apps, mut inputs)) => {
                for input in &mut inputs {
                    // Tiles do not show it, so it is no reason to draw them again.
                    input.state.clear();
                }
                let mut catalog = lock(&shell.apps.catalog);
                let new_apps = apps != catalog.installed();
                if new_apps {
                    catalog.set_installed(apps);
                }
                drop(catalog);
                if new_apps {
                    remote::changed();
                }
                if new_apps || inputs != shell.apps.inputs {
                    shell.apps.inputs = inputs;
                    shell.nav.set_sections(shell.apps.sections());
                    shell.nav.set_apps(shell.apps.grid());
                    shell.show_rows();
                }
                shell.load_pictures(activity);
            }
            Err(error) => shell
                .nav
                .show_notice(format!("Cannot list the installed apps: {error}")),
        },
    );
}

impl Shell {
    /// Updates the grid of all apps after the phone hid, showed or pinned one.
    pub fn catalog_changed(&mut self, activity: Activity) {
        self.nav.set_apps(self.apps.grid());
        // The tile that opens the grid shows how many apps it holds.
        self.show_rows();
        self.load_pictures(activity);
    }

    fn show_remote_hint(&self, config: &config::Remote) {
        self.show_remote_address(remote::address_hint(config).as_deref());
    }

    fn save(&self, file: &Path) {
        let state = State {
            snapshot: self.nav.snapshot(),
            apps: lock(&self.apps.catalog).installed().to_vec(),
            inputs: self.apps.inputs.clone(),
        };
        let result = toml::to_string(&state)
            .map_err(|e| e.to_string())
            .and_then(|text| std::fs::write(file, text).map_err(|e| e.to_string()));
        if let Err(error) = result {
            eprintln!("telka: cannot save {}: {error}", file.display());
        }
    }

    /// Fetches the icons of the grid one after another on a background thread. They wait until it
    /// is open. The home screen has none.
    pub fn load_pictures(&mut self, activity: Activity) {
        if self.nav.screen() != Screen::Apps {
            return;
        }
        let mut wanted = Vec::new();
        for tile in self.nav.apps() {
            if let Tile::App { package, .. } = tile
                && brand::of(tile).glyph == Glyph::Letter
                && self.apps.requested.insert(package.clone())
            {
                wanted.push(package.clone());
            }
        }
        if wanted.is_empty() {
            return;
        }
        std::thread::spawn(move || {
            for package in wanted {
                let Some(pixels) = activity.picture(&package) else {
                    continue;
                };
                let show = move || {
                    with_shell(|shell| {
                        let image = Image::from_rgba8_premultiplied(pixels);
                        shell.apps.pictures.insert(package.clone(), image);
                        shell.show_pictures(
                            |tile| matches!(tile, Tile::App { package: p, .. } if *p == package),
                        );
                    });
                };
                if slint::invoke_from_event_loop(show).is_err() {
                    return;
                }
            }
            if let Err(error) = activity.call(|env, activity| activity.release_apks(env)) {
                eprintln!("telka: {error}");
            }
        });
    }
}

/// Methods in Java return an empty string or a message for the user.
fn as_result(message: String) -> Result<(), String> {
    message.is_empty().then_some(()).ok_or(message)
}

/// The Java activity. Its methods may be called from any thread.
#[derive(Clone)]
pub struct Activity {
    java: Arc<Global<TelkaActivity<'static>>>,
    /// The package that shows TV inputs, or nothing to let `TvInputs` find it.
    input_app: Arc<str>,
}

impl Activity {
    /// Must be called on the thread of `android_main`, where the app's classes can be found.
    fn new(app: &AndroidApp, input_app: Option<&str>) -> jni::errors::Result<Self> {
        // SAFETY: android-activity documents this pointer as a valid `JavaVM`.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        let raw = app.activity_as_ptr().cast();
        vm.attach_current_thread(|env| {
            // SAFETY: the reference is valid while `app` lives, and is only borrowed here.
            let activity = unsafe { env.as_cast_raw::<Global<TelkaActivity>>(&raw)? };
            Ok(Self {
                java: Arc::new(env.new_global_ref(activity.as_ref())?),
                input_app: input_app.unwrap_or_default().into(),
            })
        })
    }

    pub fn call<T>(
        &self,
        f: impl FnOnce(&mut Env, &TelkaActivity) -> jni::errors::Result<T>,
    ) -> Result<T, String> {
        JavaVM::singleton()
            .and_then(|vm| vm.attach_current_thread(|env| f(env, self.java.as_ref())))
            .map_err(|e| e.to_string())
    }

    pub fn run(&self, job: &Job) -> Result<(), String> {
        // These methods return an empty string or a message for the user.
        let message = match job {
            Job::Command { .. } => "Android cannot run commands. Use an app tile.".into(),
            Job::App { title, package } => self
                .call(|env, activity| {
                    let package = JString::new(env, package)?;
                    activity.launch(env, package)?.try_to_string(env)
                })?
                .replace(package, title),
            Job::Input { title, input, port } => {
                let inputs = self.inputs()?;
                let Some(found) = tv_input::choose(&inputs, input.as_deref(), title, *port) else {
                    return Err(format!(
                        "{title} was not found. Check that it is connected and switched on."
                    ));
                };
                return self.open_input(&found.id);
            }
            Job::Settings { .. } => {
                self.call(|env, activity| activity.open_settings(env)?.try_to_string(env))?
            }
            Job::Play { path, .. } => self.call(|env, activity| {
                let path = JString::new(env, path.to_string_lossy())?;
                activity.play(env, path)?.try_to_string(env)
            })?,
        };
        as_result(message)
    }

    /// The one way to an input, for its tile and for the phone remote.
    pub fn open_input(&self, id: &str) -> Result<(), String> {
        as_result(self.call(|env, activity| {
            let id = JString::new(env, id)?;
            let app = JString::new(env, &*self.input_app)?;
            activity.open_input(env, id, app)?.try_to_string(env)
        })?)
    }

    fn apps(&self) -> Result<Vec<Tile>, String> {
        let text = self.call(|env, activity| activity.apps(env)?.try_to_string(env))?;
        let mut apps: Vec<_> = text
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(package, title)| Tile::App {
                title: title.into(),
                package: package.into(),
            })
            .collect();
        apps.sort_by(|a, b| library::natural_cmp(a.title(), b.title()));
        Ok(apps)
    }

    pub fn inputs(&self) -> Result<Vec<Input>, String> {
        let text = self.call(|env, activity| activity.inputs(env)?.try_to_string(env))?;
        Ok(text.lines().filter_map(Input::parse).collect())
    }

    fn picture(&self, package: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
        let mut pixels: Vec<u8> = self
            .call(|env, activity| {
                let package = JString::new(env, package)?;
                let pixels: JByteArray = activity.icon(env, package, ICON as jint)?;
                env.convert_byte_array(pixels)
            })
            .inspect_err(|e| eprintln!("telka: no icon for {package}: {e}"))
            .ok()?;
        brand::remove_colour(&mut pixels);
        (pixels.len() == (ICON * ICON * 4) as usize)
            .then(|| SharedPixelBuffer::clone_from_slice(&pixels, ICON, ICON))
    }

    // The methods below return at once: Java carries them out on its main thread, which must
    // never be waited for, because it waits for this thread when the activity stops.

    pub fn open(
        &self,
        session: jint,
        path: &Path,
        title: &str,
        from: u64,
        subtitles: &[Subtitles],
    ) -> Result<(), String> {
        self.call(|env, activity| {
            for Subtitles { tag, text } in subtitles {
                let (tag, text) = (JString::new(env, tag)?, JString::new(env, text)?);
                activity.add_subtitles(env, tag, text)?;
            }
            let path = JString::new(env, path.to_string_lossy())?;
            let title = JString::new(env, title)?;
            activity.open_video(env, session, path, title, from.cast_signed())
        })
    }

    pub fn set_playing(&self, session: jint, playing: bool) -> Result<(), String> {
        self.call(|env, activity| activity.set_playing(env, session, playing))
    }

    pub fn seek(&self, session: jint, position: u64) -> Result<(), String> {
        self.call(|env, activity| activity.seek(env, session, position.cast_signed()))
    }

    /// `None` turns subtitles off.
    pub fn select_track(&self, session: jint, id: Option<u32>) -> Result<(), String> {
        let id = id.map_or(-1, u32::cast_signed);
        self.call(|env, activity| activity.select_track(env, session, id))
    }

    pub fn close_video(&self) -> Result<(), String> {
        self.call(|env, activity| activity.close_video(env))
    }

    pub fn require_storage(&self) -> Result<(), String> {
        if self.call(|env, activity| activity.storage_allowed(env))? {
            Ok(())
        } else {
            Err("Allow access to videos, then go back and open this folder again.".into())
        }
    }
}
