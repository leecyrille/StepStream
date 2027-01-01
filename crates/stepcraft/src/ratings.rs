//! Players' own ratings of songs: the music out of 10, and the steps of the
//! level they played out of 10 (Lee, Jan 1 2027; docs/SPEC.md "Rate a song").
//!
//! They are kept in `<config>/ratings.jsonl`, one JSON object per saved
//! rating. Nothing is ever rewritten: a changed rating is a new line, and the
//! last one counts. They stay on this computer.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Format version of a [`Record`] line.
pub const VERSION: u32 = 1;
/// The best rating; the worst is 1.
pub const MAX: u8 = 10;

/// What a player thinks of a song and of the steps of one of its levels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rating {
    /// 1 to 10; `None`: not rated.
    pub music: Option<u8>,
    pub steps: Option<u8>,
}

/// One line of the file: a player's ratings as they stood when saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub v: u32,
    /// Unix seconds.
    pub time: u64,
    pub profile: String,
    /// The song's id: its folder, `Pack/Song`.
    pub song: String,
    pub title: String,
    pub artist: String,
    pub pack: String,
    /// `dance-single` or `dance-double`.
    pub style: String,
    /// The slot as simfiles name it (`Hard`, `Challenge`).
    pub difficulty: String,
    /// The level's name as players see it (`Expert`).
    pub level: String,
    pub meter: i32,
    /// The song ended on a level with this meter: dropped after a fail, or
    /// changed on the pause card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_on: Option<i32>,
    /// [`stepcraft_chart::ChartHashes::steps`]: the steps that were rated.
    pub steps_hash: String,
    #[serde(flatten)]
    pub rating: Rating,
    /// How it was played, 0 to 100.
    pub percent: f64,
    pub failed: bool,
    pub song_speed: f64,
    /// Watched, not played.
    pub autoplay: bool,
}

/// All ratings on this computer.
#[derive(Debug, Default)]
pub struct Ratings {
    file: PathBuf,
    /// By profile and song.
    music: HashMap<(String, String), u8>,
    /// By profile, song and steps hash.
    steps: HashMap<(String, String, String), u8>,
}

impl Ratings {
    /// Reads `<config>/ratings.jsonl`; a line that can't be read is left alone.
    pub fn open(config_dir: &Path) -> Self {
        let mut all = Ratings {
            file: config_dir.join("ratings.jsonl"),
            ..Ratings::default()
        };
        let text = match std::fs::read(&all.file) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("{}: {e}", all.file.display());
                }
                return all;
            }
        };
        for (i, line) in text.lines().enumerate().filter(|(_, l)| !l.is_empty()) {
            match serde_json::from_str::<Record>(line) {
                Ok(r) => all.keep(&r),
                Err(e) => log::warn!("{} line {}: {e}", all.file.display(), i + 1),
            }
        }
        all
    }

    fn keep(&mut self, r: &Record) {
        if let Some(n) = r.rating.music {
            let key = (r.profile.clone(), r.song.clone());
            self.music.insert(key, n);
        }
        if let Some(n) = r.rating.steps {
            let key = (r.profile.clone(), r.song.clone(), r.steps_hash.clone());
            self.steps.insert(key, n);
        }
    }

    /// What `profile` said about `song` and its level with these steps.
    pub fn of(&self, profile: &str, song: &str, steps_hash: &str) -> Rating {
        let (profile, song) = (profile.to_string(), song.to_string());
        Rating {
            steps: self
                .steps
                .get(&(profile.clone(), song.clone(), steps_hash.to_string()))
                .copied(),
            music: self.music.get(&(profile, song)).copied(),
        }
    }

    /// Adds a line to the file.
    pub fn save(&mut self, r: &Record) -> std::io::Result<()> {
        let mut line = serde_json::to_string(r).map_err(std::io::Error::other)?;
        line.push('\n');
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)?
            .write_all(line.as_bytes())?;
        self.keep(r);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(profile: &str, steps_hash: &str, music: Option<u8>, steps: Option<u8>) -> Record {
        Record {
            v: VERSION,
            time: 1,
            profile: profile.into(),
            song: "Blind/Song A".into(),
            title: "Song".into(),
            artist: String::new(),
            pack: "Blind".into(),
            style: "dance-single".into(),
            difficulty: "Hard".into(),
            level: "Hard".into(),
            meter: 8,
            finished_on: None,
            steps_hash: steps_hash.into(),
            rating: Rating { music, steps },
            percent: 81.25,
            failed: false,
            song_speed: 1.0,
            autoplay: false,
        }
    }

    #[test]
    fn the_last_rating_counts_and_no_line_is_lost() {
        let dir = tempfile::tempdir().unwrap();
        let mut all = Ratings::open(dir.path());
        all.save(&record("Lee", "s1:a", Some(8), Some(3))).unwrap();
        all.save(&record("Lee", "s1:a", Some(8), Some(6))).unwrap();
        // Another level: the music is the song's, the steps are the level's.
        all.save(&record("Lee", "s1:b", Some(9), None)).unwrap();
        let file = dir.path().join("ratings.jsonl");
        let mut text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text.lines().count(), 3);
        assert!(text.contains(r#""music":8,"steps":6"#), "{text}");
        // A broken line costs only itself.
        text.insert_str(0, "{\"v\":1,\n");
        std::fs::write(&file, text).unwrap();
        for all in [all, Ratings::open(dir.path())] {
            let of = |who, steps| {
                let r = all.of(who, "Blind/Song A", steps);
                (r.music, r.steps)
            };
            assert_eq!(of("Lee", "s1:a"), (Some(9), Some(6)));
            assert_eq!(of("Lee", "s1:b"), (Some(9), None));
            assert_eq!(of("Kids", "s1:a"), (None, None));
        }
    }
}
