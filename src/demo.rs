//! Debug builds only: fills the UI with the apps of a pretend TV, and can press keys
//! and save screenshots by itself. See `demo/README.md`.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::time::Duration;

use slint::{ComponentHandle, Image, Timer};

use crate::brand;
use crate::catalog::{Catalog, Prefs};
use crate::config::Tile;
use crate::input::Action;
use crate::library;
use crate::ui::{self, Glyph, Shell, with_shell};

#[derive(Default)]
pub struct Demo {
    installed: HashMap<String, Image>,
}

impl Demo {
    pub fn picture(&self, tile: &Tile) -> Image {
        match tile {
            Tile::App { package, .. } if brand::of(tile).glyph == Glyph::Letter => {
                self.installed.get(package).cloned().unwrap_or_default()
            }
            _ => Image::default(),
        }
    }

    pub fn is_missing(&self, tile: &Tile) -> bool {
        matches!(tile, Tile::App { package, .. }
            if !self.installed.is_empty() && !self.installed.contains_key(package))
    }
}

/// Does nothing unless `TELKA_DEMO` is set to a directory.
pub fn start(shell: &mut Shell) {
    let Some(dir) = std::env::var_os("TELKA_DEMO") else {
        return;
    };
    let dir = Path::new(&dir);
    let list = std::fs::read_to_string(dir.join("apps.txt")).expect("apps.txt in the demo folder");
    let mut apps = Vec::new();
    for (package, title) in list.lines().filter_map(|line| line.split_once('\t')) {
        // Those with a glyph need no icon.
        let file = dir.join(format!("{package}.png"));
        let picture = file
            .exists()
            .then(|| Image::load_from_path(&file).ok().map(gray))
            .flatten();
        let installed = &mut shell.demo.installed;
        installed.insert(package.into(), picture.unwrap_or_default());
        apps.push(Tile::App {
            title: title.into(),
            package: package.into(),
        });
    }
    apps.sort_by(|a, b| library::natural_cmp(a.title(), b.title()));
    let catalog = Catalog::new(apps, shell.nav.sections(), vec![], Prefs::default());
    shell.nav.set_apps(catalog.grid());
    shell.show_rows();
    if let Ok(script) = std::env::var("TELKA_DEMO_KEYS") {
        let steps = script.split_whitespace().map(str::to_owned).collect();
        Timer::single_shot(Duration::from_millis(100), move || step(steps));
    }
}

fn gray(picture: Image) -> Image {
    let Some(mut pixels) = picture.to_rgba8_premultiplied() else {
        return picture;
    };
    brand::remove_colour(pixels.make_mut_bytes());
    Image::from_rgba8_premultiplied(pixels)
}

/// `right`, `ok` and so on press a key, a number waits that many milliseconds, `notice` shows a
/// message, `address` and `code` show what the phone remote does, `quit` ends, and anything else is the file to save a screenshot to, as PPM.
fn step(mut steps: VecDeque<String>) {
    let Some(word) = steps.pop_front() else {
        return;
    };
    let mut wait = 0;
    match word.as_str() {
        "up" => ui::press(Action::Up, false),
        "down" => ui::press(Action::Down, false),
        "left" => ui::press(Action::Left, false),
        "right" => ui::press(Action::Right, false),
        "ok" => ui::press(Action::Select, false),
        "back" => ui::press(Action::Back, false),
        "home" => ui::press(Action::Home, false),
        "notice" => with_shell(|shell| {
            shell.nav.show_notice(
                "PlayStation 5 was not found. Check that it is connected and switched on.",
            );
        }),
        "address" => with_shell(|shell| shell.show_remote("", Some("http://192.168.0.50:8080"))),
        "code" => {
            with_shell(|shell| shell.show_remote("185939", Some("http://192.168.0.50:8080")));
        }
        "quit" => {
            let _ = slint::quit_event_loop();
        }
        word => match word.parse() {
            Ok(time) => wait = time,
            Err(_) => with_shell(|shell| save(shell, Path::new(word))),
        },
    }
    Timer::single_shot(Duration::from_millis(wait), move || step(steps));
}

fn save(shell: &Shell, file: &Path) {
    let pixels = shell.window().window().take_snapshot();
    let pixels = pixels.expect("the renderer can take a screenshot");
    let mut ppm = format!("P6 {} {} 255\n", pixels.width(), pixels.height()).into_bytes();
    ppm.extend(pixels.as_slice().iter().flat_map(|p| [p.r, p.g, p.b]));
    std::fs::write(file, ppm).expect("the screenshot can be written");
}
