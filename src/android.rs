//! Android: the entry point, and calls to `HearthActivity`, which does what needs the framework.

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

use crate::all_apps;
use crate::config::{Config, Section, Tile};
use crate::input::Action;
use crate::library;
use crate::nav::{Job, Nav, Screen, Snapshot};
use crate::tv_input::{self, Input};
use crate::ui::{self, Shell, in_background, with_shell};

/// The size in which apps supply banners for 1080p. Larger ones would only cost memory.
const BANNER: (u32, u32) = (320, 180);
const ICON: u32 = 96;

/// `~` in a library path.
const HOME: &str = "/storage/emulated/0";

bind_java_type! {
    pub HearthActivity => "dev.hearth.HearthActivity",
    methods {
        fn apps() -> JString,
        fn launch(package: JString) -> JString,
        fn play(path: JString) -> JString,
        fn picture(package: JString, banner_width: jint, banner_height: jint, icon_size: jint) -> jbyte[],
        fn release_apks(),
        fn storage_allowed() -> jboolean,
        fn inputs() -> JString,
        fn open_input(id: JString) -> JString,
        fn open_settings() -> JString,
    },
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    if let Err(error) = run(app) {
        // Goes to logcat.
        eprintln!("hearth: {error}");
    }
}

fn run(app: AndroidApp) -> Result<(), String> {
    let activity = Activity::new(&app).map_err(|e| e.to_string())?;
    let data_dir = app.internal_data_path().ok_or("no data directory")?;
    let state_file = data_dir.join("state.toml");
    let config_file = app
        .external_data_path()
        .unwrap_or_default()
        .join("config.toml");

    let (config, config_error) = Config::load_from(&config_file, Some(Path::new(HOME)));
    let port = config.remote.port;

    let listener = {
        let activity = activity.clone();
        let state_file = state_file.clone();
        move |event: &PollEvent<'_>| match event {
            PollEvent::Main(MainEvent::Resume { .. }) => {
                with_shell(|shell| shell.start_clock());
                refresh_apps(&activity);
                with_shell(|shell| shell.show_remote_hint(port));
            }
            // Another app is in front, and Android may kill the process soon.
            PollEvent::Main(MainEvent::Pause) => with_shell(|shell| shell.save(&state_file)),
            PollEvent::Main(MainEvent::Stop) => with_shell(|shell| shell.stop_clock()),
            _ => {}
        }
    };
    slint::android::init_with_event_listener(app, listener).map_err(|e| e.to_string())?;

    let (mut config, config_error) = Config::load_from(&config_file, Some(Path::new(HOME)));
    let state = State::load(&state_file);
    // The apps of last time are shown at once; `refresh_apps` corrects them.
    config.add_system_tiles();
    let apps = Apps {
        configured: config.sections,
        hide_missing: config.hide_missing,
        installed: state.apps,
        inputs: state.inputs,
        ..Apps::default()
    };
    let mut nav = Nav::new(apps.sections());
    nav.set_apps(apps.grid());
    let mut shell = Shell::new(nav, activity)?;
    shell.apps = apps;
    shell.show_rows();
    let effect = shell.nav.restore(state.snapshot);
    shell.apply(effect);
    if let Some(error) = config_error.or(remote_error) {
        shell.nav.show_notice(error);
    }
    ui::show(shell)
}

/// `HearthActivity` calls this on Android's main thread.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_HearthActivity_homePressed(_: EnvUnowned<'_>) {
    let _ = slint::invoke_from_event_loop(|| ui::press(Action::Home));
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

/// The installed apps and the pictures of all app tiles.
#[derive(Default)]
pub struct Apps {
    configured: Vec<Section>,
    hide_missing: bool,
    /// Empty until they were listed for the first time.
    installed: Vec<Tile>,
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
        all_apps::grid(&self.installed, &self.configured)
    }

    /// Whether the TV lacks the app or input. Nothing is missing before the apps are known.
    pub fn is_missing(&self, tile: &Tile) -> bool {
        if self.installed.is_empty() {
            return false;
        }
        match tile {
            Tile::App { package, .. } => !self
                .installed
                .iter()
                .any(|app| matches!(app, Tile::App { package: p, .. } if p == package)),
            Tile::Input { title, input, port } => {
                tv_input::choose(&self.inputs, input.as_deref(), title, *port).is_none()
            }
            _ => false,
        }
    }

    pub fn picture(&self, tile: &Tile) -> Image {
        match tile {
            Tile::App { package, .. } => self.pictures.get(package).cloned().unwrap_or_default(),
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
            Ok((apps, inputs)) => {
                if apps != shell.apps.installed || inputs != shell.apps.inputs {
                    shell.apps.installed = apps;
                    shell.apps.inputs = inputs;
                    shell.nav.set_sections(shell.apps.sections());
                    shell.nav.set_apps(shell.apps.grid());
                    shell.show_rows();
                }
            }
            Err(error) => shell
                .nav
                .show_notice(format!("Cannot list the installed apps: {error}")),
        },
    );
}

impl Shell {
    /// Rebuilds the rows after the catalog changed.
    pub fn show_apps(&mut self, activity: Activity) {
        self.nav.set_sections(self.apps.sections());
        self.show_rows();
        self.load_pictures(activity);
    }

    fn show_remote_hint(&self, port: u16) {
        self.show_remote_address(remote::address_hint(port).as_deref());
    }

    fn save(&self, file: &Path) {
        let state = State {
            snapshot: self.nav.snapshot(),
            apps: self.apps.installed.clone(),
            inputs: self.apps.inputs.clone(),
        };
        let result = toml::to_string(&state)
            .map_err(|e| e.to_string())
            .and_then(|text| std::fs::write(file, text).map_err(|e| e.to_string()));
        if let Err(error) = result {
            eprintln!("hearth: cannot save {}: {error}", file.display());
        }
    }

    /// Fetches missing pictures one after another on a background thread. Those of the grid
    /// wait until it is open, because they would take most of the memory.
    pub fn load_pictures(&mut self, activity: Activity) {
        let mut wanted = Vec::new();
        let grid = match self.nav.screen() {
            Screen::Apps => self.nav.apps(),
            _ => &[],
        };
        let home = self.nav.sections().iter().flat_map(|s| &s.tiles);
        for tile in home.chain(grid) {
            if let Tile::App { package, .. } = tile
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
                eprintln!("hearth: {error}");
            }
        });
    }
}

/// The Java activity. Its methods may be called from any thread.
#[derive(Clone)]
pub struct Activity(Arc<Global<HearthActivity<'static>>>);

impl Activity {
    /// Must be called on the thread of `android_main`, where the app's classes can be found.
    fn new(app: &AndroidApp) -> jni::errors::Result<Self> {
        // SAFETY: android-activity documents this pointer as a valid `JavaVM`.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        let raw = app.activity_as_ptr().cast();
        vm.attach_current_thread(|env| {
            // SAFETY: the reference is valid while `app` lives, and is only borrowed here.
            let activity = unsafe { env.as_cast_raw::<Global<HearthActivity>>(&raw)? };
            Ok(Self(Arc::new(env.new_global_ref(activity.as_ref())?)))
        })
    }

    pub fn call<T>(
        &self,
        f: impl FnOnce(&mut Env, &HearthActivity) -> jni::errors::Result<T>,
    ) -> Result<T, String> {
        JavaVM::singleton()
            .and_then(|vm| vm.attach_current_thread(|env| f(env, self.0.as_ref())))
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
                self.call(|env, activity| {
                    let id = JString::new(env, &found.id)?;
                    activity.open_input(env, id)?.try_to_string(env)
                })?
            }
            Job::Settings { .. } => {
                self.call(|env, activity| activity.open_settings(env)?.try_to_string(env))?
            }
            Job::Play { path, .. } => self.call(|env, activity| {
                let path = JString::new(env, path.to_string_lossy())?;
                activity.play(env, path)?.try_to_string(env)
            })?,
        };
        if message.is_empty() {
            Ok(())
        } else {
            Err(message)
        }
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

    fn inputs(&self) -> Result<Vec<Input>, String> {
        let text = self.call(|env, activity| activity.inputs(env)?.try_to_string(env))?;
        Ok(text.lines().filter_map(Input::parse).collect())
    }

    fn picture(&self, package: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
        let pixels: Vec<u8> = self
            .call(|env, activity| {
                let package = JString::new(env, package)?;
                let (width, height, icon) = (BANNER.0 as jint, BANNER.1 as jint, ICON as jint);
                let pixels: JByteArray = activity.picture(env, package, width, height, icon)?;
                env.convert_byte_array(pixels)
            })
            .inspect_err(|e| eprintln!("hearth: no picture for {package}: {e}"))
            .ok()?;
        [BANNER, (ICON, ICON)]
            .into_iter()
            .find(|(width, height)| pixels.len() == (width * height * 4) as usize)
            .map(|(width, height)| SharedPixelBuffer::clone_from_slice(&pixels, width, height))
    }

    pub fn require_storage(&self) -> Result<(), String> {
        if self.call(|env, activity| activity.storage_allowed(env))? {
            Ok(())
        } else {
            Err("Allow access to videos, then go back and open this folder again.".into())
        }
    }
}
