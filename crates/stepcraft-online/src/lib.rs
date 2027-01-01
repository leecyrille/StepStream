//! What the game and the leaderboard server agree on (docs/ONLINE.md).
//!
//! The game sends what the player's feet did, never a score. The server
//! judges it again with this same code, compiled to WebAssembly
//! ([`wasm`]), so a score can't simply be typed in, and every play is
//! ranked by one set of rules ([`rules`]) whatever timing it was played by.

use serde::{Deserialize, Serialize};
use stepcraft_chart::{HashedChart, TimingData};
use stepcraft_config::scorings::{ddr_shown, itg_grade, MOST};
use stepcraft_config::Scoring;
use stepcraft_gameplay::{
    FailMode, GameplayConfig, JudgeEvent, LifeMeter, PlayerSession, ScoreKeeper, ScoreWeights,
    TapJudgment, TimingWindows,
};

#[cfg(target_arch = "wasm32")]
pub mod wasm;

/// Version of the scoring rules, saved with every score. 2 (Jan 2027): ITG's
/// percent and grades instead of StepMania's, with the DDR and EX scores
/// beside them.
pub const RULES: u32 = 2;

/// Limits on what is accepted: far above any real play.
pub const MAX_PRESSES: usize = 60_000;
pub const MAX_CHART_BYTES: usize = 1_000_000;

/// The rules all rankings use: ITG timing and the life bar as the game has
/// them, so a play on ITG timing (the default) has the same scores in both.
/// Spelled out where a changed default would move the rankings; a change here
/// is a new [`RULES`].
pub fn rules() -> GameplayConfig {
    GameplayConfig {
        windows: TimingWindows::ITG,
        score: ScoreWeights::percent_defaults(),
        fail: FailMode::Off,
        ..Default::default()
    }
}

/// One panel press or release: `[ms/100, column, down]`, in units of 10
/// microseconds of chart time, beat 0 at 0 ([`on_hashed_time`]).
pub type Press = (i64, u8, u8);

/// Seconds to a press's time unit.
pub const UNITS: f64 = 1e5;

/// What is judged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Judged {
    /// Music rate, constant through the song.
    pub rate: f64,
    pub presses: Vec<Press>,
    /// Also say how it went, step by step ([`Detail`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detail: bool,
}

/// A play step by step, for the website's result page. All times are in real
/// ms (a changed song speed is taken out) from the chart's beat 0: where in
/// the audio that is differs between copies of a song.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    /// Every row of steps (a jump is one): when it was due, how far off it
    /// was hit (+ is late; `None`: missed), the judgment (0 Marvelous to 5
    /// Miss) and the combo after it.
    pub steps: Vec<(u32, Option<f64>, u8, u32)>,
    /// The life bar, 0 to 1, where it changed.
    pub life: Vec<(u32, f64)>,
    /// When the life bar ran out.
    pub failed_at: Option<u32>,
}

/// The server's result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    pub rules: u32,
    /// ITG's percent times 10,000 (`952_345` = 95.2345%), rounded down, and
    /// its grade.
    pub score: u32,
    pub grade: String,
    /// DDR's points, 0 to 1,000,000, in tens.
    pub ddr: u32,
    /// The EX score times 10,000, rounded down.
    pub ex: u32,
    /// The life bar ran out on the way.
    pub failed: bool,
    /// Marvelous, Perfect, Great, Good, Boo, Miss.
    pub judgments: [u32; 6],
    /// The Marvelous ones within 15 ms, which only the EX score tells apart.
    pub inner: u32,
    /// Holds and rolls held, and not.
    pub holds: [u32; 2],
    pub mines_hit: u32,
    pub max_combo: u32,
    /// Every step Great or better and every hold held.
    pub full_combo: bool,
    /// Steps in the chart, and its length to the last note in real ms.
    pub steps: u32,
    pub length_ms: u32,
    /// Hits: how far off on average (ms, + is late) and how much that varies.
    pub mean_ms: f64,
    pub deviation_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Detail>,
}

/// Writes a [`Detail`]. It keeps its own score and life, one event at a time:
/// the session's have already taken in everything a press led to.
struct Recorder<'a> {
    chart: &'a TimingData,
    rate: f64,
    score: ScoreKeeper,
    life: LifeMeter,
    /// Rows with a panel hit, and how far off the last one was (s).
    hit: Vec<(i32, f64)>,
    detail: Detail,
}

impl<'a> Recorder<'a> {
    fn new(s: &PlayerSession, chart: &'a TimingData, rate: f64) -> Self {
        let mut detail = Detail::default();
        detail.life.push((0, s.life.life()));
        Self {
            chart,
            rate,
            score: s.score.clone(),
            life: s.life.clone(),
            hit: Vec::new(),
            detail,
        }
    }

    fn add(&mut self, events: &[JudgeEvent]) {
        for e in events {
            self.score.apply(e);
            self.life.apply(e);
            let at = real_ms(e.time(), self.rate);
            let life = (self.life.life() * 1e4).round() / 1e4;
            if self.detail.life.last().is_none_or(|l| l.1 != life) {
                self.detail.life.push((at, life));
            }
            if self.life.is_failed() {
                self.detail.failed_at.get_or_insert(at);
            }
            match *e {
                JudgeEvent::Tap { row, offset, .. } => {
                    self.hit.retain(|h| h.0 != row);
                    self.hit.push((row, offset));
                }
                JudgeEvent::Row { row, judgment, .. } => {
                    let hit = self.hit.iter().position(|h| h.0 == row);
                    let offset = hit.map(|i| self.hit.swap_remove(i).1);
                    let due = real_ms(self.chart.time_at_row(row), self.rate);
                    let off = offset
                        .filter(|_| judgment != TapJudgment::Miss)
                        .map(|o| cents(o * 1000.0 / self.rate));
                    let combo = self.score.combo();
                    self.detail.steps.push((due, off, judgment as u8, combo));
                }
                _ => {}
            }
        }
    }

    fn done(mut self) -> Detail {
        // A missed row is known only after the next one may have been hit.
        self.detail.steps.sort_by_key(|s| s.0);
        self.detail
    }
}

fn real_ms(t: f64, rate: f64) -> u32 {
    (t * 1000.0 / rate).max(0.0) as u32
}

fn cents(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Judges a play on the chart.
pub fn score(chart: &HashedChart, play: &Judged) -> Result<Scored, &'static str> {
    if !(0.1..=4.0).contains(&play.rate) {
        return Err("rate");
    }
    if play.presses.len() > MAX_PRESSES {
        return Err("too many presses");
    }
    let columns = chart.steps_type.columns().ok_or("steps type")?;
    let mut config = rules();
    config.windows = config.windows.scaled(play.rate);
    let mut s = PlayerSession::new(&chart.notes, &chart.timing, columns, &config);
    let steps = s.judge.totals().steps;
    if steps == 0 {
        return Err("no steps");
    }
    let mut detail = play
        .detail
        .then(|| Recorder::new(&s, &chart.timing, play.rate));
    let mut offsets = Vec::new();
    let mut last = i64::MIN;
    for &(t, column, down) in &play.presses {
        if t < last || column >= columns || down > 1 {
            return Err("presses");
        }
        last = t;
        let t = t as f64 / UNITS;
        let events = if down == 1 {
            s.press(column, t)
        } else {
            s.release(column, t)
        };
        if let Some(d) = &mut detail {
            d.add(&events);
        }
        for e in events {
            if let JudgeEvent::Tap {
                offset, judgment, ..
            } = e
            {
                if judgment != TapJudgment::Miss {
                    offsets.push(offset * 1000.0 / play.rate);
                }
            }
        }
    }
    let end = chart
        .notes
        .iter()
        .map(|n| chart.timing.time_at_row(n.end_row.unwrap_or(n.row)))
        .fold(0.0, f64::max);
    let events = s.update(end.max(last as f64 / UNITS) + 10.0);
    if let Some(d) = &mut detail {
        d.add(&events);
    }
    let n = offsets.len().max(1) as f64;
    let mean = offsets.iter().sum::<f64>() / n;
    let var = offsets.iter().map(|o| (o - mean).powi(2)).sum::<f64>() / n;
    let c = s.score.counts();
    let failed = s.life.is_failed();
    let itg = s.score.by(Scoring::Itg);
    Ok(Scored {
        rules: RULES,
        score: whole(itg),
        grade: itg_grade(itg, failed).into(),
        ddr: ddr_shown(s.score.by(Scoring::Ddr) * MOST / 100.0),
        ex: whole(s.score.by(Scoring::Ex)),
        failed,
        inner: c.inner,
        judgments: [c.marvelous, c.perfect, c.great, c.good, c.boo, c.miss],
        holds: [c.held, c.let_go + c.missed_hold],
        mines_hit: c.mines_hit,
        max_combo: s.score.max_combo(),
        full_combo: c.full_combo_of(TapJudgment::Great),
        steps,
        length_ms: real_ms(end, play.rate),
        mean_ms: cents(mean),
        deviation_ms: cents(var.sqrt()),
        detail: detail.map(Recorder::done),
    })
}

/// A percent times 10,000, rounded down. The hair more is for shares that add
/// up to just under a whole number (96% as 95.99999999999999).
fn whole(percent: f64) -> u32 {
    (percent * 1e4 + 1e-6).clamp(0.0, 1e6) as u32
}

/// Moves chart time `t` of the song as played (its `#OFFSET`, any song
/// timing correction, BPMs to the last decimal) to the hashed chart's: the
/// same place between the notes. So copies of a song with another sync, or
/// saved by another editor, are judged alike.
pub fn on_hashed_time(played: &TimingData, hashed: &TimingData, t: f64) -> f64 {
    let beat = played.position_at(t).beat;
    hashed.time_at_beat(beat) + (t - played.time_at_beat(beat))
}

/// The presses in the form the server takes, from `(time, column, down)` in
/// the order the judge got them.
pub fn presses(
    played: &TimingData,
    hashed: &TimingData,
    list: impl IntoIterator<Item = (f64, u8, bool)>,
) -> Vec<Press> {
    let mut last = i64::MIN;
    list.into_iter()
        .map(|(t, column, down)| {
            let t = (on_hashed_time(played, hashed, t) * UNITS).round() as i64;
            last = last.max(t);
            (last, column, u8::from(down))
        })
        .collect()
}

/// [`score`] on the steps text and a [`Judged`] in JSON, as the server has
/// them.
pub fn score_json(chart: &[u8], play: &[u8]) -> Result<String, &'static str> {
    if chart.len() > MAX_CHART_BYTES {
        return Err("chart too long");
    }
    let chart = std::str::from_utf8(chart)
        .ok()
        .and_then(HashedChart::parse)
        .ok_or("chart")?;
    let play = serde_json::from_slice(play).map_err(|_| "play")?;
    serde_json::to_string(&score(&chart, &play)?).map_err(|_| "result")
}
