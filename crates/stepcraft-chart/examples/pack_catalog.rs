//! Writes the charts of song packs as JSON lines, for the list of packs on
//! the leaderboard (docs/ONLINE.md "Packs and their downloads").
//! Usage: pack_catalog LIST.tsv OUT.jsonl
//!
//! Each line of LIST.tsv is `pack id <TAB> path [<TAB> page]`. The path is a
//! pack folder, a song folder or one simfile, and `page` is the song's own
//! download page where a pack has one per song.
//!
//! One line per chart: `{"steps", "pack", "title", "artist", "style",
//! "difficulty", "meter", "rating", "length"}`, with `name` for a
//! level in the Edit slot that has its own, `title_translit` and
//! `artist_translit` where the simfile has them and `page` where the list
//! does. Nothing about the PC it ran on (paths, folder names) is written.
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::json;
use stepcraft_chart::rating::rate;
use stepcraft_chart::{find_simfile, hash_song_file, load_song_file, Chart, Song};

/// The simfiles at `path`: itself, the song folder's, or those of the songs
/// in a pack folder.
fn simfiles(path: &Path) -> Vec<PathBuf> {
    if path.is_file() {
        return vec![path.to_path_buf()];
    }
    if let Ok(Some(file)) = find_simfile(path) {
        return vec![file];
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter_map(|p| find_simfile(&p).ok().flatten())
        .collect();
    files.sort();
    files
}

/// Seconds from the song start to the chart's last note.
fn end(song: &Song, chart: &Chart) -> Option<f64> {
    let beats = chart.notes.iter().map(|n| n.end_beat().unwrap_or(n.beat()));
    let last = beats.reduce(f64::max)?;
    Some(chart.timing(song).time_at_beat(last))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [list, out] = args.as_slice() else {
        eprintln!("Usage: pack_catalog LIST.tsv OUT.jsonl");
        std::process::exit(2);
    };
    let list = std::fs::read_to_string(list).expect("read the list");
    let mut out = std::io::BufWriter::new(std::fs::File::create(out).expect("create the output"));
    let mut seen = HashSet::new();
    let (mut songs, mut charts) = (0, 0);
    for line in list.lines().filter(|l| !l.trim().is_empty()) {
        let mut parts = line.split('\t');
        let (Some(pack), Some(path)) = (parts.next(), parts.next()) else {
            eprintln!("skipped, no path: {line}");
            continue;
        };
        let page = parts.next().filter(|p| !p.is_empty());
        let files = simfiles(Path::new(path));
        if files.is_empty() {
            eprintln!("no songs: {path}");
        }
        for file in files {
            let (song, hashes) = match (load_song_file(&file), hash_song_file(&file)) {
                (Ok(s), Ok(h)) => (s, h),
                (Err(e), _) | (_, Err(e)) => {
                    eprintln!("skipped {}: {e}", file.display());
                    continue;
                }
            };
            let length = song
                .charts
                .iter()
                .filter_map(|c| end(&song, c))
                .fold(0.0_f64, f64::max);
            songs += 1;
            for (chart, hash) in song.charts.iter().zip(hashes) {
                let style = chart.steps_type.as_str();
                if !matches!(style, "dance-single" | "dance-double") || chart.notes.is_empty() {
                    continue;
                }
                if !seen.insert((pack.to_owned(), hash.steps.clone())) {
                    continue;
                }
                let mut row = json!({
                    "steps": hash.steps,
                    "pack": pack,
                    "title": song.title,
                    "artist": song.artist,
                    "style": style,
                    "difficulty": chart.difficulty.as_str(),
                    "meter": chart.meter,
                    "rating": rate(&song, chart).map(|r| (r.overall * 10.0).round() / 10.0),
                    "length": (length * 10.0).round() / 10.0,
                });
                for (key, text) in [
                    ("name", chart.own_name().unwrap_or_default()),
                    ("title_translit", song.title_translit.as_str()),
                    ("artist_translit", song.artist_translit.as_str()),
                    ("page", page.unwrap_or_default()),
                ] {
                    if !text.is_empty() {
                        row[key] = text.into();
                    }
                }
                writeln!(out, "{row}").expect("write the output");
                charts += 1;
            }
        }
    }
    eprintln!("{songs} songs, {charts} charts");
}
