//! Rating the song just played: the music and the steps, 1 to 10 each (Lee,
//! Jan 1 2027; docs/SPEC.md "Rate a song"). The card opens from the RATE tile,
//! or by itself after a song that asks for it (`#STEPSTREAMASKRATING`).
//!
//! Everyone rates at the same time, each in their own panel: Left / Right
//! choose, Start goes from the music to the steps and then saves, Back saves
//! nothing. It closes when everyone is done, or when player 1 presses Start or
//! Back once more.

use stepcraft_config::bindings::Action;
use stepcraft_gameplay::ChartStyle;
use stepcraft_render::{Align, Frame, Rect};

use super::{ResultsData, ResultsScreen, Tile};
use crate::app::{Ctx, Input};
use crate::ratings::{self, Rating};
use crate::screens::wheel::style_name;
use crate::theme::{self, pal, player_color, H, W};
use crate::ui::{self, Cap};

/// What is being rated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Music,
    Steps,
}

const PARTS: [Part; 2] = [Part::Music, Part::Steps];

impl Part {
    fn of(self, r: &mut Rating) -> &mut Option<u8> {
        match self {
            Part::Music => &mut r.music,
            Part::Steps => &mut r.steps,
        }
    }

    fn get(self, mut r: Rating) -> Option<u8> {
        *self.of(&mut r)
    }
}

/// One player's side of the card.
#[derive(Debug, Clone, PartialEq)]
struct Rater {
    /// As it was when the card opened.
    before: Rating,
    now: Rating,
    at: Part,
    done: bool,
}

impl Rater {
    fn new(before: Rating) -> Self {
        Rater {
            before,
            now: before,
            at: Part::Music,
            done: false,
        }
    }

    fn press(&mut self, action: Action) {
        if self.done {
            return;
        }
        match action {
            Action::Left => step(self.at.of(&mut self.now), false),
            Action::Right => step(self.at.of(&mut self.now), true),
            Action::Up => self.at = Part::Music,
            Action::Down => self.at = Part::Steps,
            Action::Start if self.at == Part::Music => self.at = Part::Steps,
            Action::Start => self.done = true,
            Action::Back => {
                self.now = self.before;
                self.done = true;
            }
            _ => {}
        }
    }
}

/// One up or down. The first press starts in the middle, so that every number
/// is at most five presses away.
fn step(n: &mut Option<u8>, up: bool) {
    *n = Some(match (*n, up) {
        (None, false) => ratings::MAX / 2,
        (None, true) => ratings::MAX / 2 + 1,
        (Some(k), false) => k.saturating_sub(1).max(1),
        (Some(k), true) => (k + 1).min(ratings::MAX),
    });
}

/// The open card.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct RateCard {
    players: Vec<Rater>,
}

impl RateCard {
    fn new(known: &[Rating]) -> Self {
        RateCard {
            players: known.iter().map(|r| Rater::new(*r)).collect(),
        }
    }

    /// Player `p` (0-based) pressed `action`. True: the card closes.
    fn press(&mut self, p: usize, action: Action) -> bool {
        let Some(r) = self.players.get_mut(p) else {
            return false;
        };
        // Player 1 doesn't have to wait for the others.
        if p == 0 && r.done && matches!(action, Action::Start | Action::Back) {
            return true;
        }
        r.press(action);
        self.players.iter().all(|r| r.done)
    }
}

/// What the players said about this song and their levels before. A Guest is
/// somebody else every time.
pub(super) fn known(ctx: &Ctx, d: &ResultsData) -> Vec<Rating> {
    let song = &d.meta.summary.id;
    d.players
        .iter()
        .map(|p| {
            if p.guest.is_some() {
                Rating::default()
            } else {
                ctx.ratings.of(&p.preset, song, &p.steps_hash)
            }
        })
        .collect()
}

const PANEL_H: f32 = 470.0;
const PANEL_GAP: f32 = 24.0;
const PANEL_Y: f32 = 360.0;
/// Inside a panel, left and right.
const PAD: f32 = 26.0;

/// Player `p`'s panel of `n`.
fn panel(p: usize, n: usize) -> Rect {
    let k = n.max(1) as f32;
    let w = ((W - 64.0 - PANEL_GAP * (k - 1.0)) / k).min(960.0);
    let x0 = (W - w * k - PANEL_GAP * (k - 1.0)) * 0.5;
    Rect::new(x0 + p as f32 * (w + PANEL_GAP), PANEL_Y, w, PANEL_H)
}

/// The box around a panel's music or steps.
fn part_rect(panel: Rect, part: Part) -> Rect {
    let h = 180.0;
    let y = panel.y + 76.0 + if part == Part::Steps { h + 16.0 } else { 0.0 };
    Rect::new(panel.x + 12.0, y, panel.w - 24.0, h)
}

/// The box of number `n` (1 to 10).
fn cell(part: Rect, n: u8) -> Rect {
    let gap = 6.0;
    let w = (part.w - 2.0 * (PAD - 12.0) + gap) / f32::from(ratings::MAX) - gap;
    let x = part.x + PAD - 12.0 + f32::from(n - 1) * (w + gap);
    Rect::new(x, part.y + 100.0, w, 62.0)
}

impl ResultsScreen {
    /// A question or the rating card is over the screen.
    pub(crate) fn card_open(&self) -> bool {
        self.asking().is_some() || self.rate.is_some()
    }

    /// The song wants to be rated, and somebody hasn't rated their level yet.
    /// Never in a Nonstop run, where the next song is on its way.
    pub(super) fn asks_to_rate(&self, ctx: &Ctx) -> bool {
        self.data.meta.ask_rating
            && !(self.nonstop || self.data.autoplay || ctx.kiosk)
            && self.rated.iter().any(|r| r.steps.is_none())
    }

    pub(super) fn open_rating(&mut self) {
        self.rate = Some(RateCard::new(&self.rated));
    }

    pub(super) fn rate_input(&mut self, ctx: &mut Ctx, i: &Input) {
        let p = if self.multi() {
            usize::from(i.player.max(1)) - 1
        } else {
            0
        };
        if self.rate.as_mut().is_some_and(|c| c.press(p, i.action)) {
            self.close_rating(ctx);
        }
    }

    /// A click on a number chooses it, for whoever's panel it is in.
    pub(super) fn rate_mouse(&mut self, ctx: &mut Ctx) -> super::Next {
        if ctx.pointer.take_right_click() {
            if self.rate.as_mut().is_some_and(|c| c.press(0, Action::Back)) {
                self.close_rating(ctx);
            }
            return super::Next::Stay;
        }
        let (Some(c), Some(card)) = (ctx.pointer.take_click(), self.rate.as_mut()) else {
            return super::Next::Stay;
        };
        let n = card.players.len();
        for (p, r) in card.players.iter_mut().enumerate() {
            for part in PARTS {
                let around = part_rect(panel(p, n), part);
                if !around.contains(c) {
                    continue;
                }
                r.at = part;
                r.done = false;
                if let Some(k) = (1..=ratings::MAX).find(|k| cell(around, *k).contains(c)) {
                    *part.of(&mut r.now) = Some(k);
                }
            }
        }
        super::Next::Stay
    }

    /// Saves what changed, and the highlight goes on to the next song.
    fn close_rating(&mut self, ctx: &mut Ctx) {
        let Some(card) = self.rate.take() else { return };
        for (p, r) in card.players.iter().enumerate() {
            if r.now == r.before {
                continue;
            }
            let record = self.rating_record(p, r.now);
            match ctx.ratings.save(&record) {
                Ok(()) => {
                    log::info!("{}: rated {}: {:?}", record.profile, record.song, r.now);
                    self.rated[p] = r.now;
                }
                Err(e) => log::warn!("rating not saved: {e}"),
            }
        }
        if self.tiles.get(self.sel) == Some(&Tile::Rate) {
            self.sel = self.home;
        }
    }

    fn rating_record(&self, p: usize, rating: Rating) -> ratings::Record {
        let (d, r) = (&self.data, &self.data.players[p]);
        let s = &d.meta.summary;
        ratings::Record {
            v: ratings::VERSION,
            time: stepcraft_config::now_unix() as u64,
            profile: r.preset.clone(),
            song: s.id.clone(),
            title: s.title.clone(),
            artist: s.artist.clone(),
            pack: s.pack.clone(),
            style: style_name(ChartStyle::for_mode(d.mode)).into(),
            difficulty: r.difficulty.as_str().into(),
            level: r.level_name.clone(),
            meter: r.meter,
            finished_on: r.dropped_to.or(r.changed_to),
            steps_hash: r.steps_hash.clone(),
            rating,
            percent: (r.percent * 10_000.0).round() / 100.0,
            failed: r.failed,
            song_speed: r.song_speed,
            autoplay: d.autoplay,
        }
    }

    // ---- drawing --------------------------------------------------------------

    /// The RATE tile's middle: what everyone said, in their colours.
    pub(super) fn draw_rate_tile(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let f = &ctx.fonts;
        let cx = r.x + r.w * 0.5;
        let half = (r.h - 40.0) * 0.5;
        for (k, (part, word)) in PARTS.into_iter().zip(["MUSIC", "STEPS"]).enumerate() {
            let y = r.y + 40.0 + k as f32 * half;
            let (font, white) = (f.xbold, pal().text);
            ui::spaced(
                frame,
                font,
                word,
                cx,
                y + half * 0.24,
                15.0,
                2.0,
                white,
                Align::Center,
            );
            let n = self.rated.len().max(1) as f32;
            let px = if n > 2.0 { 24.0 } else { 40.0 };
            let w = (r.w - 16.0) / n;
            for (p, rated) in self.rated.iter().enumerate() {
                let x = cx + (p as f32 - (n - 1.0) * 0.5) * w.min(px * 1.5);
                let (text, color) = match part.get(*rated) {
                    Some(v) if n > 1.0 => (v.to_string(), player_color(p + 1)),
                    Some(v) => (v.to_string(), white),
                    None => ("\u{2013}".into(), white.with_alpha(0.45)),
                };
                ui::label(
                    frame,
                    f.heavy,
                    &text,
                    x,
                    y + half * 0.64,
                    px,
                    color,
                    Align::Center,
                );
            }
        }
    }

    pub(super) fn draw_rating(&self, ctx: &Ctx, frame: &mut Frame<'_>, card: &RateCard) {
        let f = &ctx.fonts;
        ctx.hints.clear();
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().background.with_alpha(0.94));
        let white = pal().text;
        ui::label(
            frame,
            f.xbold,
            "Rate this song",
            W * 0.5,
            190.0,
            64.0,
            white,
            Align::Center,
        );
        let s = &self.data.meta.summary;
        let name = if s.artist.is_empty() {
            s.title.clone()
        } else {
            format!("{}  \u{2013}  {}", s.artist, s.title)
        };
        let name = theme::fit_text(frame, f.medium, &name, 34.0, W - 240.0);
        ui::label(
            frame,
            f.medium,
            &name,
            W * 0.5,
            268.0,
            34.0,
            white,
            Align::Center,
        );
        let n = card.players.len();
        for (p, r) in card.players.iter().enumerate() {
            self.draw_rater(ctx, frame, p, panel(p, n), r);
        }
        // What player 1's buttons do now.
        let Some(first) = card.players.first() else {
            return;
        };
        let mut hints = vec![
            (Cap::LeftRight, false, "Rating"),
            (Cap::UpDown, false, "Music or steps"),
        ];
        if first.done {
            hints = vec![(Cap::Text("START"), true, "Save, without waiting")];
        } else {
            let next = match first.at {
                Part::Music => "Next: the steps",
                Part::Steps => "Save",
            };
            hints.push((Cap::Text("START"), true, next));
            hints.push((Cap::Text("BACK"), false, "Skip"));
        }
        let st = ui::HintStyle::small(white);
        let mut x = W * 0.5 - if first.done { 150.0 } else { 385.0 };
        for hint in hints {
            x = ui::key_hint(ctx, frame, &st, x, H - 120.0, hint) + 36.0;
        }
    }

    fn draw_rater(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: usize, at: Rect, r: &Rater) {
        let f = &ctx.fonts;
        let d = &self.data.players[p];
        let color = player_color(p + 1);
        let white = pal().text;
        let border = if r.done { pal().border } else { color };
        ui::card(frame, at, 26.0, pal().card, border, 3.0);
        let left = at.x + PAD;
        let right = at.x + at.w - PAD;
        let mut room = right - left;
        if r.done {
            let w = ui::spaced_width(frame, f.xbold, "DONE", 20.0, 2.0);
            ui::spaced(
                frame,
                f.xbold,
                "DONE",
                right,
                at.y + 40.0,
                20.0,
                2.0,
                color,
                Align::Right,
            );
            room -= w + 16.0;
        }
        let name = theme::fit_text(frame, f.bold, &d.preset, 30.0, room);
        ui::label(
            frame,
            f.bold,
            &name,
            left,
            at.y + 40.0,
            30.0,
            color,
            Align::Left,
        );
        for part in PARTS {
            let b = part_rect(at, part);
            let on = r.at == part && !r.done;
            if on {
                frame.round_rect(b, 18.0, pal().card_selected);
                frame.round_border(b, 18.0, 3.0, color);
            }
            let value = part.get(r.now);
            let (word, level) = match part {
                Part::Music => ("MUSIC", String::new()),
                Part::Steps => ("STEPS", format!("{} {}", d.level_name, d.meter)),
            };
            let y = b.y + 50.0;
            ui::spaced(frame, f.xbold, word, left, y, 28.0, 3.0, white, Align::Left);
            let after = left + ui::spaced_width(frame, f.xbold, word, 28.0, 3.0) + 20.0;
            let big = value.map_or("\u{2013}".to_string(), |v| v.to_string());
            let of = " / 10";
            let of_w = frame.measure_text(f.medium, of, 26.0)[0];
            let big_w = frame.measure_text(f.heavy, &big, 56.0)[0];
            ui::label(
                frame,
                f.medium,
                of,
                right,
                y + 6.0,
                26.0,
                white,
                Align::Right,
            );
            ui::label(
                frame,
                f.heavy,
                &big,
                right - of_w,
                y,
                56.0,
                white,
                Align::Right,
            );
            let level_w = right - of_w - big_w - 16.0 - after;
            let level = theme::fit_text(frame, f.medium, &level, 24.0, level_w);
            ui::label(
                frame,
                f.medium,
                &level,
                after,
                y + 2.0,
                24.0,
                white,
                Align::Left,
            );
            for k in 1..=ratings::MAX {
                let c = cell(b, k);
                let filled = value.is_some_and(|v| k <= v);
                let hot = ui::hit(ctx.pointer.pos, c);
                let fill = match (filled, hot) {
                    (true, _) => color,
                    (false, true) => pal().keycap,
                    (false, false) => pal().field,
                };
                frame.round_rect(c, 10.0, fill);
                if value == Some(k) {
                    frame.round_border(c, 10.0, 4.0, white);
                }
                let fg = if filled {
                    ui::text_on(color, 0.45)
                } else {
                    white
                };
                let mid = [c.x + c.w * 0.5, c.y + c.h * 0.5];
                let text = k.to_string();
                ui::label(
                    frame,
                    f.bold,
                    &text,
                    mid[0],
                    mid[1],
                    24.0,
                    fg,
                    Align::Center,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::{Back, Down, Left, Right, Start};

    fn card(n: usize) -> RateCard {
        RateCard::new(&vec![Rating::default(); n])
    }

    #[test]
    fn a_few_presses_rate_both() {
        let mut c = card(1);
        // 8 for the music, 4 for the steps.
        for a in [Right, Right, Right, Start, Left, Left] {
            assert!(!c.press(0, a));
        }
        assert!(c.press(0, Start));
        let r = c.players[0].now;
        assert_eq!((r.music, r.steps), (Some(8), Some(4)));
        // Nothing beyond 1 and 10.
        let mut n = Some(9);
        for _ in 0..3 {
            step(&mut n, true);
        }
        assert_eq!(n, Some(10));
        for _ in 0..12 {
            step(&mut n, false);
        }
        assert_eq!(n, Some(1));
    }

    #[test]
    fn one_part_alone_is_fine_and_back_saves_nothing() {
        let mut c = card(1);
        for a in [Down, Right] {
            c.press(0, a);
        }
        assert!(c.press(0, Start));
        let r = c.players[0].now;
        assert_eq!((r.music, r.steps), (None, Some(6)));
        let mut c = card(1);
        c.press(0, Right);
        assert!(c.press(0, Back));
        assert_eq!(c.players[0].now, c.players[0].before);
    }

    #[test]
    fn player_1_can_go_on_without_the_others() {
        let mut c = card(2);
        c.press(1, Right);
        for a in [Right, Start, Right, Start] {
            assert!(!c.press(0, a), "P2 is still at it");
        }
        // P2's choice so far counts.
        assert!(c.press(0, Start));
        assert_eq!(c.players[1].now.music, Some(6));
        let mut c = card(2);
        assert!(!c.press(0, Back));
        assert!(!c.press(1, Start));
        assert!(c.press(1, Start), "everyone is done");
        // Nobody else can close it, and there is no player 3.
        let mut c = card(2);
        assert!(!c.press(1, Back) && !c.press(1, Back) && !c.press(2, Start));
    }

    #[test]
    fn panels_and_numbers_fit() {
        for n in 1..=4 {
            let last = panel(n - 1, n);
            assert!(panel(0, n).x >= 31.0 && last.x + last.w <= W - 31.0);
            let b = part_rect(last, Part::Steps);
            assert!(b.y + b.h <= last.y + last.h);
            let c = cell(b, ratings::MAX);
            assert!(c.w >= 30.0 && c.x + c.w <= b.x + b.w);
            assert!(c.y + c.h <= b.y + b.h);
        }
    }
}
