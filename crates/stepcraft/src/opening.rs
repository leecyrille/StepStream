//! Gets a song's file ready before the song opens.
//!
//! Opening a song needs its simfile, whether its music is there and what else
//! is in its folder. All of that is done on a thread while the song's preview
//! plays, because the picture stands still until it is done: reading the steps
//! of a big simfile (500 KB) takes 10 ms on a fast computer and several times
//! that on a Raspberry Pi, and the disk may be slow or busy.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use stepcraft_chart::{hash_song_file, load_song_file, ChartError, ChartHashes, Song};

use crate::library::SongMeta;
use crate::net::{task, Task};
use crate::screens::gameplay::playable_music;

/// What a song needs from its folder to open.
pub struct Opened {
    /// The simfile, with the presets in the song's folder.
    pub song: Result<Song, ChartError>,
    /// The name of each chart's steps as they are in the simfile (empty if it
    /// couldn't be read again).
    pub hashes: Vec<ChartHashes>,
    /// The music file, or why there is none to play.
    pub music: Result<PathBuf, String>,
    /// How big the music file is.
    pub music_len: Option<u64>,
    /// It was ready when the song was picked.
    pub ahead: bool,
}

/// When a file was last changed and how long it is.
type Stamp = (SystemTime, u64);

fn stamp(file: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(file).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn read(meta: &SongMeta) -> Opened {
    let music_len = meta
        .music
        .as_ref()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.len());
    let mut song = load_song_file(&meta.file);
    if let (Ok(song), Some(dir)) = (&mut song, meta.file.parent()) {
        crate::visualizer::presets::bring_own(song, dir);
    }
    let hashes = hash_song_file(&meta.file).unwrap_or_else(|e| {
        log::warn!("steps hash: {e}");
        Vec::new()
    });
    Opened {
        song,
        hashes,
        music: playable_music(meta),
        music_len,
        ahead: false,
    }
}

/// The song that was made ready last.
#[derive(Default)]
pub struct Opening(Option<Ready>);

struct Ready {
    /// The simfile.
    file: PathBuf,
    /// Its stamp from before it was read, then what was read.
    task: Task<(Option<Stamp>, Opened)>,
}

impl Opening {
    /// Starts reading what `meta`'s song needs.
    pub fn prepare(&mut self, meta: &SongMeta) {
        let m = meta.clone();
        let work = move || (stamp(&m.file), read(&m));
        self.0 = Some(Ready {
            file: meta.file.clone(),
            task: task("open-ahead", work),
        });
    }

    /// What `meta`'s song needs: made ready before, unless that isn't done,
    /// didn't work out or the simfile has changed since, or else read now.
    pub fn open(&mut self, meta: &SongMeta) -> Opened {
        self.take(meta).unwrap_or_else(|| read(meta))
    }

    fn take(&mut self, meta: &SongMeta) -> Option<Opened> {
        let Ready { file, task } = self.0.take()?;
        if file != meta.file {
            return None;
        }
        let (then, opened) = task.poll().ok()??;
        let good = opened.song.is_ok() && opened.music.is_ok();
        (good && then.is_some() && then == stamp(&meta.file)).then_some(Opened {
            ahead: true,
            ..opened
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_made_ready_is_used_unless_its_file_changed() {
        let dir = tempfile::tempdir().unwrap();
        let songs = dir.path().join("songs");
        crate::testsong::write_test_song(&songs).unwrap();
        let lib = crate::library::SongLibrary::scan(&[songs], None);
        let meta = &lib.songs[0];
        let prepare = |o: &mut Opening| {
            o.prepare(meta);
            let ready = o.0.take().unwrap();
            o.0 = Some(Ready {
                task: ready.task.finish(),
                ..ready
            });
        };

        let mut o = Opening::default();
        let now = o.open(meta);
        assert!(!now.ahead && now.music.is_ok() && now.music_len.unwrap() > 0);
        prepare(&mut o);
        let ready = o.open(meta);
        assert!(ready.ahead);
        assert_eq!(ready.song.unwrap(), now.song.unwrap());
        assert!(!now.hashes.is_empty() && ready.hashes == now.hashes);
        assert_eq!((ready.music, ready.music_len), (now.music, now.music_len));
        assert!(!o.open(meta).ahead, "it is handed out once");

        prepare(&mut o);
        let mut text = std::fs::read_to_string(&meta.file).unwrap();
        text.push_str("\n// changed\n");
        std::fs::write(&meta.file, text).unwrap();
        assert!(!o.open(meta).ahead, "the file changed");

        prepare(&mut o);
        let mut other = meta.clone();
        other.file = dir.path().join("other.ssc");
        assert!(o.open(&other).song.is_err(), "another song");
    }
}
