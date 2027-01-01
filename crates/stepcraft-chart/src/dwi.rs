//! Dance With Intensity files (`.dwi`), the format of most packs from before
//! about 2005.
//!
//! [`to_sm`] turns a file's tags into the ones a `.sm` of the same song has,
//! so everything after it (timing, steps hashes, scores) works as for `.sm`:
//! a song somebody converted keeps its scores.
//!
//! What a file holds, as StepMania 5 (MIT) reads it:
//! - `#GAP`: milliseconds from the start of the music to beat 0.
//! - `#FREEZE` and `#CHANGEBPM`: `position=value`, positions in 16th notes,
//!   freezes in milliseconds. Negative BPMs count as in `.sm`, though
//!   StepMania leaves them out here: files with them were written from a `.sm`.
//! - `#SINGLE:difficulty:meter:steps;`, and `#DOUBLE`, `#COUPLE` and `#SOLO`
//!   with a second `:steps` for the right-hand pad.
//! - Steps: one character per 8th note, laid out like a phone's or numpad's
//!   keys (`4` left, `2` down, `8` up, `6` right, corners for two at once,
//!   `A` up and down, `B` left and right, `0` nothing). `(...)` are 16ths,
//!   `[...]` 24ths, `{...}` 64ths and `` `...' `` 192nds.
//! - `4!4`: the arrows after the `!` are held until the next arrow in the
//!   same column, which only ends the hold.
//! - `<46>`: several characters on one row.

use crate::msd::{parse_msd_plain, MsdValue};
use crate::ROWS_PER_MEASURE;

/// Rows of one character outside brackets (an 8th note).
const EIGHTH: usize = 24;

/// The file's tags as `.sm` tags. Empty when there are none.
pub(crate) fn to_sm(text: &str) -> Vec<MsdValue> {
    let values = parse_msd_plain(text);
    let mut out: Vec<MsdValue> = Vec::new();
    let mut bpms: Vec<String> = Vec::new();
    for v in &values {
        let tag = v.tag();
        let first = v.param(1).trim();
        let mut put = |tag: &str, value: String| out.push(MsdValue::new([tag.to_string(), value]));
        match tag.as_str() {
            "TITLE" => {
                let full = v.joined();
                let (title, subtitle) = split_title(full.trim());
                put("TITLE", title.to_string());
                put("SUBTITLE", subtitle.to_string());
            }
            "ARTIST" | "GENRE" => put(&tag, v.joined().trim().to_string()),
            // A file name can't hold a colon, a path can ("C:\...").
            "FILE" => put("MUSIC", v.joined().trim().to_string()),
            "GAP" => {
                if let Some(ms) = number(first) {
                    put("OFFSET", (-ms / 1000.0).to_string());
                }
            }
            "BPM" => {
                if let Some(bpm) = number(first).filter(|b| *b > 0.0) {
                    bpms.insert(0, format!("0={bpm}"));
                }
            }
            "CHANGEBPM" | "BPMCHANGE" => {
                bpms.extend(positions(&v.joined()).map(|(beat, bpm)| format!("{beat}={bpm}")))
            }
            "FREEZE" => {
                let stops: Vec<String> = positions(&v.joined())
                    .map(|(beat, ms)| format!("{beat}={}", ms / 1000.0))
                    .collect();
                put("STOPS", stops.join(","));
            }
            "DISPLAYBPM" => {
                let mut params = vec!["DISPLAYBPM".to_string()];
                match first.split_once("..") {
                    Some((lo, hi)) => params.extend([lo.trim().into(), hi.trim().into()]),
                    None => params.push(first.to_string()),
                }
                out.push(MsdValue { params });
            }
            "SAMPLESTART" => {
                if let Some(s) = timestamp(v) {
                    put("SAMPLESTART", s.to_string());
                }
            }
            "SAMPLELENGTH" => {
                // Some files give whole seconds, which reads as milliseconds.
                if let Some(s) = timestamp(v) {
                    let s = if s > 0.0 && s < 1.0 { s * 1000.0 } else { s };
                    put("SAMPLELENGTH", s.to_string());
                }
            }
            _ => {}
        }
    }
    if !bpms.is_empty() {
        out.push(MsdValue::new(["BPMS".to_string(), bpms.join(",")]));
    }
    for v in &values {
        let (style, pads) = match v.tag().as_str() {
            "SINGLE" => ("dance-single", vec![PAD]),
            "DOUBLE" => ("dance-double", vec![PAD, PAD.map(|c| c + 4)]),
            "COUPLE" => ("dance-couple", vec![PAD, PAD.map(|c| c + 4)]),
            "SOLO" => ("dance-solo", vec![SOLO]),
            _ => continue,
        };
        // Editors write the levels that weren't made, too.
        if !v.params.iter().skip(3).any(|p| !p.trim().is_empty()) {
            continue;
        }
        let columns = if style == "dance-solo" {
            6
        } else {
            4 * pads.len()
        };
        let mut rows: Vec<Row> = Vec::new();
        for (i, pad) in pads.iter().enumerate() {
            read_steps(v.param(3 + i), pad, columns, &mut rows);
        }
        out.push(MsdValue::new([
            "NOTES",
            style,
            "",
            v.param(1).trim(),
            v.param(2).trim(),
            "",
            &grid(&rows, columns),
        ]));
    }
    out
}

/// "Song ~mix~" and the like as title and subtitle, as StepMania splits them.
fn split_title(full: &str) -> (&str, &str) {
    ["\t", " -", " ~", " (", " ["]
        .iter()
        .find_map(|sep| full.find(sep))
        .map_or((full, ""), |at| (&full[..at], full[at + 1..].trim()))
}

fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|x| x.is_finite())
}

/// `position=value,...` with the positions (16th notes) in beats.
fn positions(s: &str) -> impl Iterator<Item = (f64, f64)> + '_ {
    s.split(',').filter_map(|item| {
        let (at, value) = item.split_once('=')?;
        Some((number(at)? / 4.0, number(value)?))
    })
}

/// A time in seconds: `12.5`, `12500` (ms), `1:02.5` or `0:01:02.5`.
fn timestamp(v: &MsdValue) -> Option<f64> {
    let parts: Vec<&str> = v
        .params
        .get(1..)?
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect();
    match parts[..] {
        [one] if one.contains('.') => number(one),
        [one] => Some(number(one)? / 1000.0),
        _ => parts
            .iter()
            .try_fold(0.0, |sum, p| Some(sum * 60.0 + number(p)?)),
    }
}

/// The columns of left, down, up, right, up-left and up-right. A 4-panel pad
/// has no corners: [`NONE`].
type Pad = [usize; 6];
const NONE: usize = 100;
const PAD: Pad = [0, 1, 2, 3, NONE, NONE];
const SOLO: Pad = [0, 2, 3, 5, 1, 4];

/// Which of a [`Pad`]'s arrows a character stands for.
fn arrows(c: u8) -> &'static [usize] {
    const L: usize = 0;
    const D: usize = 1;
    const U: usize = 2;
    const R: usize = 3;
    const UL: usize = 4;
    const UR: usize = 5;
    match c.to_ascii_uppercase() {
        b'1' => &[D, L],
        b'2' => &[D],
        b'3' => &[D, R],
        b'4' => &[L],
        b'6' => &[R],
        b'7' => &[U, L],
        b'8' => &[U],
        b'9' => &[U, R],
        b'A' => &[U, D],
        b'B' => &[L, R],
        b'C' => &[UL],
        b'D' => &[UR],
        b'E' => &[L, UL],
        b'F' => &[UL, D],
        b'G' => &[UL, U],
        b'H' => &[UL, R],
        b'I' => &[L, UR],
        b'J' => &[D, UR],
        b'K' => &[U, UR],
        b'L' => &[UR, R],
        b'M' => &[UL, UR],
        _ => &[],
    }
}

/// The note characters of one row, as `.sm` writes them.
type Row = Vec<u8>;

/// Adds one pad's steps to `rows`.
fn read_steps(steps: &str, pad: &Pad, columns: usize, rows: &mut Vec<Row>) {
    let s: Vec<u8> = steps.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut put = |row: usize, c: u8, kind: u8| {
        if rows.len() <= row {
            rows.resize(row + 1, vec![b'0'; columns]);
        }
        for col in arrows(c).iter().map(|a| pad[*a]).filter(|c| *c < columns) {
            rows[row][col] = kind;
        }
    };
    let (mut row, mut step, mut i) = (0, EIGHTH, 0);
    while let Some(&c) = s.get(i) {
        i += 1;
        match c {
            b'(' => step = 12,
            b'[' => step = 8,
            b'{' => step = 3,
            b'`' => step = 1,
            b')' | b']' | b'}' | b'\'' | b'>' => step = EIGHTH,
            b'<' => {
                let group: Vec<u8> = s[i..].iter().copied().take_while(|c| *c != b'>').collect();
                // Old files write 192nds as <...>, which always has gaps.
                if group.contains(&b'0') {
                    step = 1;
                    continue;
                }
                i += group.len() + 1;
                let mut held = false;
                for c in group {
                    match c {
                        b'!' => held = true,
                        _ => {
                            put(row, c, if held { b'2' } else { b'1' });
                            held = false;
                        }
                    }
                }
                row += step;
            }
            _ => {
                put(row, c, b'1');
                if s.get(i) == Some(&b'!') {
                    if let Some(&held) = s.get(i + 1) {
                        put(row, held, b'2');
                    }
                    i += 2;
                }
                row += step;
            }
        }
    }
    // The next note in a held column ends the hold.
    for col in pad.iter().copied().filter(|c| *c < columns) {
        let mut open: Option<&mut u8> = None;
        for note in rows.iter_mut().map(|r| &mut r[col]).filter(|n| **n != b'0') {
            if open.take().is_some() {
                *note = b'3';
            } else if *note == b'2' {
                open = Some(note);
            }
        }
        if let Some(head) = open {
            *head = b'1';
        }
    }
}

/// `.sm` note data: each measure in the fewest lines that hold its notes.
fn grid(rows: &[Row], columns: usize) -> String {
    let measure = ROWS_PER_MEASURE as usize;
    let blank = vec![b'0'; columns];
    let used = rows.iter().rposition(|r| *r != blank).map_or(0, |r| r + 1);
    let mut out = String::new();
    for (m, rows) in rows[..used].chunks(measure).enumerate() {
        if m > 0 {
            out.push_str(",\n");
        }
        let lines = [4, 8, 12, 16, 24, 32, 48, 64, 96, 192]
            .into_iter()
            .find(|n| {
                let every = measure / n;
                rows.iter()
                    .enumerate()
                    .all(|(i, r)| i % every == 0 || *r == blank)
            })
            .unwrap_or(measure);
        for i in 0..lines {
            let row = rows.get(i * measure / lines).unwrap_or(&blank);
            out.extend(row.iter().copied().map(char::from));
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{chart_hashes, parse_simfile, DisplayBpm, NoteKind, SimfileFormat, Song};

    fn dwi(text: &str) -> Song {
        parse_simfile(text, SimfileFormat::Dwi).unwrap()
    }

    /// (row, column, last row of a hold) of a `#SINGLE`'s notes.
    fn notes(steps: &str) -> Vec<(i32, u8, Option<i32>)> {
        let s = dwi(&format!("#BPM:120;\n#SINGLE:BASIC:3:\n{steps};"));
        let n = s.charts[0].notes.iter();
        n.map(|n| (n.row, n.column, n.end_row)).collect()
    }

    #[test]
    fn a_song_reads_like_its_sm() {
        let old = "#TITLE:Song ~mix~;\r\n#ARTIST:Me;\r\n#FILE:..\\mp3\\Song.mp3;\r\n#GAP:-81;\r\n\
#BPM:150.5;\r\n#DISPLAYBPM:75..150;\r\n#SAMPLESTART:1:02.5;\r\n#SAMPLELENGTH:12;\r\n\
#FREEZE:16=500,32.000=250.000;\r\n#CHANGEBPM:32=75;\r\n\
#SINGLE:SMANIAC:9:\r\n4286(7A00)\r\nB!B000000B0;\r\n\
#DOUBLE:ANOTHER:6:\r\n40000000:\r\n00060000;\r\n#SINGLE:BASIC:4:\r\n;\r\n";
        let none = "0000\n";
        let single = format!(
            "1000\n{none}0100\n{none}0010\n{none}0001\n{none}1010\n0110\n{none}{none}\
             2002\n{none}{none}{none},\n{}3003\n{none}{none}",
            none.repeat(5)
        );
        let none = "00000000\n";
        let double = format!("10000000\n{none}{none}00000001\n{}", none.repeat(4));
        let new = format!(
            "#TITLE:Song;\n#OFFSET:0.081;\n#BPMS:0=150.5,8=75;\n#STOPS:4=0.5,8=0.25;\n\
             #NOTES:\ndance-single:\n:\nChallenge:\n9:\n:\n{single};\n\
             #NOTES:\ndance-double:\n:\nMedium:\n6:\n:\n{double};\n"
        );
        let s = dwi(old);
        assert_eq!(
            (&*s.title, &*s.subtitle, &*s.artist),
            ("Song", "~mix~", "Me")
        );
        assert_eq!(s.music.as_deref(), Some("..\\mp3\\Song.mp3"));
        assert_eq!(s.display_bpm, DisplayBpm::Range(75.0, 150.0));
        assert_eq!((s.sample_start, s.sample_length), (62.5, 12.0));
        // The level without steps isn't one.
        assert_eq!(s.charts.iter().map(|c| c.meter).collect::<Vec<_>>(), [9, 6]);
        assert_eq!(
            chart_hashes(old, SimfileFormat::Dwi).unwrap(),
            chart_hashes(&new, SimfileFormat::Sm).unwrap()
        );
    }

    #[test]
    fn brackets_set_the_note_length() {
        let rows = |s: &str| notes(s).iter().map(|n| n.0).collect::<Vec<_>>();
        assert_eq!(rows("44(44)4"), [0, 24, 48, 60, 72]);
        assert_eq!(rows("[444]{44}4"), [0, 8, 16, 24, 27, 30]);
        assert_eq!(rows("`44'4"), [0, 1, 2]);
        // 192nds as old files have them, with a gap; without, one row.
        assert_eq!(rows("<404>4"), [0, 2, 3]);
        assert_eq!(notes("<46>8"), [(0, 0, None), (0, 3, None), (24, 2, None)]);
    }

    #[test]
    fn holds_end_on_the_next_arrow() {
        // Left and right held, right ends first, left with a jump.
        let n = notes("B!B2670");
        let want = [
            (0, 0, Some(72)),
            (0, 3, Some(48)),
            (24, 1, None),
            (72, 2, None),
        ];
        assert_eq!(n, want);
        // Only one of two arrows held, in a group too.
        assert_eq!(
            notes("7!804 8"),
            [(0, 0, None), (0, 2, Some(72)), (48, 0, None)]
        );
        assert_eq!(notes("<4!42>4"), [(0, 0, Some(24)), (0, 1, None)]);
        // A hold that never ends is an arrow.
        let s = dwi("#BPM:120;#SINGLE:BASIC:3:4!40;");
        assert_eq!(s.charts[0].notes[0].kind, NoteKind::Tap);
    }

    #[test]
    fn odd_files() {
        assert!(parse_simfile("not a dwi", SimfileFormat::Dwi).is_err());
        // Cut short, unknown characters, half a hold: no panic.
        for steps in ["4!", "<4", "<", "`", "?é!8", "4!!4", "(((", "4!4!4"] {
            notes(steps);
        }
        let s = dwi("#BPM:x;\n#GAP:;\n#FREEZE:;\n#CHANGEBPM:1,=,2=;\n#SAMPLESTART:;\n#SINGLE:;\n#SOLO:BASIC:1:CD;");
        assert_eq!(s.charts.len(), 1);
        let columns: Vec<u8> = s.charts[0].notes.iter().map(|n| n.column).collect();
        assert_eq!((s.charts[0].columns, columns), (6, vec![1, 4]));
    }
}
