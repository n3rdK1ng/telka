//! The thin layer between Slint and the rest: forwards keys to `Nav`, carries out its effects
//! and copies its state into the window.

use std::cell::RefCell;
use std::time::Duration;
#[cfg(not(target_os = "android"))]
use std::{path::PathBuf, sync::Arc};

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

#[cfg(target_os = "android")]
use crate::android::{Activity as Runner, Apps};
use crate::config::Tile;
use crate::input::Action;
use crate::library;
use crate::nav::{Effect, GRID_COLUMNS, Job, Level, Listing, Nav, Screen};
#[cfg(not(target_os = "android"))]
use crate::{config::Config, handoff::Handoff, launch::Launcher};

slint::include_modules!();

thread_local! {
    /// Lives on the UI thread; workers reach it through `slint::invoke_from_event_loop`.
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
}

pub struct Shell {
    window: AppWindow,
    pub nav: Nav,
    runner: Runner,
    /// A program has the screen; keys are ignored until it exits.
    busy: bool,
    shown_listing: Option<u32>,
    /// `Nav::depth` of what is on screen.
    shown_depth: usize,
    clock: Timer,
    #[cfg(target_os = "android")]
    pub apps: Apps,
    #[cfg(all(debug_assertions, not(target_os = "android")))]
    pub demo: crate::demo::Demo,
}

#[cfg(not(target_os = "android"))]
#[derive(Clone)]
pub enum Runner {
    /// Start programs from this process and stay open behind them.
    InProcess(Arc<Launcher>),
    /// Leave the program to the supervisor. See `handoff`.
    Handoff(PathBuf),
}

/// Whether the UI will render through KMS rather than in a window.
#[cfg(not(target_os = "android"))]
pub fn uses_kms() -> bool {
    if !cfg!(all(target_os = "linux", feature = "linuxkms")) {
        return false;
    }
    let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    !cfg!(feature = "desktop") || !(set("WAYLAND_DISPLAY") || set("DISPLAY"))
}

/// Shows the UI until it is closed or, given a handoff file, until something is launched.
#[cfg(not(target_os = "android"))]
pub fn run(handoff_file: Option<PathBuf>) -> Result<(), String> {
    let backend = if uses_kms() { "linuxkms" } else { "winit" };
    slint::BackendSelector::new()
        .backend_name(backend.into())
        .select()
        .map_err(|e| format!("cannot use the {backend} backend: {e}"))?;

    let (config, config_error) = Config::load();
    let mut nav = Nav::new(config.sections);
    if let Some(error) = config_error {
        nav.show_notice(error);
    }
    let resumed = handoff_file.as_deref().and_then(Handoff::take);
    let runner = match handoff_file {
        Some(file) => Runner::Handoff(file),
        None => Runner::InProcess(Arc::new(
            Launcher::new(config.player)
                .map_err(|e| format!("cannot create a runtime directory: {e}"))?,
        )),
    };
    let mut shell = Shell::new(nav, runner)?;
    if let Some(Handoff {
        notice, snapshot, ..
    }) = resumed
    {
        let effect = shell.nav.restore(snapshot);
        if let Some(notice) = notice {
            shell.nav.show_notice(notice);
        }
        shell.apply(effect);
    }
    #[cfg(debug_assertions)]
    crate::demo::start(&mut shell);
    show(shell)
}

/// Runs the event loop until the window closes.
pub fn show(mut shell: Shell) -> Result<(), String> {
    shell.render();
    shell.start_clock();
    let window = shell.window.clone_strong();
    SHELL.set(Some(shell));

    window.on_key(|key, repeat| {
        let Some(action) = crate::input::action_for(&key, repeat) else {
            return false;
        };
        press(action);
        true
    });
    let result = window.run().map_err(|e| e.to_string());
    SHELL.set(None);
    result
}

pub fn press(action: Action) {
    with_shell(|shell| {
        if !shell.busy {
            if action == Action::Select {
                shell.window.invoke_press();
            }
            let effect = shell.nav.handle(action);
            shell.apply(effect);
        }
    });
}

/// Runs `f` on the shell, then updates the window.
pub fn with_shell(f: impl FnOnce(&mut Shell)) {
    SHELL.with_borrow_mut(|shell| {
        if let Some(shell) = shell {
            f(shell);
            shell.render();
        }
    });
}

/// Runs `work` on its own thread and hands the result to `done` on the UI thread.
pub fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut Shell, T) + Send + 'static,
) {
    std::thread::spawn(move || {
        let result = work();
        // Fails only when the UI has already quit.
        let _ = slint::invoke_from_event_loop(move || with_shell(|shell| done(shell, result)));
    });
}

impl Shell {
    pub fn new(nav: Nav, runner: Runner) -> Result<Self, String> {
        let shell = Self {
            window: AppWindow::new().map_err(|e| e.to_string())?,
            nav,
            runner,
            busy: false,
            shown_listing: None,
            shown_depth: 0,
            clock: Timer::default(),
            #[cfg(target_os = "android")]
            apps: Apps::default(),
            #[cfg(all(debug_assertions, not(target_os = "android")))]
            demo: Default::default(),
        };
        shell.window.set_app_columns(index(GRID_COLUMNS));
        shell.show_rows();
        Ok(shell)
    }

    /// Copies the rows into the window, after they changed.
    pub fn show_rows(&self) {
        let rows = self.nav.sections().iter().map(|section| {
            let tiles = section.tiles.iter().map(|tile| self.tile_data(tile));
            RowData {
                title: section.name.as_str().into(),
                tiles: ModelRc::new(tiles.collect::<VecModel<_>>()),
            }
        });
        self.window
            .set_rows(ModelRc::new(rows.collect::<VecModel<_>>()));
        let apps = self.nav.apps().iter().map(|tile| self.tile_data(tile));
        self.window
            .set_apps(ModelRc::new(apps.collect::<VecModel<_>>()));
    }

    fn tile_data(&self, tile: &Tile) -> TileData {
        #[cfg(target_os = "android")]
        let (picture, missing) = (self.apps.picture(tile), self.apps.is_missing(tile));
        #[cfg(all(debug_assertions, not(target_os = "android")))]
        let (picture, missing) = (self.demo.picture(tile), self.demo.is_missing(tile));
        #[cfg(not(any(debug_assertions, target_os = "android")))]
        let (picture, missing) = (slint::Image::default(), false);
        let (glyph, missing) = match tile {
            Tile::App { .. } if missing => (Glyph::Absent, "Not installed"),
            _ if missing => (glyph(tile), "Not connected"),
            _ => (glyph(tile), ""),
        };
        TileData {
            title: tile.title().into(),
            picture,
            glyph,
            missing: missing.into(),
        }
    }

    /// Updates the tiles for which `changed` is true and leaves the others on screen alone.
    #[cfg(target_os = "android")]
    pub fn show_pictures(&self, changed: impl Fn(&Tile) -> bool) {
        for (section, row) in self
            .nav
            .sections()
            .iter()
            .zip(self.window.get_rows().iter())
        {
            for (column, tile) in section.tiles.iter().enumerate() {
                if changed(tile) {
                    row.tiles.set_row_data(column, self.tile_data(tile));
                }
            }
        }
        let apps = self.window.get_apps();
        for (index, tile) in self.nav.apps().iter().enumerate() {
            if changed(tile) {
                apps.set_row_data(index, self.tile_data(tile));
            }
        }
    }

    #[cfg(all(debug_assertions, not(target_os = "android")))]
    pub fn window(&self) -> &AppWindow {
        &self.window
    }

    pub fn start_clock(&self) {
        show_time(&self.window);
        let weak = self.window.as_weak();
        self.clock
            .start(TimerMode::Repeated, Duration::from_secs(1), move || {
                if let Some(window) = weak.upgrade() {
                    show_time(&window);
                }
            });
    }

    /// Shows the pairing code of the phone remote, or hides it when empty.
    #[cfg(target_os = "android")]
    pub fn show_remote(&self, code: &str, address: Option<&str>) {
        self.window.set_remote_code(code.into());
        self.show_remote_address(address);
    }

    /// Shows where a phone finds the remote, or hides it.
    #[cfg(target_os = "android")]
    pub fn show_remote_address(&self, address: Option<&str>) {
        self.window
            .set_remote_address(address.unwrap_or_default().into());
    }

    #[cfg(target_os = "android")]
    pub fn stop_clock(&self) {
        self.clock.stop();
    }

    pub fn apply(&mut self, effect: Option<Effect>) {
        match effect {
            None => {}
            Some(Effect::Scan(dir)) => {
                let scanned = dir.clone();
                #[cfg(target_os = "android")]
                let activity = self.runner.clone();
                in_background(
                    move || {
                        #[cfg(target_os = "android")]
                        activity.require_storage()?;
                        library::scan(&scanned)
                    },
                    move |shell, result| shell.nav.listing_ready(&dir, result),
                );
            }
            Some(Effect::Launch(job)) => self.launch(job),
        }
    }

    /// The other app covers hearth and Android brings it back, so there is nothing to wait for.
    #[cfg(target_os = "android")]
    fn launch(&mut self, job: Job) {
        let activity = self.runner.clone();
        in_background(
            move || activity.run(&job),
            |shell, result| shell.finished(result),
        );
    }

    #[cfg(not(target_os = "android"))]
    fn launch(&mut self, job: Job) {
        self.busy = true;
        self.window.set_running(job.title().into());
        match self.runner.clone() {
            Runner::InProcess(launcher) => {
                in_background(
                    move || launcher.run(&job),
                    |shell, result| shell.finished(result),
                );
            }
            Runner::Handoff(file) => {
                let handoff = Handoff {
                    job: Some(job),
                    notice: None,
                    snapshot: self.nav.snapshot(),
                };
                let result = handoff
                    .write(&file)
                    .and_then(|()| slint::quit_event_loop().map_err(|e| e.to_string()));
                if let Err(error) = result {
                    self.finished(Err(format!("Cannot hand over the screen: {error}")));
                }
            }
        }
    }

    fn finished(&mut self, result: Result<(), String>) {
        self.busy = false;
        if let Err(message) = result {
            self.nav.show_notice(message);
        }
    }

    fn render(&mut self) {
        let window = &self.window;
        window.set_busy(self.busy);
        window.set_notice(self.nav.notice().unwrap_or_default().into());
        window.set_focused_row(index(self.nav.row()));
        let columns = window.get_focused_columns();
        if columns.row_count() == self.nav.columns().len() {
            for (row, &column) in self.nav.columns().iter().enumerate() {
                if columns.row_data(row) != Some(index(column)) {
                    columns.set_row_data(row, index(column));
                }
            }
        } else {
            let columns: Vec<i32> = self.nav.columns().iter().map(|&c| index(c)).collect();
            window.set_focused_columns(ModelRc::new(VecModel::from(columns)));
        }

        let (before, depth) = (self.shown_depth, self.nav.depth());
        self.shown_depth = depth;
        if depth > before {
            window.invoke_move(true);
        }
        #[cfg(target_os = "android")]
        if depth > before && self.nav.screen() == Screen::Apps {
            self.load_pictures(self.runner.clone());
        }
        let window = &self.window;
        window.set_view(match self.nav.screen() {
            Screen::Home => View::Home,
            Screen::Apps => View::Apps,
            Screen::Folder => View::Folder,
        });
        window.set_focused_app(index(self.nav.grid_focus()));
        if let Some(level) = self.nav.level() {
            window.set_focused_entry(index(level.focus));
            self.show_listing(level);
        }
        if depth < before {
            window.invoke_move(false);
        }
        self.shown_listing = Some(self.nav.listing_revision());
    }

    fn show_listing(&self, level: &Level) {
        if self.shown_listing == Some(self.nav.listing_revision()) {
            return;
        }
        let window = &self.window;
        window.set_folder_title(level.title.as_str().into());
        let (entries, status) = match &level.listing {
            Listing::Loading => (&[][..], "Loading…".into()),
            Listing::Failed(message) => (&[][..], SharedString::from(message)),
            Listing::Ready(entries) if entries.is_empty() => (&[][..], "No videos here".into()),
            Listing::Ready(entries) => (&entries[..], SharedString::default()),
        };
        window.set_folder_loading(level.listing == Listing::Loading);
        window.set_folder_status(status);
        window.set_folder_hint(match &level.listing {
            Listing::Ready(entries) if entries.is_empty() => {
                "Folders and mkv, mp4, avi, mov, webm or m4v files show up here.".into()
            }
            _ => SharedString::default(),
        });
        let entries: Vec<EntryData> = entries
            .iter()
            .map(|entry| EntryData {
                name: entry.name.as_str().into(),
                folder: entry.is_dir,
            })
            .collect();
        window.set_entries(ModelRc::new(VecModel::from(entries)));
    }
}

/// Setting the same text again redraws nothing.
fn show_time(window: &AppWindow) {
    let now = chrono::Local::now();
    window.set_clock(now.format("%H:%M").to_string().into());
    window.set_date(now.format("%A, %-d %B").to_string().into());
}

/// What is drawn on a tile without a picture.
fn glyph(tile: &Tile) -> Glyph {
    match tile {
        // The picture is still loading, or there is none.
        Tile::App { .. } => Glyph::None,
        Tile::Command { .. } => Glyph::Terminal,
        Tile::Library { .. } => Glyph::Folder,
        Tile::Settings { .. } => Glyph::Settings,
        Tile::Apps { .. } => Glyph::Apps,
        Tile::Input { title, .. } => {
            let title = title.to_lowercase();
            let consoles = ["playstation", "ps4", "ps5", "xbox", "nintendo", "switch"];
            if consoles.iter().any(|console| title.contains(console)) {
                Glyph::Controller
            } else {
                Glyph::Screen
            }
        }
    }
}

/// Slint integers are 32-bit.
fn index(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::config::{Player, Section};
    use slint::platform::software_renderer::{
        MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
    };
    use slint::platform::{Platform, WindowAdapter};
    use std::cell::Cell;
    use std::rc::Rc;

    thread_local! {
        static NOW: Cell<Duration> = const { Cell::new(Duration::ZERO) };
        static WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
    }

    struct Headless;

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            window.set_size(slint::PhysicalSize::new(960, 540));
            WINDOW.set(Some(window.clone()));
            Ok(window)
        }

        fn duration_since_start(&self) -> Duration {
            NOW.get()
        }
    }

    /// Slint keeps its platform per thread, and every test has its own.
    fn show_headless(titles: &[&str]) {
        slint::platform::set_platform(Box::new(Headless)).unwrap();
        let tiles = titles.iter().map(|title| Tile::Command {
            title: (*title).into(),
            command: "true".into(),
            args: vec![],
        });
        let more = [Tile::Apps {
            title: "All apps".into(),
        }];
        let nav = Nav::new(vec![
            Section {
                name: "Apps".into(),
                tiles: tiles.collect(),
            },
            Section {
                name: "More".into(),
                tiles: more.into(),
            },
        ]);
        let launcher = Launcher::new(Player::default()).unwrap();
        let shell = Shell::new(nav, Runner::InProcess(Arc::new(launcher))).unwrap();
        shell.window.show().unwrap();
        SHELL.set(Some(shell));
    }

    /// Draws as a 60 Hz screen would. Returns whether anything still moves.
    fn run_for(milliseconds: u64) -> bool {
        let end = NOW.get() + Duration::from_millis(milliseconds);
        let mut pixels = vec![PremultipliedRgbaColor::default(); 960 * 540];
        WINDOW.with_borrow(|window| {
            let window = window.as_ref().unwrap();
            while NOW.get() < end {
                NOW.set(NOW.get() + Duration::from_millis(16));
                slint::platform::update_timers_and_animations();
                window.draw_if_needed(|renderer| {
                    renderer.render(&mut pixels, 960);
                });
            }
            window.has_active_animations()
        })
    }

    #[test]
    fn holding_a_key_piles_nothing_up_and_an_idle_screen_rests() {
        let titles: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        show_headless(&titles.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(run_for(100), "the tiles appear one after another");
        assert!(!run_for(1500));
        for held in 1..=30 {
            press(Action::Right);
            assert_eq!(column(), held);
            run_for(33);
        }
        assert!(!run_for(220), "everything settles after the last key");

        // The same for changing the view, also when going back at once.
        press(Action::Down);
        press(Action::Select);
        assert!(run_for(50));
        press(Action::Back);
        assert!(run_for(50));
        assert!(!run_for(300));
    }

    fn column() -> usize {
        SHELL.with_borrow(|shell| shell.as_ref().unwrap().nav.columns()[0])
    }

    #[test]
    fn keys_are_ignored_while_a_program_has_the_screen() {
        show_headless(&["A", "B", "C"]);
        press(Action::Right);
        assert_eq!(column(), 1);
        with_shell(|shell| shell.busy = true);
        press(Action::Right);
        press(Action::Home);
        assert_eq!(column(), 1);
        with_shell(|shell| shell.finished(Ok(())));
        press(Action::Right);
        assert_eq!(column(), 2);
    }
}
