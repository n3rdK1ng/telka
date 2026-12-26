//! Loading and validating the TOML configuration.

#[cfg(not(target_os = "android"))]
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

/// Used without a config file. On a desktop the example shipped in the repo doubles as this.
const DEFAULT_CONFIG: &str = if cfg!(target_os = "android") {
    ANDROID_CONFIG
} else {
    include_str!("../config.example.toml")
};

const ANDROID_CONFIG: &str = include_str!("../android/config.default.toml");

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Android: leave out tiles for apps and inputs that the TV does not have, instead of
    /// showing them as missing.
    #[serde(default)]
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub hide_missing: bool,
    #[serde(default, deserialize_with = "player")]
    pub player: Player,
    #[serde(rename = "section", default)]
    pub sections: Vec<Section>,
    /// Packages of installed apps to leave out of the grid of all apps. Android only.
    #[serde(default)]
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub hidden: Vec<String>,
    #[serde(default)]
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub remote: Remote,
}

/// The phone remote. Android only.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub struct Remote {
    pub enabled: bool,
    pub port: u16,
    /// What the TV tells phones to open, instead of its own IP address.
    pub address: Option<String>,
    /// Names under which the page may be opened. IP addresses always work.
    pub hosts: Vec<String>,
    /// Packages of the apps for pasted links and for TV inputs. Without them, known ones are used.
    pub youtube_app: Option<String>,
    pub twitch_app: Option<String>,
    pub input_app: Option<String>,
    /// Passes connections on to port 6466 of this TV, whose remote service refuses commands that
    /// come from the TV itself.
    pub system_relay: Option<Relay>,
}

/// Written as `host:port`, or `[address]:port` for IPv6.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub struct Relay {
    /// A name or an IP address, without brackets.
    pub host: String,
    pub port: u16,
}

impl TryFrom<String> for Relay {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let parse = || {
            let (host, port) = text.rsplit_once(':')?;
            let port = port.parse().ok().filter(|port| *port != 0)?;
            let host = match host.strip_prefix('[') {
                Some(rest) => {
                    let address = rest.strip_suffix(']')?;
                    address.parse::<std::net::Ipv6Addr>().ok()?;
                    address
                }
                None => host,
            };
            let is_name = |c: char| c.is_ascii_alphanumeric() || "-._".contains(c);
            let fine = !host.is_empty() && (text.starts_with('[') || host.chars().all(is_name));
            fine.then(|| Self {
                host: host.into(),
                port,
            })
        };
        parse().ok_or_else(|| format!("{text:?} is not like \"192.168.0.2:6466\""))
    }
}

impl std::fmt::Display for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

impl Default for Remote {
    fn default() -> Self {
        Self {
            enabled: true,
            port: 8080,
            address: None,
            hosts: vec!["telka.local".into()],
            youtube_app: None,
            twitch_app: None,
            input_app: None,
            system_relay: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Player {
    pub command: String,
    pub args: Vec<String>,
    /// Android: open videos in another app. Elsewhere the player is always a program.
    #[serde(skip)]
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub external: bool,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            command: "mpv".into(),
            args: Vec::new(),
            external: false,
        }
    }
}

/// Reads `player = "external"`, `player = "builtin"` or a `[player]` table.
fn player<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Player, D::Error> {
    struct Visitor;

    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Player;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("\"builtin\", \"external\" or a [player] table")
        }

        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Player, E> {
            let external = match value {
                "external" => true,
                "builtin" if cfg!(target_os = "android") => false,
                "builtin" => return Err(E::custom("the built-in player only works on Android")),
                _ => return Err(E::invalid_value(serde::de::Unexpected::Str(value), &self)),
            };
            Ok(Player {
                external,
                ..Player::default()
            })
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Player, A::Error> {
            Player::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_any(Visitor)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub name: String,
    #[serde(rename = "tile", default)]
    pub tiles: Vec<Tile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Tile {
    Command {
        title: String,
        command: String,
        #[serde(default)]
        args: Vec<String>,
    },
    Library {
        title: String,
        path: PathBuf,
    },
    /// An installed Android app.
    App {
        title: String,
        package: String,
    },
    /// A TV input such as an HDMI port. See `tv_input::choose` for how it is found.
    Input {
        title: String,
        /// The input's Android ID.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<String>,
        /// The number of the HDMI port, from 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u8>,
    },
    /// The system settings.
    Settings {
        #[serde(default = "settings_title")]
        title: String,
    },
    /// Opens the grid of all other installed apps.
    Apps {
        #[serde(default = "apps_title")]
        title: String,
    },
}

fn settings_title() -> String {
    "Settings".into()
}

fn apps_title() -> String {
    "All apps".into()
}

impl Tile {
    pub fn title(&self) -> &str {
        match self {
            Tile::Command { title, .. }
            | Tile::Library { title, .. }
            | Tile::App { title, .. }
            | Tile::Input { title, .. }
            | Tile::Settings { title }
            | Tile::Apps { title } => title,
        }
    }
}

impl Config {
    fn parse(text: &str, home: Option<&Path>) -> Result<Self, String> {
        let mut config: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        // An empty row could never take focus.
        config.sections.retain(|section| !section.tiles.is_empty());
        if config.sections.is_empty() && !cfg!(target_os = "android") {
            return Err("no tiles are configured".into());
        }
        for tile in config.sections.iter_mut().flat_map(|s| &mut s.tiles) {
            match tile {
                Tile::Library { path, .. } => *path = expand_home(path, home),
                Tile::Command { command, args, .. } => expand_command(command, args, home),
                Tile::App { .. }
                | Tile::Input { .. }
                | Tile::Settings { .. }
                | Tile::Apps { .. } => {}
            }
        }
        expand_command(&mut config.player.command, &mut config.player.args, home);
        Ok(config)
    }

    /// Adds the tiles for all apps and the settings if the config has none, in a row "More".
    /// Without them nobody could open other apps, or change the launcher back.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn add_system_tiles(&mut self) {
        let has = |wanted: fn(&Tile) -> bool| {
            let mut tiles = self.sections.iter().flat_map(|s| &s.tiles);
            tiles.any(wanted)
        };
        let mut added = Vec::new();
        if !has(|tile| matches!(tile, Tile::Settings { .. })) {
            added.push(Tile::Settings {
                title: settings_title(),
            });
        }
        if !has(|tile| matches!(tile, Tile::Apps { .. })) {
            added.push(Tile::Apps {
                title: apps_title(),
            });
        }
        if !added.is_empty() {
            self.sections.push(Section {
                name: "More".into(),
                tiles: added,
            });
        }
    }

    fn builtin(home: Option<&Path>) -> Self {
        Self::parse(DEFAULT_CONFIG, home).expect("the built-in config is valid")
    }

    /// Loads the user's config. A broken file yields the default and a message to show,
    /// because a TV has no terminal on which to read an error.
    #[cfg(not(target_os = "android"))]
    pub fn load() -> (Self, Option<String>) {
        let home = std::env::home_dir();
        let Some(path) = config_path(std::env::var_os("XDG_CONFIG_HOME"), home.as_deref()) else {
            return (Self::builtin(None), None);
        };
        Self::load_from(&path, home.as_deref())
    }

    pub fn load_from(path: &Path, home: Option<&Path>) -> (Self, Option<String>) {
        let error = match std::fs::read_to_string(path) {
            Ok(text) => match Self::parse(&text, home) {
                Ok(config) => return (config, None),
                Err(e) => e,
            },
            Err(e) if e.kind() == ErrorKind::NotFound => return (Self::builtin(home), None),
            Err(e) => e.to_string(),
        };
        let message = format!("Using the default config. {}: {error}", path.display());
        (Self::builtin(home), Some(message))
    }
}

/// The XDG spec says relative and empty values must be ignored.
#[cfg(not(target_os = "android"))]
fn config_path(xdg_config_home: Option<OsString>, home: Option<&Path>) -> Option<PathBuf> {
    xdg_config_home
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| home.join(".config")))
        .map(|dir| dir.join("telka/config.toml"))
}

fn expand_home(path: &Path, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) if rest.as_os_str().is_empty() => home.to_path_buf(),
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_path_buf(),
    }
}

/// As in a shell, only a leading `~` counts, so `--dir=~/x` stays as it is.
fn expand_command(command: &mut String, args: &mut [String], home: Option<&Path>) {
    for word in std::iter::once(command).chain(args) {
        // A home directory that is not UTF-8 cannot be written into a string.
        if let Some(expanded) = expand_home(Path::new(word), home).to_str()
            && word.starts_with('~')
        {
            *word = expanded.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/tv";

    fn parse(text: &str) -> Result<Config, String> {
        Config::parse(text, Some(Path::new(HOME)))
    }

    #[test]
    fn builtin_config_is_valid() {
        let config = Config::builtin(Some(Path::new(HOME)));
        assert_eq!(config.sections[0].name, "Apps");
        assert_eq!(config.player, Player::default());
    }

    #[test]
    fn parses_both_tile_kinds_and_expands_home() {
        let config = parse(
            r#"
            [player]
            args = ["--hwdec=auto"]
            [[section]]
            name = "All"
            [[section.tile]]
            kind = "command"
            title = "Web"
            command = "firefox"
            [[section.tile]]
            kind = "library"
            title = "Films"
            path = "~/films"
            "#,
        )
        .unwrap();
        assert_eq!(config.player.command, "mpv");
        assert_eq!(config.player.args, ["--hwdec=auto"]);
        assert_eq!(
            config.sections[0].tiles,
            [
                Tile::Command {
                    title: "Web".into(),
                    command: "firefox".into(),
                    args: vec![]
                },
                Tile::Library {
                    title: "Films".into(),
                    path: "/home/tv/films".into()
                },
            ]
        );
    }

    #[test]
    fn expands_home_in_commands_and_the_player() {
        let text = r#"
            [player]
            command = "~/bin/mpv"
            args = ["--fs", "~/a/b", "--x=~/c", "~other/d", "~"]
            [[section]]
            name = "All"
            [[section.tile]]
            kind = "command"
            title = "Web"
            command = "~/bin/web"
            args = ["-c", "~/web.conf"]
            "#;
        let config = parse(text).unwrap();
        assert_eq!(config.player.command, "/home/tv/bin/mpv");
        assert_eq!(
            config.player.args,
            ["--fs", "/home/tv/a/b", "--x=~/c", "~other/d", "/home/tv"]
        );
        let web = Tile::Command {
            title: "Web".into(),
            command: "/home/tv/bin/web".into(),
            args: vec!["-c".into(), "/home/tv/web.conf".into()],
        };
        assert_eq!(config.sections[0].tiles, [web]);
        let config = Config::parse(text, None).unwrap();
        assert_eq!(config.player.command, "~/bin/mpv");
    }

    #[test]
    fn the_player_is_a_word_or_a_table() {
        let tile =
            "[[section]]\nname='A'\n[[section.tile]]\nkind='library'\ntitle='T'\npath='/t'\n";
        let with = |player: &str| parse(&format!("{player}\n{tile}")).map(|c| c.player);
        assert!(with("player = 'external'").unwrap().external);
        assert!(!with("[player]\ncommand = 'vlc'").unwrap().external);
        assert!(with("player = 'mpv'").unwrap_err().contains("external"));
        assert!(
            with("[player]\ncomand = 'vlc'")
                .unwrap_err()
                .contains("comand")
        );
    }

    #[test]
    fn drops_empty_sections_and_rejects_a_config_without_tiles() {
        let tile = "[[section.tile]]\nkind='library'\ntitle='T'\npath='/t'\n";
        let config = parse(&format!(
            "[[section]]\nname='A'\n[[section]]\nname='B'\n{tile}"
        ))
        .unwrap();
        assert_eq!(config.sections.len(), 1);
        assert_eq!(config.sections[0].name, "B");
        assert!(parse("[[section]]\nname='A'\n").is_err());
    }

    #[test]
    fn rejects_typos_and_unknown_kinds() {
        let with = |tile: &str| parse(&format!("[[section]]\nname='A'\n[[section.tile]]\n{tile}"));
        assert!(with("kind='library'\ntitle='T'\npath='/t'\n").is_ok());
        assert!(with("kind='library'\ntitle='T'\npath='/t'\nptah='/x'\n").is_err());
        assert!(with("kind='game'\ntitle='T'\n").is_err());
    }

    #[test]
    fn parses_app_tiles() {
        let text =
            "[[section]]\nname='A'\n[[section.tile]]\nkind='app'\ntitle='T'\npackage='org.t'\n";
        let tile = Tile::App {
            title: "T".into(),
            package: "org.t".into(),
        };
        assert_eq!(parse(text).unwrap().sections[0].tiles, [tile]);
    }

    #[test]
    fn parses_inputs_settings_and_all_apps() {
        let text = "[[section]]\nname='A'
            [[section.tile]]\nkind='input'\ntitle='PlayStation 5'\ninput='tv/.Hdmi/HDMI100004'\nport=1
            [[section.tile]]\nkind='input'\ntitle='HDMI 2'\nport=2
            [[section.tile]]\nkind='settings'
            [[section.tile]]\nkind='apps'\ntitle='Vše'\n";
        let tiles = [
            Tile::Input {
                title: "PlayStation 5".into(),
                input: Some("tv/.Hdmi/HDMI100004".into()),
                port: Some(1),
            },
            Tile::Input {
                title: "HDMI 2".into(),
                input: None,
                port: Some(2),
            },
            Tile::Settings {
                title: "Settings".into(),
            },
            Tile::Apps {
                title: "Vše".into(),
            },
        ];
        assert_eq!(parse(text).unwrap().sections[0].tiles, tiles);
        assert!(parse(&text.replace("port=2", "prot=2")).is_err());
        assert!(parse(&text.replace("port=2", "port=-2")).is_err());
    }

    #[test]
    fn the_configs_for_android_tv_are_valid_and_complete() {
        for (text, hide_missing) in [
            (ANDROID_CONFIG, true),
            (include_str!("../config.tv.toml"), false),
        ] {
            let mut config = parse(text).unwrap();
            assert_eq!(config.hide_missing, hide_missing);
            assert_eq!(config.sections.len(), 2);
            let before = config.clone();
            config.add_system_tiles();
            assert_eq!(config, before);
        }
        let config = parse(include_str!("../config.tv.toml")).unwrap();
        let titles = |row: usize| -> Vec<&str> {
            let tiles = config.sections[row].tiles.iter();
            tiles.map(Tile::title).collect()
        };
        assert_eq!(
            titles(0),
            ["PlayStation 5", "YouTube", "Spotify", "Twitch", "Kick"]
        );
        assert_eq!(
            titles(1),
            [
                "YouTube (classic)",
                "Netflix",
                "Jellyfin",
                "HBO Max",
                "Apple TV",
                "Prime Video",
                "Settings",
                "All apps"
            ]
        );
        assert_eq!(config.hidden, ["com.mstar.netflixobserver"]);
        let remote = Remote {
            address: Some("https://telka.example.com".into()),
            hosts: vec!["telka.local".into(), "telka.example.com".into()],
            system_relay: Some(Relay {
                host: "192.168.0.2".into(),
                port: 6466,
            }),
            ..Remote::default()
        };
        assert_eq!(config.remote, remote);
    }

    #[test]
    fn settings_and_all_apps_cannot_be_lost() {
        let app = "[[section]]\nname='A'\n[[section.tile]]\nkind='app'\ntitle='T'\npackage='t'\n";
        let mut config = parse(app).unwrap();
        config.add_system_tiles();
        assert_eq!(config.sections[1].name, "More");
        assert_eq!(config.sections[1].tiles.len(), 2);

        let mut config = parse(&format!("{app}[[section.tile]]\nkind='settings'\n")).unwrap();
        config.add_system_tiles();
        assert_eq!(
            config.sections[1].tiles,
            [Tile::Apps {
                title: "All apps".into()
            }]
        );
    }

    #[test]
    fn parses_the_remote_and_hidden_apps() {
        let tile = "[[section]]\nname='A'\n[[section.tile]]\nkind='app'\ntitle='T'\npackage='t'\n";
        assert_eq!(parse(tile).unwrap().remote, Remote::default());
        let text = format!("hidden = ['a.b']\n[remote]\nport = 9000\nyoutube_app = 'y'\n{tile}");
        let config = parse(&text).unwrap();
        assert_eq!(config.hidden, ["a.b"]);
        assert!(config.remote.enabled);
        assert_eq!(config.remote.port, 9000);
        assert_eq!(config.remote.hosts, ["telka.local"]);
        assert_eq!(config.remote.address, None);
        assert_eq!(config.remote.youtube_app.as_deref(), Some("y"));
        let text = format!("[remote]\naddress = 'http://tv.lan'\nhosts = ['tv.lan']\n{tile}");
        let remote = parse(&text).unwrap().remote;
        assert_eq!(remote.address.as_deref(), Some("http://tv.lan"));
        assert_eq!(remote.hosts, ["tv.lan"]);
        assert_eq!(remote.system_relay, None);
    }

    #[test]
    fn parses_the_address_of_the_relay() {
        let relay = |value: &str| {
            let app = "[[section]]\nname='A'\n[[section.tile]]\nkind='apps'\n";
            parse(&format!("[remote]\nsystem_relay = '{value}'\n{app}"))
                .map(|config| config.remote.system_relay.unwrap())
        };
        for (value, host) in [
            ("192.168.0.2:6466", "192.168.0.2"),
            ("pi.lan:7000", "pi.lan"),
            ("[fd00::2]:6466", "fd00::2"),
        ] {
            let relay = relay(value).unwrap();
            assert_eq!(relay.host, host);
            assert_eq!(relay.to_string(), value);
        }
        for wrong in [
            "",
            "pi.lan",
            "pi.lan:",
            ":6466",
            "pi.lan:0",
            "pi.lan:70000",
            "fd00::2:6466",
            "[pi.lan]:6466",
            "[fd00::2:6466",
            "tcp://pi.lan:6466",
            "pi lan:6466",
        ] {
            let error = relay(wrong).unwrap_err();
            assert!(error.contains("192.168.0.2:6466"), "{wrong}: {error}");
        }
    }

    #[test]
    fn config_path_prefers_an_absolute_xdg_dir() {
        let home = Some(Path::new(HOME));
        let fallback = Some(PathBuf::from("/home/tv/.config/telka/config.toml"));
        assert_eq!(
            config_path(Some("/etc/xdg".into()), home),
            Some("/etc/xdg/telka/config.toml".into())
        );
        assert_eq!(config_path(Some("".into()), home), fallback);
        assert_eq!(config_path(None, home), fallback);
        assert_eq!(config_path(None, None), None);
    }

    #[test]
    fn missing_file_is_silent_but_a_broken_one_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(Config::load_from(&path, None).1, None);
        std::fs::write(&path, "nonsense").unwrap();
        let (config, error) = Config::load_from(&path, None);
        assert_eq!(config, Config::builtin(None));
        assert!(error.unwrap().contains("config.toml"));
    }
}
