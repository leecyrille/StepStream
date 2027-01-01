//! What a play scores by In The Groove's scoring, Dance Dance Revolution's and
//! the EX score ([`Scoring`]), and the best scores by each.
//!
//! - ITG: its percent and grades, as In The Groove 2 and today's ITGmania
//!   themes have them (the numbers were looked up in the theme Simply Love).
//! - DDR: the formula since DDR A (2016), as players worked it out (RemyWiki,
//!   "DanceDanceRevolution SuperNOVA2 Scoring System"); Konami publishes
//!   none. Nothing was found that says DDR WORLD changed it.
//! - EX: what ITG tournaments (ITL Online) go by. It asks for steps within
//!   15 ms, closer than any Marvelous ([`INNER`]).
//!
//! The play with the best score by one isn't always the best by another, so
//! the bests by each are lists of their own, under every timing, in
//! `scoring-scores.json`. That file can be deleted at any time: the game makes
//! it again from the play log and the other bests.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{JudgeTiming, Result, Score, ScoreEntry, Scoring};

/// The file's name in the config directory.
pub const FILE: &str = "scoring-scores.json";

/// How far off a step may be, in seconds of real time, to count in full for
/// the EX score.
pub const INNER: f64 = 0.015;

/// The judgments a score is made of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Marvelous, Perfect, Great, Good, Boo, Miss.
    pub taps: [u32; 6],
    /// The Marvelous ones within [`INNER`].
    pub inner: u32,
    /// Holds and rolls held.
    pub held: u32,
    pub mines: u32,
}

impl Counts {
    /// The ITG percent, 0 to 100, of a song with `steps` steps and holds (a
    /// jump is one step): 5 points for a Marvelous ("Fantastic") or a hold
    /// held, 4 for a Perfect, 2 for a Great, 6 off for a Boo ("Way Off") or a
    /// mine hit and 12 off for a Miss, out of 5 for each.
    pub fn itg(&self, steps: f64) -> f64 {
        let [m, p, g, _, b, x] = self.taps.map(f64::from);
        let (held, mines) = (f64::from(self.held), f64::from(self.mines));
        let points = 5.0 * (m + held) + 4.0 * p + 2.0 * g - 6.0 * (b + mines) - 12.0 * x;
        share(points, 5.0 * steps)
    }

    /// The EX score, 0 to 100, of a song with `steps` steps and holds, of
    /// which `holds` holds: 3.5 points for a step within [`INNER`], 3 for
    /// another Marvelous, 2 for a Perfect, 1 for a Great or a hold held and 1
    /// off for a mine hit, out of 3.5 for a step and 1 for a hold.
    pub fn ex(&self, steps: f64, holds: f64) -> f64 {
        let [m, p, g, ..] = self.taps.map(f64::from);
        let inner = f64::from(self.inner.min(self.taps[0]));
        let (held, mines) = (f64::from(self.held), f64::from(self.mines));
        let points = 3.0 * m + 0.5 * inner + 2.0 * p + g + held - mines;
        share(points, 3.5 * (steps - holds) + holds)
    }

    /// DDR's points, 0 to [`MOST`].
    pub fn ddr(&self, steps: f64) -> f64 {
        let [m, p, g, o, ..] = self.taps;
        ddr_score([m, p, g, o], self.held, steps.round() as u32)
    }

    /// How much of the most possible this is by `scoring`, 0 to 100, for a
    /// song with `steps` steps and holds, of which `holds` holds.
    pub fn by(&self, scoring: Scoring, steps: f64, holds: f64) -> f64 {
        match scoring {
            Scoring::Percent => {
                let [m, p, g, ..] = self.taps.map(f64::from);
                let (held, mines) = (f64::from(self.held), f64::from(self.mines));
                share(3.0 * (m + held) + 2.0 * p + g - 2.0 * mines, 3.0 * steps)
            }
            Scoring::Itg => self.itg(steps),
            Scoring::Ddr => self.ddr(steps) * 100.0 / MOST,
            Scoring::Ex => self.ex(steps, holds),
        }
    }
}

fn share(points: f64, of: f64) -> f64 {
    if of <= 0.0 {
        return 0.0;
    }
    (points * 100.0 / of).clamp(0.0, 100.0)
}

/// A percent as ITG shows it: two decimals, rounded down ("99.99%" is never
/// shown as 100%).
pub fn percent_shown(percent: f64) -> f64 {
    ((percent + 1e-7) * 100.0).floor() / 100.0
}

/// ITG's grade for its percent: one star to four, then S+ to D.
pub fn itg_grade(percent: f64, failed: bool) -> &'static str {
    const GRADES: [(f64, &str); 16] = [
        (100.0, "\u{2605}\u{2605}\u{2605}\u{2605}"),
        (99.0, "\u{2605}\u{2605}\u{2605}"),
        (98.0, "\u{2605}\u{2605}"),
        (96.0, "\u{2605}"),
        (94.0, "S+"),
        (92.0, "S"),
        (89.0, "S-"),
        (86.0, "A+"),
        (83.0, "A"),
        (80.0, "A-"),
        (76.0, "B+"),
        (72.0, "B"),
        (68.0, "B-"),
        (64.0, "C+"),
        (60.0, "C"),
        (55.0, "C-"),
    ];
    if failed {
        return "F";
    }
    let found = GRADES.iter().find(|(from, _)| percent + 1e-7 >= *from);
    found.map_or("D", |(_, g)| g)
}

/// The most points a song gives.
pub const MOST: f64 = 1_000_000.0;

/// DDR's points for these judgments of a song with `steps` steps and holds.
///
/// Every step (a jump is one) and every hold is worth the same share of
/// 1,000,000. Marvelous and a held hold give all of it, Perfect 10 points
/// less, Great 60% and Good 20% less 10. The rest gives nothing. DDR has no
/// single mines, so hitting one costs life but no points.
pub fn ddr_score([marvelous, perfect, great, good]: [u32; 4], held: u32, steps: u32) -> f64 {
    if steps == 0 {
        return 0.0;
    }
    let each = MOST / f64::from(steps);
    let n = f64::from;
    let of = |share: f64| (each * share - 10.0).max(0.0);
    let points =
        n(marvelous + held) * each + n(perfect) * of(1.0) + n(great) * of(0.6) + n(good) * of(0.2);
    points.clamp(0.0, MOST)
}

/// The points as DDR shows them: in tens, rounded down.
pub fn ddr_shown(points: f64) -> u32 {
    // All the shares of a perfect song can add up to a hair less.
    ((points + 1e-3) / 10.0) as u32 * 10
}

/// DDR's grade for a score, since DDR A.
pub fn ddr_grade(points: f64, failed: bool) -> &'static str {
    const GRADES: [(u32, &str); 14] = [
        (990_000, "AAA"),
        (950_000, "AA+"),
        (900_000, "AA"),
        (890_000, "AA-"),
        (850_000, "A+"),
        (800_000, "A"),
        (790_000, "A-"),
        (750_000, "B+"),
        (700_000, "B"),
        (690_000, "B-"),
        (650_000, "C+"),
        (600_000, "C"),
        (590_000, "C-"),
        (550_000, "D+"),
    ];
    if failed {
        return "E";
    }
    let points = ddr_shown(points);
    let found = GRADES.iter().find(|(from, _)| points >= *from);
    found.map_or("D", |(_, g)| g)
}

impl Score {
    /// How much of the most possible this is, 0 to 100, by `scoring`: the
    /// saved percent, or worked out from the judgments.
    pub fn by(&self, scoring: Scoring) -> f64 {
        let taps = [
            self.marvelous,
            self.perfect,
            self.great,
            self.good,
            self.boo,
            self.miss,
        ];
        let rows = taps.iter().sum::<u32>();
        if scoring == Scoring::Percent || rows == 0 {
            // Without judgments only a percent is known, by this scoring.
            return self.percent.clamp(0.0, 100.0);
        }
        let n = f64::from;
        let holds = n(self.ok + self.ng);
        let mut steps = n(rows) + holds;
        let got = n(self.marvelous + self.ok) * 3.0 + n(self.perfect) * 2.0 + n(self.great);
        let percent = self.percent / 100.0;
        let mines = self.mines.unwrap_or_else(|| {
            // What the percent is short of its steps, 2 points a mine.
            let short = (got - percent * 3.0 * steps) / 2.0;
            if self.failed || percent <= 0.0 {
                0
            } else {
                short.round().max(0.0) as u32
            }
        });
        if self.failed && percent > 0.0 {
            // Stopped at the fail: the percent is out of the whole song.
            steps = steps.max(((got - 2.0 * n(mines)) / (3.0 * percent)).round());
        }
        let counts = Counts {
            taps,
            inner: self.inner.unwrap_or_else(|| likely_inner(taps[0], rows)),
            held: self.ok,
            mines,
        };
        counts.by(scoring, steps, holds)
    }

    /// The grade by `scoring`. The EX score has none of its own: it goes with
    /// ITG's, as in ITG's themes.
    pub fn grade_by(&self, scoring: Scoring) -> &str {
        match scoring {
            Scoring::Percent if self.failed => "F",
            Scoring::Percent => &self.grade,
            Scoring::Itg => itg_grade(self.by(scoring), self.failed),
            Scoring::Ddr => ddr_grade(self.by(scoring) * MOST / 100.0, self.failed),
            // Of an estimated one only the EX score is known.
            Scoring::Ex if !self.failed && self.marvelous + self.perfect + self.great == 0 => "",
            Scoring::Ex => itg_grade(self.by(Scoring::Itg), self.failed),
        }
    }
}

/// About how many of `marvelous` were within [`INNER`], of `rows` steps, where
/// it isn't known (a best from another PC with an older version of the game).
/// From 120 plays of one player: 44% with 30% Marvelous, 76% with 70%.
fn likely_inner(marvelous: u32, rows: u32) -> u32 {
    let of = f64::from(marvelous) / f64::from(rows.max(1));
    (f64::from(marvelous) * (0.2 + 0.8 * of)).round() as u32
}

/// The bests by one scoring, under each timing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ByTiming {
    pub itg: Vec<ScoreEntry>,
    pub ddr: Vec<ScoreEntry>,
    pub stepmania: Vec<ScoreEntry>,
}

/// What `scoring-scores.json` holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScoringScores {
    /// Unix seconds of the last score in here. Newer bests elsewhere were set
    /// by an older version of the game.
    pub seen: u64,
    pub itg: ByTiming,
    pub ddr: ByTiming,
    pub ex: ByTiming,
}

impl ScoringScores {
    /// The bests by `s` under `t`; `None` for the percent's, which aren't here.
    pub(crate) fn of(&self, t: JudgeTiming, s: Scoring) -> Option<&Vec<ScoreEntry>> {
        let by = match s {
            Scoring::Percent => return None,
            Scoring::Itg => &self.itg,
            Scoring::Ddr => &self.ddr,
            Scoring::Ex => &self.ex,
        };
        Some(match t {
            JudgeTiming::Itg => &by.itg,
            JudgeTiming::Ddr => &by.ddr,
            JudgeTiming::Stepmania => &by.stepmania,
        })
    }

    pub(crate) fn of_mut(&mut self, t: JudgeTiming, s: Scoring) -> Option<&mut Vec<ScoreEntry>> {
        let by = match s {
            Scoring::Percent => return None,
            Scoring::Itg => &mut self.itg,
            Scoring::Ddr => &mut self.ddr,
            Scoring::Ex => &mut self.ex,
        };
        Some(match t {
            JudgeTiming::Itg => &mut by.itg,
            JudgeTiming::Ddr => &mut by.ddr,
            JudgeTiming::Stepmania => &mut by.stepmania,
        })
    }

    /// Nothing where the file is missing or unreadable: it is made again.
    pub(crate) fn load(dir: &Path) -> ScoringScores {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, dir: &Path) -> Result<()> {
        let text = serde_json::to_vec(self).unwrap_or_default();
        crate::atomic_write(&dir.join(FILE), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_follow_ddrs_formula() {
        // 1,000 steps: 1,000 points each.
        assert_eq!(ddr_score([1000, 0, 0, 0], 0, 1000), MOST);
        assert_eq!(ddr_score([990, 0, 0, 0], 10, 1000), MOST);
        assert_eq!(ddr_score([0, 1000, 0, 0], 0, 1000), 990_000.0);
        assert_eq!(ddr_score([600, 300, 100, 0], 0, 1000), 956_000.0);
        assert_eq!(ddr_score([0, 0, 0, 10], 0, 1000), 1_900.0);
        assert_eq!(ddr_score([0; 4], 0, 0), 0.0);
        // A perfect song shows all of it, however the shares round.
        for n in 1..3000 {
            assert_eq!(ddr_shown(ddr_score([n, 0, 0, 0], 0, n)), 1_000_000, "{n}");
        }
        assert_eq!(ddr_shown(956_009.9), 956_000);
    }

    #[test]
    fn grades_since_ddr_a() {
        let g = |p| ddr_grade(p, false);
        assert_eq!(g(1_000_000.0), "AAA");
        assert_eq!(g(989_999.0), "AA+");
        assert_eq!(g(900_000.0), "AA");
        assert_eq!(g(549_990.0), "D");
        assert_eq!(ddr_grade(990_000.0, true), "E");
    }

    #[test]
    fn itg_and_ex_percents() {
        // 8 steps and 2 holds: 50 points for ITG, 30 for EX.
        let c = Counts {
            taps: [4, 1, 1, 0, 1, 1],
            inner: 2,
            held: 1,
            mines: 1,
        };
        // 20 + 4 + 2 - 6 - 12 + 5 - 6, and 7 + 6 + 2 + 1 + 1 - 1.
        assert!((c.itg(10.0) - 14.0).abs() < 1e-9);
        assert!((c.ex(10.0, 2.0) - 1600.0 / 30.0).abs() < 1e-9);
        let best = Counts {
            taps: [8, 0, 0, 0, 0, 0],
            inner: 8,
            held: 2,
            mines: 0,
        };
        for s in Scoring::ALL {
            assert_eq!(best.by(s, 10.0, 2.0), 100.0);
        }
        let none = Counts {
            taps: [0, 0, 0, 0, 0, 8],
            ..Counts::default()
        };
        assert_eq!(none.itg(8.0), 0.0);
        assert_eq!(percent_shown(99.999), 99.99);
        assert_eq!(percent_shown(14.0), 14.0);
    }

    #[test]
    fn itg_grades() {
        let g = |p| itg_grade(p, false);
        assert_eq!(g(100.0), "\u{2605}\u{2605}\u{2605}\u{2605}");
        assert_eq!(g(99.99), "\u{2605}\u{2605}\u{2605}");
        assert_eq!((g(96.0), g(95.99)), ("\u{2605}", "S+"));
        assert_eq!((g(83.0), g(55.0), g(54.99)), ("A", "C-", "D"));
        assert_eq!(itg_grade(97.0, true), "F");
    }

    #[test]
    fn a_saved_score_by_each_scoring() {
        let s = Score {
            percent: 2500.0 / 30.0,
            marvelous: 600,
            perfect: 300,
            great: 100,
            ..Score::default()
        };
        assert!((s.by(Scoring::Ddr) - 95.6).abs() < 1e-9);
        assert!((s.by(Scoring::Itg) - 88.0).abs() < 1e-9);
        // 408 of the 600 taken for within 15 ms: 2,704 of 3,500.
        assert!((s.by(Scoring::Ex) - 2704.0 / 35.0).abs() < 1e-9);
        let exact = Score {
            inner: Some(500),
            ..s.clone()
        };
        assert!((exact.by(Scoring::Ex) - 2750.0 / 35.0).abs() < 1e-9);
        assert_eq!(exact.grade_by(Scoring::Ex), "A+");
        assert_eq!(s.grade_by(Scoring::Ddr), "AA+");
        // 10 points less than its steps give: 5 mines hit, 30 off for ITG.
        let mines = Score {
            percent: 2490.0 / 30.0,
            ..s.clone()
        };
        assert!((mines.by(Scoring::Itg) - (88.0 - 0.6)).abs() < 1e-9);
        // Failed and stopped halfway: out of the whole song.
        let half = Score {
            percent: 50.0,
            marvelous: 500,
            failed: true,
            ..Score::default()
        };
        assert_eq!(half.by(Scoring::Ddr), 50.0);
        assert_eq!(half.by(Scoring::Itg), 50.0);
        assert_eq!(half.grade_by(Scoring::Itg), "F");
        let bare = Score {
            percent: 80.0,
            ..Score::default()
        };
        for by in Scoring::ALL {
            assert_eq!(bare.by(by), 80.0);
        }
    }
}
