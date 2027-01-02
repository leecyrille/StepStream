//! How earlier plays of the same steps went, moment by moment: the lines
//! over the setup's time bar that show what is worth practicing (Lee,
//! Dec 28: "show a performance graph over the timeline so people can easily
//! map what they should practice. show multiple lines, including their best
//! result"). See docs/SPEC.md "Practice a section".
//!
//! They come from the play log, which is read on a thread of its own, with
//! the saved passes of earlier practices: those count for the best result of
//! a section only.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use stepcraft_chart::TimingData;
use stepcraft_config::{JudgeTiming, Launchers, Modifiers, PlayStyle};
use stepcraft_gameplay::{ChartTotals, TimingWindows};

use crate::app::Ctx;
use crate::moments::{self, Judged};
use crate::rescore;

use super::runs::{self, Run, Take};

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
    /// The play's score ([`crate::scoring`]).
    pub score: Option<f64>,
    rows: Rows,
    /// Accuracy (0-1) at each of [`POINTS`] moments of the song; `None` where
    /// there are no steps.
    pub points: Vec<Option<f32>>,
}

impl Line {
    fn new(kind: Kind, score: Option<f64>, rows: Rows, whole: (f64, f64)) -> Line {
        let points = smooth(&rows, whole);
        Line {
            kind,
            score,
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
    score: Option<f64>,
    /// At normal song speed.
    normal: bool,
    rows: Rows,
}

/// What was played before.
#[derive(Debug, Clone, Default)]
struct Earlier {
    /// The lines of the time bar.
    lines: Vec<Line>,
    /// Plays of the song, whole or not, and passes of practices.
    takes: Vec<Take>,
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

/// Each player's lines and bests.
pub(super) struct History {
    loading: Option<Receiver<Vec<Earlier>>>,
    past: Vec<Earlier>,
    /// This practice's passes.
    takes: Vec<Vec<Take>>,
    practice: Vec<Option<Line>>,
    whole: (f64, f64),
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
        let plays = moments::log_files(&ctx.store);
        let passes = runs::files(ctx.store.dir());
        let names = ctx.store.launchers().clone();
        let (tx, rx) = mpsc::channel();
        let run = move || {
            let started = std::time::Instant::now();
            let earlier = read((&plays, &passes), &names, &wanted, &rules);
            log::info!(
                "practice: past plays read in {:.0} ms",
                started.elapsed().as_secs_f64() * 1000.0
            );
            // Only fails when the practice was left meanwhile.
            let _ = tx.send(earlier);
        };
        let thread = std::thread::Builder::new().name("past plays".into());
        if let Err(e) = thread.spawn(run) {
            log::warn!("past plays: {e}");
        }
        History {
            loading: Some(rx),
            past: vec![Earlier::default(); g.players.len()],
            takes: vec![Vec::new(); g.players.len()],
            practice: vec![None; g.players.len()],
            whole,
        }
    }

    /// Whether the earlier plays came in just now.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            return false;
        };
        match rx.try_recv() {
            Ok(earlier) => {
                self.past = earlier;
                self.loading = None;
                return true;
            }
            Err(mpsc::TryRecvError::Disconnected) => self.loading = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        false
    }

    /// Player `p`'s best result of the section from before this practice, and
    /// in it. See [`Take::run`].
    pub fn bests(
        &self,
        p: usize,
        span: (f64, f64),
        totals: ChartTotals,
        rate: f64,
    ) -> [Option<Run>; 2] {
        let past = self.past.get(p).into_iter().flat_map(|e| &e.takes);
        let now = self.takes.get(p).into_iter().flatten();
        [
            runs::best(past, span, totals, rate),
            runs::best(now, span, totals, rate),
        ]
    }

    /// The log has been read and there is nothing to show.
    pub fn is_empty(&self) -> bool {
        self.loading.is_none()
            && self.past.iter().all(|e| e.lines.is_empty())
            && self.practice.iter().all(Option::is_none)
    }

    /// Player `p`'s lines, the most important last. With `one`, only one:
    /// the best result, else the best there is.
    pub fn lines(&self, p: usize, one: bool) -> Vec<&Line> {
        let past = self.past.get(p).into_iter().flat_map(|e| &e.lines);
        let mut lines: Vec<&Line> = past.collect();
        if one {
            let best = lines.iter().position(|l| l.kind == Kind::Best);
            let last = lines.iter().position(|l| l.kind == Kind::Last);
            return best.or(last).map(|k| lines[k]).into_iter().collect();
        }
        lines.extend(self.practice.get(p).into_iter().flatten());
        lines
    }

    /// Player `p` finished a pass of the part from `from` to `to`: in the line
    /// of this practice it takes the place of what was there before.
    pub fn add_pass(&mut self, p: usize, take: Take, (from, to): (f64, f64)) {
        let new = take.rows();
        if let Some(takes) = self.takes.get_mut(p) {
            takes.push(take);
        }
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

fn read(
    (plays, passes): (&[PathBuf], &[PathBuf]),
    names: &Launchers,
    wanted: &[Wanted],
    rules: &Rules,
) -> Vec<Earlier> {
    let mut past: Vec<(Vec<Past>, Vec<Take>)> = wanted.iter().map(|_| Default::default()).collect();
    // One song for everyone. Most lines are other songs': they aren't parsed.
    let song = wanted.first().map(|w| w.song.as_str()).unwrap_or_default();
    let quoted = serde_json::to_string(song).unwrap_or_default();
    let plays = plays.iter().map(|f| (f, true));
    for (path, play) in plays.chain(passes.iter().map(|f| (f, false))) {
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
            for (w, (past, takes)) in wanted.iter().zip(&mut past) {
                let Some(take) = take(&v, names, w, rules) else {
                    continue;
                };
                if play {
                    past.extend(whole_play(&v, &take, rules));
                }
                takes.push(take);
            }
        }
    }
    let earlier = |(w, (past, takes)): (&Wanted, (Vec<Past>, Vec<Take>))| Earlier {
        lines: lines(past, w.whole),
        takes,
    };
    wanted.iter().zip(past).map(earlier).collect()
}

/// The song time from which a play was of another level, if it was.
fn other_level(v: &serde_json::Value) -> Option<f64> {
    let result = &v["result"];
    let dropped = result["dropped_to"].as_i64().is_some();
    result["level_changes"][0]["t"]
        .as_f64()
        .or(result["failed_at"].as_f64().filter(|_| dropped))
}

/// What was judged in a line of the play log or of the saved passes, if it is
/// one of those wanted.
fn take(v: &serde_json::Value, names: &Launchers, w: &Wanted, rules: &Rules) -> Option<Take> {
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
    let until = other_level(v).unwrap_or(f64::MAX);
    let events = v["events"].as_array()?;
    let steps: Vec<Judged> = events
        .iter()
        .filter_map(Judged::from_json)
        // The oldest lines don't say which row of the chart it was.
        .filter(|s| s.row.is_some() && s.t < until)
        .collect();
    let others = events.iter().filter_map(|e| {
        let (t, r) = (e["t"].as_f64()?, e["r"].as_i64()?);
        (t < until).then_some((t, r as i32, e["k"].as_str()?))
    });
    let was = moments::windows_of(v);
    let now = Some(&rules.windows).filter(|now| **now != was);
    let take = Take::new(&steps, others, &moments::rates_of(v), &was, now, &w.timing);
    (!steps.is_empty()).then_some(take)
}

/// The play of a whole song that `take` is, `v` in the play log.
fn whole_play(v: &serde_json::Value, take: &Take, rules: &Rules) -> Option<Past> {
    let result = &v["result"];
    let dropped = result["dropped_to"].as_i64().is_some();
    let whole = !dropped && !result["failed"].as_bool().unwrap_or(false);
    Some(Past {
        at: v["time"].as_u64()?,
        score: rescore::score_of(v, rules.timing).filter(|_| whole),
        normal: take.rates.iter().all(|r| crate::speed::is_normal(r.1)),
        rows: take.rows(),
    })
}

/// The lines for one player's plays, the most important last.
fn lines(mut past: Vec<Past>, whole: (f64, f64)) -> Vec<Line> {
    // A slower song is easier: those only count when there is nothing else.
    if past.iter().any(|p| p.normal) {
        past.retain(|p| p.normal);
    }
    past.sort_by_key(|p| p.at);
    let score = |k: &usize| past[*k].score.unwrap_or(-1.0);
    let best = (0..past.len())
        .filter(|k| past[*k].score.is_some())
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
            lines.push(Line::new(kind, p.score, p.rows.clone(), whole));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: (f64, f64) = (0.0, 112.0);

    fn past(at: u64, score: Option<f64>, points: f32, n: usize) -> Past {
        Past {
            at,
            score,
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
        assert_eq!((l[2].kind, l[2].score), (Kind::Best, Some(90.0)));
        assert_eq!((l[1].kind, l[1].score), (Kind::Last, Some(80.0)));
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
        assert_eq!(lines(vec![slow.clone()], WHOLE)[0].score, Some(99.0));
        let l = lines(vec![slow, past(2, Some(70.0), 0.7, 200)], WHOLE);
        assert_eq!((l.len(), l[0].score), (1, Some(70.0)));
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

    /// A step a second from `from` to `to`, at 120 BPM.
    fn line_of(from: i32, to: i32, k: &str) -> serde_json::Value {
        let step = |t: i32| {
            let o = (k != "Miss").then_some(5.0);
            serde_json::json!({ "t": t, "r": t * 96, "c": 0, "k": k, "o": o })
        };
        serde_json::json!({
            "profile": "Alex", "time": 7,
            "chart": { "song": "A/B", "style": "dance-single", "difficulty": "Hard", "steps": "s1" },
            "setup": { "timing": "itg", "music_rate": 1.0, "side": "pad" },
            "events": (from..to).map(step).collect::<Vec<_>>(),
        })
    }

    fn wanted() -> Wanted {
        Wanted {
            profile: "Alex".into(),
            side: PlayStyle::Pad,
            song: "A/B".into(),
            style: "dance-single",
            difficulty: "Hard",
            steps: "s1".into(),
            hash: String::new(),
            chart: 0,
            timing: TimingData::constant(120.0, 0.0),
            whole: (0.0, 60.0),
        }
    }

    #[test]
    fn the_best_comes_from_plays_and_saved_passes() {
        let dir = tempfile::tempdir().unwrap();
        let save = |name: &str, lines: &[serde_json::Value]| {
            let path = dir.path().join(name);
            let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
            std::fs::write(&path, text).unwrap();
            path
        };
        // A song that was left at 30 s, and a good pass of 10 to 20 s.
        let plays = save("plays", &[line_of(0, 30, "W4")]);
        let mut other = line_of(10, 20, "W1");
        other["profile"] = "Sam".into();
        let passes = save("passes", &[line_of(10, 20, "W2"), other]);
        let rules = Rules {
            timing: JudgeTiming::Itg,
            windows: TimingWindows::ITG,
        };
        let names = Launchers::default();
        let e = read((&[plays], &[passes]), &names, &[wanted()], &rules).remove(0);
        // The time bar's lines are of plays only.
        assert_eq!(e.lines.len(), 0, "30 rows are too few for a last play");
        assert_eq!(e.takes.len(), 2);
        let totals = |step_rows| ChartTotals {
            step_rows,
            ..Default::default()
        };
        let best = |from, to, n| runs::best(e.takes.iter(), (from, to), totals(n), 1.0);
        let level = |r: Option<Run>| r.map(|r| r.line[0].unwrap());
        assert!(level(best(10.0, 20.0, 10)) > level(best(5.0, 15.0, 10)));
        assert!(best(25.0, 35.0, 10).is_none());
    }
}
