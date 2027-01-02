//! The times a player went through the section being practiced: the last
//! pass, the best one this session and the best one ever (docs/SPEC.md
//! "Practice a section"; Lee, Jan 2, 2027).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use stepcraft_chart::TimingData;
use stepcraft_gameplay::{
    ChartTotals, GradeConfig, HoldResult, JudgeEvent, ScoreKeeper, ScoreWeights, TapJudgment,
    TimingWindows,
};

use crate::moments::{self, Judged, Rates};
use crate::playlog::StepLog;
use crate::rescore;

/// A moment is the steps up to this share of the section around it, within
/// these song seconds.
const AROUND: f64 = 1.0 / 12.0;
const AROUND_S: (f64, f64) = (0.5, 2.5);
/// Moments along the section a line has.
pub(super) const POINTS: usize = 160;

/// A row of steps: song time, and its share (0-1) of the points.
pub(super) type Row = (f64, f32);

/// Something that was judged.
#[derive(Debug, Clone, PartialEq)]
struct Beat {
    /// Its row in the chart and when that is due (song time).
    row: i32,
    due: f64,
    /// When it counted: a row of steps when it was due, the rest when judged.
    at: f64,
    what: What,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Steps {
        judgment: TapJudgment,
        notes: u32,
        inner: bool,
    },
    Hold(HoldResult),
    Mine,
}

/// Everything judged in a play of the song, or of a part of it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Take {
    beats: Vec<Beat>,
    /// The song's speed over it ([`Rates`]).
    pub rates: Vec<(f64, f64)>,
}

impl Take {
    /// `others`: the time, row and [`StepLog::k`] of what may be holds and
    /// mines. `was` are the windows it was played with, `now` the ones to
    /// judge it by, if others.
    pub fn new<'a>(
        steps: &[Judged],
        others: impl Iterator<Item = (f64, i32, &'a str)>,
        rates: &Rates,
        was: &TimingWindows,
        now: Option<&TimingWindows>,
        timing: &TimingData,
    ) -> Take {
        let beat = |row, at: Option<f64>, what| {
            let due = timing.time_at_row(row);
            Beat {
                row,
                due,
                at: at.unwrap_or(due),
                what,
            }
        };
        let rows = moments::rows(steps, rates, was.boo_window());
        let mut beats: Vec<Beat> = rows
            .into_iter()
            .map(|(row, steps)| {
                let steps: Vec<Judged> = steps.into_iter().map(|s| s.1).collect();
                let (judgment, inner) = rescore::judge_row(&steps, now);
                let what = What::Steps {
                    judgment,
                    notes: steps.len() as u32,
                    inner,
                };
                beat(row, None, what)
            })
            .collect();
        beats.extend(others.filter_map(|(t, row, k)| {
            let what = match k {
                "Mine" => What::Mine,
                k => What::Hold(rescore::hold_result(k)?),
            };
            Some(beat(row, Some(t), what))
        }));
        beats.sort_by(|a, b| a.at.total_cmp(&b.at));
        Take {
            beats,
            rates: rates.to_vec(),
        }
    }

    /// A pass that was just played, at song speed `rate`.
    pub fn of_pass(
        events: &[StepLog],
        windows: &TimingWindows,
        rate: f64,
        timing: &TimingData,
    ) -> Take {
        let steps: Vec<Judged> = events.iter().filter_map(Judged::of).collect();
        let others = events.iter().map(|e| (f64::from(e.t), e.r, e.k));
        Take::new(&steps, others, &[(0.0, rate)], windows, None, timing)
    }

    /// How its part from song time `from` up to `to` went, whose chart has
    /// `totals`. `None` unless every step of that was played, at song speed
    /// `rate` or a faster one.
    pub fn run(&self, (from, to): (f64, f64), totals: ChartTotals, rate: f64) -> Option<Run> {
        let inside = |b: &&Beat| (from..to).contains(&(b.due + super::EARLY));
        let beats = || self.beats.iter().filter(inside);
        let steps = beats().filter(|b| matches!(b.what, What::Steps { .. }));
        let slow = |b: &Beat| moments::rate_at(&self.rates, b.due) < rate - 0.001;
        if totals.step_rows == 0
            || steps.clone().count() != totals.step_rows as usize
            || steps.into_iter().any(slow)
        {
            return None;
        }
        let mut k = ScoreKeeper::new(totals, ScoreWeights::default(), GradeConfig::default());
        let (mut rows, mut paces) = (Vec::new(), Vec::new());
        for b in beats() {
            let (time, row, column) = (b.at, b.row, 0);
            k.apply(&match b.what {
                What::Steps {
                    judgment,
                    notes,
                    inner,
                } => {
                    rows.push((b.due, worth(judgment)));
                    paces.push(0.0);
                    JudgeEvent::Row {
                        time,
                        row,
                        judgment,
                        notes,
                        inner,
                    }
                }
                What::Hold(result) => JudgeEvent::Hold {
                    time,
                    column,
                    row,
                    roll: false,
                    result,
                },
                What::Mine => JudgeEvent::Mine {
                    time,
                    column,
                    row,
                    hit: true,
                },
            });
            if let Some(p) = paces.last_mut() {
                *p = crate::scoring::pace(&k);
            }
        }
        Some(Run {
            score: crate::scoring::so_far(&k),
            line: line(&rows, (from, to)),
            paces,
        })
    }

    /// Each row of steps and its share of the points.
    pub fn rows(&self) -> Vec<Row> {
        let steps = self.beats.iter().filter_map(|b| match b.what {
            What::Steps { judgment, .. } => Some((b.due, worth(judgment))),
            _ => None,
        });
        steps.collect()
    }
}

/// A judgment's share (0-1) of the percent's points.
fn worth(j: TapJudgment) -> f32 {
    ScoreWeights::default().tap(j).max(0) as f32 / 3.0
}

/// The accuracy (0-1) around `t`, the steps nearest to it counting the most;
/// `None` without any. `rows` are in order, of a section `length` long.
pub(super) fn level(rows: &[Row], length: f64, t: f64) -> Option<f32> {
    let around = (length * AROUND).clamp(AROUND_S.0, AROUND_S.1);
    let first = rows.partition_point(|r| r.0 < t - around);
    let near = rows[first..].iter().take_while(|r| r.0 < t + around);
    let (mut sum, mut weight) = (0.0, 0.0);
    for (at, points) in near {
        let w = 1.0 - (at - t).abs() / around;
        sum += w * f64::from(*points);
        weight += w;
    }
    (weight > 0.1).then(|| (sum / weight) as f32)
}

/// The song time of moment `k` of [`POINTS`] from `from` to `to`.
pub(super) fn moment(k: usize, (from, to): (f64, f64)) -> f64 {
    from + (to - from) * k as f64 / (POINTS - 1) as f64
}

fn line(rows: &[Row], span: (f64, f64)) -> Vec<Option<f32>> {
    (0..POINTS)
        .map(|k| level(rows, span.1 - span.0, moment(k, span)))
        .collect()
}

/// One time through the section.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Run {
    /// The score ([`crate::scoring`]).
    pub score: f64,
    /// The accuracy (0-1) at each of [`POINTS`] moments of the section,
    /// `None` where there are no steps.
    pub line: Vec<Option<f32>>,
    /// The score it was heading for after each row of steps.
    paces: Vec<f64>,
}

impl Run {
    /// The score it was heading for after `rows` rows of steps.
    pub fn pace(&self, rows: usize) -> Option<f64> {
        self.paces.get(rows.checked_sub(1)?).copied()
    }
}

/// The best of `takes` through the section; the first of equals.
pub(super) fn best<'a>(
    takes: impl Iterator<Item = &'a Take>,
    span: (f64, f64),
    totals: ChartTotals,
    rate: f64,
) -> Option<Run> {
    let runs = takes.filter_map(|t| t.run(span, totals, rate));
    runs.reduce(|a, b| if b.score > a.score { b } else { a })
}

/// How one player's passes through the section went, at one song speed.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Passes {
    pub last: Option<Arc<Run>>,
    /// The best since practice was opened, and the best there is.
    pub best: Option<Arc<Run>>,
    pub ever: Option<Arc<Run>>,
    /// The last one beat the ones before it.
    pub new_best: bool,
    /// Nobody stepped in the last one: it doesn't count.
    pub idle: bool,
    /// The pass that is being played: its rows of steps, after so many
    /// events.
    pub now: Vec<Row>,
    pub seen: usize,
}

impl Passes {
    /// The score of the best one this session.
    pub fn best_score(&self) -> Option<f64> {
        self.best.as_ref().map(|r| r.score)
    }

    pub fn add(&mut self, run: Run) {
        let run = Arc::new(run);
        self.idle = false;
        let over = |b: &Option<Arc<Run>>| b.as_ref().is_none_or(|b| run.score > b.score);
        self.new_best = self.best.is_some() && over(&self.best);
        if over(&self.best) {
            self.best = Some(run.clone());
        }
        if over(&self.ever) {
            self.ever = Some(run.clone());
        }
        self.last = Some(run);
    }

    /// A best from before this session.
    pub fn add_earlier(&mut self, run: Option<Run>) {
        let Some(run) = run else { return };
        if self.ever.as_ref().is_none_or(|e| run.score > e.score) {
            self.ever = Some(Arc::new(run));
        }
    }
}

// ---- on disk ---------------------------------------------------------------

/// A pass as it is saved: what a line of the play log has of it, by the same
/// names.
#[derive(Debug, Serialize)]
pub(super) struct PassLog<'a> {
    pub v: u32,
    pub game: &'a str,
    /// Unix seconds at its end.
    pub time: u64,
    pub profile: &'a str,
    pub chart: serde_json::Value,
    pub setup: serde_json::Value,
    /// The section, `from` and `to` in song time.
    pub practice: serde_json::Value,
    pub events: &'a [StepLog],
}

/// Where the passes of the month of `day` (YYYY-MM-DD) are.
fn file_for(config_dir: &Path, day: &str) -> PathBuf {
    let month = day.get(..7).unwrap_or("unknown");
    config_dir.join("practice").join(format!("{month}.jsonl"))
}

/// The files of passes, oldest first.
pub(super) fn files(config_dir: &Path) -> Vec<PathBuf> {
    moments::jsonl_files(&config_dir.join("practice"))
}

fn append(config_dir: &Path, day: &str, lines: &[String]) -> std::io::Result<()> {
    let path = file_for(config_dir, day);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    f.write_all(text.as_bytes())
}

/// Saves passes on a thread of its own. Dropped, it waits for the last ones.
#[derive(Default)]
pub(super) struct Saver(Option<std::thread::JoinHandle<()>>);

impl Saver {
    pub fn save(&mut self, config_dir: PathBuf, day: String, lines: Vec<String>) {
        self.wait();
        let run = move || {
            if let Err(e) = append(&config_dir, &day, &lines) {
                log::warn!("practice passes not saved: {e}");
            }
        };
        let thread = std::thread::Builder::new().name("save-passes".into());
        self.0 = thread
            .spawn(run)
            .inspect_err(|e| log::warn!("practice passes not saved: {e}"))
            .ok();
    }

    fn wait(&mut self) {
        if let Some(t) = self.0.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::Scoring;
    use TapJudgment::*;

    /// 120 BPM: a beat is 0.5 s and 48 rows.
    fn timing() -> TimingData {
        TimingData::constant(120.0, 0.0)
    }

    fn totals(step_rows: u32, holds: u32) -> ChartTotals {
        ChartTotals {
            step_rows,
            steps: step_rows,
            holds,
            ..Default::default()
        }
    }

    /// A step on each beat from `first` on.
    fn steps(first: i32, judged: &[TapJudgment]) -> Vec<StepLog> {
        let ms = |j: &TapJudgment| match j {
            Marvelous => Some(5.0),
            Perfect => Some(30.0),
            Great => Some(60.0),
            _ => None,
        };
        let step = |(k, j): (usize, &TapJudgment)| {
            let beat = first + k as i32;
            StepLog::tap(f64::from(beat) * 0.5, beat * 48, 0, *j, ms(j))
        };
        judged.iter().enumerate().map(step).collect()
    }

    fn take(events: &[StepLog], rate: f64) -> Take {
        Take::of_pass(events, &TimingWindows::ITG, rate, &timing())
    }

    #[test]
    fn a_part_of_a_song_scores_like_a_pass_of_it() {
        crate::scoring::go_by(Scoring::Itg);
        let song = [
            steps(0, &[Miss; 8]),
            steps(8, &[Marvelous, Perfect, Miss, Marvelous]),
            steps(12, &[Miss; 8]),
        ]
        .concat();
        let pass = steps(8, &[Marvelous, Perfect, Miss, Marvelous]);
        let of = |events: &[StepLog]| take(events, 1.0).run((4.0, 6.0), totals(4, 0), 1.0);
        let (song, pass) = (of(&song).unwrap(), of(&pass).unwrap());
        assert_eq!(song, pass);
        // 5 + 4 - 12 + 5 of 20 points.
        assert!((song.score - 10.0).abs() < 1e-9, "{}", song.score);
        // It was perfect until the miss.
        assert_eq!(song.pace(0), None);
        assert_eq!(song.pace(1), Some(100.0));
        assert!(song.pace(3) < song.pace(2));
        assert_eq!(song.pace(4), Some(song.score));
        assert_eq!(song.pace(5), None);
    }

    #[test]
    fn it_has_to_be_all_of_the_section_and_as_fast() {
        let run = |events: &[StepLog], rate, now| {
            let run = take(events, rate).run((4.0, 6.0), totals(4, 0), now);
            run.is_some()
        };
        let all = steps(0, &[Perfect; 20]);
        assert!(run(&all, 1.0, 1.0));
        // Left in the middle of it.
        assert!(!run(&all[..10], 1.0, 1.0));
        // Slower is easier, faster is harder.
        assert!(!run(&all, 0.8, 1.0));
        assert!(run(&all, 1.0, 0.8));
    }

    #[test]
    fn holds_and_mines_count() {
        crate::scoring::go_by(Scoring::Itg);
        let mut e = steps(8, &[Marvelous; 4]);
        let score = |e: &[StepLog], holds| {
            let run = take(e, 1.0).run((4.0, 6.0), totals(4, holds), 1.0);
            run.unwrap().score
        };
        assert_eq!(score(&e, 0), 100.0);
        // One that isn't over yet, or was let go.
        assert!(score(&e, 1) < 100.0);
        e.push(StepLog::hold(6.5, 9 * 48, 0, false, HoldResult::Held));
        assert_eq!(score(&e, 1), 100.0);
        // Another section's.
        e.push(StepLog::mine(9.0, 18 * 48, 0));
        assert_eq!(score(&e, 1), 100.0);
        e.push(StepLog::mine(5.0, 10 * 48, 0));
        assert!(score(&e, 1) < 100.0);
    }

    fn run(score: f64) -> Run {
        Run {
            score,
            line: Vec::new(),
            paces: Vec::new(),
        }
    }

    #[test]
    fn passes_keep_the_bests() {
        let mut p = Passes::default();
        let scores = |p: &Passes| {
            let of = |r: &Option<Arc<Run>>| r.as_ref().map(|r| r.score);
            (of(&p.last), of(&p.best), of(&p.ever), p.new_best)
        };
        p.add_earlier(Some(run(88.0)));
        p.add(run(80.0));
        // The first one has nothing to beat.
        assert_eq!(scores(&p), (Some(80.0), Some(80.0), Some(88.0), false));
        p.add(run(90.0));
        assert_eq!(scores(&p), (Some(90.0), Some(90.0), Some(90.0), true));
        p.add(run(85.0));
        assert_eq!(scores(&p), (Some(85.0), Some(90.0), Some(90.0), false));
        // The song's plays were read only now.
        p.add_earlier(Some(run(70.0)));
        p.add_earlier(None);
        assert_eq!(scores(&p).2, Some(90.0));
        p.add_earlier(Some(run(95.0)));
        assert_eq!(scores(&p).2, Some(95.0));
    }

    #[test]
    fn a_line_stops_where_there_are_no_steps() {
        let rows: Vec<Row> = (0..8).map(|k| (f64::from(k) * 0.25, 1.0)).collect();
        assert_eq!(level(&rows, 12.0, 1.0), Some(1.0));
        assert_eq!(level(&rows, 12.0, 5.0), None);
        assert_eq!(level(&[], 12.0, 1.0), None);
        let l = line(&rows, (0.0, 12.0));
        assert_eq!((l.len(), l[0], l[POINTS - 1]), (POINTS, Some(1.0), None));
    }

    #[test]
    fn saved_passes_are_appended() {
        let dir = tempfile::tempdir().unwrap();
        assert!(files(dir.path()).is_empty());
        let mut s = Saver::default();
        for n in 1..=2 {
            s.save(dir.path().into(), "2027-01-02".into(), vec![n.to_string()]);
        }
        drop(s);
        let files = files(dir.path());
        assert_eq!(files, [dir.path().join("practice/2027-01.jsonl")]);
        let text = std::fs::read_to_string(&files[0]).unwrap();
        assert_eq!(text, "1\n2\n");
    }
}
