//! StepMania AMX files (`.sma`): `.sm` with timing of its own for each chart.
//!
//! [`to_ssc`] turns a file's tags into the ones a `.ssc` of the same song has.
//! As StepMania 5 (MIT) reads the format: the song's tags and timing come
//! first, the second `#ROWSPERBEAT` starts the first chart's own timing, and
//! every `#NOTES` (written as in `.sm`) takes the timing above it. A position
//! may be in rows (`96r`) in place of beats.

use crate::msd::{parse_msd, MsdValue};

/// Tags with the timing a chart can have for itself.
const TIMING: [&str; 7] = [
    "OFFSET", "BPMS", "STOPS", "FREEZES", "DELAYS", "WARPS", "FAKES",
];

/// The file's tags as `.ssc` tags. Empty when there are none.
pub(crate) fn to_ssc(text: &str) -> Vec<MsdValue> {
    let mut out: Vec<MsdValue> = Vec::new();
    // The timing above the next chart, once the song's has ended.
    let mut timing: Option<Vec<MsdValue>> = None;
    let mut rows_per_beat = None;
    for mut v in parse_msd(text) {
        let tag = v.tag();
        if TIMING.contains(&tag.as_str()) {
            for p in v.params.iter_mut().skip(1) {
                *p = in_beats(p, rows_per_beat.unwrap_or(48.0));
            }
            match &mut timing {
                Some(t) => {
                    t.retain(|old| old.tag() != tag);
                    t.push(v);
                }
                None => out.push(v),
            }
            continue;
        }
        match tag.as_str() {
            "ROWSPERBEAT" => {
                let first = v.param(1).split(',').next().unwrap_or("");
                let rows = first.rsplit('=').next().and_then(|r| r.trim().parse().ok());
                if rows_per_beat.is_some() {
                    timing = Some(Vec::new());
                }
                rows_per_beat = rows.filter(|r: &f64| *r > 0.0).or(Some(48.0));
            }
            "NOTES" | "NOTES2" => {
                if v.params.len() < 7 {
                    continue;
                }
                out.push(MsdValue::new(["NOTEDATA", ""]));
                for (name, i) in [
                    ("STEPSTYPE", 1),
                    ("DESCRIPTION", 2),
                    ("DIFFICULTY", 3),
                    ("METER", 4),
                ] {
                    out.push(MsdValue::new([name, v.param(i)]));
                }
                out.extend(timing.get_or_insert_default().iter().cloned());
                out.push(MsdValue::new(["NOTES", v.param(v.params.len() - 1)]));
            }
            _ => out.push(v),
        }
    }
    out
}

/// `position=value,...` with the positions in rows (`96r`) turned into beats.
fn in_beats(list: &str, rows_per_beat: f64) -> String {
    let item = |item: &str| -> String {
        let rows = item.split_once('=').and_then(|(at, value)| {
            let rows: f64 = at.trim().strip_suffix(['r', 'R'])?.trim().parse().ok()?;
            Some(format!("{}={value}", rows / rows_per_beat))
        });
        rows.unwrap_or_else(|| item.to_string())
    };
    list.split(',').map(item).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use crate::{parse_simfile, Difficulty, SimfileFormat, StepsType};

    #[test]
    fn charts_have_their_own_timing() {
        let notes = |level: &str| {
            format!("#NOTES:\n dance-single:\n me:\n {level}:\n 7:\n 0,0:\n1000\n0001\n;\n")
        };
        let text = format!(
            "#TITLE:T;\n#MUSIC:t.mp3;\n#ROWSPERBEAT:0=48;\n#OFFSET:-0.5;\n\
             #BPMS:0r=120,192r=60;\n#STOPS:;\n{}\
             #ROWSPERBEAT:0=48;\n#BPMS:0=240;\n#STOPS:96r=1.5;\n{}{}",
            notes("Easy"),
            notes("Hard"),
            notes("Challenge"),
        );
        let s = parse_simfile(&text, SimfileFormat::Sma).unwrap();
        assert_eq!((&*s.title, s.music.as_deref()), ("T", Some("t.mp3")));
        assert_eq!(s.charts.len(), 3);
        let c = &s.charts[0];
        assert_eq!(c.steps_type, StepsType::DanceSingle);
        assert_eq!(
            (c.difficulty, c.meter, c.notes.len()),
            (Difficulty::Easy, 7, 2)
        );
        assert_eq!(c.timing(&s).time_at_beat(4.0), 2.5);
        assert_eq!(c.timing(&s).time_at_beat(5.0), 3.5);
        // The next two have the timing above them, and the song's offset.
        for c in &s.charts[1..] {
            assert_eq!(c.timing(&s).time_at_beat(2.0), 1.0);
            assert_eq!(c.timing(&s).time_at_beat(4.0), 3.0);
        }
    }
}
