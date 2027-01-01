//! How scores are shown (Settings > Game & menus "Scoring"): by the percent
//! StepStream goes by, or in DDR's points out of 1,000,000 with its grades.
//!
//! Here a score is a number from 0 to 100: how much of the most possible it
//! is, by the scoring in use ([`stepcraft_config::Score::by`]). Skills, the
//! play log and the online leaderboards go by the percent whatever is shown.

use std::sync::atomic::{AtomicBool, Ordering};

use stepcraft_config::{ddr_grade, ddr_shown, Score, Scoring};
use stepcraft_gameplay::ScoreKeeper;

static DDR: AtomicBool = AtomicBool::new(false);

/// Shows scores by `scoring` from now on.
pub fn go_by(scoring: Scoring) {
    DDR.store(scoring == Scoring::Ddr, Ordering::Relaxed);
}

/// The scoring in use.
pub fn in_use() -> Scoring {
    if DDR.load(Ordering::Relaxed) {
        Scoring::Ddr
    } else {
        Scoring::Percent
    }
}

/// Points to one hundredth of the most possible.
const ONE: f64 = stepcraft_config::ddr_scores::MOST / 100.0;

/// "97.84%", or "962,340".
pub fn text(score: f64) -> String {
    text_by(in_use(), score)
}

fn text_by(scoring: Scoring, score: f64) -> String {
    match scoring {
        Scoring::Percent => format!("{score:.2}%"),
        Scoring::Ddr => thousands(ddr_shown(score * ONE)),
    }
}

/// An expected score, which isn't known that closely: "85%", or "846,000".
pub fn about(score: f64) -> String {
    about_by(in_use(), score)
}

fn about_by(scoring: Scoring, score: f64) -> String {
    match scoring {
        Scoring::Percent => format!("{score:.0}%"),
        Scoring::Ddr => thousands((score * ONE / 1000.0).round() as u32 * 1000),
    }
}

/// The difference between two scores, "+1.25" or "+12,500", and whether it is
/// none or better.
pub fn gain(score: f64, over: f64) -> (String, bool) {
    gain_by(in_use(), score, over)
}

fn gain_by(scoring: Scoring, score: f64, over: f64) -> (String, bool) {
    // Rounded first, so a hair behind doesn't read as −0.00.
    let (d, n) = match scoring {
        Scoring::Percent => {
            let d = ((score - over) * 100.0).round() / 100.0;
            (d, format!("{:.2}", d.abs()))
        }
        Scoring::Ddr => {
            let shown = |s: f64| f64::from(ddr_shown(s * ONE));
            let d = shown(score) - shown(over);
            (d, thousands(d.abs() as u32))
        }
    };
    let sign = if d < 0.0 { '\u{2212}' } else { '+' };
    (format!("{sign}{n}"), d >= 0.0)
}

/// What the unit is after a number of [`gain`]: "%" or nothing.
pub fn unit() -> &'static str {
    match in_use() {
        Scoring::Percent => "%",
        Scoring::Ddr => "",
    }
}

/// The score so far, out of the whole song.
pub fn so_far(k: &ScoreKeeper) -> f64 {
    match in_use() {
        Scoring::Percent => k.percent() * 100.0,
        Scoring::Ddr => k.ddr() / ONE,
    }
}

/// The score this play is heading for.
pub fn pace(k: &ScoreKeeper) -> f64 {
    match in_use() {
        Scoring::Percent => k.pace() * 100.0,
        Scoring::Ddr => k.ddr_pace() / ONE,
    }
}

/// The score counting up while playing, out of 1,000,000 either way.
pub fn counting(k: &ScoreKeeper) -> String {
    match in_use() {
        Scoring::Percent => money(k.percent()),
        Scoring::Ddr => thousands(ddr_shown(k.ddr())),
    }
}

/// A saved score's grade; empty where none was saved.
pub fn grade(s: &Score) -> String {
    match in_use() {
        Scoring::Percent if s.failed => "F".into(),
        Scoring::Percent => s.grade.clone(),
        Scoring::Ddr => ddr_grade(s.ddr(), s.failed).into(),
    }
}

/// The percent score (0-1) out of 1,000,000, in steps of 10 ("612,340").
pub fn money(percent: f64) -> String {
    thousands((percent.clamp(0.0, 1.0) * 100_000.0).round() as u32 * 10)
}

fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_is_out_of_a_million() {
        assert_eq!(money(0.0), "0");
        assert_eq!(money(0.61234), "612,340");
        assert_eq!(money(0.8352), "835,200");
        assert_eq!(money(1.0), "1,000,000");
    }

    #[test]
    fn scores_as_text() {
        let (p, d) = (Scoring::Percent, Scoring::Ddr);
        assert_eq!(text_by(p, 97.84), "97.84%");
        assert_eq!(text_by(d, 97.84), "978,400");
        assert_eq!(text_by(d, 100.0), "1,000,000");
        // Rounded down to tens, as DDR does.
        assert_eq!(text_by(d, 96.23459), "962,340");
        assert_eq!(about_by(p, 84.56), "85%");
        assert_eq!(about_by(d, 84.56), "846,000");
    }

    #[test]
    fn a_gain_shows_its_sign() {
        let p = Scoring::Percent;
        assert_eq!(gain_by(p, 95.5, 94.25), ("+1.25".into(), true));
        assert_eq!(gain_by(p, 90.0, 94.25), ("\u{2212}4.25".into(), false));
        assert_eq!(gain_by(p, 94.249, 94.25), ("+0.00".into(), true));
        let d = Scoring::Ddr;
        assert_eq!(gain_by(d, 95.5, 94.25), ("+12,500".into(), true));
        assert_eq!(gain_by(d, 90.0, 94.25), ("\u{2212}42,500".into(), false));
        assert_eq!(gain_by(d, 94.25, 94.25), ("+0".into(), true));
    }
}
