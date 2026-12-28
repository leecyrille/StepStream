//! How earlier plays of the same steps went, moment by moment: the lines
//! over the setup's time bar that show what is worth practicing (Lee,
//! Dec 28: "show a performance graph over the timeline so people can easily
//! map what they should practice. show multiple lines, including their best
//! result"). See docs/SPEC.md "Practice a section".
//!
//! They come from the play log, which is read on a thread of its own.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use stepcraft_chart::TimingData;
use stepcraft_config::{JudgeTiming, Launchers, Modifiers, PlayStyle};
use stepcraft_gameplay::TimingWindows;

use crate::app::Ctx;
use crate::moments::{self, Judged};
use crate::playlog::StepLog;
use crate::rescore;

/// The average is over this many plays, the latest ones.
const RECENT: usize = 10;
/// With fewer it would say no more than the other lines.
const RECENT_MIN: usize = 3;
/// A play left after fewer rows of steps than this isn't the last result.
const LAST_MIN: usize = 32;
/// Moments along the song a line has.
const POINTS: usize = 224;
/// A moment is the steps up to this far around it (song seconds), the nearest
/// the most.
const AROUND: f64 = 2.5;

/// A row of steps: song time, and its share (0-1) of the score's points.
type Rows = Vec<(f64, f32)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Best,
    /// The latest play, when it isn't the best one.
    Last,
    /// Of this many plays.
    Average(usize),
    /// The passes of this practice.
    Practice,
}

/// One line of the graph.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Line {
    pub kind: Kind,
    /// The play's score, percent.
    pub percent: Option<f64>,
    rows: Rows,
    /// Accuracy (0-1) at each of [`POINTS`] moments of the song; `None` where
    /// there are no steps.
    pub points: Vec<Option<f32>>,
}

impl Line {
    fn new(kind: Kind, percent: Option<f64>, rows: Rows, whole: (f64, f64)) -> Line {
        let points = smooth(&rows, whole);
        Line {
            kind,
            percent,
            rows,
            points,
        }
    }

    /// The accuracy (0-1) from song time `from` to `to`.
    pub fn within(&self, from: f64, to: f64) -> Option<f64> {
        let inside = self.rows.iter().filter(|r| (from..to).contains(&r.0));
        let (sum, n) = inside.fold((0.0, 0u32), |(s, n), r| (s + f64::from(r.1), n + 1));
        (n > 0).then(|| sum / f64::from(n))
    }
}

/// The accuracy around each of [`POINTS`] moments from `whole.0` to `whole.1`.
fn smooth(rows: &Rows, (from, to): (f64, f64)) -> Vec<Option<f32>> {
    let each = (to - from).max(0.001) / POINTS as f64;
    let around = AROUND.max(each);
    // Not a bit further than the steps go.
    let first = rows.iter().map(|r| r.0).fold(f64::MAX, f64::min) - each;
    let last = rows.iter().map(|r| r.0).fold(f64::MIN, f64::max) + each;
    (0..POINTS)
        .map(|k| {
            let mid = from + (k as f64 + 0.5) * each;
            if !(first..=last).contains(&mid) {
                return None;
            }
            let (mut sum, mut weight) = (0.0, 0.0);
            for (t, points) in rows {
                let w = (1.0 - (t - mid).abs() / around).max(0.0);
                sum += w * f64::from(*points);
                weight += w;
            }
            (weight > 0.25).then(|| (sum / weight) as f32)
        })
        .collect()
}

/// One earlier play.
#[derive(Debug, Clone, PartialEq)]
struct Past {
    /// Unix seconds at its end.
    at: u64,
    /// Its score under today's timing, if the song was played to the end as it
    /// was picked and not failed.
    percent: Option<f64>,
    /// At normal song speed.
    normal: bool,
    rows: Rows,
}

/// Whose plays of what.
struct Wanted {
    profile: String,
    side: PlayStyle,
    song: String,
    style: &'static str,
    difficulty: &'static str,
    /// The steps as they are now, and the simfile, for lines from before the
    /// log had the steps.
    steps: String,
    hash: String,
    chart: usize,
    timing: TimingData,
    whole: (f64, f64),
}

/// How steps are judged now.
#[derive(Clone)]
struct Rules {
    timing: JudgeTiming,
    windows: TimingWindows,
}

/// Each player's lines.
pub(super) struct History {
    loading: Option<Receiver<Vec<Vec<Line>>>>,
    past: Vec<Vec<Line>>,
    practice: Vec<Option<Line>>,
    whole: (f64, f64),
    windows: TimingWindows,
}

impl History {
    /// Starts reading the play log for every player of `g`, whose song goes
    /// from `whole.0` to `whole.1`.
    pub fn load(ctx: &Ctx, g: &super::GameplayScreen, whole: (f64, f64)) -> History {
        let settings = &ctx.store.settings().gameplay;
        let rules = Rules {
            timing: settings.timing,
            windows: super::windows_from(settings),
        };
        let style = super::super::style_name(super::super::ChartStyle::for_mode(g.mode));
        let wanted: Vec<Wanted> = g
            .players
            .iter()
            .map(|pl| Wanted {
                profile: pl.preset.name.clone(),
                side: pl.preset.play_style,
                song: g.meta.summary.id.clone(),
                style,
                difficulty: pl.chart.difficulty.as_str(),
                steps: g.originals.hashes(pl.chart_index).steps,
                hash: g.meta.hash.clone(),
                chart: pl.chart_index,
                timing: pl.timing.clone(),
                whole,
            })
            .collect();
        let windows = rules.windows.clone();
        let files = moments::log_files(ctx.store.dir());
        let names = ctx.store.launchers().clone();
        let (tx, rx) = mpsc::channel();
        let run = move || {
            let started = std::time::Instant::now();
            let lines = read(&files, &names, &wanted, &rules);
            log::info!(
                "practice: past plays read in {:.0} ms",
                started.elapsed().as_secs_f64() * 1000.0
            );
            // Only fails when the practice was left meanwhile.
            let _ = tx.send(lines);
        };
        let thread = std::thread::Builder::new().name("past plays".into());
        if let Err(e) = thread.spawn(run) {
            log::warn!("past plays: {e}");
        }
        History {
            loading: Some(rx),
            past: vec![Vec::new(); g.players.len()],
            practice: vec![None; g.players.len()],
            whole,
            windows,
        }
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.loading else { return };
        match rx.try_recv() {
            Ok(lines) => {
                self.past = lines;
                self.loading = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => self.loading = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    /// The log has been read and there is nothing to show.
    pub fn is_empty(&self) -> bool {
        self.loading.is_none()
            && self.past.iter().all(Vec::is_empty)
            && self.practice.iter().all(Option::is_none)
    }

    /// Player `p`'s lines, the most important last. With `one`, only one:
    /// the best result, else the best there is.
    pub fn lines(&self, p: usize, one: bool) -> Vec<&Line> {
        let past = self.past.get(p).into_iter().flatten();
        let mut lines: Vec<&Line> = past.collect();
        if one {
            let best = lines.iter().position(|l| l.kind == Kind::Best);
            let last = lines.iter().position(|l| l.kind == Kind::Last);
            return best.or(last).map(|k| lines[k]).into_iter().collect();
        }
        lines.extend(self.practice.get(p).into_iter().flatten());
        lines
    }

    /// Player `p` finished a pass of the part from `from` to `to`: it takes the
    /// place of what was practiced there before.
    pub fn add_pass(
        &mut self,
        p: usize,
        events: &[StepLog],
        timing: &TimingData,
        (from, to): (f64, f64),
    ) {
        let steps: Vec<Judged> = events.iter().filter_map(Judged::of).collect();
        // Nobody was stepping.
        if steps.iter().all(|s| s.offset.is_none()) {
            return;
        }
        let new = rows(&steps, &[], &self.windows, &self.windows, timing);
        let Some(line) = self.practice.get_mut(p).filter(|_| !new.is_empty()) else {
            return;
        };
        let mut all = line.take().map_or(Vec::new(), |l| l.rows);
        all.retain(|r| !(from..to).contains(&r.0));
        all.extend(new);
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        *line = Some(Line::new(Kind::Practice, None, all, self.whole));
    }
}

/// Each row's time in the song and share of the points under `now`, judged
/// with the windows `was`.
fn rows(
    steps: &[Judged],
    rates: &moments::Rates,
    was: &TimingWindows,
    now: &TimingWindows,
    timing: &TimingData,
) -> Rows {
    moments::rows(steps, rates, was.boo_window())
        .into_iter()
        .map(|(row, steps)| {
            let mut offsets = steps.iter().map(|(_, s)| s.offset);
            // Judged by its last step; one missed is all of it.
            let last = offsets.try_fold(f64::MIN, |a, o| Some(a.max(o?)));
            let points = last.map_or(0.0, |o| moments::points(o, now) / 3.0);
            (timing.time_at_row(row), points as f32)
        })
        .collect()
}

fn read(files: &[PathBuf], names: &Launchers, wanted: &[Wanted], rules: &Rules) -> Vec<Vec<Line>> {
    let mut past: Vec<Vec<Past>> = wanted.iter().map(|_| Vec::new()).collect();
    // One song for everyone. Most lines are other songs': they aren't parsed.
    let song = wanted.first().map(|w| w.song.as_str()).unwrap_or_default();
    let quoted = serde_json::to_string(song).unwrap_or_default();
    for path in files {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                log::warn!("can't read {}: {e}", path.display());
                continue;
            }
        };
        for line in text.lines().filter(|l| l.contains(&quoted)) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            for (w, past) in wanted.iter().zip(&mut past) {
                past.extend(play(&v, names, w, rules));
            }
        }
    }
    let lines = |(w, past): (&Wanted, Vec<Past>)| lines(past, w.whole);
    wanted.iter().zip(past).map(lines).collect()
}

/// A line of the play log, if it is one of the plays wanted.
fn play(v: &serde_json::Value, names: &Launchers, w: &Wanted, rules: &Rules) -> Option<Past> {
    let (chart, setup, result) = (&v["chart"], &v["setup"], &v["result"]);
    let is = |v: &serde_json::Value, s: &str| v.as_str() == Some(s);
    let same_steps = match chart["steps"].as_str() {
        Some(steps) if !steps.is_empty() => steps == w.steps,
        _ => is(&chart["hash"], &w.hash) && chart["chart"].as_u64() == Some(w.chart as u64),
    };
    let same = is(&chart["song"], &w.song)
        && is(&chart["style"], w.style)
        && is(&chart["difficulty"], w.difficulty)
        && same_steps
        && names.current_name(v["profile"].as_str()?) == w.profile
        && moments::side_of(v) == w.side;
    let mods: Modifiers = serde_json::from_value(setup["mods"].clone()).unwrap_or_default();
    if !same || mods.changes_difficulty() || result["abandoned"].as_bool().unwrap_or(false) {
        return None;
    }
    // From here on it was another level.
    let changed = result["level_changes"][0]["t"].as_f64();
    let dropped = result["dropped_to"].as_i64().is_some();
    let until = changed
        .or(result["failed_at"].as_f64().filter(|_| dropped))
        .unwrap_or(f64::MAX);
    let events = v["events"].as_array()?;
    let steps: Vec<Judged> = events
        .iter()
        .filter_map(Judged::from_json)
        // The oldest lines don't say which row of the chart it was.
        .filter(|s| s.row.is_some() && s.t < until)
        .collect();
    let rates = moments::rates_of(v);
    let rows = rows(
        &steps,
        &rates,
        &moments::windows_of(v),
        &rules.windows,
        &w.timing,
    );
    let normal = rates.iter().all(|r| crate::speed::is_normal(r.1));
    let whole = !dropped && !result["failed"].as_bool().unwrap_or(false);
    Some(Past {
        at: v["time"].as_u64()?,
        percent: rescore::percent_of(v, rules.timing).filter(|_| whole),
        normal,
        rows,
    })
    .filter(|p| !p.rows.is_empty())
}

/// The lines for one player's plays, the most important last.
fn lines(mut past: Vec<Past>, whole: (f64, f64)) -> Vec<Line> {
    // A slower song is easier: those only count when there is nothing else.
    if past.iter().any(|p| p.normal) {
        past.retain(|p| p.normal);
    }
    past.sort_by_key(|p| p.at);
    let score = |k: &usize| past[*k].percent.unwrap_or(-1.0);
    let best = (0..past.len())
        .filter(|k| past[*k].percent.is_some())
        .max_by(|a, b| score(a).total_cmp(&score(b)));
    let last = (0..past.len())
        .rev()
        .find(|k| past[*k].rows.len() >= LAST_MIN)
        .filter(|k| best != Some(*k));
    let recent = &past[past.len().saturating_sub(RECENT)..];
    let mut lines = Vec::new();
    if recent.len() >= RECENT_MIN {
        let rows = recent.iter().flat_map(|p| p.rows.clone()).collect();
        let kind = Kind::Average(recent.len());
        lines.push(Line::new(kind, None, rows, whole));
    }
    for (kind, k) in [(Kind::Last, last), (Kind::Best, best)] {
        if let Some(p) = k.map(|k| &past[k]) {
            lines.push(Line::new(kind, p.percent, p.rows.clone(), whole));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: (f64, f64) = (0.0, 112.0);

    fn past(at: u64, percent: Option<f64>, points: f32, n: usize) -> Past {
        Past {
            at,
            percent,
            normal: true,
            rows: (0..n).map(|i| (i as f64 * 0.5, points)).collect(),
        }
    }

    fn kinds(past: Vec<Past>) -> Vec<Kind> {
        lines(past, WHOLE).iter().map(|l| l.kind).collect()
    }

    #[test]
    fn best_last_and_average() {
        let plays = vec![
            past(3, Some(80.0), 0.8, 200),
            past(1, Some(70.0), 0.7, 200),
            past(2, Some(90.0), 0.9, 200),
        ];
        let l = lines(plays, WHOLE);
        assert_eq!(l.len(), 3);
        assert_eq!((l[2].kind, l[2].percent), (Kind::Best, Some(90.0)));
        assert_eq!((l[1].kind, l[1].percent), (Kind::Last, Some(80.0)));
        assert_eq!(l[0].kind, Kind::Average(3));
        assert!((l[0].within(10.0, 20.0).unwrap() - 0.8).abs() < 1e-6);
        assert_eq!(l[0].within(105.0, 110.0), None);
    }

    #[test]
    fn one_play_is_one_line() {
        assert_eq!(kinds(vec![past(1, Some(80.0), 0.8, 200)]), [Kind::Best]);
        // Failed: there is no best, but it says where it went wrong.
        assert_eq!(kinds(vec![past(1, None, 0.4, 200)]), [Kind::Last]);
        // The best is also the last one.
        let two = vec![past(1, Some(70.0), 0.7, 200), past(2, Some(80.0), 0.8, 200)];
        assert_eq!(kinds(two), [Kind::Best]);
        // Left after a few steps: not the last result.
        let left = vec![past(1, Some(70.0), 0.7, 200), past(2, None, 0.8, 5)];
        assert_eq!(kinds(left), [Kind::Best]);
        assert!(kinds(Vec::new()).is_empty());
    }

    #[test]
    fn slower_plays_count_only_without_others() {
        let mut slow = past(1, Some(99.0), 1.0, 200);
        slow.normal = false;
        assert_eq!(lines(vec![slow.clone()], WHOLE)[0].percent, Some(99.0));
        let l = lines(vec![slow, past(2, Some(70.0), 0.7, 200)], WHOLE);
        assert_eq!((l.len(), l[0].percent), (1, Some(70.0)));
    }

    #[test]
    fn a_line_dips_where_steps_were_lost_and_stops_without_any() {
        // Steps to 60 s, bad ones from 30 to 40 s.
        let rows: Rows = (0..240)
            .map(|i| f64::from(i) * 0.25)
            .map(|t| (t, if (30.0..40.0).contains(&t) { 0.2 } else { 1.0 }))
            .collect();
        let l = Line::new(Kind::Best, None, rows, WHOLE);
        let at = |t: f64| l.points[(t / WHOLE.1 * POINTS as f64) as usize];
        assert_eq!(at(20.0), Some(1.0));
        assert!((at(35.0).unwrap() - 0.2).abs() < 0.01);
        assert_eq!(at(61.0), None);
    }
}
