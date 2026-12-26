//! Which installed apps the launcher shows and in what order. The phone remote changes both.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::Tile;

/// Entries that Android lists as apps although nobody would open them from a TV. The phone remote
/// can bring each one back.
const NOT_APPS: &[&str] = &[
    "com.android.camera2",
    "com.android.cts.priv.ctsshim",
    "com.android.documentsui",
    "com.android.inputmethod.latin",
    "com.android.managedprovisioning",
    "com.android.printspooler",
    "com.android.provision",
    "com.android.stk",
    "com.android.traceur",
    "com.google.android.apps.mediashell",
    "com.google.android.apps.tv.launcherx",
    "com.google.android.katniss",
    "com.google.android.leanbacklauncher",
    "com.google.android.marvin.talkback",
    "com.google.android.syncadapters.calendar",
    "com.google.android.tts",
    "com.google.android.tungsten.setupwraith",
    "com.google.android.tv.remote.service",
    "com.google.android.tvlauncher",
    "com.google.android.tvrecommendations",
];

/// The same for entries whose package differs between TV makers.
const NOT_APP_TITLES: &[&str] = &["disclaimer"];

/// Choices made on the phone. They take precedence over the config and the lists above.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    hidden: BTreeSet<String>,
    shown: BTreeSet<String>,
    /// These come first, in this order. The others follow by name.
    pinned: Vec<String>,
}

impl Prefs {
    pub fn load(file: &Path) -> Self {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        toml::from_str(&text)
            .inspect_err(|e| eprintln!("hearth: {}: {e}", file.display()))
            .unwrap_or_default()
    }
}

/// Replaces a file in one step, so that losing power cannot leave half of it.
pub fn save(file: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = toml::to_string(value).map_err(|e| e.to_string())?;
    let draft = file.with_extension("new");
    std::fs::write(&draft, text)
        .and_then(|()| std::fs::rename(&draft, file))
        .map_err(|e| format!("Cannot save {}: {e}", file.display()))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct App {
    pub package: String,
    pub title: String,
    pub hidden: bool,
    pub pinned: bool,
}

#[derive(Debug, Default)]
pub struct Catalog {
    /// All of them, by name.
    installed: Vec<Tile>,
    /// From the config file.
    hidden: Vec<String>,
    prefs: Prefs,
    revision: u32,
}

impl Catalog {
    pub fn new(installed: Vec<Tile>, hidden: Vec<String>, prefs: Prefs) -> Self {
        Self {
            installed,
            hidden,
            prefs,
            revision: 0,
        }
    }

    pub fn installed(&self) -> &[Tile] {
        &self.installed
    }

    pub fn set_installed(&mut self, installed: Vec<Tile>) {
        self.installed = installed;
        self.revision += 1;
    }

    pub fn prefs(&self) -> &Prefs {
        &self.prefs
    }

    /// Changes whenever [`Self::apps`] does.
    pub fn revision(&self) -> u32 {
        self.revision
    }

    fn is_hidden(&self, package: &str, title: &str) -> bool {
        if self.prefs.shown.contains(package) {
            return false;
        }
        let title = title.to_lowercase();
        self.prefs.hidden.contains(package)
            || self.hidden.iter().any(|p| p == package)
            || NOT_APPS.contains(&package)
            || NOT_APP_TITLES.iter().any(|t| title.starts_with(t))
    }

    /// Pinned apps, then the others.
    pub fn apps(&self) -> Vec<App> {
        let mut apps: Vec<App> = self
            .installed
            .iter()
            .filter_map(|tile| match tile {
                Tile::App { title, package } => Some(App {
                    package: package.clone(),
                    title: title.clone(),
                    hidden: self.is_hidden(package, title),
                    pinned: self.prefs.pinned.contains(package),
                }),
                _ => None,
            })
            .collect();
        apps.sort_by_key(|app| self.pin_position(&app.package));
        apps
    }

    fn pin_position(&self, package: &str) -> usize {
        let mut pinned = self.prefs.pinned.iter();
        pinned.position(|p| p == package).unwrap_or(usize::MAX)
    }

    /// The tiles of the launcher's app row.
    pub fn tiles(&self) -> Vec<Tile> {
        let visible = self.apps().into_iter().filter(|app| !app.hidden);
        visible
            .map(|App { package, title, .. }| Tile::App { title, package })
            .collect()
    }

    pub fn contains(&self, package: &str) -> bool {
        self.installed
            .iter()
            .any(|tile| matches!(tile, Tile::App { package: p, .. } if p == package))
    }

    pub fn set_hidden(&mut self, package: &str, hidden: bool) {
        if hidden {
            self.prefs.shown.remove(package);
            self.prefs.hidden.insert(package.into());
            self.prefs.pinned.retain(|p| p != package);
        } else {
            self.prefs.hidden.remove(package);
            self.prefs.shown.insert(package.into());
        }
        self.revision += 1;
    }

    /// Ignores packages that are not installed, and repeated ones.
    pub fn set_pinned(&mut self, packages: Vec<String>) {
        let mut seen = BTreeSet::new();
        self.prefs.pinned = packages
            .into_iter()
            .filter(|package| self.contains(package) && seen.insert(package.clone()))
            .collect();
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(title: &str, package: &str) -> Tile {
        Tile::App {
            title: title.into(),
            package: package.into(),
        }
    }

    fn catalog() -> Catalog {
        let installed = vec![
            tile("Disclaimer Customization", "com.maker.disclaimer"),
            tile("Netflix", "netflix"),
            tile("Spotify", "spotify"),
            tile("Traceur", "com.android.traceur"),
            tile("VLC", "vlc"),
        ];
        Catalog::new(installed, vec!["netflix".into()], Prefs::default())
    }

    fn titles(catalog: &Catalog) -> Vec<String> {
        let tiles = catalog.tiles();
        tiles.iter().map(|tile| tile.title().to_owned()).collect()
    }

    #[test]
    fn hides_non_apps_and_what_the_config_names() {
        assert_eq!(titles(&catalog()), ["Spotify", "VLC"]);
    }

    #[test]
    fn choices_from_the_phone_win() {
        let mut catalog = catalog();
        catalog.set_hidden("com.android.traceur", false);
        catalog.set_hidden("netflix", false);
        catalog.set_hidden("spotify", true);
        assert_eq!(titles(&catalog), ["Netflix", "Traceur", "VLC"]);
        catalog.set_hidden("netflix", true);
        assert_eq!(titles(&catalog), ["Traceur", "VLC"]);
    }

    #[test]
    fn pinned_apps_come_first_in_their_order() {
        let mut catalog = catalog();
        catalog.set_hidden("netflix", false);
        catalog.set_pinned(["vlc", "gone", "spotify", "vlc"].map(String::from).into());
        assert_eq!(titles(&catalog), ["VLC", "Spotify", "Netflix"]);
        catalog.set_hidden("vlc", true);
        assert_eq!(titles(&catalog), ["Spotify", "Netflix"]);
    }

    #[test]
    fn choices_outlive_a_changed_list_of_apps() {
        let mut catalog = catalog();
        catalog.set_hidden("vlc", true);
        catalog.set_pinned(vec!["spotify".into()]);
        let revision = catalog.revision();
        let mut installed = catalog.installed().to_vec();
        installed.insert(0, tile("Arte", "arte"));
        catalog.set_installed(installed);
        assert_ne!(catalog.revision(), revision);
        assert_eq!(titles(&catalog), ["Spotify", "Arte"]);
    }

    #[test]
    fn prefs_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("apps.toml");
        assert_eq!(Prefs::load(&file), Prefs::default());
        let mut catalog = catalog();
        catalog.set_hidden("vlc", true);
        catalog.set_pinned(vec!["spotify".into()]);
        save(&file, catalog.prefs()).unwrap();
        assert_eq!(&Prefs::load(&file), catalog.prefs());
    }
}
