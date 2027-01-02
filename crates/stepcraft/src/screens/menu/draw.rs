//! Drawing the pickers, and where their parts are (shared with the mouse).

use stepcraft_config::bindings::PlayMode;
use stepcraft_render::{Align, Color, Frame, Rect, Sprite};

use super::look::{self, lean_x, text, NameSpace, Shade, Slab, BUTTON_H, NEAR_BLACK, YELLOW};
use super::turn::{self, Open, Upright};
use super::{quit_caps, By, Confirm, Item, MenuScreen, Step, CONFIRM_KEYS, CONFIRM_SECS};
use crate::app::Ctx;
use crate::hints::Press;
use crate::seats::FIRST;
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, Cap, Dir};
use crate::visualizer;
use stepcraft_config::bindings::Action;

/// How bright the visualizer is behind the pickers.
const VISUALIZER: f32 = 0.6;
/// The header's and footer's black, over the visualizer.
const BAR_ALPHA: f32 = 0.8;
/// The Fitness and Technical bars.
const FITNESS: Color = Color::WHITE;
const TECHNICAL: Color = YELLOW;

// ---- where things are --------------------------------------------------------------

/// Gap between slabs.
const GAP: f32 = 10.0;

/// The header's Settings button (Unlocked).
pub fn settings_button() -> Slab {
    Slab::at(1766.0, 55.0, 186.0, 52.0)
}

/// The header's play mode chip on the profile step: a click goes back.
pub fn mode_chip(mode: PlayMode, unlocked: bool) -> Slab {
    let w = 56.0
        + mode_name(mode).chars().count() as f32 * 15.0
        + pad_players(mode).len() as f32 * 34.0;
    let right = if unlocked { 1470.0 } else { 1864.0 };
    Slab::at(right - w * 0.5, 55.0, w, 52.0)
}

/// A play mode slab's room when closed, gap included.
const CLOSED_W: f32 = 322.0;
/// Where the last slab's contents end at the lean's axis.
const MODES_W: f32 = 1870.0;

/// Left edges and widths of the play mode slabs (gaps included).
fn mode_spans(open: &[f32]) -> Vec<(f32, f32)> {
    let wide = MODES_W - (open.len() as f32 - 1.0) * CLOSED_W;
    let mut x = 0.0;
    open.iter()
        .map(|w| {
            let span = (x, CLOSED_W + (wide - CLOSED_W) * w);
            x += span.1;
            span
        })
        .collect()
}

/// The play mode slabs; the outer ones run off the screen.
pub fn mode_columns(open: &[f32]) -> Vec<Slab> {
    let last = open.len().saturating_sub(1);
    mode_spans(open)
        .into_iter()
        .enumerate()
        .map(|(i, (x, w))| {
            let left = if i == 0 { -250.0 } else { x };
            let right = if i == last { 2250.0 } else { x + w - GAP };
            Slab::column(left, right)
        })
        .collect()
}

/// The line slab `i`'s contents are centred on.
pub fn mode_center(open: &[f32], i: usize) -> f32 {
    mode_spans(open)
        .get(i)
        .map_or(0.0, |(x, w)| x + (w - GAP) * 0.5)
}

/// The boxes for a player count's `n` play modes.
pub fn choice_boxes(center: f32, n: usize) -> Vec<Slab> {
    let step = 270.0;
    let y0 = 305.0 - (n as f32 - 1.0) * step * 0.5;
    (0..n)
        .map(|k| Slab::around(center + 200.0, 430.0, y0 + k as f32 * step, 250.0))
        .collect()
}

pub fn mode_button(center: f32) -> Slab {
    look::button_slab(center - 78.0, 480.0)
}

/// A line through `(-4, table[0]), (-3, table[1])...` at `d`.
fn along(table: &[f32], d: f32) -> f32 {
    let t = (d + 4.0).clamp(0.0, table.len() as f32 - 1.0001);
    let i = t as usize;
    table[i] + (table[i + 1] - table[i]) * (t - i as f32)
}

/// Left edges of the one-player row's slabs, by place from the chosen one
/// (-4 to 5).
const ROW_LEFT: [f32; 10] = [
    -520.0, -360.0, -200.0, 256.0, 420.0, 1436.0, 1598.0, 1760.0, 2200.0, 2360.0,
];
/// The lines their contents are centred on.
const ROW_CENTER: [f32; 10] = [
    -460.0, -300.0, 166.0, 332.0, 922.0, 1512.0, 1674.0, 1844.0, 2280.0, 2440.0,
];

/// The slab `d` places right of the chosen one (in between while turning).
pub fn row_slab(d: f32) -> Slab {
    Slab::column(along(&ROW_LEFT, d), along(&ROW_LEFT, d + 1.0) - GAP)
}

/// Segments on every skill bar (the ITG 1-20 scale).
const SEGMENTS: usize = 20;

/// Width for the name and the speed on the open slab.
const OPEN_ROOM: f32 = 590.0;

/// Right of the speed on the open slab: where the icons end, how tall they
/// may be, and the line they are centred on.
const OPEN_ICONS: (f32, f32, f32) = (1024.0, 198.0, 658.0);

/// How the levels are set, after the big tag: all of it, or left out.
const SMALL_TAG: [f32; 3] = [34.0, 30.0, 26.0];

/// "P1", then in big letters what the profile plays on, then how its levels
/// are set if that fits before `right`. One person's two profiles have to be
/// told apart from across the room (Lee, Dec 26).
#[allow(clippy::too_many_arguments)]
fn seat_tags(
    frame: &mut Frame<'_>,
    f: &theme::Fonts,
    seat: usize,
    l: &stepcraft_config::Launcher,
    levels: &str,
    (x, right): (f32, f32),
    c: Shade,
    a: f32,
) {
    let (cy, px) = (168.0, 72.0);
    let white = Color::WHITE.with_alpha(a);
    let dark = c.dark.with_alpha(a);
    let ink = NEAR_BLACK.with_alpha(a);
    let mut x = x;
    x += look::tag(frame, f, &format!("P{seat}"), x, cy, px, white, ink) + 12.0;
    let what = look::plays_on_name(l);
    x += look::tag(frame, f, what, x, cy, px, dark, white) + 12.0;
    if levels == what {
        return;
    }
    // Two words go over two lines.
    let lines = look::two_lines(levels).map_or(vec![levels.to_string()], |(a, b)| vec![a, b]);
    let wide = |px: f32| {
        let w = lines.iter().map(|s| look::text_w(frame, f, s, px));
        w.fold(0.0, f32::max) + 32.0
    };
    if let Some(px) = SMALL_TAG.into_iter().find(|px| x + wide(*px) <= right) {
        let (w, n) = (wide(px), lines.len() as f32);
        let mid = x + w * 0.5;
        Slab::at(mid, cy, w, px * n + 18.0).fill(frame, dark);
        for (k, line) in lines.iter().enumerate() {
            let y = cy + (k as f32 - (n - 1.0) * 0.5) * px;
            let lx = mid + lean_x(0.0, y) - lean_x(0.0, cy);
            text(frame, f, line, lx, y, px, white, Align::Center);
        }
    }
}

/// The speed on the open slab: its size, its words and how wide it is. The
/// icons need the rest of the line.
fn open_speed(frame: &Frame<'_>, f: &theme::Fonts, speed: &str) -> ((f32, String), f32) {
    let (px, s) = look::fit(frame, f, speed, &[166.0, 140.0, 110.0], OPEN_ROOM - 220.0);
    let w = look::text_w(frame, f, &s, px);
    ((px, s), w)
}

/// The chosen profile's name: as big as it fits, long ones over two lines.
fn open_name(dx: f32) -> Open<'static> {
    Open {
        x: 496.0 + dx,
        cy: 390.0,
        room: NameSpace {
            width: OPEN_ROOM,
            one: &[410.0, 330.0, 270.0],
            two: &[220.0, 180.0, 150.0, 120.0],
        },
    }
}

pub fn solo_button() -> Slab {
    look::button_slab(748.0, 560.0)
}

/// A click on the chosen profile's Fitness and Technical bars shows it in
/// detail.
pub fn details_area() -> Slab {
    Slab::new(1050.0, 1392.0, 140.0, 710.0)
}

/// What Guest is, where the other profiles have their skill.
pub const GUEST_LINES: [&str; 2] = ["Anyone can jump in", "No scores are kept"];

/// Edit and Delete for the mouse, under the skill bars (Unlocked).
pub fn edit_buttons() -> [Slab; 2] {
    [1130.0, 1312.0].map(|x| look::button_slab(x, 168.0))
}

// ---- words ----------------------------------------------------------------------------

fn mode_name(m: PlayMode) -> &'static str {
    match m {
        PlayMode::Solo => "Solo",
        PlayMode::Doubles => "Doubles",
        PlayMode::TwoPlayer => "2 players",
        PlayMode::ThreePlayer => "3 players",
        PlayMode::FourPlayer => "4 players",
        PlayMode::TwoPlayerDouble => "2P doubles",
    }
}

/// What the mode is called on its player count's slab.
fn choice_name(m: PlayMode) -> &'static str {
    match m {
        PlayMode::Solo | PlayMode::Doubles => mode_name(m),
        PlayMode::TwoPlayerDouble => "Two pads each",
        _ => "One pad each",
    }
}

/// Whose pad each pad of the mode is (0-based players).
fn pad_players(m: PlayMode) -> &'static [usize] {
    match m {
        PlayMode::Solo => &[0],
        PlayMode::Doubles => &[0, 0],
        PlayMode::TwoPlayer => &[0, 1],
        PlayMode::ThreePlayer => &[0, 1, 2],
        PlayMode::FourPlayer => &[0, 1, 2, 3],
        PlayMode::TwoPlayerDouble => &[0, 0, 1, 1],
    }
}

/// A footer hint's key.
enum Key<'a> {
    Text(&'a str),
    Arrows(&'a [Dir]),
}

const LEFT_RIGHT: Key<'static> = Key::Arrows(&[Dir::Left, Dir::Right]);
const UP_DOWN: Key<'static> = Key::Arrows(&[Dir::Up, Dir::Down]);
const START: Key<'static> = Key::Text("START");
/// What the hint that closes the game says.
const QUIT: &str = "Quit";

/// The visualizer behind the pickers.
pub fn backdrop(ctx: &Ctx, frame: &mut Frame<'_>) {
    theme::backdrop(frame);
    if let Some((tex, size)) = ctx.visualizer.texture(ctx.now) {
        frame.begin_tone_layer(visualizer::projectm_tone(VISUALIZER));
        visualizer::draw_frame(frame, tex, size, 1.0);
        frame.end_tone_layer();
    } else {
        frame.begin_tone_layer(visualizer::stand_in_tone(1.0));
        ui::visualizer_lines(frame, [560.0, 560.0], 1.0, [820.0, 870.0]);
        frame.end_tone_layer();
    }
}

impl MenuScreen {
    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        backdrop(ctx, frame);
        match (&self.versus, self.step) {
            (Some(v), _) => self.draw_lanes(ctx, frame, v),
            (None, Step::Mode) => self.draw_modes(ctx, frame),
            (None, Step::Profile) => self.draw_solo(ctx, frame),
        }
        self.draw_header(ctx, frame);
        self.draw_footer(ctx, frame);
        if let Some((msg, _)) = &self.toast {
            self.draw_toast(ctx, frame, msg);
        }
        if let Some(c) = &self.confirm {
            self.draw_confirm(ctx, frame, c);
        }
        if let Some(offer) = &self.join {
            offer.draw(ctx, frame);
        }
        if !self.kiosk {
            ui::quit_hold(frame, ctx, self.flow.quit_progress(ctx.now));
        }
    }

    /// The pointer is on `s` and a click would reach it.
    pub(super) fn hot(&self, ctx: &Ctx, s: Slab) -> bool {
        self.confirm.is_none()
            && self.join.is_none()
            && ctx.pointer.pos.is_some_and(|p| s.contains(p))
    }

    // ---- header and footer ----------------------------------------------------------

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = look::TOP * 0.5;
        frame.rect(
            Rect::new(0.0, 0.0, W, look::TOP),
            NEAR_BLACK.with_alpha(BAR_ALPHA),
        );
        let lw = ui::brand_logo(frame, ctx.logo, 56.0, cy, 84.0, Align::Left, 1.0);
        let title = match self.step {
            Step::Mode => "HOW MANY PLAYERS?",
            Step::Profile if self.versus.is_some() => "PICK YOUR PLACE",
            Step::Profile => "WHO\u{2019}S PLAYING?",
        };
        let x = if lw > 0.0 { 56.0 + lw + 34.0 } else { 56.0 };
        text(frame, f, title, x, cy, 84.0, Color::WHITE, Align::Left);
        if self.step == Step::Profile {
            let m = self.mode();
            let s = self.mode_chip();
            let hot = self.hot(ctx, s) && !self.only_mode();
            let (bg, ink) = if hot {
                (Color::WHITE, NEAR_BLACK)
            } else {
                (Shade::GREY.main, Color::WHITE)
            };
            s.fill(frame, bg);
            let who = pad_players(m);
            let pads_w = who.len() as f32 * 34.0 - 4.0;
            let [cx, _] = s.center();
            let x0 = cx - (s.right - s.left) * 0.5 + 22.0;
            let colors: Vec<Color> = who.iter().map(|&p| theme::player_color(p + 1)).collect();
            look::pads(
                frame,
                [x0 + pads_w * 0.5, cy],
                30.0,
                4.0,
                &colors,
                if hot { NEAR_BLACK } else { Color::TRANSPARENT },
            );
            text(
                frame,
                f,
                mode_name(m),
                x0 + pads_w + 14.0,
                cy,
                34.0,
                ink,
                Align::Left,
            );
        }
        if self.unlocked {
            let s = Slab::at(1570.0, cy, 164.0, 48.0);
            s.outline(frame, 3.0, Color::WHITE);
            text(
                frame,
                f,
                "Unlocked",
                1570.0,
                cy,
                30.0,
                Color::WHITE,
                Align::Center,
            );
            let s = settings_button();
            let bg = if self.on_settings || self.hot(ctx, s) {
                YELLOW
            } else {
                Color::WHITE
            };
            if self.on_settings {
                s.grow(6.0).fill(frame, Color::WHITE);
                s.grow(3.0).fill(frame, NEAR_BLACK);
            }
            s.fill(frame, bg);
            let [cx, _] = s.center();
            ui::gear(frame, [cx - 58.0, cy], 12.0, NEAR_BLACK, bg);
            ui::label(
                frame,
                f.bold,
                "Settings",
                cx - 34.0,
                cy,
                22.0,
                NEAR_BLACK,
                Align::Left,
            );
        }
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = (look::BOTTOM + H) * 0.5;
        frame.rect(
            Rect::new(0.0, look::BOTTOM, W, H - look::BOTTOM),
            NEAR_BLACK.with_alpha(BAR_ALPHA),
        );
        let caps = quit_caps(&ctx.footer);
        let quit = (Key::Text(caps.last().map_or("HOLD ESC", |c| c)), QUIT);
        let back = (Key::Text("BACK"), "Play mode");
        let mut keys: Vec<(Key<'_>, &str)> = match (self.step, &self.versus) {
            (Step::Mode, _) => {
                let mut v = vec![(LEFT_RIGHT, "Players")];
                if let Some(c) = self.columns.get(self.column).filter(|c| c.modes.len() > 1) {
                    v.push((
                        UP_DOWN,
                        if c.players == 1 {
                            "Solo or doubles"
                        } else {
                            "One pad or two"
                        },
                    ));
                }
                v.push((START, "Continue"));
                v
            }
            (Step::Profile, None) => {
                let mut v = vec![(LEFT_RIGHT, "Player"), (START, "Play")];
                if matches!(self.item(), Some(Item::Preset(_))) && !self.on_guest() {
                    v.push((Key::Arrows(&[Dir::Down]), "Full profile"));
                }
                if !self.only_mode() {
                    v.push(back);
                }
                if self.unlocked && !self.on_guest() {
                    v.push((Key::Text("HOLD START"), "Edit profile"));
                }
                v
            }
            (Step::Profile, Some(v)) => {
                let mut k = vec![
                    (LEFT_RIGHT, "Your place"),
                    (UP_DOWN, "Your profile"),
                    (START, "Lock in"),
                ];
                if v.ready.contains(&true) {
                    k.push((Key::Text("BACK"), "Undo"));
                } else if !self.only_mode() {
                    k.push(back);
                }
                k
            }
        };
        if self.unlocked && self.versus.is_none() {
            keys.push((Key::Arrows(&[Dir::Up]), "Settings"));
        }
        if !self.kiosk {
            keys.push(quit);
        }
        // "Brought to you by" PactoTech (Lee, Dec 20) at the right end.
        let mut right = W - 56.0;
        if let Some(logo) = ctx.sponsor_logo {
            let h = 34.0;
            let w = h * logo.size[0] as f32 / logo.size[1].max(1) as f32;
            let s = Sprite::new(logo.texture, [right - w * 0.5, cy], [w, h]);
            frame.sprite(&s);
            right -= w + 16.0;
            let by = "Brought to you by";
            ui::label(
                frame,
                f.body,
                by,
                right,
                cy,
                20.0,
                Color::WHITE,
                Align::Right,
            );
            right -= frame.measure_text(f.body, by, 20.0)[0] + 24.0;
        }
        let mut presser = 1;
        // The mouse picks for whoever hasn't yet, as player 1's buttons do.
        if let Some(v) = &self.versus {
            let next = (0..v.players()).find(|&p| !v.ready[p]).unwrap_or(0);
            let me = v.seat(&ctx.seats, By::Player(0));
            presser = me.map_or(next, |_| 0) as u8 + 1;
        }
        let mut x = 60.0;
        for (key, what) in keys {
            let text_w = frame.measure_text(f.body, what, 22.0)[0];
            let cap_w = match &key {
                Key::Text(t) => frame.measure_text(f.xbold, t, 20.0)[0] + 32.0,
                Key::Arrows(a) => a.len() as f32 * 26.0 + 24.0,
            };
            if x + cap_w + 14.0 + text_w > right {
                break;
            }
            // Left and Right move the controller that was used last.
            let moves = matches!(key, Key::Arrows([Dir::Left, ..]));
            ctx.hints.set_player(match &self.versus {
                Some(v) if moves => FIRST + v.last as u8,
                _ => presser,
            });
            let start = matches!(key, Key::Text("START"));
            let (bg, ink) = if start {
                (theme::player_color(1), Color::WHITE)
            } else {
                (Color::WHITE, NEAR_BLACK)
            };
            let mid = x + cap_w * 0.5;
            let cap = Rect::new(x, cy - 20.0, cap_w, 40.0);
            let end = x + cap_w + 14.0 + text_w;
            match key {
                _ if what == QUIT => ui::hint_press(ctx, frame, Press::Quit, cap, end),
                // Player 1's BACK leaves the others' picks alone; the right
                // mouse button undoes the last one, whoever made it.
                Key::Text("BACK") if self.versus.is_some() => {
                    ui::hint_press(ctx, frame, Press::RightClick, cap, end);
                }
                Key::Text(t) => ui::hint_area(ctx, frame, Cap::Text(t), cap, end),
                Key::Arrows([Dir::Down]) => {
                    ui::hint_press(ctx, frame, Press::Tap(Action::Down), cap, end);
                }
                Key::Arrows([Dir::Up]) => {
                    let to = Press::Click(settings_button().center());
                    ui::hint_press(ctx, frame, to, cap, end);
                }
                Key::Arrows([Dir::Up, ..]) => ui::hint_area(ctx, frame, Cap::UpDown, cap, end),
                Key::Arrows(_) => ui::hint_area(ctx, frame, Cap::LeftRight, cap, end),
            }
            Slab::at(mid, cy, cap_w, 40.0).fill(frame, bg);
            match key {
                Key::Text(t) => {
                    ui::label(frame, f.xbold, t, mid, cy, 20.0, ink, Align::Center);
                }
                Key::Arrows(a) => {
                    let n = a.len() as f32;
                    for (i, d) in a.iter().enumerate() {
                        let ax = mid + (i as f32 - (n - 1.0) * 0.5) * 26.0;
                        ui::tri(frame, [ax, cy], 17.0, *d, ink);
                    }
                }
            }
            x += cap_w + 14.0;
            ui::label(frame, f.body, what, x, cy, 22.0, Color::WHITE, Align::Left);
            x += text_w + 32.0;
        }
    }

    // ---- play mode -------------------------------------------------------------------

    fn draw_modes(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let slabs = mode_columns(&self.open);
        // The open one last: its white edge lies over its neighbours.
        for i in (0..slabs.len()).filter(|&i| i != self.column) {
            self.draw_mode(ctx, frame, i, slabs[i]);
        }
        if let Some(&s) = slabs.get(self.column) {
            self.draw_mode(ctx, frame, self.column, s);
        }
    }

    fn draw_mode(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, s: Slab) {
        let f = &ctx.fonts;
        let c = &self.columns[i];
        let players = usize::from(c.players);
        let shade = Shade::player(players - 1);
        let w = self.open[i];
        let on = i == self.column;
        if on {
            Slab {
                left: s.left - 8.0,
                right: s.right + 8.0,
                ..s
            }
            .fill(frame, Color::WHITE.with_alpha(w));
        }
        let lit = if !on && self.hot(ctx, s) { 0.6 } else { w };
        look::column(frame, s, shade, lit);
        let x = mode_center(&self.open, i);
        // Closed: just the number.
        let a = (1.0 - w * 2.2).clamp(0.0, 1.0);
        if a > 0.0 {
            let ink = shade.ink.with_alpha(a);
            let word = if players == 1 { "player" } else { "players" };
            text(
                frame,
                f,
                &players.to_string(),
                lean_x(x, 430.0),
                440.0,
                500.0,
                ink,
                Align::Center,
            );
            let white = Color::WHITE.with_alpha(a);
            text(
                frame,
                f,
                word,
                lean_x(x, 819.0),
                822.0,
                66.0,
                white,
                Align::Center,
            );
            look::pads(
                frame,
                [lean_x(x, 902.0), 902.0],
                54.0,
                8.0,
                &vec![white; players],
                Color::TRANSPARENT,
            );
        }
        let a = ((w - 0.45) * 2.2).clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        look::big_arrow(
            frame,
            [x + 40.0, 440.0],
            false,
            shade.main.lerp(shade.print(), a),
        );
        text(
            frame,
            f,
            &players.to_string(),
            lean_x(x - 210.0, 435.0),
            450.0,
            640.0,
            shade.ink.with_alpha(a),
            Align::Center,
        );
        text(
            frame,
            f,
            if players == 1 { "PLAYER" } else { "PLAYERS" },
            lean_x(x - 120.0, 830.0),
            835.0,
            140.0,
            Color::WHITE.with_alpha(a),
            Align::Center,
        );
        for (k, b) in choice_boxes(x, c.modes.len()).into_iter().enumerate() {
            let m = c.modes[k];
            let chosen = k == c.pick;
            let (bg, ink) = if chosen {
                (Color::WHITE, NEAR_BLACK)
            } else if self.hot(ctx, b) {
                (shade.dark.lerp(Color::WHITE, 0.25), Color::WHITE)
            } else {
                (shade.dark, Color::WHITE)
            };
            b.fill(frame, bg.with_alpha(a));
            let who = pad_players(m);
            let (size, gap) = match who.len() {
                4 => (84.0, 9.0),
                3 => (104.0, 12.0),
                _ => (112.0, 12.0),
            };
            let colors: Vec<Color> = who
                .iter()
                .map(|&p| {
                    let pad = if players == 1 {
                        shade.main
                    } else {
                        Shade::player(p).main
                    };
                    if chosen { pad } else { Color::WHITE }.with_alpha(a)
                })
                .collect();
            let [cx, cy] = b.center();
            look::pads(
                frame,
                [cx + 8.0, cy - 45.0],
                size,
                gap,
                &colors,
                Color::TRANSPARENT,
            );
            let (px, name) = look::fit(frame, f, choice_name(m), &[76.0, 68.0], 390.0);
            text(
                frame,
                f,
                &name,
                cx - 11.0,
                cy + 64.0,
                px,
                ink.with_alpha(a),
                Align::Center,
            );
        }
        let b = mode_button(x);
        look::button(
            frame,
            f,
            b,
            "START to continue",
            50.0,
            false,
            self.hot(ctx, b),
            a,
        );
    }

    // ---- one player --------------------------------------------------------------------

    fn draw_solo(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let off = self.reel - self.pos as f32;
        // With few profiles the row would show the same one twice: only the
        // nearest gets its name.
        let mut seen: Vec<Item> = Vec::new();
        let mut order: Vec<i32> = (-4..=4).collect();
        order.sort_by_key(|d| (d.abs(), -d));
        let named: Vec<(i32, Option<Item>)> = order
            .into_iter()
            .map(|d| {
                let it = self.item_at(self.pos + d).filter(|i| !seen.contains(i));
                seen.extend(it);
                (d, it)
            })
            .collect();
        for (d, it) in named.into_iter().rev() {
            self.draw_row_slab(ctx, frame, d as f32 - off, it, d == 0);
        }
        if off == 0.0 {
            for d in [1, -1] {
                if let Some(Item::Preset(i)) = self.item_at(self.pos + d) {
                    turn::warm(frame, &ctx.fonts, &self.presets[i].name, &open_name(0.0));
                }
            }
        }
    }

    fn draw_row_slab(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        d: f32,
        item: Option<Item>,
        chosen: bool,
    ) {
        let f = &ctx.fonts;
        let s = row_slab(d);
        let near = (1.0 - d.abs()).clamp(0.0, 1.0);
        // A profile keeps its colour when it opens.
        let shade = match item {
            Some(Item::Preset(i)) => Shade::profile(i, self.presets.len()),
            Some(Item::New) | None => Shade::GREY,
        };
        if chosen {
            Slab {
                left: s.left - 8.0,
                right: s.right + 8.0,
                ..s
            }
            .fill(frame, Color::WHITE.with_alpha(near));
        }
        let lit = if !chosen && item.is_some() && self.hot(ctx, s) {
            0.6
        } else {
            near
        };
        look::column(frame, s, shade, lit);
        let x = along(&ROW_CENTER, d);
        // Everything on the open slab moves with it.
        let dx = x - ROW_CENTER[4];
        // Beside the chosen one: speed and levels under the name.
        let a = ((d.abs() - 0.5) * 2.2).clamp(0.0, 1.0);
        if a > 0.0 {
            match item {
                Some(Item::Preset(i)) => {
                    let l = self.preset(ctx, i, 0).unwrap_or(&self.presets[i]);
                    let white = Color::WHITE.with_alpha(a);
                    let mut line = |s: &str, cy: f32, sizes: &[f32]| {
                        let (px, s) = look::fit(frame, f, s, sizes, 140.0);
                        text(frame, f, &s, lean_x(x, cy), cy, px, white, Align::Center);
                    };
                    line(&l.speed_mod.to_string(), 815.0, &[62.0, 52.0, 42.0]);
                    let (what, range) = if l.guest() {
                        ("Songs", "All".to_string())
                    } else {
                        ("Levels", format!("{}\u{2013}{}", l.min, l.max))
                    };
                    line(what, 877.0, &[32.0]);
                    line(&range, 934.0, &[72.0, 60.0, 50.0]);
                }
                Some(Item::New) => {
                    let white = Color::WHITE.with_alpha(a);
                    let cx = lean_x(x, 540.0);
                    ui::plus(frame, [cx, 488.0], 58.0, 13.0, white);
                    text(frame, f, "New", cx, 562.0, 40.0, white, Align::Center);
                    text(frame, f, "profile", cx, 602.0, 40.0, white, Align::Center);
                }
                None => {}
            }
        }
        let a = ((near - 0.5) * 2.0).clamp(0.0, 1.0);
        match item {
            Some(Item::Preset(i)) if a > 0.0 => self.draw_open(ctx, frame, i, shade, dx, a),
            Some(Item::New) if a > 0.0 => {
                let white = Color::WHITE.with_alpha(a);
                ui::plus(
                    frame,
                    [lean_x(922.0, 330.0) + dx, 330.0],
                    200.0,
                    44.0,
                    white,
                );
                text(
                    frame,
                    f,
                    "NEW PROFILE",
                    lean_x(922.0, 560.0) + dx,
                    560.0,
                    170.0,
                    white,
                    Align::Center,
                );
                if ctx.online.on() && !ctx.kiosk {
                    text(
                        frame,
                        f,
                        "Sign in, or play without an account",
                        lean_x(922.0, 690.0) + dx,
                        690.0,
                        44.0,
                        white,
                        Align::Center,
                    );
                }
                let b = solo_button();
                let hot = self.hot(ctx, b);
                look::button(frame, f, b, "START to create", 50.0, false, hot, a);
            }
            _ => {}
        }
        // The name runs up the slab beside the chosen one and turns level as
        // the slab opens.
        if let Some(Item::Preset(i)) = item {
            let up = Upright {
                x,
                cy: 516.0,
                sizes: &[160.0, 140.0, 118.0, 96.0, 78.0],
                length: 460.0,
            };
            let t = turn::progress(d);
            let l = &self.presets[i];
            // What it plays on: over the name in icons and a word, and big
            // beside the speed once open. They fade over, clear of the name
            // as it turns.
            let on = look::plays_on(l);
            let (h0, w0) = look::stacked_fit(on, 132.0, 104.0);
            let (right, tall, cy1) = OPEN_ICONS;
            let speed = self.preset(ctx, i, 0).unwrap_or(l).speed_mod.to_string();
            let (_, sw) = open_speed(frame, f, &speed);
            // Clear of what Guest has instead of the bars.
            let right = if l.guest() { right - 70.0 } else { right };
            let left = 454.0 + sw + 34.0;
            let (h1, w1) = look::stacked_fit(on, right - left, tall);
            let fade = |a: f32| shade.ink.with_alpha(a.clamp(0.0, 1.0));
            let word = fade(1.0 - t * 2.5);
            let r0 = lean_x(x, 172.0) + w0 * 0.5;
            look::play_icons_stacked(frame, on, r0, 172.0, h0, word);
            let r1 = (left + right + w1) * 0.5 + dx;
            look::play_icons_stacked(frame, on, r1, cy1, h1, fade(t * 2.5 - 1.5));
            let what = look::plays_on_name(l);
            let (px, what) = look::fit(frame, f, what, &[36.0, 33.0, 30.0], 126.0);
            let wx = lean_x(x, 250.0);
            text(frame, f, &what, wx, 250.0, px, word, Align::Center);
            let name = &l.name;
            turn::name(frame, f, name, &up, &open_name(dx), t, shade.ink);
        }
    }

    /// The chosen profile, `dx` off its place while the row turns.
    fn draw_open(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, c: Shade, dx: f32, a: f32) {
        let f = &ctx.fonts;
        let l = self.preset(ctx, i, 0).unwrap_or(&self.presets[i]);
        let (skill, keyboard) = &self.skills[i];
        let ink = c.ink.with_alpha(a);
        look::big_arrow(frame, [750.0 + dx, 440.0], false, c.print().with_alpha(a));
        let levels = look::profile_tag(l, skill);
        let span = (536.0 + dx, 1116.0 + dx);
        seat_tags(frame, f, 1, l, &levels, span, c, a);
        text(frame, f, "Speed", 458.0 + dx, 581.0, 34.0, ink, Align::Left);
        let speed = l.speed_mod.to_string();
        let ((px, speed), _) = open_speed(frame, f, &speed);
        text(frame, f, &speed, 454.0 + dx, 677.0, px, ink, Align::Left);
        look::levels(
            frame,
            f,
            l,
            424.0 + dx,
            828.0,
            (66.0, 76.0, 50.0),
            590.0,
            c,
            Align::Left,
            a,
        );
        // Fitness and Technical as bars running up.
        let skills = look::shown_skill(l, skill, *keyboard);
        let bars = [
            (1130.0, "Fitness", skills[0], FITNESS),
            (1312.0, "Technical", skills[1], TECHNICAL),
        ];
        if l.guest() {
            // Lower right, clear of the big name.
            for (line, cy) in GUEST_LINES.iter().zip([606.0, 672.0]) {
                let cx = lean_x(1190.0, cy) + dx;
                text(frame, f, line, cx, cy, 52.0, ink, Align::Center);
            }
        }
        for (x, label, v, color) in bars.into_iter().filter(|_| !l.guest()) {
            text(
                frame,
                f,
                &look::skill_text(v),
                lean_x(x, 188.0) + dx,
                192.0,
                104.0,
                ink,
                Align::Center,
            );
            for k in 0..SEGMENTS {
                let y = 704.0 - k as f32 * 24.0;
                let seg = Slab::around(x + dx, 124.0, y, 19.0);
                seg.fill(frame, c.main.lerp(c.dark, 0.75).with_alpha(a));
                let part = (v.unwrap_or(0.0) as f32 - k as f32).clamp(0.0, 1.0);
                if part > 0.05 {
                    let h = 19.0 * part;
                    Slab {
                        y: seg.y + 19.0 - h,
                        h,
                        ..seg
                    }
                    .fill(frame, color.with_alpha(a));
                }
            }
            let white = Color::WHITE.with_alpha(a);
            let lx = lean_x(x, 815.0) + dx;
            text(frame, f, label, lx, 817.0, 50.0, white, Align::Center);
        }
        let b = solo_button();
        look::button(
            frame,
            f,
            b,
            "START to play",
            50.0,
            false,
            self.hot(ctx, b),
            a,
        );
        // How far the hold that edits has got.
        let hold = self.flow.menu_progress(self.now);
        if hold > 0.2 && !self.on_settings {
            let part = (hold - 0.2) / 0.8;
            Slab {
                right: b.left + (b.right - b.left) * part,
                y: b.y + BUTTON_H - 10.0,
                h: 10.0,
                ..b
            }
            .fill(frame, YELLOW);
        }
        if self.unlocked && ctx.pointer.pos.is_some() && !l.guest() {
            for (b, label) in edit_buttons().into_iter().zip(["Edit", "Delete"]) {
                look::button(frame, f, b, label, 44.0, false, self.hot(ctx, b), a);
            }
        }
    }

    fn draw_toast(&self, ctx: &Ctx, frame: &mut Frame<'_>, msg: &str) {
        let f = &ctx.fonts;
        let w = frame.measure_text(f.body, msg, 22.0)[0] + 56.0;
        let r = Rect::new((W - w) * 0.5, H - 60.0 - 60.0, w, 60.0);
        ui::card(frame, r, 16.0, pal().card, pal().accent, 2.0);
        ui::label(
            frame,
            f.body,
            msg,
            W * 0.5,
            r.y + 30.0,
            22.0,
            pal().text,
            Align::Center,
        );
    }

    fn draw_confirm(&self, ctx: &Ctx, frame: &mut Frame<'_>, c: &Confirm) {
        ctx.hints.clear();
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().background.with_alpha(0.85));
        let dw = 820.0;
        let top = H * 0.5 - 250.0;
        let d = Rect::new((W - dw) * 0.5, top - 40.0, dw, 560.0);
        ui::card(frame, d, 36.0, pal().card, pal().accent, 6.0);
        let l = self.presets.iter().find(|l| l.name == c.name);
        ui::label(
            frame,
            f.bold,
            &format!("Delete {}?", c.name),
            W * 0.5,
            top + 30.0,
            40.0,
            pal().text,
            Align::Center,
        );
        if let Some(l) = l {
            ui::label(
                frame,
                f.body,
                &if l.other_side.is_some() {
                    "This deletes both entries, dance pad and keyboard".to_string()
                } else {
                    format!(
                        "{} \u{b7} {}, nominal {}",
                        l.speed_mod,
                        l.range_label(),
                        l.nominal
                    )
                },
                W * 0.5,
                top + 90.0,
                24.0,
                pal().text,
                Align::Center,
            );
        }
        ui::label(
            frame,
            f.body,
            "Press these in order to confirm",
            W * 0.5,
            top + 150.0,
            22.0,
            pal().label,
            Align::Center,
        );
        let (keys, cancel) = Self::confirm_rects();
        for (k, r) in keys.iter().enumerate() {
            let done = k < c.step;
            let cur = k == c.step;
            let hot = hit(ctx.pointer.pos, *r);
            let bg = if done {
                pal().accent
            } else if hot {
                pal().card_selected
            } else {
                pal().menu_background
            };
            frame.round_rect(*r, 24.0, if cur { pal().text } else { pal().border_strong });
            frame.round_rect(ui::inset(*r, 4.0), 20.0, bg);
            let dir = match CONFIRM_KEYS[k] {
                Action::Left => Dir::Left,
                Action::Up => Dir::Up,
                _ => Dir::Down,
            };
            let col = if k <= c.step {
                pal().text
            } else {
                Color::hex(0x5A5A66)
            };
            ui::block_arrow(frame, [r.x + r.w * 0.5, r.y + r.h * 0.5], 64.0, dir, col);
        }
        let left = (CONFIRM_SECS - (self.now - c.since)).max(0.0);
        let bar = Rect::new(d.x + 56.0, top + 352.0, dw - 112.0, 10.0);
        frame.round_rect(bar, 5.0, Color::hex(0x2E2E36));
        frame.round_rect(
            Rect::new(bar.x, bar.y, bar.w * (left / CONFIRM_SECS) as f32, bar.h),
            5.0,
            pal().accent,
        );
        ui::label(
            frame,
            f.body,
            &format!(
                "{} s left \u{b7} any other button cancels",
                left.ceil() as u32
            ),
            W * 0.5,
            top + 392.0,
            20.0,
            pal().label,
            Align::Center,
        );
        let hot = hit(ctx.pointer.pos, cancel);
        ui::text_button(frame, f, cancel, "Cancel", 19.0, false, false, hot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_slabs_fill_the_screen_with_the_open_one_wide() {
        for n in 1..=4 {
            for on in 0..n {
                let mut open = vec![0.0; n];
                open[on] = 1.0;
                let s = mode_columns(&open);
                assert!(s[0].left < 0.0 && s[n - 1].right > W);
                for w in s.windows(2) {
                    assert!((w[1].left - w[0].right - GAP).abs() < 0.01);
                }
                // The open one's boxes and button stay on its slab.
                let x = mode_center(&open, on);
                for b in choice_boxes(x, 2) {
                    assert!(b.left > s[on].left && b.right <= s[on].right, "{n} {on}");
                }
                assert!(mode_button(x).left > s[on].left.max(0.0));
            }
        }
    }

    #[test]
    fn the_row_covers_the_screen_while_it_turns() {
        for step in 0..=10 {
            let off = step as f32 / 10.0 - 0.5;
            let s: Vec<Slab> = (-4..=4).map(|d| row_slab(d as f32 - off)).collect();
            assert!(s[0].left < -78.0);
            assert!(s[8].right > W + 78.0);
            for w in s.windows(2) {
                assert!((w[1].left - w[0].right - GAP).abs() < 0.01);
            }
        }
        assert_eq!(row_slab(0.0).left, 420.0);
    }
}
