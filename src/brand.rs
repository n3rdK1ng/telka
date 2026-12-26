//! How a tile looks: its glyph and the quiet second line.

use crate::config::Tile;
use crate::ui::Glyph;

pub struct Brand {
    pub glyph: Glyph,
    pub detail: String,
}

/// By package: the glyph and what the app is, or which app it is where the title does not say.
const APPS: &[(&str, Glyph, &str)] = &[
    (
        "com.amazon.amazonvideo.livingroom",
        Glyph::Play,
        "Films and series",
    ),
    (
        "com.apple.atve.androidtv.appletv",
        Glyph::Appletv,
        "Films and series",
    ),
    ("com.fgl27.twitch", Glyph::Twitch, "SmartTV Client"),
    ("com.google.android.youtube.tv", Glyph::Youtube, "Videos"),
    ("com.kick.mobile", Glyph::Kick, "Live streams"),
    ("com.netflix.ninja", Glyph::Netflix, "Films and series"),
    ("com.spotify.tv.android", Glyph::Spotify, "Music"),
    ("com.wbd.stream", Glyph::Hbo, "Films and series"),
    ("org.jellyfin.androidtv", Glyph::Jellyfin, "Media server"),
    ("org.smarttube.stable", Glyph::Youtube, "SmartTube"),
    ("tv.twitch.android.app", Glyph::Twitch, "Live streams"),
];

pub fn of(tile: &Tile) -> Brand {
    let (glyph, detail) = match tile {
        Tile::App { title, package } => {
            let known = APPS.iter().find(|(p, ..)| p == package);
            let (glyph, detail) = known.map_or((Glyph::Letter, "App"), |(_, g, d)| (*g, *d));
            (glyph, if detail == title { "App" } else { detail })
        }
        Tile::Command { .. } => (Glyph::Terminal, "Program"),
        Tile::Library { .. } => (Glyph::Folder, "Folder"),
        Tile::Settings { .. } => (Glyph::Settings, "System"),
        Tile::Apps { .. } => (Glyph::Apps, ""),
        Tile::Input { title, port, .. } => {
            let detail = port.map_or("TV input".into(), |port| format!("HDMI {port}"));
            let detail = if detail == *title {
                "TV input".into()
            } else {
                detail
            };
            return Brand {
                glyph: input_glyph(title),
                detail,
            };
        }
    };
    Brand {
        glyph,
        detail: detail.into(),
    }
}

fn input_glyph(title: &str) -> Glyph {
    let title = title.to_lowercase();
    let is = |names: &[&str]| names.iter().any(|name| title.contains(name));
    if is(&["playstation", "ps4", "ps5"]) {
        Glyph::Playstation
    } else if is(&["xbox", "nintendo", "switch"]) {
        Glyph::Controller
    } else {
        Glyph::Screen
    }
}

/// Turns RGBA pixels, premultiplied or not, gray.
#[cfg_attr(not(any(debug_assertions, target_os = "android")), allow(dead_code))]
pub fn remove_colour(rgba: &mut [u8]) {
    for pixel in rgba.chunks_exact_mut(4) {
        let [red, green, blue] = [pixel[0], pixel[1], pixel[2]].map(u32::from);
        // At most 255, because the weights add up to 256.
        let gray = (54 * red + 183 * green + 19 * blue) >> 8;
        pixel[..3].fill(gray as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_line_adds_something_to_the_title() {
        let app = |title: &str, package: &str| Tile::App {
            title: title.into(),
            package: package.into(),
        };
        assert_eq!(
            of(&app("YouTube", "org.smarttube.stable")).detail,
            "SmartTube"
        );
        assert_eq!(of(&app("SmartTube", "org.smarttube.stable")).detail, "App");
        assert!(of(&app("VLC", "org.videolan.vlc")).glyph == Glyph::Letter);
        let input = |title: &str, port| Tile::Input {
            title: title.into(),
            input: None,
            port,
        };
        let ps5 = of(&input("PlayStation 5", Some(1)));
        assert!(ps5.glyph == Glyph::Playstation);
        assert_eq!(ps5.detail, "HDMI 1");
        assert_eq!(of(&input("HDMI 1", Some(1))).detail, "TV input");
        assert_eq!(of(&input("Box", None)).detail, "TV input");
    }

    #[test]
    fn removes_colour_and_keeps_transparency() {
        let mut pixels = [255, 255, 255, 255, 200, 0, 0, 200, 0, 0, 0, 0];
        remove_colour(&mut pixels);
        assert_eq!(pixels, [255, 255, 255, 255, 42, 42, 42, 200, 0, 0, 0, 0]);
    }
}
