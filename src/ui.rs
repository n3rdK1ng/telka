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
use crate::nav::{Effect, Job, Listing, Nav};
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
    clock: Timer,
    #[cfg(target_os = "android")]
    pub apps: Apps,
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
            clock: Timer::default(),
            #[cfg(target_os = "android")]
            apps: Apps::default(),
        };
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
    }

    fn tile_data(&self, tile: &Tile) -> TileData {
        TileData {
            title: tile.title().into(),
            #[cfg(target_os = "android")]
            picture: self.apps.picture(tile),
            #[cfg(not(target_os = "android"))]
            picture: slint::Image::default(),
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
    }

    pub fn start_clock(&self) {
        self.window.set_clock(clock_text());
        let weak = self.window.as_weak();
        self.clock
            .start(TimerMode::Repeated, Duration::from_secs(1), move || {
                if let Some(window) = weak.upgrade() {
                    window.set_clock(clock_text());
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

        let level = self.nav.level();
        window.set_browsing(level.is_some());
        let Some(level) = level else { return };
        window.set_focused_entry(index(level.focus));
        let revision = Some(self.nav.listing_revision());
        if self.shown_listing == revision {
            return;
        }
        self.shown_listing = revision;
        window.set_folder_title(level.title.as_str().into());
        let (entries, status) = match &level.listing {
            Listing::Loading => (&[][..], "Loading…".into()),
            Listing::Failed(message) => (&[][..], SharedString::from(message)),
            Listing::Ready(entries) if entries.is_empty() => (&[][..], "No videos here".into()),
            Listing::Ready(entries) => (&entries[..], SharedString::default()),
        };
        window.set_folder_status(status);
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

fn clock_text() -> SharedString {
    chrono::Local::now().format("%H:%M").to_string().into()
}

/// Slint integers are 32-bit.
fn index(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::config::{Player, Section};
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, WindowAdapter};
    use std::rc::Rc;

    struct Headless;

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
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
        let nav = Nav::new(vec![Section {
            name: "Apps".into(),
            tiles: tiles.collect(),
        }]);
        let launcher = Launcher::new(Player::default()).unwrap();
        let shell = Shell::new(nav, Runner::InProcess(Arc::new(launcher))).unwrap();
        SHELL.set(Some(shell));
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
