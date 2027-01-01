//! Compares step files of the same song in different formats: every chart of
//! the first file against the one with the same style and difficulty in the
//! others. Used to check the `.dwi` loader against songs that come as `.sm`
//! too.
//!
//! `cargo run -p stepcraft-chart --example same_steps -- <folder>...`

use std::path::{Path, PathBuf};

use stepcraft_chart::{hash_song_file, load_song_file, NoteKind, SimfileFormat};

fn main() {
    let (mut same, mut other) = (0, 0);
    for dir in std::env::args().skip(1) {
        let files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("a folder")
            .flatten()
            .map(|e| e.path())
            .filter(|p| SimfileFormat::of(p).is_some())
            .collect();
        let (old, new): (Vec<_>, Vec<_>) = files
            .iter()
            .partition(|p| SimfileFormat::of(p) == Some(SimfileFormat::Dwi));
        let (Some(old), false) = (old.first(), new.is_empty()) else {
            continue;
        };
        // An `.sm` and an `.ssc` can differ themselves: the nearest counts.
        let (s, o, text) = new
            .iter()
            .map(|new| compare(&dir, old, new))
            .min_by_key(|(_, o, _)| *o)
            .unwrap();
        same += s;
        other += o;
        print!("{text}");
    }
    println!("{same} charts the same, {other} not");
}

fn compare(dir: &str, old: &Path, new: &Path) -> (usize, usize, String) {
    use std::fmt::Write;
    let mut out = String::new();
    let (a, b) = (load_song_file(old).unwrap(), load_song_file(new).unwrap());
    let (ha, hb) = (hash_song_file(old).unwrap(), hash_song_file(new).unwrap());
    let (mut same, mut other) = (0, 0);
    let about = |s: &stepcraft_chart::Song| {
        format!(
            "{} | {} | {} | {:?} | {:.3}+{:.3} | {:?}",
            s.title, s.subtitle, s.artist, s.music, s.sample_start, s.sample_length, s.display_bpm
        )
    };
    if about(&a) != about(&b) {
        let _ = writeln!(out, "{dir}\n  info {}\n       {}", about(&a), about(&b));
    }
    for (c, h) in a.charts.iter().zip(&ha) {
        let twin = b
            .charts
            .iter()
            .zip(&hb)
            .filter(|(d, _)| d.steps_type == c.steps_type && d.difficulty == c.difficulty)
            .max_by_key(|(_, g)| (g.steps == h.steps, g.groovestats == h.groovestats));
        let Some((d, g)) = twin else {
            let _ = writeln!(
                out,
                "{dir}\n  {} {} only in the old file",
                c.steps_type, c.difficulty
            );
            continue;
        };
        // The offset isn't compared: converting a song's audio moves it.
        if h.steps == g.steps {
            same += 1;
            continue;
        }
        other += 1;
        let new_kinds = [
            NoteKind::Mine,
            NoteKind::Roll,
            NoteKind::Lift,
            NoteKind::Fake,
        ];
        let more = d.notes.iter().any(|n| new_kinds.contains(&n.kind));
        // As far as a `.dwi` can say it.
        let plain: Vec<_> = (d.notes.iter())
            .filter(|n| !matches!(n.kind, NoteKind::Mine | NoteKind::Fake))
            .map(|n| match n.kind {
                NoteKind::Roll => (n.row, n.column, NoteKind::Hold, n.end_row),
                kind => (n.row, n.column, kind, n.end_row),
            })
            .collect();
        let ours = c.notes.iter().map(|n| (n.row, n.column, n.kind, n.end_row));
        let differ = ours.clone().filter(|n| !plain.contains(n)).count();
        let first = c.notes.iter().zip(&d.notes).find(|(x, y)| x != y);
        let _ = writeln!(
            out,
            "{dir}\n  {} {} {}/{}: newer kinds of notes {more}, {differ} of ours differ, notes {}/{} grid {} offset {}/{} bpms {}/{} stops {}/{} first {first:?}",
            c.steps_type, c.difficulty, c.meter, d.meter, c.notes.len(), d.notes.len(),
            h.groovestats == g.groovestats, h.offset, g.offset,
            a.timing.segments().bpms.len(), d.timing(&b).segments().bpms.len(),
            a.timing.segments().stops.len(), d.timing(&b).segments().stops.len(),
        );
    }
    (same, other, out)
}
