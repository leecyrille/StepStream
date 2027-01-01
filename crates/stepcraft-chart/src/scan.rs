//! Song library scanning: `<root>/<Pack>/<Song>/` with a step file in it.

use std::fs;
use std::path::{Path, PathBuf};

use crate::hash::ChartHashes;
use crate::song::{chart_hashes, chart_texts, parse_simfile, SimfileFormat, Song};
use crate::ChartError;

/// A song found on disk.
#[derive(Debug, Clone, PartialEq)]
pub struct ScannedSong {
    /// Index into the `roots` slice given to [`scan_library`].
    pub root_index: usize,
    /// Pack (group) folder name.
    pub pack: String,
    /// Song folder relative to the root, e.g. `Pack/Song`.
    pub dir: PathBuf,
    /// Simfile path relative to the root, e.g. `Pack/Song/song.ssc`.
    pub file: PathBuf,
    pub song: Song,
}

/// Result of a scan: every song that loaded plus every failure.
#[derive(Debug, Default)]
pub struct ScanReport {
    pub songs: Vec<ScannedSong>,
    /// Failures with the absolute (root-joined) path involved.
    pub errors: Vec<(PathBuf, ChartError)>,
}

/// Decodes simfile bytes: UTF-8 when valid, else Windows-1252 (old simfiles
/// often aren't UTF-8).
fn decode(bytes: &[u8]) -> String {
    /// 0x80 to 0x9F, where Windows-1252 isn't Latin-1.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    let char = |&b: &u8| match b {
        0x80..=0x9f => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    };
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(char).collect(),
    }
}

/// Reads and parses one step file.
pub fn load_song_file(path: &Path) -> Result<Song, ChartError> {
    let (text, format) = read_text(path)?;
    parse_simfile(&text, format)
}

/// [`chart_hashes`] of a simfile.
pub fn hash_song_file(path: &Path) -> Result<Vec<ChartHashes>, ChartError> {
    let (text, format) = read_text(path)?;
    chart_hashes(&text, format)
}

/// [`chart_texts`] of a simfile.
pub fn song_file_texts(path: &Path) -> Result<Vec<String>, ChartError> {
    let (text, format) = read_text(path)?;
    chart_texts(&text, format)
}

fn read_text(path: &Path) -> Result<(String, SimfileFormat), ChartError> {
    let format = SimfileFormat::of(path)
        .ok_or_else(|| ChartError::UnsupportedExtension(path.to_path_buf()))?;
    let bytes = fs::read(path).map_err(|source| ChartError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok((decode(&bytes), format))
}

/// Picks the step file in a song folder: the first kind it has of
/// [`SimfileFormat::ALL`] (alphabetically first when there are several).
pub fn find_simfile(song_dir: &Path) -> Result<Option<PathBuf>, ChartError> {
    let entries = fs::read_dir(song_dir).map_err(|source| ChartError::Io {
        path: song_dir.to_path_buf(),
        source,
    })?;
    let rank = |p: &Path| {
        let format = SimfileFormat::of(p)?;
        SimfileFormat::ALL.iter().position(|(f, _)| *f == format)
    };
    Ok(entries
        .flatten()
        .map(|e| e.path())
        .filter_map(|p| Some((rank(&p)?, p)))
        .filter(|(_, p)| p.is_file())
        .min()
        .map(|(_, p)| p))
}

fn sorted_subdirs(dir: &Path) -> Result<Vec<PathBuf>, ChartError> {
    let entries = fs::read_dir(dir).map_err(|source| ChartError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    Ok(dirs)
}

/// Scans library roots. Each root holds pack folders, which hold song
/// folders. If a root contains a `Songs` folder, packs are read from it
/// instead (relative paths then start with `Songs/`). Songs come back sorted
/// by root, then relative path. Errors are collected, never fatal.
pub fn scan_library<P: AsRef<Path>>(roots: &[P]) -> ScanReport {
    let mut report = ScanReport::default();
    for (root_index, root) in roots.iter().enumerate() {
        let root = root.as_ref();
        let songs_dir = root.join("Songs");
        let packs_dir = if songs_dir.is_dir() {
            songs_dir
        } else {
            root.to_path_buf()
        };
        let packs = match sorted_subdirs(&packs_dir) {
            Ok(p) => p,
            Err(e) => {
                report.errors.push((packs_dir.clone(), e));
                continue;
            }
        };
        for pack_dir in packs {
            let pack = pack_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let song_dirs = match sorted_subdirs(&pack_dir) {
                Ok(d) => d,
                Err(e) => {
                    report.errors.push((pack_dir.clone(), e));
                    continue;
                }
            };
            for song_dir in song_dirs {
                let file = match find_simfile(&song_dir) {
                    Ok(Some(f)) => f,
                    Ok(None) => continue, // not a song folder
                    Err(e) => {
                        report.errors.push((song_dir.clone(), e));
                        continue;
                    }
                };
                match load_song_file(&file) {
                    Ok(song) => {
                        let rel = |p: &Path| p.strip_prefix(root).unwrap_or(p).to_path_buf();
                        report.songs.push(ScannedSong {
                            root_index,
                            pack: pack.clone(),
                            dir: rel(&song_dir),
                            file: rel(&file),
                            song,
                        });
                    }
                    Err(e) => report.errors.push((file, e)),
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("stepcraft-scan-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scans_packs_and_prefers_ssc() {
        let root = temp_dir("lib");
        let a = root.join("Pack A").join("Song 1");
        let b = root.join("Pack A").join("Song 2");
        let empty = root.join("Pack B").join("Not A Song");
        for d in [&a, &b, &empty] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(a.join("s.sm"), "#TITLE:From SM;").unwrap();
        fs::write(a.join("s.SSC"), "#TITLE:From SSC;").unwrap();
        // Latin-1 encoded title.
        fs::write(b.join("x.sm"), b"#TITLE:Caf\xe9;".as_slice()).unwrap();
        fs::write(empty.join("readme.txt"), "hi").unwrap();

        let report = scan_library(&[&root]);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.songs.len(), 2);
        let s1 = &report.songs[0];
        assert_eq!(s1.song.title, "From SSC");
        assert_eq!(s1.pack, "Pack A");
        assert_eq!(s1.dir, Path::new("Pack A").join("Song 1"));
        assert_eq!(s1.file, Path::new("Pack A").join("Song 1").join("s.SSC"));
        assert_eq!(report.songs[1].song.title, "Café");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn every_format_and_which_goes_first() {
        let root = temp_dir("formats");
        let d = root.join("Pack").join("Song");
        fs::create_dir_all(&d).unwrap();
        let found = || find_simfile(&d).unwrap().unwrap();
        for (name, text) in [
            ("Song.DWI", b"#TITLE:It\x92s;#BPM:120;".as_slice()),
            ("a.sma", b"#TITLE:sma;"),
            ("b.sm", b"#TITLE:sm;"),
            ("a.sm", b"#TITLE:sm;"),
            ("z.ssc", b"#TITLE:ssc;"),
        ] {
            fs::write(d.join(name), text).unwrap();
            assert_eq!(found(), d.join(name));
            let title = load_song_file(&found()).unwrap().title;
            assert_eq!(
                title,
                if name == "Song.DWI" {
                    "It’s"
                } else {
                    &name[2..]
                }
            );
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn songs_subfolder_and_errors() {
        let root = temp_dir("songsdir");
        let s = root.join("Songs").join("P").join("S");
        fs::create_dir_all(&s).unwrap();
        fs::write(s.join("bad.sm"), "no tags here").unwrap();
        let report = scan_library(&[root.clone(), root.join("missing")]);
        assert!(report.songs.is_empty());
        assert_eq!(report.errors.len(), 2);
        assert!(matches!(report.errors[0].1, ChartError::NotSimfile));
        fs::remove_dir_all(&root).unwrap();
    }
}
