//! Which scale StepStream's own level numbers are shown on (Settings > Game &
//! menus "Level numbers"): In The Groove's, which everything is worked out and
//! saved on, or today's DDR (1 to 20, since DDR X).
//!
//! Only what is shown changes. Ratings, skills, level ranges and every rule
//! that compares them stay on the ITG scale, so switching back and forth loses
//! nothing. A pack's own number is shown as the pack has it.

use std::sync::atomic::{AtomicBool, Ordering};

use stepcraft_config::LevelScale;

/// What DDR levels 1 to 19 are on StepStream's scale, from 1,145 official
/// single and double charts of the DDR A era (docs/RATING.md, "Scales").
/// Singles and doubles share it, as they share a player's skill.
///
/// Fitted by Claude Opus 5.6, January 1, 2027, to version 3 of the rating
/// (`stepcraft_chart::rating`): refit it when that changes.
const DDR: [f64; 19] = [
    0.64, 1.31, 2.28, 2.97, 3.59, 4.34, 5.00, 5.57, 6.16, 6.79, 7.34, 7.79, 8.77, 9.49, 10.12,
    10.77, 11.53, 12.25, 12.91,
];
/// DDR levels to one of ours past both ends of the table.
const BEYOND: f64 = 1.5;

static SHOW_DDR: AtomicBool = AtomicBool::new(false);

/// Shows levels on `scale` from now on.
pub fn show_on(scale: LevelScale) {
    SHOW_DDR.store(scale == LevelScale::Ddr, Ordering::Relaxed);
}

fn scale() -> LevelScale {
    if SHOW_DDR.load(Ordering::Relaxed) {
        LevelScale::Ddr
    } else {
        LevelScale::Itg
    }
}

/// A level or skill as the number to show.
pub fn shown(level: f64) -> f64 {
    on(scale(), level)
}

/// The level that shows as `n`, for the lines of a graph.
pub fn that_shows(n: f64) -> f64 {
    from(scale(), n)
}

/// "9.4", or "14.0" on DDR's scale.
pub fn text(level: f64) -> String {
    format!("{:.1}", shown(level))
}

/// A whole level, as in a profile's range: "9", or "13" on DDR's scale.
pub fn whole(level: impl Into<f64>) -> String {
    format!("{:.0}", shown(level.into()))
}

fn on(scale: LevelScale, level: f64) -> f64 {
    let (first, last) = (DDR[0], DDR[DDR.len() - 1]);
    if scale == LevelScale::Itg || !level.is_finite() {
        level
    } else if level <= first {
        (1.0 + (level - first) * BEYOND).max(0.0)
    } else if level >= last {
        DDR.len() as f64 + (level - last) * BEYOND
    } else {
        let i = DDR.partition_point(|&l| l <= level);
        i as f64 + (level - DDR[i - 1]) / (DDR[i] - DDR[i - 1])
    }
}

fn from(scale: LevelScale, n: f64) -> f64 {
    let (first, last) = (DDR[0], DDR[DDR.len() - 1]);
    if scale == LevelScale::Itg {
        n
    } else if n <= 1.0 {
        first + (n - 1.0) / BEYOND
    } else if n >= DDR.len() as f64 {
        last + (n - DDR.len() as f64) / BEYOND
    } else {
        let i = n as usize;
        DDR[i - 1] + (n - i as f64) * (DDR[i] - DDR[i - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn itg_levels_stay_as_they_are() {
        for v in [0.0, 1.0, 9.4, 14.3] {
            assert_eq!(on(LevelScale::Itg, v), v);
            assert_eq!(from(LevelScale::Itg, v), v);
        }
    }

    #[test]
    fn ddr_levels_follow_the_table_and_go_on_past_it() {
        let ddr = |v| on(LevelScale::Ddr, v);
        assert_eq!(ddr(3.59), 5.0);
        assert_eq!(ddr(6.79), 10.0);
        assert_eq!(ddr(10.12), 15.0);
        assert!((ddr(13.91) - 20.5).abs() < 1e-9);
        assert_eq!(ddr(0.0), (1.0 - 0.64 * BEYOND).max(0.0));
        assert_eq!(ddr(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn harder_always_shows_higher_and_reads_back() {
        let mut before = -1.0;
        for i in 1..=180 {
            let v = f64::from(i) / 10.0;
            let n = on(LevelScale::Ddr, v);
            assert!(n > before, "{v}: {n}");
            assert!((from(LevelScale::Ddr, n) - v).abs() < 1e-9, "{v}");
            before = n;
        }
    }

    #[test]
    fn whole_levels_of_a_range_stay_apart() {
        let all: Vec<i32> = (1..=15)
            .map(|l| on(LevelScale::Ddr, f64::from(l)).round() as i32)
            .collect();
        assert!(all.windows(2).all(|w| w[0] < w[1]), "{all:?}");
    }
}
