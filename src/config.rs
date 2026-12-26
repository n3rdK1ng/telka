//! Loading and validating the TOML configuration.

#[cfg(not(target_os = "android"))]
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The example shipped in the repo doubles as the built-in default. On Android the list of
/// installed apps, which is always there, is enough.
const DEFAULT_CONFIG: &str = if cfg!(target_os = "android") {
    ""
} else {
    include_str!("../config.example.toml")
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub player: Player,
    #[serde(rename = "section", default)]
    pub sections: Vec<Section>,
    /// Packages of installed apps to leave out of the app row. Android only.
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
    /// Packages of the apps for pasted links and for TV inputs. Without them, known ones are used.
    pub youtube_app: Option<String>,
    pub twitch_app: Option<String>,
    pub input_app: Option<String>,
}

impl Default for Remote {
    fn default() -> Self {
        Self {
            enabled: true,
            port: 8080,
            youtube_app: None,
            twitch_app: None,
            input_app: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Player {
    pub command: String,
    pub args: Vec<String>,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            command: "mpv".into(),
            args: Vec::new(),
        }
    }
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
}

impl Tile {
    pub fn title(&self) -> &str {
        match self {
            Tile::Command { title, .. } | Tile::Library { title, .. } | Tile::App { title, .. } => {
                title
            }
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
                Tile::App { .. } => {}
            }
        }
        expand_command(&mut config.player.command, &mut config.player.args, home);
        Ok(config)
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
        .map(|dir| dir.join("hearth/config.toml"))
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
    fn parses_the_remote_and_hidden_apps() {
        let tile = "[[section]]\nname='A'\n[[section.tile]]\nkind='app'\ntitle='T'\npackage='t'\n";
        assert_eq!(parse(tile).unwrap().remote, Remote::default());
        let text = format!("hidden = ['a.b']\n[remote]\nport = 9000\nyoutube_app = 'y'\n{tile}");
        let config = parse(&text).unwrap();
        assert_eq!(config.hidden, ["a.b"]);
        assert!(config.remote.enabled);
        assert_eq!(config.remote.port, 9000);
        assert_eq!(config.remote.youtube_app.as_deref(), Some("y"));
    }

    #[test]
    fn config_path_prefers_an_absolute_xdg_dir() {
        let home = Some(Path::new(HOME));
        let fallback = Some(PathBuf::from("/home/tv/.config/hearth/config.toml"));
        assert_eq!(
            config_path(Some("/etc/xdg".into()), home),
            Some("/etc/xdg/hearth/config.toml".into())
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
