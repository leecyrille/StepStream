//! What was found, kept in `<config>/song-timing.json`. Song files are never
//! changed: the game corrects a chart as it loads it, so turning the fixes
//! off undoes them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::check::{Check, Fix, Verdict, ALGORITHM_VERSION};

/// File name inside the config directory.
pub const FILE: &str = "song-timing.json";

/// One checked song.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Song id (`Pack/Song`), for people reading the file.
    pub song: String,
    /// Size of the audio file checked: another file needs another check.
    pub audio_bytes: u64,
    /// [`version`] it was checked with.
    pub version: u32,
    #[serde(flatten)]
    pub check: Check,
}

/// Every checked song by simfile hash, and whether the fixes are in use.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SongTiming {
    /// Use the corrections when songs are played.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub songs: BTreeMap<String, Entry>,
}

/// MP3s start 25 to 50 ms later than they did in version 1 (StepMania's way).
const MP3_VERSION: u32 = 2;

fn is_mp3(music: &Path) -> bool {
    music
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp3"))
}

/// The version of a check of this file made now.
pub fn version(music: &Path) -> u32 {
    if is_mp3(music) {
        ALGORITHM_VERSION.max(MP3_VERSION)
    } else {
        ALGORITHM_VERSION
    }
}

/// Songs per verdict.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub on_time: usize,
    pub offset: usize,
    pub tempo: usize,
    pub varies: usize,
    pub unclear: usize,
}

impl Counts {
    pub fn add(&mut self, v: Verdict) {
        *match v {
            Verdict::OnTime => &mut self.on_time,
            Verdict::Offset => &mut self.offset,
            Verdict::Tempo => &mut self.tempo,
            Verdict::Varies => &mut self.varies,
            Verdict::Unclear => &mut self.unclear,
        } += 1;
    }

    /// Songs with a correction.
    pub fn fixable(&self) -> usize {
        self.offset + self.tempo
    }

    pub fn total(&self) -> usize {
        self.on_time + self.fixable() + self.varies + self.unclear
    }
}

impl SongTiming {
    pub fn path(config_dir: &Path) -> PathBuf {
        config_dir.join(FILE)
    }

    /// Reads the file; a missing one is empty.
    pub fn load(config_dir: &Path) -> Result<Self, String> {
        let path = Self::path(config_dir);
        match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Writes the file (to a temporary one first, then renamed over it).
    pub fn save(&self, config_dir: &Path) -> Result<(), String> {
        let path = Self::path(config_dir);
        let tmp = config_dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(config_dir).map_err(err)?;
        std::fs::write(&tmp, text).map_err(err)?;
        std::fs::rename(&tmp, &path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            err(e)
        })
    }

    /// The song's entry, if this very chart file and audio were checked by
    /// the current version of the check.
    pub fn entry(&self, hash: &str, music: &Path, audio_bytes: u64) -> Option<&Entry> {
        self.songs
            .get(hash)
            .filter(|e| e.audio_bytes == audio_bytes && e.version == version(music))
    }

    /// The correction to play the song with, if any.
    pub fn fix(&self, hash: &str, music: &Path, audio_bytes: u64) -> Option<(Fix, &Check)> {
        if !self.enabled {
            return None;
        }
        // An older version's correction still beats none, unless the music
        // plays at another time now.
        let e = self
            .songs
            .get(hash)
            .filter(|e| e.audio_bytes == audio_bytes)
            .filter(|e| !is_mp3(music) || e.version >= MP3_VERSION)?;
        Some((e.check.fix?, &e.check))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_only_fixes_the_same_audio() {
        let dir = std::env::temp_dir().join(format!("sc-timing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(SongTiming::load(&dir).unwrap(), SongTiming::default());
        let mut t = SongTiming::default();
        let fix = Fix {
            shift: 0.03,
            stretch: 0.0,
        };
        t.songs.insert(
            "h".into(),
            Entry {
                song: "Pack/Song".into(),
                audio_bytes: 10,
                version: ALGORITHM_VERSION,
                check: Check {
                    verdict: Verdict::Offset,
                    lag_ms: 30.0,
                    drift_ms: 0.0,
                    fix: Some(fix),
                },
            },
        );
        let (opus, mp3) = (Path::new("a.opus"), Path::new("a.MP3"));
        assert!(t.fix("h", opus, 10).is_none(), "off until asked for");
        t.enabled = true;
        t.save(&dir).unwrap();
        let t = SongTiming::load(&dir).unwrap();
        assert_eq!(t.fix("h", opus, 10).unwrap().0, fix);
        assert!(t.fix("h", opus, 11).is_none() && t.fix("x", opus, 10).is_none());
        // Checked when MP3s still started too early.
        assert!(t.fix("h", mp3, 10).is_none() && t.entry("h", mp3, 10).is_none());
        assert!(t.entry("h", opus, 10).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
