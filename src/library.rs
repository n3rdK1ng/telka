//! Listing the folders and videos in a directory.

use std::cmp::Ordering;
use std::path::Path;

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const VIDEO_EXTENSIONS: &[&str] = &["mkv", "mp4", "avi", "mov", "webm", "m4v"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: std::path::PathBuf,
    pub is_dir: bool,
}

/// Folders first, then videos, each in natural order. Hidden and unreadable entries are skipped.
pub fn scan(dir: &Path) -> Result<Vec<Entry>, String> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("Cannot open {}: {e}", dir.display()))?;
    let mut found: Vec<Entry> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            // Follows symlinks, unlike `DirEntry::file_type`.
            let is_dir = std::fs::metadata(&path).ok()?.is_dir();
            (is_dir || is_video(&path)).then_some(Entry { name, path, is_dir })
        })
        .collect();
    found.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    Ok(found)
}

fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| VIDEO_EXTENSIONS.iter().any(|v| ext.eq_ignore_ascii_case(v)))
}

/// Czech alphabetical order, with digit runs compared as numbers: "Episode 2" before "Episode 10".
///
/// Case and accents only break ties, except in the letters that Czech sorts on their own:
/// č, ř, š and ž follow their plain letter, and ch follows h.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a_folded, b_folded) = (fold(a), fold(b));
    let (mut x, mut y) = (a_folded.as_str(), b_folded.as_str());
    loop {
        let (Some(cx), Some(cy)) = (x.chars().next(), y.chars().next()) else {
            // Equal apart from case, accents or leading zeros: fall back to a stable order.
            return x.len().cmp(&y.len()).then_with(|| a.cmp(b));
        };
        let order = if cx.is_ascii_digit() && cy.is_ascii_digit() {
            let (nx, ny) = (take_number(&mut x), take_number(&mut y));
            nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny))
        } else {
            x = &x[cx.len_utf8()..];
            y = &y[cy.len_utf8()..];
            cx.cmp(&cy)
        };
        if order.is_ne() {
            return order;
        }
    }
}

/// Follows a letter to sort it after all words with the plain letter. Greater than any letter.
const AFTER: char = char::MAX;

/// Lower case without accents. Decomposing also makes names written by macOS, which stores the
/// accent as a character of its own, equal to others.
fn fold(text: &str) -> String {
    const CARON: char = '\u{30c}';
    let mut folded = String::with_capacity(text.len());
    for c in text.to_lowercase().nfd() {
        match (folded.chars().next_back(), c) {
            (Some('c' | 'r' | 's' | 'z'), CARON) => folded.push(AFTER),
            (Some('c'), 'h') => {
                folded.pop();
                folded.extend(['h', AFTER]);
            }
            _ if is_combining_mark(c) => {}
            _ => folded.push(match c {
                'ł' => 'l',
                'đ' => 'd',
                'ø' => 'o',
                _ => c,
            }),
        }
    }
    folded
}

/// Splits the leading digits off `text` and returns them without leading zeros.
fn take_number<'a>(text: &mut &'a str) -> &'a str {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, rest) = text.split_at(end);
    *text = rest;
    number.trim_start_matches('0')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn lists_folders_then_videos_and_skips_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "b.MKV",
            "a.mp4",
            "notes.txt",
            ".hidden.mkv",
            "._a.mp4",
            "noext",
        ] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        for name in ["Zoo", "alps", ".git"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        let entries = scan(dir.path()).unwrap();
        let names: Vec<_> = entries
            .iter()
            .map(|e| (e.name.as_str(), e.is_dir))
            .collect();
        assert_eq!(
            names,
            [
                ("alps", true),
                ("Zoo", true),
                ("a.mp4", false),
                ("b.MKV", false)
            ]
        );
        assert_eq!(entries[2].path, dir.path().join("a.mp4"));
    }

    #[test]
    #[cfg(unix)]
    fn follows_symlinks_and_skips_broken_ones() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("real")).unwrap();
        symlink(dir.path().join("real"), dir.path().join("link")).unwrap();
        symlink(dir.path().join("gone"), dir.path().join("broken.mkv")).unwrap();
        let entries = scan(dir.path()).unwrap();
        let names: Vec<_> = entries
            .iter()
            .map(|e| (e.name.as_str(), e.is_dir))
            .collect();
        assert_eq!(names, [("link", true), ("real", true)]);
    }

    #[test]
    fn missing_directory_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(scan(&dir.path().join("nope")).unwrap_err().contains("nope"));
    }

    #[test]
    fn sorts_naturally() {
        assert_sorted(&["a", "E1", "e01", "e2", "E2 a", "E2 b", "E10", "Žena"]);
        // Longer than any integer type.
        assert!(natural_cmp("99999999999999999999998", "99999999999999999999999").is_lt());
    }

    /// Checks every pair, so that the order is also proven to be consistent.
    fn assert_sorted(names: &[&str]) {
        for (i, a) in names.iter().enumerate() {
            for (j, b) in names.iter().enumerate() {
                assert_eq!(natural_cmp(a, b), i.cmp(&j), "{a} and {b}");
            }
        }
    }

    #[test]
    fn sorts_czech_letters_where_a_czech_reader_expects_them() {
        assert_sorted(&[
            "Amélie",
            "Cesta",
            "Cyril",
            "Čelisti",
            "Ďábel",
            "Dům",
            "Ela",
            "Éra",
            "Hvězda",
            "Chata",
            "Interstellar",
            "Rys",
            "Řeka",
            "Sůl",
            "Šakal",
            "Tma",
            "Úsvit",
            "Zuzana",
            "Žena",
            "Život",
        ]);
    }

    #[test]
    fn accents_break_ties_only() {
        assert_sorted(&["Byt", "Být", "Byt 2"]);
        // The second name is decomposed, as macOS writes it.
        assert_sorted(&["Cz", "C\u{30c}a", "Čb", "D"]);
    }
}
