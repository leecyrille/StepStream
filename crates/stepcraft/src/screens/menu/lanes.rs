//! Drawing the player select for 2-4 players ([`super::places`]), and where
//! its parts are for the mouse: a column for each place, a row for each
//! controller, and below them every player's profile.

use stepcraft_config::bindings::PlayMode;
use stepcraft_render::{Align, Color, Frame, Rect};

use super::draw::GUEST_LINES;
use super::look::{self, lean_x, text, NameSpace, Shade, Slab, NEAR_BLACK, YELLOW};
use super::places::{player_of, stops, Versus};
use super::MenuScreen;
use crate::app::Ctx;
use crate::seats::Seats;
use crate::ui::{self, Dir};

/// Gap between columns.
const GAP: f32 = 10.0;
/// The controllers' rows: from here, this much together, and one at most.
const ROWS_Y: f32 = 218.0;
const ROWS_H: f32 = 314.0;
const ROW_H: f32 = 82.0;
/// With more controllers than this, those nobody touches aren't shown.
const ROWS: usize = 6;
/// The unlit column of who doesn't play.
const IDLE: Color = Color::hex(0x1C1C24);

/// How wide a column is, its gap included.
fn pitch(mode: PlayMode) -> f32 {
    1880.0 / stops(mode).len() as f32
}

/// The line column `k`'s contents are centred on.
fn center(mode: PlayMode, k: f32) -> f32 {
    20.0 + pitch(mode) * (k + 0.5)
}

/// Column `k`; the outer ones run off the screen.
fn column(mode: PlayMode, k: usize) -> Slab {
    let (w, x) = (pitch(mode), center(mode, k as f32));
    let left = if k == 0 {
        -250.0
    } else {
        x - w * 0.5 + GAP * 0.5
    };
    let last = k + 1 == stops(mode).len();
    Slab::column(
        left,
        if last {
            2250.0
        } else {
            x + w * 0.5 - GAP * 0.5
        },
    )
}

/// The player (0-based) whose column `at` is on.
pub fn player_at(mode: PlayMode, at: [f32; 2]) -> Option<usize> {
    let mut all = stops(mode).into_iter().enumerate();
    let stop = all.find(|(k, _)| column(mode, *k).contains(at))?.1;
    stop.map(|p| player_of(mode, p))
}

/// The middle and the width of player `p`'s columns.
fn span(mode: PlayMode, p: usize) -> (f32, f32) {
    let stops = stops(mode);
    let own = |s: &Option<u8>| s.is_some_and(|s| player_of(mode, s) == p);
    let mine = stops.iter().enumerate().filter(|(_, s)| own(s));
    let ks: Vec<f32> = mine.map(|(k, _)| k as f32).collect();
    let mid = ks.iter().sum::<f32>() / ks.len().max(1) as f32;
    (center(mode, mid), pitch(mode) * ks.len() as f32)
}

/// The parts of a player's profile that a click turns or locks in.
pub struct Reel {
    pub up: Slab,
    pub name: Slab,
    pub down: Slab,
    pub button: Slab,
}

pub fn reel(mode: PlayMode, p: usize) -> Reel {
    let (x, w) = span(mode, p);
    let w = (w - 44.0).min(620.0);
    Reel {
        up: Slab::around(x, w, 540.0, 48.0),
        name: Slab::around(x, w, 592.0, 116.0),
        down: Slab::around(x, w, 712.0, 46.0),
        button: look::button_slab(x, w.min(500.0)),
    }
}

/// The rows in view, as numbers of controllers: all of them if they fit.
fn rows(seats: &Seats) -> Vec<usize> {
    let n = seats.list.len();
    let shown = |i: &usize| !seats.list[*i].gone || seats.list[*i].place.is_some();
    let all: Vec<usize> = (0..n).filter(shown).collect();
    if all.len() <= ROWS {
        return all;
    }
    let busy = |i: &usize| seats.list[*i].place.is_some() || seats.list[*i].used;
    all.into_iter().filter(busy).collect()
}

/// Where the controllers are, by number.
pub fn chips(mode: PlayMode, seats: &Seats) -> Vec<(usize, Slab)> {
    let rows = rows(seats);
    let h = (ROWS_H / rows.len().max(1) as f32).min(ROW_H);
    let y0 = ROWS_Y + (ROWS_H - h * rows.len() as f32) * 0.5;
    let w = (pitch(mode) - 84.0).min(400.0);
    let row = |(r, i): (usize, usize)| {
        let k = seats.list[i].x.unwrap_or(0.0);
        let y = y0 + h * r as f32 + h * 0.07;
        (i, Slab::around(center(mode, k), w, y, h * 0.86))
    };
    rows.into_iter().enumerate().map(row).collect()
}

/// A dashed frame round what isn't there any more.
fn dashed(frame: &mut Frame<'_>, s: Slab, color: Color) {
    let (dash, gap, t) = (22.0, 14.0, 4.0);
    let n = ((s.right - s.left + gap) / (dash + gap)).floor();
    let each = (s.right - s.left + gap) / n;
    for i in 0..n as usize {
        let x = s.left + each * i as f32;
        Slab::new(x, x + each - gap, s.y, t).fill(frame, color);
        Slab::new(x, x + each - gap, s.y + s.h - t, t).fill(frame, color);
    }
    for x in [s.left, s.right - t] {
        Slab::new(x, x + t, s.y, s.h * 0.32).fill(frame, color);
        Slab::new(x, x + t, s.y + s.h * 0.68, s.h * 0.32).fill(frame, color);
    }
}

impl MenuScreen {
    /// Controllers glide to their places, and a press lights them up.
    pub(super) fn animate_lanes(&self, ctx: &mut Ctx) {
        let Some(v) = &self.versus else { return };
        let stops = stops(v.mode);
        for s in &mut ctx.seats.list {
            let to = stops.iter().position(|p| *p == s.place).unwrap_or(0) as f32;
            let x = s.x.unwrap_or(to);
            s.x = Some(super::approach(x, to, ctx.dt, 18.0));
            s.lit = super::approach(s.lit, 0.0, ctx.dt, 5.0);
        }
    }

    pub(super) fn draw_lanes(&self, ctx: &Ctx, frame: &mut Frame<'_>, v: &Versus) {
        let f = &ctx.fonts;
        let mode = v.mode;
        let here = |p: usize| (0..ctx.seats.list.len()).any(|i| v.player(&ctx.seats, i) == Some(p));
        for (k, stop) in stops(mode).into_iter().enumerate() {
            let s = column(mode, k);
            let x = center(mode, k as f32);
            let hx = lean_x(x, 166.0);
            let Some(place) = stop else {
                s.fill(frame, IDLE.with_alpha(0.86));
                let ink = Color::WHITE.with_alpha(0.7);
                let px = 54.0_f32.min(pitch(mode) * 0.15);
                text(frame, f, "Not playing", hx, 166.0, px, ink, Align::Center);
                let lines = ["Press a button", "to see which", "controller", "is yours"];
                for (line, cy) in lines.iter().zip([640.0, 686.0, 732.0, 778.0]) {
                    text(frame, f, line, lean_x(x, cy), cy, 40.0, ink, Align::Center);
                }
                continue;
            };
            let p = player_of(mode, place);
            let c = shade(p, here(p));
            let open = if v.ready[p] { 1.0 } else { 0.0 };
            if !mode.is_double() {
                look::column(frame, s, c, open);
            } else if place % 2 == 0 {
                // Two pads each: one column, parted between the pads' names.
                let right = column(mode, k + 1).right;
                look::column(frame, Slab { right, ..s }, c, open);
                let half = Slab::new(s.right, s.right + GAP, s.y, ROWS_Y + ROWS_H - s.y);
                half.fill(frame, NEAR_BLACK);
            }
            let seat = format!("P{}", p + 1);
            if mode.is_double() {
                let side = if place % 2 == 0 { "left" } else { "right" };
                let title = format!("{seat} {side}");
                text(frame, f, &title, hx, 166.0, 76.0, c.ink, Align::Center);
            } else {
                text(frame, f, &seat, hx, 166.0, 104.0, c.ink, Align::Center);
            }
        }
        for p in 0..v.players() {
            self.draw_pick(ctx, frame, v, p, here(p));
        }
        for (i, s) in chips(mode, &ctx.seats) {
            self.draw_chip(ctx, frame, v, i, s);
        }
    }

    fn draw_chip(&self, ctx: &Ctx, frame: &mut Frame<'_>, v: &Versus, i: usize, s: Slab) {
        let f = &ctx.fonts;
        let seat = &ctx.seats.list[i];
        let [cx, cy] = s.center();
        let w = s.right - s.left;
        // Its lane.
        let mut x = 30.0;
        while x < 1900.0 {
            let dot = Rect::new(x, cy - 2.0, 4.0, 4.0);
            frame.rect(dot, Color::WHITE.with_alpha(0.3));
            x += 22.0;
        }
        let px = (s.h * 0.66).min(46.0);
        if seat.gone {
            s.fill(frame, NEAR_BLACK);
            dashed(frame, s, Color::WHITE);
            let white = Color::WHITE;
            text(frame, f, "Unplugged", cx, cy, px, white, Align::Center);
            return;
        }
        let ready = v.player(&ctx.seats, i).is_some_and(|p| v.ready[p]);
        let grown = s.grow(8.0 * seat.lit);
        let bg = if ready { YELLOW } else { Color::WHITE };
        // One nobody has touched yet stands back.
        let calm = !ready && !seat.used && seat.place.is_none();
        let bg = if calm { Color::hex(0xB4B4C0) } else { bg };
        if seat.lit > 0.05 {
            let ring = YELLOW.with_alpha(seat.lit.min(1.0));
            grown.grow(7.0).fill(frame, ring);
        }
        grown.fill(frame, bg);
        let h = s.h * 0.66;
        let left = cx - w * 0.5 + 22.0;
        look::controller(
            frame,
            f,
            seat.who.kind,
            [left + h * 0.75, cy],
            h,
            NEAR_BLACK,
        );
        let from = left + h * 1.5 + 12.0;
        let room = cx + w * 0.5 - 16.0 - from;
        let name = ctx.seats.name(i);
        let sizes = [px, px * 0.88, px * 0.76, px * 0.64];
        let (px, name) = look::fit(frame, f, &name, &sizes, room);
        let mid = from + room * 0.5;
        text(frame, f, &name, mid, cy, px, NEAR_BLACK, Align::Center);
        if ready {
            return;
        }
        // Where it can go.
        let last = stops(v.mode).len() as f32 - 1.0;
        let at = seat.x.unwrap_or(0.0);
        for (dir, x, there) in [
            (Dir::Left, cx - w * 0.5 - 20.0, at > 0.5),
            (Dir::Right, cx + w * 0.5 + 20.0, at < last - 0.5),
        ] {
            if there {
                let a = if calm { 0.6 } else { 1.0 };
                let ink = Color::WHITE.with_alpha(a);
                ui::tri(frame, [x, cy], (s.h * 0.5).min(30.0), dir, ink);
            }
        }
    }

    /// Player `p`'s profile, the next ones above and below, and the button.
    fn draw_pick(&self, ctx: &Ctx, frame: &mut Frame<'_>, v: &Versus, p: usize, here: bool) {
        let f = &ctx.fonts;
        let (x, w) = span(v.mode, p);
        let c = shade(p, here);
        let n = self.presets.len();
        let ready = v.ready[p];
        let i = v.cursors[p];
        let Some(l) = self.preset(ctx, i, p) else {
            return;
        };
        let parts = reel(v.mode, p);
        let nw = parts.name.right - parts.name.left;
        // The names slide into place as the reel turns (harder above).
        let slide = -v.turn[p] * 34.0;
        for (part, dir, by) in [(parts.up, Dir::Up, 1), (parts.down, Dir::Down, n - 1)] {
            if n < 2 || ready {
                continue;
            }
            let cy = part.y + part.h * 0.5;
            let near = &self.presets[(i + by) % n];
            let side = look::side_icon(near);
            let iw = side.map_or(0.0, |k| look::side_icon_w(k, 32.0) + 14.0);
            let name = near.name.to_uppercase();
            let sizes = [46.0, 40.0, 34.0];
            let (px, name) = look::fit(frame, f, &name, &sizes, nw - 70.0 - iw);
            let tw = look::text_w(frame, f, &name, px);
            let a = if self.hot(ctx, part) { 1.0 } else { 0.8 };
            let ink = c.ink.with_alpha(a);
            let x0 = lean_x(x, cy) - (tw + 38.0 + iw) * 0.5;
            ui::tri(frame, [x0 + 12.0, cy], 22.0, dir, ink);
            let y = cy + slide * 0.4;
            text(frame, f, &name, x0 + 38.0, y, px, ink, Align::Left);
            if let Some(k) = side {
                let ix = x0 + 38.0 + tw + 14.0 + look::side_icon_w(k, 32.0) * 0.5;
                look::controller(frame, f, k, [ix, y], 32.0, ink);
            }
        }
        let own = Shade::profile(i, n);
        let (band, ink) = if ready {
            (YELLOW, NEAR_BLACK)
        } else {
            (own.main, own.ink)
        };
        parts.name.fill(frame, band);
        parts.name.outline(frame, 6.0, Color::WHITE);
        let [nx, ny] = parts.name.center();
        // Beside the name, a dance pad or the arrow keys: two sides of one
        // profile have the same name.
        let side = look::side_icon(l);
        let ih = if nw > 400.0 { 74.0 } else { 54.0 };
        let gap = ih * 0.35;
        let iw = side.map_or(0.0, |k| look::side_icon_w(k, ih) + gap);
        let space = NameSpace {
            width: nw - 40.0 - iw,
            one: &[124.0, 108.0, 92.0, 76.0],
            two: &[56.0, 48.0, 40.0, 34.0],
        };
        let y = ny + (slide * 0.5).clamp(-14.0, 14.0);
        let lines = look::name_lines(frame, f, &l.name, nx - iw * 0.5, y, &space);
        let mut tw: f32 = 0.0;
        for t in &lines {
            tw = tw.max(look::text_w(frame, f, &t.s, t.px));
            text(frame, f, &t.s, t.x, t.cy, t.px, ink, Align::Center);
        }
        if let Some(k) = side {
            look::controller(frame, f, k, [nx + (tw + gap) * 0.5, y], ih, ink);
        }
        // What it plays on, and the speed.
        let speed = l.speed_mod.to_string();
        let on = look::plays_on(l);
        let sw = look::text_w(frame, f, &speed, 60.0);
        let h = ((w - 72.0 - sw) / look::play_icons_w(on, 1.0)).min(46.0);
        let iw = look::play_icons_w(on, h) + 18.0;
        let sx = lean_x(x, 798.0) - (iw + sw) * 0.5;
        let white = Color::WHITE;
        look::play_icons(frame, on, sx, 799.0, h, white);
        text(frame, f, &speed, sx + iw, 798.0, 60.0, white, Align::Left);
        let cx = lean_x(x, 856.0);
        if l.guest() {
            let line = GUEST_LINES[0];
            text(frame, f, line, cx, 856.0, 34.0, white, Align::Center);
        } else {
            let size = (44.0, 38.0, 28.0);
            // On the dark band the chips are as on a dark colour.
            let dark = Shade {
                ink: white,
                main: c.dark,
                ..c
            };
            let room = (w - 70.0).min(560.0);
            look::levels(frame, f, l, cx, 856.0, size, room, dark, Align::Center, 1.0);
        }
        let label = match (ready, here) {
            (true, _) => "READY!",
            (_, true) => "START to lock in",
            _ => "Free",
        };
        let b = parts.button;
        look::button(frame, f, b, label, 46.0, ready, self.hot(ctx, b), 1.0);
    }
}

/// A player's colours, dimmed while no controller is there.
fn shade(p: usize, here: bool) -> Shade {
    let c = Shade::player(p);
    if here {
        return c;
    }
    let dim = |c: Color| c.lerp(NEAR_BLACK, 0.58);
    Shade {
        main: dim(c.main),
        dark: dim(c.dark),
        ink: Color::WHITE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seats::tests::connected;
    use crate::theme::W;

    const MODES: [PlayMode; 4] = [
        PlayMode::TwoPlayer,
        PlayMode::ThreePlayer,
        PlayMode::FourPlayer,
        PlayMode::TwoPlayerDouble,
    ];

    #[test]
    fn columns_fill_the_screen_and_a_click_finds_its_player() {
        for mode in MODES {
            let n = stops(mode).len();
            let all: Vec<Slab> = (0..n).map(|k| column(mode, k)).collect();
            assert!(all[0].left < -78.0 && all[n - 1].right > W + 78.0);
            for w in all.windows(2) {
                assert!((w[1].left - w[0].right - GAP).abs() < 0.01);
            }
            for p in 0..usize::from(mode.players()) {
                let r = reel(mode, p);
                for part in [&r.up, &r.name, &r.down, &r.button] {
                    // Two pads each: the middle is between the two columns.
                    let at = part.center();
                    assert_eq!(player_at(mode, [at[0] - 20.0, at[1]]), Some(p));
                    let x = lean_x(part.left, part.y + part.h);
                    assert!(x > 0.0, "{mode:?} P{p} starts at {x}");
                    assert!(lean_x(part.right, part.y) < W);
                }
            }
        }
    }

    #[test]
    fn rows_stay_between_the_heading_and_the_names() {
        for n in 0..=8 {
            let mut s = Seats::default();
            s.follow(connected(n));
            for (i, seat) in s.list.iter_mut().enumerate() {
                seat.x = Some(0.0);
                seat.place = (i < 4).then_some(i as u8);
            }
            let all = chips(PlayMode::FourPlayer, &s);
            assert!(!all.is_empty() && all.len() <= ROWS);
            for w in all.windows(2) {
                assert!(w[0].1.y + w[0].1.h < w[1].1.y);
            }
            assert!(all[0].1.y >= ROWS_Y);
            let last = all[all.len() - 1].1;
            assert!(last.y + last.h < reel(PlayMode::FourPlayer, 0).up.y);
        }
        // One that is pressed shows up.
        let mut s = Seats::default();
        s.follow(connected(8));
        assert!(rows(&s).is_empty());
        s.list[9].used = true;
        assert_eq!(rows(&s), [9]);
    }
}
