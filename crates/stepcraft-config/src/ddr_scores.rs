//! Dance Dance Revolution's scoring, and the best scores by it.
//!
//! The formula is the one since DDR A (2016), as players worked it out
//! (RemyWiki, "DanceDanceRevolution SuperNOVA2 Scoring System"); Konami
//! publishes none. Nothing was found that says DDR WORLD changed it.
//!
//! The play with the best percent isn't always the one with the most points,
//! so the bests by points are lists of their own, under every timing, in
//! `ddr-scores.json`. That file can be deleted at any time: the game makes it
//! again from the play log and the other bests.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{JudgeTiming, Result, Score, ScoreEntry};

/// The file's name in the config directory.
pub const FILE: &str = "ddr-scores.json";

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
    /// This score by DDR's scoring, 0 to 1,000,000, from its judgments.
    pub fn ddr(&self) -> f64 {
        let taps = [self.marvelous, self.perfect, self.great, self.good];
        let rows = taps.iter().sum::<u32>() + self.boo + self.miss;
        let judged = rows + self.ok + self.ng;
        if rows == 0 {
            // Only a percent is known.
            return self.percent.clamp(0.0, 100.0) * MOST / 100.0;
        }
        let mut steps = f64::from(judged);
        if self.failed && self.percent > 0.0 {
            // Stopped at the fail: the percent is out of the whole song.
            let n = f64::from;
            let got = n(self.marvelous + self.ok) * 3.0 + n(self.perfect) * 2.0 + n(self.great);
            steps = steps.max(got * 100.0 / (3.0 * self.percent)).round();
        }
        ddr_score(taps, self.ok, steps as u32)
    }
}

/// What `ddr-scores.json` holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DdrScores {
    /// Unix seconds of the last score in here. Newer bests elsewhere were set
    /// by an older version of the game.
    pub seen: u64,
    pub itg: Vec<ScoreEntry>,
    pub ddr: Vec<ScoreEntry>,
    pub stepmania: Vec<ScoreEntry>,
}

impl DdrScores {
    /// The bests under `t`.
    pub fn of(&self, t: JudgeTiming) -> &Vec<ScoreEntry> {
        match t {
            JudgeTiming::Itg => &self.itg,
            JudgeTiming::Ddr => &self.ddr,
            JudgeTiming::Stepmania => &self.stepmania,
        }
    }

    pub(crate) fn of_mut(&mut self, t: JudgeTiming) -> &mut Vec<ScoreEntry> {
        match t {
            JudgeTiming::Itg => &mut self.itg,
            JudgeTiming::Ddr => &mut self.ddr,
            JudgeTiming::Stepmania => &mut self.stepmania,
        }
    }

    /// Nothing where the file is missing or unreadable: it is made again.
    pub(crate) fn load(dir: &Path) -> DdrScores {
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
    fn a_saved_score_says_its_points() {
        let s = Score {
            percent: 83.33,
            marvelous: 600,
            perfect: 300,
            great: 100,
            ..Score::default()
        };
        assert_eq!(s.ddr(), 956_000.0);
        // Failed and stopped halfway: out of the whole song.
        let half = Score {
            percent: 50.0,
            marvelous: 500,
            failed: true,
            ..Score::default()
        };
        assert_eq!(half.ddr(), 500_000.0);
        let bare = Score {
            percent: 80.0,
            ..Score::default()
        };
        assert_eq!(bare.ddr(), 800_000.0);
    }
}
