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
}

impl Job {
    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub fn title(&self) -> &str {
        match self {
            Job::Command { title, .. } | Job::Play { title, .. } | Job::App { title, .. } => title,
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
    columns: Vec<usize>,
    #[serde(default)]
    levels: Vec<SavedLevel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedLevel {
    title: String,
    dir: PathBuf,
    focused: Option<String>,
}

pub struct Nav {
    sections: Vec<Section>,
    row: usize,
    /// The focused column of every row.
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

    /// Swaps the rows while running. Every row keeps its focused tile, wherever it moved to.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn set_sections(&mut self, sections: Vec<Section>) {
        self.columns = sections
            .iter()
            .enumerate()
            .map(|(row, section)| {
                let column = self.columns.get(row).copied().unwrap_or(0);
                let focused = self.sections.get(row).and_then(|old| old.tiles.get(column));
                section
                    .tiles
                    .iter()
                    .position(|tile| Some(tile) == focused)
                    .unwrap_or(column.min(section.tiles.len() - 1))
            })
            .collect();
        self.row = self.row.min(sections.len().saturating_sub(1));
        self.sections = sections;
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
        if self.levels.is_empty() {
            self.handle_home(action)
        } else {
            self.handle_browser(action)
        }
    }

    fn handle_home(&mut self, action: Action) -> Option<Effect> {
        let last_column = self.sections.get(self.row)?.tiles.len() - 1;
        let column = &mut self.columns[self.row];
        match action {
            Action::Up => self.row = self.row.saturating_sub(1),
            Action::Down => self.row = (self.row + 1).min(self.sections.len() - 1),
            Action::Left => *column = column.saturating_sub(1),
            Action::Right => *column = (*column + 1).min(last_column),
            Action::Select => {
                return match self.sections[self.row].tiles[*column].clone() {
                    Tile::Command {
                        title,
                        command,
                        args,
                    } => Some(Effect::Launch(Job::Command {
                        title,
                        command,
                        args,
                    })),
                    Tile::App { title, package } => {
                        Some(Effect::Launch(Job::App { title, package }))
                    }
                    Tile::Library { title, path } => Some(self.open(title, path)),
                };
            }
            Action::Back => {}
            Action::Home => {
                self.row = 0;
                self.columns.fill(0);
            }
        }
        None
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
            columns: self.columns.clone(),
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

    /// Goes back to a saved place. The config may have been edited since, so focus is clamped.
    #[must_use]
    pub fn restore(&mut self, snapshot: Snapshot) -> Option<Effect> {
        self.row = snapshot.row.min(self.sections.len().saturating_sub(1));
        for ((column, saved), section) in self
            .columns
            .iter_mut()
            .zip(snapshot.columns)
            .zip(&self.sections)
        {
            *column = saved.min(section.tiles.len() - 1);
        }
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
mod tests {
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

    fn films() -> Vec<Entry> {
        let mut entries = vec![entry("/films", "Series", true)];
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
    fn home_focus_stops_at_edges_and_is_kept_per_row() {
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
        assert_eq!(focus(&nav), 20);
        press(&mut nav, &[Left]);
        assert_eq!(focus(&nav), 12);
    }

    #[test]
    fn selecting_a_file_plays_it() {
        let mut nav = in_library();
        let job = Job::Play {
            title: "1.mkv".into(),
            path: "/films/1.mkv".into(),
        };
        assert_eq!(press(&mut nav, &[Down, Select]), Some(Effect::Launch(job)));
        assert_eq!(focus(&nav), 1);
    }

    #[test]
    fn back_goes_up_one_folder_and_restores_its_focus() {
        let mut nav = in_library();
        let series = Path::new("/films/Series");
        assert_eq!(
            press(&mut nav, &[Select]),
            Some(Effect::Scan(series.into()))
        );
        nav.listing_ready(series, Ok(vec![entry("/films/Series", "s1.mkv", false)]));
        assert_eq!(press(&mut nav, &[Back]), None);
        assert_eq!(nav.level().unwrap().title, "Films");
        assert_eq!(nav.level().unwrap().entries().len(), 21);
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
        press(&mut before, &[Select]);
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
        assert_eq!(focus(&nav), 0);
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

    #[test]
    fn restore_clamps_to_a_smaller_config() {
        let mut nav = nav();
        let snapshot = Snapshot {
            row: 7,
            columns: vec![9, 9, 9],
            levels: vec![],
        };
        assert_eq!(nav.restore(snapshot), None);
        assert_eq!((nav.row(), nav.columns()), (1, &[2, 0][..]));
    }
}
