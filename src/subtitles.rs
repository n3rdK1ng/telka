//! Finding and decoding subtitle files next to a video.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Larger files are not subtitles.
const MAX_SIZE: u64 = 4 << 20;

/// The upper half of Windows-1250. The five unused codes become U+FFFD.
const WINDOWS_1250: &str = "\
€\u{fffd}‚\u{fffd}„…†‡\u{fffd}‰Š‹ŚŤŽŹ\u{fffd}‘’“”•–—\u{fffd}™š›śťžź\
\u{a0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{ad}®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľż\
ŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢß\
ŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";

#[derive(Debug, PartialEq)]
pub struct Subtitles {
    /// What the file name has between the video's name and `.srt`, like "cs". Often empty.
    pub tag: String,
    /// The contents, still in SubRip format.
    pub text: String,
}

/// Reads `Film.srt` and `Film.<tag>.srt` for `Film.mkv`, the plain one first.
pub fn find(video: &Path) -> Vec<Subtitles> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem()) else {
        return vec![];
    };
    let stem = stem.to_string_lossy().to_lowercase();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut found: Vec<_> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_string_lossy().to_lowercase();
            let rest = name.strip_prefix(&stem)?.strip_suffix(".srt")?;
            let tag = match rest.strip_prefix('.') {
                Some(tag) => tag.to_owned(),
                None if rest.is_empty() => String::new(),
                None => return None,
            };
            let mut bytes = Vec::new();
            let mut file = File::open(&path).ok()?;
            if file.metadata().ok()?.len() > MAX_SIZE {
                return None;
            }
            file.read_to_end(&mut bytes).ok()?;
            let text = decode(&bytes);
            Some(Subtitles { tag, text })
        })
        .collect();
    found.sort_by(|a, b| a.tag.cmp(&b.tag));
    found
}

/// Text that is not valid UTF-8 is taken for Windows-1250, the usual encoding of Czech subtitles.
fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    let upper: Vec<char> = WINDOWS_1250.chars().collect();
    bytes
        .iter()
        .map(|&byte| match byte.checked_sub(0x80) {
            None => char::from(byte),
            Some(index) => upper[usize::from(index)],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_and_windows_1250() {
        assert_eq!(WINDOWS_1250.chars().count(), 128);
        assert_eq!(decode("Žluťoučký".as_bytes()), "Žluťoučký");
        assert_eq!(decode(b"\xef\xbb\xbfAhoj"), "Ahoj");
        // "Příliš žluťoučký kůň úpěl ďábelské ódy", as iconv writes it.
        let text =
            b"P\xf8\xedli\x9a \x9elu\x9dou\xe8k\xfd k\xf9\xf2 \xfap\xecl \xef\xe1belsk\xe9 \xf3dy";
        assert_eq!(decode(text), "Příliš žluťoučký kůň úpěl ďábelské ódy");
        assert_eq!(
            decode(b"\x8a\x8d\x8e\xc8\xd8\xcc\xd9\x84\x93\x85"),
            "ŠŤŽČŘĚŮ„“…"
        );
    }

    #[test]
    fn finds_files_with_the_name_of_the_video() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "Film.SRT",
            "film.cs.srt",
            "Film 2.srt",
            "Film.txt",
            "Film.mkv",
        ] {
            std::fs::write(dir.path().join(name), name).unwrap();
        }
        let found = find(&dir.path().join("Film.mkv"));
        let found: Vec<_> = found.iter().map(|s| (&*s.tag, &*s.text)).collect();
        assert_eq!(found, [("", "Film.SRT"), ("cs", "film.cs.srt")]);
        assert_eq!(find(&dir.path().join("Other.mkv")), []);
        assert_eq!(find(Path::new("/no/such/Film.mkv")), []);
    }
}
