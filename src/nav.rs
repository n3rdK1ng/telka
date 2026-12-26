//! The navigation state machine: which screen is open, what has focus, and what an action does.
//!
//! It performs no I/O. Anything that needs the outside world is returned as an [`Effect`].

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{Section, Tile};
use crate::input::Action;
use crate::library::Entry;

/// How many list entries Left and Right skip.
const PAGE: usize = 8;

/// Tiles per line in the grid of all apps. The UI lays the grid out by this number.
pub const GRID_COLUMNS: usize = 4;

/// The same for a section of the home screen: the first has large tiles, the others small ones.
pub const fn section_columns(row: usize) -> usize {
    if row == 0 { 5 } else { 4 }
}

/// The column below or above `column` when lines are divided differently.
fn nearest(column: usize, from: usize, to: usize) -> usize {
    (2 * column + 1) * to / (2 * from)
}

/// Moves within lines of `columns` tiles. `None` if that would leave the tiles, except that Down
/// reaches a last line that is too short to have a tile right below.
fn step(focus: usize, len: usize, columns: usize, action: Action) -> Option<usize> {
    let last = len.checked_sub(1)?;
    match action {
        Action::Up => focus.checked_sub(columns),
        Action::Down => (focus / columns < last / columns).then(|| (focus + columns).min(last)),
        Action::Left => (!focus.is_multiple_of(columns)).then(|| focus - 1),
        Action::Right => {
            (!(focus + 1).is_multiple_of(columns) && focus < last).then_some(focus + 1)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// List this directory and pass the result to [`Nav::listing_ready`].
    Scan(PathBuf),
    /// Run this and ignore input until it exits.
    Launch(Job),
}

/// Something that takes over the screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Job {
    Command {
        title: String,
        command: String,
        args: Vec<String>,
    },
    Play {
        title: String,
        path: PathBuf,
    },
    /// An installed Android app.
    App {
        title: String,
        package: String,
    },
    /// Switch the TV to an input. See `tv_input::choose`.
    Input {
        title: String,
        input: Option<String>,
        port: Option<u8>,
    },
    /// The system settings.
    Settings {
        title: String,
    },
}

impl Job {
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub fn title(&self) -> &str {
        match self {
            Job::Command { title, .. }
            | Job::Play { title, .. }
            | Job::App { title, .. }
            | Job::Input { title, .. }
            | Job::Settings { title } => title,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Listing {
    Loading,
    Ready(Vec<Entry>),
    Failed(String),
}

/// One opened directory.
#[derive(Debug)]
pub struct Level {
    pub title: String,
    dir: PathBuf,
    pub listing: Listing,
    pub focus: usize,
    /// The entry to focus once the listing arrives, after a restore.
    wanted: Option<String>,
}

impl Level {
    fn loading(title: String, dir: PathBuf, wanted: Option<String>) -> Self {
        Self {
            title,
            dir,
            listing: Listing::Loading,
            focus: 0,
            wanted,
        }
    }

    fn entries(&self) -> &[Entry] {
        match &self.listing {
            Listing::Ready(entries) => entries,
            _ => &[],
        }
    }

    fn focused_name(&self) -> Option<String> {
        self.entries()
            .get(self.focus)
            .map(|e| e.name.clone())
            .or_else(|| self.wanted.clone())
    }
}

/// Focus and open folders, saved while the UI process is gone. See `handoff`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    row: usize,
    #[serde(default)]
    rows: Vec<SavedRow>,
    #[serde(default)]
    levels: Vec<SavedLevel>,
    /// The focused tile of the grid of all apps, if that was open.
    #[serde(default)]
    grid: Option<Tile>,
}

/// Holds the tile itself, because the rows may be different when it is restored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedRow {
    name: String,
    column: usize,
    tile: Option<Tile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedLevel {
    title: String,
    dir: PathBuf,
    focused: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    /// The grid of all apps.
    Apps,
    Folder,
}

pub struct Nav {
    sections: Vec<Section>,
    /// What the grid of all apps holds, whether or not it is open.
    apps: Vec<Tile>,
    /// The focused tile of the grid while it is open. It opens no folders, so either this or
    /// `levels` is in use.
    grid: Option<usize>,
    row: usize,
    /// The focused tile of every row, counted from its start. A long row wraps into lines.
    columns: Vec<usize>,
    /// Open directories, innermost last. Empty on the home screen.
    levels: Vec<Level>,
    /// A message covering the screen until the next key press.
    notice: Option<String>,
    listing_revision: u32,
}

impl Nav {
    /// `sections` must hold no empty section, which `Config` guarantees.
    pub fn new(sections: Vec<Section>) -> Self {
        let columns = vec![0; sections.len()];
        Self {
            sections,
            apps: Vec::new(),
            grid: None,
            row: 0,
            columns,
            levels: Vec::new(),
            notice: None,
            listing_revision: 0,
        }
    }

    pub fn row(&self) -> usize {
        self.row
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// Swaps the rows while running. Focus stays on the same tiles, wherever they moved to.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn set_sections(&mut self, sections: Vec<Section>) {
        let (row, rows) = (self.row, self.saved_rows());
        self.sections = sections;
        self.focus_rows(row, &rows);
    }

    pub fn screen(&self) -> Screen {
        match (self.levels.is_empty(), self.grid) {
            (false, _) => Screen::Folder,
            (true, Some(_)) => Screen::Apps,
            (true, None) => Screen::Home,
        }
    }

    /// How many times Back works before the home screen shows.
    pub fn depth(&self) -> usize {
        self.levels.len() + usize::from(self.grid.is_some())
    }

    pub fn apps(&self) -> &[Tile] {
        &self.apps
    }

    pub fn grid_focus(&self) -> usize {
        self.grid.unwrap_or(0)
    }

    /// Swaps the tiles of the grid. Focus stays on the same app if it is still there.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn set_apps(&mut self, apps: Vec<Tile>) {
        if let Some(focus) = self.grid {
            let focused = self.apps.get(focus);
            let found = apps.iter().position(|tile| Some(tile) == focused);
            self.grid = Some(found.unwrap_or(focus.min(apps.len().saturating_sub(1))));
        }
        self.apps = apps;
    }

    fn saved_rows(&self) -> Vec<SavedRow> {
        self.sections
            .iter()
            .zip(&self.columns)
            .map(|(section, &column)| SavedRow {
                name: section.name.clone(),
                column,
                tile: section.tiles.get(column).cloned(),
            })
            .collect()
    }

    /// Finds saved rows by name and their tiles by content. Where one is gone, focus goes to
    /// what is now at its position, or to the last one there is.
    fn focus_rows(&mut self, row: usize, saved: &[SavedRow]) {
        let mut rows: Vec<Option<&SavedRow>> = vec![None; self.sections.len()];
        let mut focused = None;
        for (index, old) in saved.iter().enumerate() {
            // Two rows may have the same name, so the one at the same position goes first.
            let mut candidates = std::iter::once(index).chain(0..self.sections.len());
            let found = candidates.find(|&i| {
                rows.get(i).is_some_and(Option::is_none) && self.sections[i].name == old.name
            });
            if let Some(found) = found {
                rows[found] = Some(old);
                if index == row {
                    focused = Some(found);
                }
            }
        }
        self.row = focused.unwrap_or(row.min(self.sections.len().saturating_sub(1)));
        self.columns = rows
            .iter()
            .zip(&self.sections)
            .map(|(old, section)| {
                let Some(old) = old else { return 0 };
                let mut tiles = section.tiles.iter();
                tiles
                    .position(|tile| Some(tile) == old.tile.as_ref())
                    .unwrap_or(old.column.min(section.tiles.len() - 1))
            })
            .collect();
    }

    pub fn columns(&self) -> &[usize] {
        &self.columns
    }

    /// The directory on screen, or `None` on the home screen.
    pub fn level(&self) -> Option<&Level> {
        self.levels.last()
    }

    /// Changes whenever [`Self::level`] shows different entries.
    pub fn listing_revision(&self) -> u32 {
        self.listing_revision
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn show_notice(&mut self, message: impl Into<String>) {
        self.notice = Some(message.into());
    }

    #[must_use]
    pub fn handle(&mut self, action: Action) -> Option<Effect> {
        if self.notice.take().is_some() {
            return None;
        }
        match self.screen() {
            Screen::Home => self.handle_home(action),
            Screen::Apps => self.handle_grid(action),
            Screen::Folder => self.handle_browser(action),
        }
    }

    fn handle_home(&mut self, action: Action) -> Option<Effect> {
        let focus = *self.columns.get(self.row)?;
        let tiles = &self.sections[self.row].tiles;
        match action {
            Action::Up | Action::Down | Action::Left | Action::Right => {
                let next = step(focus, tiles.len(), section_columns(self.row), action);
                match (next, action) {
                    (Some(next), _) => self.columns[self.row] = next,
                    (None, Action::Up) if self.row > 0 => self.enter_section(self.row - 1),
                    (None, Action::Down) if self.row + 1 < self.sections.len() => {
                        self.enter_section(self.row + 1);
                    }
                    _ => {}
                }
            }
            Action::Select => {
                let tile = tiles[focus].clone();
                return self.select(tile);
            }
            Action::Back => {}
            Action::Home => {
                self.row = 0;
                self.columns.fill(0);
            }
            // Media keys do nothing outside the player.
            _ => {}
        }
        None
    }

    /// Goes to the tile nearest to the focused one, in the line that faces it.
    fn enter_section(&mut self, row: usize) {
        let (from, to) = (section_columns(self.row), section_columns(row));
        let len = self.sections[row].tiles.len();
        let line = if row < self.row { (len - 1) / to } else { 0 };
        let focus = self.columns[self.row];
        let here = focus % from;
        // The focused line may end before the tile that would be nearest.
        let end = (self.sections[self.row].tiles.len() - 1 - (focus - here)).min(from - 1);
        // Going back returns to the very tile the focus came from, if this one is nearest to it.
        let before = self.columns[row];
        let came_from = before / to == line && nearest(before % to, to, from).min(end) == here;
        if !came_from {
            self.columns[row] = (line * to + nearest(here, from, to)).min(len - 1);
        }
        self.row = row;
    }

    fn handle_grid(&mut self, action: Action) -> Option<Effect> {
        let focus = self.grid.as_mut()?;
        match action {
            Action::Up | Action::Down | Action::Left | Action::Right => {
                *focus = step(*focus, self.apps.len(), GRID_COLUMNS, action).unwrap_or(*focus);
            }
            Action::Select => {
                let tile = self.apps.get(*focus)?.clone();
                return self.select(tile);
            }
            Action::Back | Action::Home => self.grid = None,
            _ => {}
        }
        None
    }

    fn select(&mut self, tile: Tile) -> Option<Effect> {
        let job = match tile {
            Tile::Library { title, path } => return Some(self.open(title, path)),
            Tile::Apps { .. } => {
                self.grid = Some(0);
                return None;
            }
            Tile::Command {
                title,
                command,
                args,
            } => Job::Command {
                title,
                command,
                args,
            },
            Tile::App { title, package } => Job::App { title, package },
            Tile::Input { title, input, port } => Job::Input { title, input, port },
            Tile::Settings { title } => Job::Settings { title },
        };
        Some(Effect::Launch(job))
    }

    fn handle_browser(&mut self, action: Action) -> Option<Effect> {
        let level = self.levels.last_mut()?;
        let last = level.entries().len().saturating_sub(1);
        match action {
            Action::Up => level.focus = level.focus.saturating_sub(1),
            Action::Down => level.focus = (level.focus + 1).min(last),
            Action::Left => level.focus = level.focus.saturating_sub(PAGE),
            Action::Right => level.focus = (level.focus + PAGE).min(last),
            Action::Select => {
                let entry = level.entries().get(level.focus)?.clone();
                return Some(if entry.is_dir {
                    self.open(entry.name, entry.path)
                } else {
                    Effect::Launch(Job::Play {
                        title: entry.name,
                        path: entry.path,
                    })
                });
            }
            Action::Back => {
                self.levels.pop();
                self.listing_revision += 1;
                return self.scan_if_loading();
            }
            Action::Home => {
                self.levels.clear();
                self.listing_revision += 1;
            }
            _ => {}
        }
        None
    }

    fn open(&mut self, title: String, dir: PathBuf) -> Effect {
        self.levels.push(Level::loading(title, dir.clone(), None));
        self.listing_revision += 1;
        Effect::Scan(dir)
    }

    /// Parents of a restored directory have no listing until they are shown.
    fn scan_if_loading(&self) -> Option<Effect> {
        let level = self.levels.last()?;
        (level.listing == Listing::Loading).then(|| Effect::Scan(level.dir.clone()))
    }

    /// Delivers a scan result. It is dropped when the user has left that directory meanwhile.
    pub fn listing_ready(&mut self, dir: &Path, result: Result<Vec<Entry>, String>) {
        let Some(level) = self.levels.last_mut() else {
            return;
        };
        if level.dir != dir || level.listing != Listing::Loading {
            return;
        }
        level.listing = match result {
            Ok(entries) => {
                if let Some(wanted) = level.wanted.take() {
                    level.focus = entries.iter().position(|e| e.name == wanted).unwrap_or(0);
                }
                Listing::Ready(entries)
            }
            Err(message) => Listing::Failed(message),
        };
        self.listing_revision += 1;
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            row: self.row,
            rows: self.saved_rows(),
            grid: self.grid.and_then(|focus| self.apps.get(focus).cloned()),
            levels: self
                .levels
                .iter()
                .map(|level| SavedLevel {
                    title: level.title.clone(),
                    dir: level.dir.clone(),
                    focused: level.focused_name(),
                })
                .collect(),
        }
    }

    /// Goes back to a saved place, even if the config has been edited since.
    #[must_use]
    pub fn restore(&mut self, snapshot: Snapshot) -> Option<Effect> {
        self.focus_rows(snapshot.row, &snapshot.rows);
        self.grid = snapshot
            .grid
            .map(|tile| self.apps.iter().position(|t| *t == tile).unwrap_or(0));
        self.levels = snapshot
            .levels
            .into_iter()
            .map(|saved| Level::loading(saved.title, saved.dir, saved.focused))
            .collect();
        self.listing_revision += 1;
        self.scan_if_loading()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use Action::*;

    fn command(title: &str) -> Tile {
        Tile::Command {
            title: title.into(),
            command: "true".into(),
            args: vec![],
        }
    }

    fn sections() -> Vec<Section> {
        vec![
            Section {
                name: "Apps".into(),
                tiles: vec![command("A"), command("B"), command("C")],
            },
            Section {
                name: "Library".into(),
                tiles: vec![Tile::Library {
                    title: "Films".into(),
                    path: "/films".into(),
                }],
            },
        ]
    }

    fn nav() -> Nav {
        Nav::new(sections())
    }

    fn press(nav: &mut Nav, actions: &[Action]) -> Option<Effect> {
        actions.iter().fold(None, |_, action| nav.handle(*action))
    }

    fn entry(dir: &str, name: &str, is_dir: bool) -> Entry {
        Entry {
            name: name.into(),
            path: Path::new(dir).join(name),
            is_dir,
        }
    }

    /// Entry 0 is a folder without a test of its own, so that "Series" is not the default focus.
    fn films() -> Vec<Entry> {
        let mut entries = vec![
            entry("/films", "Kids", true),
            entry("/films", "Series", true),
        ];
        entries.extend((1..=20).map(|i| entry("/films", &format!("{i}.mkv"), false)));
        entries
    }

    /// Opens the library with `films()` loaded.
    fn in_library() -> Nav {
        let mut nav = nav();
        assert_eq!(
            press(&mut nav, &[Down, Select]),
            Some(Effect::Scan("/films".into()))
        );
        nav.listing_ready(Path::new("/films"), Ok(films()));
        nav
    }

    fn focus(nav: &Nav) -> usize {
        nav.level().unwrap().focus
    }

    #[test]
    fn home_focus_stops_at_edges_and_returns_to_its_tile() {
        let mut nav = nav();
        press(&mut nav, &[Up, Left]);
        assert_eq!((nav.row(), nav.columns()), (0, &[0, 0][..]));
        press(&mut nav, &[Right, Right, Right, Right]);
        assert_eq!(nav.columns(), [2, 0]);
        press(&mut nav, &[Down, Down, Right]);
        assert_eq!((nav.row(), nav.columns()), (1, &[2, 0][..]));
        press(&mut nav, &[Up]);
        assert_eq!((nav.row(), nav.columns()), (0, &[2, 0][..]));
    }

    #[test]
    fn back_does_nothing_on_home_and_home_resets_focus() {
        let mut nav = nav();
        press(&mut nav, &[Right, Down, Back]);
        assert_eq!((nav.row(), nav.columns()), (1, &[1, 0][..]));
        press(&mut nav, &[Home]);
        assert_eq!((nav.row(), nav.columns()), (0, &[0, 0][..]));
    }

    #[test]
    fn selecting_a_command_launches_it_and_keeps_focus() {
        let mut nav = nav();
        let effect = press(&mut nav, &[Right, Select]);
        let job = Job::Command {
            title: "B".into(),
            command: "true".into(),
            args: vec![],
        };
        assert_eq!(effect, Some(Effect::Launch(job)));
        assert_eq!(nav.columns(), [1, 0]);
    }

    #[test]
    fn browser_moves_pages_and_stops_at_edges() {
        let mut nav = in_library();
        press(&mut nav, &[Up]);
        assert_eq!(focus(&nav), 0);
        press(&mut nav, &[Down, Right]);
        assert_eq!(focus(&nav), 9);
        press(&mut nav, &[Right, Right, Down]);
        assert_eq!(focus(&nav), 21);
        press(&mut nav, &[Left]);
        assert_eq!(focus(&nav), 13);
    }

    #[test]
    fn selecting_a_file_plays_it() {
        let mut nav = in_library();
        let job = Job::Play {
            title: "1.mkv".into(),
            path: "/films/1.mkv".into(),
        };
        assert_eq!(
            press(&mut nav, &[Down, Down, Select]),
            Some(Effect::Launch(job))
        );
        assert_eq!(focus(&nav), 2);
    }

    #[test]
    fn back_goes_up_one_folder_and_restores_its_focus() {
        let mut nav = in_library();
        let series = Path::new("/films/Series");
        assert_eq!(
            press(&mut nav, &[Down, Select]),
            Some(Effect::Scan(series.into()))
        );
        assert_eq!(focus(&nav), 0);
        nav.listing_ready(series, Ok(vec![entry("/films/Series", "s1.mkv", false)]));
        assert_eq!(press(&mut nav, &[Back]), None);
        assert_eq!(nav.level().unwrap().title, "Films");
        assert_eq!(nav.level().unwrap().entries().len(), 22);
        assert_eq!(focus(&nav), 1);
        press(&mut nav, &[Back]);
        assert!(nav.level().is_none());
        assert_eq!(nav.row(), 1);
    }

    #[test]
    fn home_leaves_nested_folders_and_keeps_the_tile_focused() {
        let mut nav = in_library();
        press(&mut nav, &[Select, Home]);
        assert!(nav.level().is_none());
        assert_eq!(nav.row(), 1);
    }

    #[test]
    fn keys_are_harmless_while_loading_empty_or_failed() {
        let mut nav = nav();
        press(&mut nav, &[Down, Select]);
        assert_eq!(press(&mut nav, &[Down, Right, Select]), None);
        nav.listing_ready(Path::new("/films"), Ok(vec![]));
        assert_eq!(press(&mut nav, &[Down, Right, Select]), None);
        assert_eq!(focus(&nav), 0);

        press(&mut nav, &[Back, Select]);
        nav.listing_ready(Path::new("/films"), Err("no such directory".into()));
        assert_eq!(
            nav.level().unwrap().listing,
            Listing::Failed("no such directory".into())
        );
        assert_eq!(press(&mut nav, &[Down, Select]), None);
        press(&mut nav, &[Back]);
        assert!(nav.level().is_none());
    }

    #[test]
    fn late_scan_results_are_dropped() {
        let mut nav = nav();
        press(&mut nav, &[Down, Select, Back]);
        nav.listing_ready(Path::new("/films"), Ok(films()));
        assert!(nav.level().is_none());

        let mut nav = in_library();
        press(&mut nav, &[Select]);
        nav.listing_ready(Path::new("/films"), Ok(films()));
        assert_eq!(nav.level().unwrap().listing, Listing::Loading);
    }

    #[test]
    fn a_notice_swallows_the_key_that_dismisses_it() {
        let mut nav = nav();
        nav.show_notice("mpv is missing");
        assert_eq!(press(&mut nav, &[Select]), None);
        assert_eq!(nav.notice(), None);
        assert!(press(&mut nav, &[Select]).is_some());
    }

    #[test]
    fn revision_changes_only_with_the_listing() {
        let mut nav = in_library();
        let before = nav.listing_revision();
        press(&mut nav, &[Down, Down, Up]);
        assert_eq!(nav.listing_revision(), before);
        press(&mut nav, &[Back]);
        assert_ne!(nav.listing_revision(), before);
    }

    #[test]
    fn snapshot_restores_nested_folders_by_entry_name() {
        let mut before = in_library();
        press(&mut before, &[Down, Select]);
        let series = Path::new("/films/Series");
        let episodes = |names: &[&str]| -> Vec<Entry> {
            names
                .iter()
                .map(|n| entry("/films/Series", n, false))
                .collect()
        };
        before.listing_ready(series, Ok(episodes(&["1.mkv", "2.mkv"])));
        press(&mut before, &[Down]);

        let text = toml::to_string(&before.snapshot()).unwrap();
        let mut nav = nav();
        let effect = nav.restore(toml::from_str(&text).unwrap());
        assert_eq!(effect, Some(Effect::Scan(series.into())));
        // An episode appeared in the meantime.
        nav.listing_ready(series, Ok(episodes(&["0.mkv", "1.mkv", "2.mkv"])));
        assert_eq!(focus(&nav), 2);

        // The parent is scanned when Back reveals it.
        assert_eq!(
            press(&mut nav, &[Back]),
            Some(Effect::Scan("/films".into()))
        );
        nav.listing_ready(Path::new("/films"), Ok(films()));
        assert_eq!(focus(&nav), 1);
        press(&mut nav, &[Back]);
        assert_eq!(nav.row(), 1);
    }

    #[test]
    fn replaced_rows_keep_the_focused_tile() {
        let mut nav = nav();
        press(&mut nav, &[Right]);
        let mut changed = sections();
        changed[0].tiles.insert(0, command("New"));
        nav.set_sections(changed);
        assert_eq!((nav.row(), nav.columns()), (0, &[2, 0][..]));

        // The focused tile is gone, and so is the row below.
        press(&mut nav, &[Right, Down]);
        nav.set_sections(vec![sections().remove(0)]);
        assert_eq!((nav.row(), nav.columns()), (0, &[2][..]));
    }

    #[test]
    fn keys_are_harmless_without_any_rows() {
        let mut nav = Nav::new(vec![]);
        for action in [Up, Down, Left, Right, Select, Back, Home] {
            assert_eq!(nav.handle(action), None);
        }
        assert_eq!(nav.restore(Snapshot::default()), None);
        nav.set_sections(sections());
        assert_eq!((nav.row(), nav.columns()), (0, &[0, 0][..]));
    }

    #[test]
    fn selecting_an_app_launches_its_package() {
        let mut nav = Nav::new(vec![Section {
            name: "Apps".into(),
            tiles: vec![Tile::App {
                title: "VLC".into(),
                package: "org.videolan.vlc".into(),
            }],
        }]);
        let job = Job::App {
            title: "VLC".into(),
            package: "org.videolan.vlc".into(),
        };
        assert_eq!(nav.handle(Select), Some(Effect::Launch(job)));
    }

    fn app(index: usize) -> Tile {
        Tile::App {
            title: format!("App {index}"),
            package: format!("app.{index}"),
        }
    }

    /// The layout of a TV: five large tiles, then "More", which ends with the grid of all apps.
    fn tv(apps: usize) -> Nav {
        let mut more: Vec<Tile> = (0..3).map(app).collect();
        more.push(Tile::Settings {
            title: "Settings".into(),
        });
        more.push(Tile::Apps {
            title: "All apps".into(),
        });
        let mut nav = Nav::new(vec![
            Section {
                name: "Watch".into(),
                tiles: (10..15).map(app).collect(),
            },
            Section {
                name: "More".into(),
                tiles: more,
            },
        ]);
        nav.set_apps((20..20 + apps).map(app).collect());
        nav
    }

    fn open_grid(nav: &mut Nav) {
        assert_eq!(press(nav, &[Down, Down, Select]), None);
        assert_eq!((nav.screen(), nav.depth()), (Screen::Apps, 1));
    }

    #[test]
    fn moves_between_the_large_row_more_and_the_grid() {
        let mut nav = tv(14);
        open_grid(&mut nav);
        assert_eq!(nav.grid_focus(), 0);
        press(&mut nav, &[Back]);
        // Back on the tile that opened it.
        assert_eq!((nav.screen(), nav.row()), (Screen::Home, 1));
        assert_eq!(nav.columns(), [0, 4]);
        press(&mut nav, &[Select, Home]);
        assert_eq!((nav.screen(), nav.row()), (Screen::Home, 1));
        press(&mut nav, &[Up, Up]);
        assert_eq!((nav.row(), nav.columns()), (0, &[0, 0][..]));
        press(&mut nav, &[Down, Home]);
        assert_eq!((nav.row(), nav.columns()), (0, &[0, 0][..]));
    }

    #[test]
    fn up_and_down_go_to_the_nearest_tile_and_back() {
        // From five tiles per line to four.
        for (above, below) in [(0, 0), (1, 1), (2, 2), (3, 2), (4, 3)] {
            let mut nav = tv(0);
            press(&mut nav, &vec![Right; above]);
            press(&mut nav, &[Down]);
            assert_eq!((nav.row(), nav.columns()[1]), (1, below), "below {above}");
            press(&mut nav, &[Up]);
            assert_eq!((nav.row(), nav.columns()[0]), (0, above));
        }
        // After moving sideways it is the nearest one again, not the one of before.
        let mut nav = tv(0);
        press(&mut nav, &[Down, Right, Right, Right, Up]);
        assert_eq!((nav.row(), nav.columns()), (0, &[4, 3][..]));
        // The second line of "More" has one tile only.
        press(&mut nav, &[Down, Down]);
        assert_eq!((nav.row(), nav.columns()), (1, &[4, 4][..]));
        press(&mut nav, &[Down, Right]);
        assert_eq!((nav.row(), nav.columns()), (1, &[4, 4][..]));
    }

    #[test]
    fn grid_focus_stops_at_edges_and_reaches_a_short_last_line() {
        // Three full lines and a last one with two tiles.
        let mut nav = tv(14);
        open_grid(&mut nav);
        press(&mut nav, &[Up, Left]);
        assert_eq!(nav.grid_focus(), 0);
        press(&mut nav, &[Right; 9]);
        assert_eq!(nav.grid_focus(), 3);
        press(&mut nav, &[Down, Down]);
        assert_eq!(nav.grid_focus(), 11);
        press(&mut nav, &[Down]);
        assert_eq!(nav.grid_focus(), 13);
        press(&mut nav, &[Down, Right]);
        assert_eq!(nav.grid_focus(), 13);
        press(&mut nav, &[Up, Left]);
        assert_eq!(nav.grid_focus(), 8);
        let job = Job::App {
            title: "App 28".into(),
            package: "app.28".into(),
        };
        assert_eq!(press(&mut nav, &[Select]), Some(Effect::Launch(job)));
        assert_eq!(nav.screen(), Screen::Apps);
    }

    #[test]
    fn an_empty_grid_opens_and_closes() {
        let mut nav = tv(0);
        open_grid(&mut nav);
        assert_eq!(press(&mut nav, &[Down, Right, Up, Left, Select]), None);
        assert_eq!(nav.grid_focus(), 0);
        press(&mut nav, &[Back]);
        assert_eq!(nav.screen(), Screen::Home);
    }

    #[test]
    fn the_grid_keeps_its_focused_app() {
        let mut nav = tv(14);
        open_grid(&mut nav);
        press(&mut nav, &[Down, Right]);
        let text = toml::to_string(&nav.snapshot()).unwrap();

        nav.set_apps((22..30).map(app).collect());
        assert_eq!(nav.grid_focus(), 3);
        nav.set_apps(vec![app(1), app(2)]);
        assert_eq!(nav.grid_focus(), 1);

        let mut nav = tv(14);
        assert_eq!(nav.restore(toml::from_str(&text).unwrap()), None);
        assert_eq!((nav.screen(), nav.grid_focus()), (Screen::Apps, 5));
    }

    #[test]
    fn inputs_and_settings_are_launched() {
        let mut nav = Nav::new(vec![Section {
            name: "TV".into(),
            tiles: vec![
                Tile::Input {
                    title: "PlayStation 5".into(),
                    input: None,
                    port: Some(1),
                },
                Tile::Settings {
                    title: "Settings".into(),
                },
            ],
        }]);
        let input = Job::Input {
            title: "PlayStation 5".into(),
            input: None,
            port: Some(1),
        };
        assert_eq!(nav.handle(Select), Some(Effect::Launch(input)));
        let settings = Job::Settings {
            title: "Settings".into(),
        };
        assert_eq!(
            press(&mut nav, &[Right, Select]),
            Some(Effect::Launch(settings))
        );
    }

    /// A place other than the default: the last tile of the first row, and an open folder.
    pub fn nested_snapshot() -> Snapshot {
        let mut nav = nav();
        press(&mut nav, &[Right, Right, Down, Select]);
        nav.listing_ready(Path::new("/films"), Ok(films()));
        press(&mut nav, &[Down, Select]);
        nav.snapshot()
    }

    #[test]
    fn restore_finds_tiles_that_moved() {
        // Focus was on "C", the third tile of "Apps", and on "Films" in the second row.
        let mut new_row = sections().remove(0);
        new_row.name = "New".into();
        let [mut apps, library] = <[Section; 2]>::try_from(sections()).unwrap();
        apps.tiles = vec![command("New"), command("C"), command("A"), command("B")];
        let mut nav = Nav::new(vec![new_row, apps, library]);
        assert!(nav.restore(nested_snapshot()).is_some());
        assert_eq!((nav.row(), nav.columns()), (2, &[0, 1, 0][..]));
    }

    #[test]
    fn rows_with_the_same_name_keep_their_own_focus() {
        let twins = || vec![sections().remove(0), sections().remove(0)];
        let mut nav = Nav::new(twins());
        press(&mut nav, &[Right, Down, Right, Right]);
        nav.set_sections(twins());
        assert_eq!((nav.row(), nav.columns()), (1, &[1, 2][..]));
    }

    #[test]
    fn restore_clamps_to_a_smaller_config() {
        let mut before = nav();
        press(&mut before, &[Right, Right, Down]);
        let mut smaller = sections();
        smaller.truncate(1);
        smaller[0].tiles.truncate(2);
        let mut nav = Nav::new(smaller);
        assert_eq!(nav.restore(before.snapshot()), None);
        assert_eq!((nav.row(), nav.columns()), (0, &[1][..]));
        // What it was saved with is still intact.
        assert_eq!(before.columns(), [2, 0]);
    }
}
