//! Where each video was left, and which ones have been watched.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The least recently played videos beyond this many are forgotten.
const LIMIT: usize = 1000;
/// Leaving a video earlier than this is not worth a question the next time.
const MIN_RESUME_MS: u64 = 10_000;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct History {
    /// The last played one is last.
    #[serde(default, rename = "video")]
    videos: Vec<Video>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Video {
    path: PathBuf,
    /// 0 if there is nothing to resume.
    position_ms: u64,
    duration_ms: u64,
    watched: bool,
}

/// What a folder shows next to a video.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mark {
    pub watched: bool,
    /// How much has been played, from 0 to 1. 0 if there is nothing to resume.
    pub progress: f32,
}

impl History {
    pub fn load(file: &Path) -> Self {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        toml::from_str(&text).unwrap_or_default()
    }

    /// Replaces the file in one step, because a TV may lose power at any time.
    pub fn save(&self, file: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        let new = file.with_extension("new");
        std::fs::write(&new, text)
            .and_then(|()| std::fs::rename(&new, file))
            .map_err(|e| e.to_string())
    }

    fn find(&self, path: &Path) -> Option<&Video> {
        // Comparing paths by component would be slow.
        let path = path.as_os_str();
        self.videos.iter().find(|v| v.path.as_os_str() == path)
    }

    pub fn resume_ms(&self, path: &Path) -> Option<u64> {
        let position = self.find(path)?.position_ms;
        (position > 0).then_some(position)
    }

    pub fn mark(&self, path: &Path) -> Mark {
        let Some(video) = self.find(path) else {
            return Mark::default();
        };
        Mark {
            watched: video.watched,
            progress: video.position_ms as f32 / video.duration_ms.max(1) as f32,
        }
    }

    /// Remembers where a video was left. The credits, its last twentieth, count as watched.
    pub fn record(&mut self, path: &Path, position_ms: u64, duration_ms: u64) {
        // Without a duration the video never started.
        if duration_ms == 0 {
            return;
        }
        let old = self.videos.iter().position(|v| v.path == path);
        let old = old.map(|index| self.videos.remove(index));
        let finished = position_ms >= duration_ms - duration_ms / 20;
        let keep = !finished && position_ms >= MIN_RESUME_MS;
        let watched = finished || old.is_some_and(|video| video.watched);
        if keep || watched {
            self.videos.push(Video {
                path: path.into(),
                position_ms: if keep { position_ms } else { 0 },
                duration_ms,
                watched,
            });
            if self.videos.len() > LIMIT {
                self.videos.remove(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: u64 = 60_000;

    fn mark(watched: bool, progress: f32) -> Mark {
        Mark { watched, progress }
    }

    #[test]
    fn remembers_the_position_until_the_video_is_finished() {
        let film = Path::new("/film.mkv");
        let mut history = History::default();
        assert_eq!(history.resume_ms(film), None);
        history.record(film, 25 * MINUTE, 100 * MINUTE);
        assert_eq!(history.resume_ms(film), Some(25 * MINUTE));
        assert_eq!(history.mark(film), mark(false, 0.25));

        history.record(film, 95 * MINUTE, 100 * MINUTE);
        assert_eq!(history.resume_ms(film), None);
        assert_eq!(history.mark(film), mark(true, 0.0));

        // Watching it again does not make it unwatched.
        history.record(film, 50 * MINUTE, 100 * MINUTE);
        assert_eq!(history.mark(film), mark(true, 0.5));
        assert_eq!(history.videos.len(), 1);
    }

    #[test]
    fn a_short_look_leaves_no_trace() {
        let film = Path::new("/film.mkv");
        let mut history = History::default();
        history.record(film, 9_000, 100 * MINUTE);
        history.record(film, 0, 0);
        assert!(history.videos.is_empty());
        // Going back to the beginning discards the old position.
        history.record(film, MINUTE, 100 * MINUTE);
        history.record(film, 0, 100 * MINUTE);
        assert_eq!(history.resume_ms(film), None);
    }

    #[test]
    fn survives_a_restart_and_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("history.toml");
        assert!(History::load(&file).videos.is_empty());
        let mut history = History::default();
        history.record(Path::new("/Žena a \"pes\".mkv"), MINUTE, 2 * MINUTE);
        history.save(&file).unwrap();
        let loaded = History::load(&file);
        assert_eq!(
            loaded.resume_ms(Path::new("/Žena a \"pes\".mkv")),
            Some(MINUTE)
        );
        std::fs::write(&file, "nonsense").unwrap();
        assert!(History::load(&file).videos.is_empty());
    }

    #[test]
    fn forgets_the_least_recently_played() {
        let mut history = History::default();
        let path = |i: usize| PathBuf::from(format!("/{i}.mkv"));
        for i in 0..LIMIT {
            history.record(&path(i), MINUTE, 2 * MINUTE);
        }
        history.record(&path(0), MINUTE, 2 * MINUTE);
        history.record(&path(LIMIT), MINUTE, 2 * MINUTE);
        assert!(history.resume_ms(&path(0)).is_some());
        assert!(history.resume_ms(&path(1)).is_none());
        assert!(history.resume_ms(&path(2)).is_some());
    }
}
