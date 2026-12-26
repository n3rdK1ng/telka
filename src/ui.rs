//! The thin layer between Slint and the rest: forwards keys to `Nav`, carries out its effects
//! and copies its state into the window.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::config::{Config, Section};
use crate::handoff::Handoff;
use crate::launch::Launcher;
use crate::library;
use crate::nav::{Effect, Job, Listing, Nav};

slint::include_modules!();

thread_local! {
    /// Lives on the UI thread; workers reach it through `slint::invoke_from_event_loop`.
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
}

struct Shell {
    window: AppWindow,
    nav: Nav,
    runner: Runner,
    /// A program has the screen; keys are ignored until it exits.
    busy: bool,
    shown_listing: Option<u32>,
}

#[derive(Clone)]
enum Runner {
    /// Start programs from this process and stay open behind them.
    InProcess(Arc<Launcher>),
    /// Leave the program to the supervisor. See `handoff`.
    Handoff(PathBuf),
}

/// Whether the UI will render through KMS rather than in a window.
pub fn uses_kms() -> bool {
    if !cfg!(all(target_os = "linux", feature = "linuxkms")) {
        return false;
    }
    let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    !cfg!(feature = "desktop") || !(set("WAYLAND_DISPLAY") || set("DISPLAY"))
}

/// Shows the UI until it is closed or, given a handoff file, until something is launched.
pub fn run(handoff_file: Option<PathBuf>) -> Result<(), String> {
    let backend = if uses_kms() { "linuxkms" } else { "winit" };
    slint::BackendSelector::new()
        .backend_name(backend.into())
        .select()
        .map_err(|e| format!("cannot use the {backend} backend: {e}"))?;

    let (config, config_error) = Config::load();
    let window = AppWindow::new().map_err(|e| e.to_string())?;
    window.set_rows(rows_model(&config.sections));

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
    let mut shell = Shell {
        window: window.clone_strong(),
        nav,
        runner,
        busy: false,
        shown_listing: None,
    };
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
    shell.render();
    SHELL.set(Some(shell));

    window.on_key(|key, repeat| {
        let Some(action) = crate::input::action_for(&key, repeat) else {
            return false;
        };
        with_shell(|shell| {
            if !shell.busy {
                let effect = shell.nav.handle(action);
                shell.apply(effect);
            }
        });
        true
    });

    window.set_clock(clock_text());
    let clock = Timer::default();
    let weak = window.as_weak();
    clock.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        if let Some(window) = weak.upgrade() {
            window.set_clock(clock_text());
        }
    });

    let result = window.run().map_err(|e| e.to_string());
    SHELL.set(None);
    result
}

/// Runs `f` on the shell, then updates the window.
fn with_shell(f: impl FnOnce(&mut Shell)) {
    SHELL.with_borrow_mut(|shell| {
        if let Some(shell) = shell {
            f(shell);
            shell.render();
        }
    });
}

/// Runs `work` on its own thread and hands the result to `done` on the UI thread.
fn in_background<T: Send + 'static>(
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
    fn apply(&mut self, effect: Option<Effect>) {
        match effect {
            None => {}
            Some(Effect::Scan(dir)) => {
                let scanned = dir.clone();
                in_background(
                    move || library::scan(&scanned),
                    move |shell, result| shell.nav.listing_ready(&dir, result),
                );
            }
            Some(Effect::Launch(job)) => self.launch(job),
        }
    }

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

fn rows_model(sections: &[Section]) -> ModelRc<RowData> {
    let rows = sections.iter().map(|section| {
        let titles = section
            .tiles
            .iter()
            .map(|tile| SharedString::from(tile.title()));
        RowData {
            title: section.name.as_str().into(),
            tiles: ModelRc::new(titles.collect::<VecModel<_>>()),
        }
    });
    ModelRc::new(rows.collect::<VecModel<_>>())
}

fn clock_text() -> SharedString {
    chrono::Local::now().format("%H:%M").to_string().into()
}

/// Slint integers are 32-bit.
fn index(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}
