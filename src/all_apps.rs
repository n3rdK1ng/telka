//! What the "All apps" grid shows: every installed app that is neither on the home screen
//! already nor junk that TV makers list as an app.

use crate::config::{Section, Tile};

/// Entries that nobody opens on purpose. A package matches if one of these is part of its name.
/// A tile in the config shows such a package anyway.
const JUNK: &[&str] = &[
    "disclaimer",
    "customiz",
    "setupwizard",
    "setupwraith",
    "retaildemo",
    "provision",
    "com.android.camera2",
    "com.android.documentsui",
    "com.android.inputmethod",
    "com.android.stk",
    "com.android.traceur",
    "com.google.android.apps.mediashell",
    "com.google.android.apps.tv.launcherx",
    "com.google.android.katniss",
    "com.google.android.marvin.talkback",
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

fn is_junk(title: &str, package: &str) -> bool {
    let (title, package) = (title.to_lowercase(), package.to_lowercase());
    JUNK.iter().any(|junk| package.contains(junk))
        || package.split('.').any(|part| JUNK_PARTS.contains(&part))
        || JUNK_TITLES.iter().any(|junk| title.contains(junk))
}

pub fn grid(installed: &[Tile], home: &[Section]) -> Vec<Tile> {
    let mut tiles = installed.to_vec();
    tiles.retain(|tile| {
        let Tile::App { title, package } = tile else {
            return false;
        };
        let mut on_home = home.iter().flat_map(|section| &section.tiles);
        !is_junk(title, package)
            && !on_home.any(|tile| matches!(tile, Tile::App { package: p, .. } if p == package))
    });
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(title: &str, package: &str) -> Tile {
        Tile::App {
            title: title.into(),
            package: package.into(),
        }
    }

    #[test]
    fn leaves_out_junk_and_what_is_on_the_home_screen() {
        let installed = [
            app("Demolition", "com.game.demolition"),
            app("Demo", "com.maker.demo"),
            app("Disclaimer", "com.maker.legal"),
            app("Netflix", "com.netflix.ninja"),
            app("Netflix Observer", "com.mstar.netflixobserver"),
            app("Partner", "com.maker.tvcustomizer"),
            app("Setup", "com.google.android.tungsten.setupwraith"),
            app("VLC", "org.videolan.vlc"),
        ];
        // Titles in the config may differ from the app's own.
        let home = [Section {
            name: "Watch".into(),
            tiles: vec![app("Films", "com.netflix.ninja")],
        }];
        let grid = grid(&installed, &home);
        let titles: Vec<_> = grid.iter().map(Tile::title).collect();
        assert_eq!(titles, ["Demolition", "VLC"]);
    }
}
