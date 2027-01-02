//! What is beside the arrows while a section is practiced, with one player:
//! how accurate this pass is along the section, over the last pass, the best
//! one this session and the best ever (docs/SPEC.md "Practice a section"; Lee,
//! Jan 2, 2027, out of five drawings: "I like 3 lines").

use std::sync::Arc;

use stepcraft_render::{Align, Blend, Color, Frame, Rect, Shape};

use super::super::panel::{
    cap, stripe, tint, BLOCK_H, FOOT_H, FOOT_Y, STEPS_W, STRIP, TOP, X0, X1,
};
use super::super::{GameplayScreen, Player};
use super::runs::{self, Passes, Run};
use super::setup::{BEST, PRACTICED};
use super::Practice;
use crate::app::Ctx;
use crate::busiest;
use crate::theme::{pal, player_color};
use crate::ui;

/// The graph's bottom is a multiple of ten percent, this at most.
pub(super) const FLOOR_MAX: f32 = 0.5;
/// The bottom gets to where it should be in about this long (seconds).
const FLOOR_EASE: f64 = 0.25;
/// Left edge of the graph's block, and the graph itself in it: the percents
/// go on its left, the measures below.
const LEFT: f32 = X0 + STEPS_W;
const PLOT: Rect = Rect::new(LEFT + 68.0, TOP + 78.0, X1 - LEFT - 84.0, BLOCK_H - 118.0);
/// Share of the height above 100%.
const HEADROOM: f32 = 0.04;
/// Room a measure's number needs.
const NUMBER_W: f32 = 48.0;
/// Where lines are the same they take turns, each for so many moments.
const TURN: usize = 6;
/// Width of this pass's line.
const NOW_PX: f32 = 7.0;

/// This pass's colour.
fn now_color() -> Color {
    player_color(1).lerp(Color::WHITE, 0.3)
}

impl Passes {
    /// The lines to measure up to, the most important last.
    fn lines(&self) -> [(&'static str, &Option<Arc<Run>>, Color, f32); 3] {
        [
            ("LAST PASS", &self.last, Color::WHITE, 3.0),
            ("BEST THIS SESSION", &self.best, PRACTICED, 4.0),
            ("BEST EVER", &self.ever, BEST, 4.0),
        ]
    }
}

/// The bottom for a graph whose lowest point is `low` (0-1).
fn floor_under(low: f32) -> f32 {
    ((low * 10.0 + 0.01).floor() / 10.0).clamp(0.0, FLOOR_MAX)
}

/// Every how many measures there is a number, `each` pixels wide each.
fn number_every(each: f32) -> i32 {
    let fits = |n: &i32| *n as f32 * each >= NUMBER_W;
    (0..10).map(|k| 1 << k).find(fits).unwrap_or(1024)
}

impl Practice {
    /// Where the bottom of player `p`'s graph belongs (0-1).
    pub(super) fn floor_wanted(&self, p: usize) -> f32 {
        let Some(passes) = self.passes.get(p) else {
            return FLOOR_MAX;
        };
        let (from, to) = self.span();
        let runs = passes.lines().into_iter().filter_map(|l| l.1.as_deref());
        let before = runs.flat_map(|r| r.line.iter().flatten().copied());
        let rows = &passes.now;
        let now = rows
            .iter()
            .filter_map(|r| runs::level(rows, to - from, r.0));
        floor_under(before.chain(now).fold(1.0, f32::min))
    }

    /// The graph's bottom goes where it belongs, `dt` seconds later.
    pub(super) fn ease_floor(&mut self, dt: f64) {
        let k = 1.0 - (-dt / FLOOR_EASE).exp();
        let to = self.floor_wanted(0);
        self.floor += (to - self.floor) * k as f32;
    }
}

impl GameplayScreen {
    /// The part of the song it is, on the player's row.
    pub(in super::super) fn draw_section_label(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let Some(practice) = &self.practice else {
            return;
        };
        let (from, to) = practice.span();
        let (from, to) = (busiest::clock(from), busiest::clock(to));
        let text = format!("{from} \u{2013} {to}");
        let (font, white) = (ctx.fonts.bold, pal().text);
        let (y, px, gap) = (187.0, 22.0, 1.0);
        let w = ui::spaced(frame, font, &text, X1, y, px, gap, white, Align::Right);
        let dim = white.with_alpha(0.86);
        let x = X1 - w - 10.0;
        ui::spaced(frame, font, "SECTION", x, y, px, gap, dim, Align::Right);
    }

    /// The accuracy through the section, pass against pass.
    pub(in super::super) fn draw_pass_graph(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let Some(practice) = &self.practice else {
            return;
        };
        let Some(passes) = practice.passes.first() else {
            return;
        };
        let (f, white) = (&ctx.fonts, pal().text);
        frame.rect(Rect::new(LEFT, TOP, X1 - LEFT, STRIP), tint(0.10));
        let name = "ACCURACY THROUGH THE SECTION";
        cap(
            frame,
            ctx,
            name,
            LEFT + 12.0,
            TOP + STRIP * 0.5,
            16.0,
            false,
        );

        // What the lines are.
        let lines = passes.lines();
        let known = lines.iter().filter(|l| l.1.is_some());
        let known = known.map(|(name, _, color, _)| (*name, *color));
        let (mut x, cy) = (LEFT + 16.0, TOP + STRIP + 24.0);
        for (name, color) in std::iter::once(("THIS PASS", now_color())).chain(known) {
            frame.rect(Rect::new(x, cy - 3.0, 24.0, 6.0), color);
            x += 33.0;
            x += ui::spaced(frame, f.xbold, name, x, cy, 17.0, 0.5, color, Align::Left) + 30.0;
        }

        // Every other measure is a little lighter, and has its number (as in
        // the setup, from the first with steps in it).
        let (span, s) = (practice.span(), &practice.section);
        let long = (span.1 - span.0).max(0.001);
        let x_of = |t: f64| PLOT.x + PLOT.w * (((t - span.0) / long) as f32).clamp(0.0, 1.0);
        let every = number_every(PLOT.w / s.len as f32);
        for m in (0..s.len).step_by(every as usize) {
            let a = x_of(practice.at(s.start + m));
            let b = x_of(practice.at(s.start + (m + every).min(s.len)));
            if (m / every) % 2 == 1 {
                frame.rect(Rect::new(a, PLOT.y, b - a, PLOT.h), tint(0.04));
            }
            let number = (s.start + m + 1).to_string();
            let first = x_of(practice.at(s.start + m + 1));
            // In the middle of its measure, or where the several it is for begin.
            let (x, align) = if every == 1 {
                ((a + first) * 0.5, Align::Center)
            } else {
                (a + 4.0, Align::Left)
            };
            if x + NUMBER_W * 0.5 > X1 {
                continue;
            }
            let y = PLOT.y + PLOT.h + 20.0;
            ui::label(frame, f.semi, &number, x, y, 18.0, tint(0.86), align);
        }

        // Percents.
        let floor = practice.floor;
        let y_of = |v: f32| {
            let v = ((v - floor) / (1.0 - floor)).clamp(0.0, 1.0);
            PLOT.y + PLOT.h * (1.0 - v * (1.0 - HEADROOM))
        };
        let step = if floor > 0.35 { 1 } else { 2 };
        for tenth in (0..=10).rev().step_by(step) {
            let v = tenth as f32 / 10.0;
            if v < floor - 0.005 {
                break;
            }
            let y = y_of(v);
            frame.rect(Rect::new(PLOT.x, y - 0.5, PLOT.w, 1.0), tint(0.28));
            let text = format!("{}%", tenth * 10);
            let x = PLOT.x - 10.0;
            ui::label(frame, f.semi, &text, x, y, 17.0, tint(0.86), Align::Right);
        }

        // The runs before this one.
        let at = |k: usize| x_of(runs::moment(k, span));
        for (i, (_, run, _, px)) in lines.iter().enumerate() {
            let Some(run) = run else { continue };
            let same = |l: &&(_, &Option<Arc<Run>>, Color, f32)| l.1.as_ref() == Some(run);
            // Drawn once, in the colours of all that it is.
            if lines[i + 1..].iter().any(|l| same(&l)) {
                continue;
            }
            let colors: Vec<Color> = lines.iter().filter(same).map(|l| l.2).collect();
            let points: Vec<Option<[f32; 2]>> = run
                .line
                .iter()
                .enumerate()
                .map(|(k, v)| v.map(|v| [at(k), y_of(v)]))
                .collect();
            stroke(frame, &points, *px, |k| colors[(k / TURN) % colors.len()]);
        }

        // This one, up to now.
        let now = self.reached().min(span.1);
        if now <= span.0 {
            return;
        }
        let level = |t: f64| runs::level(&passes.now, long, t);
        let point = |t: f64| level(t).map(|v| [x_of(t), y_of(v)]);
        let moments = (0..runs::POINTS).map(|k| runs::moment(k, span));
        let mut points: Vec<_> = moments.take_while(|t| *t < now).map(point).collect();
        points.push(point(now));
        let color = now_color();
        stroke(frame, &points, NOW_PX, |_| color);
        let x = x_of(now);
        frame.rect(
            Rect::new(x - 1.0, PLOT.y, 2.0, PLOT.h),
            white.with_alpha(0.6),
        );
        if let Some(Some(p)) = points.last() {
            for (d, c) in [(23.0, Color::BLACK), (18.0, color)] {
                frame.shape(Shape::Circle, *p, [d, d], 0.0, c, Blend::Alpha);
            }
        }
    }

    /// This pass's score and the ones to beat, and how it compares with them
    /// so far.
    pub(in super::super) fn draw_pass_scores(&self, ctx: &Ctx, frame: &mut Frame<'_>, pl: &Player) {
        let Some(passes) = self.practice.as_ref().and_then(|p| p.passes.first()) else {
            return;
        };
        let f = &ctx.fonts;
        let c = pl.session.score.counts();
        let rows = c.marvelous + c.perfect + c.great + c.good + c.boo + c.miss;
        let pace = (rows > 0).then(|| crate::scoring::pace(&pl.session.score));
        let so_far = pace.map_or(String::new(), |_| "so far".into());
        let mut tiles = vec![("THIS PASS", pace, now_color(), so_far)];
        for (name, run, color, _) in passes.lines() {
            let then = run.as_ref().and_then(|r| r.pace(rows as usize));
            let gain = pace.zip(then).map_or(String::new(), |(now, then)| {
                format!("{} at this point", crate::scoring::gain(now, then).0)
            });
            tiles.push((name, run.as_ref().map(|r| r.score), color, gain));
        }
        let w = (X1 - X0) / tiles.len() as f32;
        for (k, (name, score, color, note)) in tiles.into_iter().enumerate() {
            let x = X0 + k as f32 * w;
            frame.rect(Rect::new(x, FOOT_Y, w, FOOT_H), stripe(k));
            frame.rect(Rect::new(x, FOOT_Y, w, 4.0), color);
            cap(frame, ctx, name, x + 16.0, FOOT_Y + 23.0, 15.0, false);
            let score = score.map_or("\u{2014}".into(), crate::scoring::text);
            let (y, left) = (FOOT_Y + 57.0, Align::Left);
            ui::label(frame, f.heavy, &score, x + 16.0, y, 40.0, color, left);
            let (y, dim) = (FOOT_Y + 92.0, tint(0.86));
            ui::label(frame, f.semi, &note, x + 16.0, y, 18.0, dim, left);
        }
    }
}

/// A line `px` wide through `points` with a dark edge, broken where there are
/// none.
fn stroke(
    frame: &mut Frame<'_>,
    points: &[Option<[f32; 2]>],
    px: f32,
    color: impl Fn(usize) -> Color,
) {
    let edge = Color::rgba(0.0, 0.0, 0.0, 0.6);
    for (px, edge) in [(px + 4.0, Some(edge)), (px, None)] {
        for (k, pair) in points.windows(2).enumerate() {
            let [Some(a), Some(b)] = pair else { continue };
            let color = edge.unwrap_or_else(|| color(k));
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let mid = [a[0] + dx * 0.5, a[1] + dy * 0.5];
            let (size, angle) = ([dx.hypot(dy) + 0.5, px], dy.atan2(dx));
            // (Told to be at an angle, it has smooth edges.)
            let angle = if angle == 0.0 { 1e-4 } else { angle };
            frame.shape(Shape::White, mid, size, angle, color, Blend::Alpha);
            // Round where it bends.
            if edge.is_none() {
                frame.shape(Shape::Circle, *b, [px, px], 0.0, color, Blend::Alpha);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bottom_is_a_round_percent_under_the_lowest_point() {
        for (low, floor) in [(1.0, 0.5), (0.55, 0.5), (0.5, 0.5), (0.49, 0.4), (0.0, 0.0)] {
            assert!((floor_under(low) - floor).abs() < 1e-6, "{low}");
        }
    }

    #[test]
    fn measures_are_numbered_as_far_as_there_is_room() {
        assert_eq!(number_every(117.0), 1);
        assert_eq!(number_every(40.0), 2);
        assert_eq!(number_every(10.0), 8);
        assert_eq!(number_every(0.0), 1024);
    }
}
