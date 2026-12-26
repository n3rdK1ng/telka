//! The installed apps: which ones the "All apps" grid shows and in what order. The phone remote
//! lists the same ones, and can change both.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::{Section, Tile};

/// Entries that TV makers and Android list as apps although nobody opens them on purpose. A
/// package matches if one of these is part of its name. The phone remote can bring each one back,
/// and a tile in the config shows it anyway.
const JUNK: &[&str] = &[
    "disclaimer",
    "customiz",
    "setupwizard",
    "setupwraith",
    "retaildemo",
    "provision",
    "com.android.camera2",
    "com.android.cts.priv.ctsshim",
    "com.android.documentsui",
    "com.android.inputmethod",
    "com.android.printspooler",
    "com.android.stk",
    "com.android.traceur",
    "com.google.android.apps.mediashell",
    "com.google.android.apps.tv.launcherx",
    "com.google.android.katniss",
    "com.google.android.leanbacklauncher",
    "com.google.android.marvin.talkback",
    "com.google.android.syncadapters",
    "com.google.android.tts",
    "com.google.android.tv.remote.service",
    "com.google.android.tvlauncher",
    "com.google.android.tvrecommendations",
    "com.mstar.netflixobserver",
];

/// The same, for a whole part between two dots, because "demo" is also in "demolition".
const JUNK_PARTS: &[&str] = &["demo", "demomode", "setup", "tvsetup", "firstrun", "oobe"];

/// And for titles, where the package gives nothing away.
const JUNK_TITLES: &[&str] = &["disclaimer", "customizer", "setup wizard", "demo mode"];

/// What a `settings` tile opens, on a TV and on other devices.
const SETTINGS: &[&str] = &["com.android.tv.settings", "com.android.settings"];

fn is_junk(title: &str, package: &str) -> bool {
    let (title, package) = (title.to_lowercase(), package.to_lowercase());
    JUNK.iter().any(|junk| package.contains(junk))
        || package.split('.').any(|part| JUNK_PARTS.contains(&part))
        || JUNK_TITLES.iter().any(|junk| title.contains(junk))
}

/// Choices made on the phone. They take precedence over `hidden` in the config and the lists above.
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
    /// It has a tile on the home screen, so it is neither in the grid nor can it be hidden.
    pub home: bool,
}

#[derive(Debug, Default)]
pub struct Catalog {
    /// All of them, by name.
    installed: Vec<Tile>,
    /// From the config file: packages with a tile on the home screen, and hidden ones.
    home: BTreeSet<String>,
    hidden: Vec<String>,
    prefs: Prefs,
    revision: u32,
}

impl Catalog {
    pub fn new(installed: Vec<Tile>, home: &[Section], hidden: Vec<String>, prefs: Prefs) -> Self {
        let mut packages = BTreeSet::new();
        for tile in home.iter().flat_map(|section| &section.tiles) {
            match tile {
                Tile::App { package, .. } => _ = packages.insert(package.clone()),
                Tile::Settings { .. } => packages.extend(SETTINGS.iter().map(|&p| p.into())),
                _ => {}
            }
        }
        Self {
            installed,
            home: packages,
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

    pub fn on_home(&self, package: &str) -> bool {
        self.home.contains(package)
    }

    fn is_hidden(&self, package: &str, title: &str) -> bool {
        if self.on_home(package) || self.prefs.shown.contains(package) {
            return false;
        }
        self.prefs.hidden.contains(package)
            || self.hidden.iter().any(|p| p == package)
            || is_junk(title, package)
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
                    pinned: !self.on_home(package) && self.prefs.pinned.contains(package),
                    home: self.on_home(package),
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

    /// The tiles of the "All apps" grid.
    pub fn grid(&self) -> Vec<Tile> {
        let mut visible = self.apps();
        visible.retain(|app| !app.hidden && !app.home);
        visible
            .into_iter()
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

    /// Ignores packages that are not installed or are on the home screen, and repeated ones.
    pub fn set_pinned(&mut self, packages: Vec<String>) {
        let mut seen = BTreeSet::new();
        self.prefs.pinned = packages
            .into_iter()
            .filter(|package| {
                self.contains(package) && !self.on_home(package) && seen.insert(package.clone())
            })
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
        Catalog::new(installed, &[], vec!["netflix".into()], Prefs::default())
    }

    fn titles(catalog: &Catalog) -> Vec<String> {
        let tiles = catalog.grid();
        tiles.iter().map(|tile| tile.title().to_owned()).collect()
    }

    #[test]
    fn hides_non_apps_and_what_the_config_names() {
        assert_eq!(titles(&catalog()), ["Spotify", "VLC"]);
    }

    #[test]
    fn leaves_out_junk_and_what_is_on_the_home_screen() {
        let installed = vec![
            tile("Demolition", "com.game.demolition"),
            tile("Demo", "com.maker.demo"),
            tile("Disclaimer", "com.maker.legal"),
            tile("Netflix", "com.netflix.ninja"),
            tile("NetflixObserver", "com.mstar.netflixobserver"),
            tile("Partner", "com.maker.tvcustomizer"),
            tile("Settings", "com.android.tv.settings"),
            tile("Setup", "com.google.android.tungsten.setupwraith"),
            tile("VLC", "org.videolan.vlc"),
        ];
        // Titles in the config may differ from the app's own.
        let home = [Section {
            name: "Watch".into(),
            tiles: vec![
                tile("Films", "com.netflix.ninja"),
                Tile::Settings {
                    title: "Settings".into(),
                },
            ],
        }];
        let mut catalog = Catalog::new(installed, &home, vec![], Prefs::default());
        assert_eq!(titles(&catalog), ["Demolition", "VLC"]);
        // The home screen is not the phone's to change.
        catalog.set_hidden("com.netflix.ninja", true);
        catalog.set_pinned(vec!["com.netflix.ninja".into()]);
        let apps = catalog.apps();
        let netflix = apps.iter().find(|app| app.title == "Netflix").unwrap();
        assert!(netflix.home && !netflix.hidden && !netflix.pinned);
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
