//! Attract mode (docs/SPEC.md "Attract mode"): with nobody at the game for a
//! while, it plays itself, one popular song after another, until somebody
//! touches anything. Nothing it plays is saved.

use std::collections::VecDeque;

use stepcraft_config::bindings::PlayMode;
use stepcraft_config::{FailSetting, Launcher, Quality, SpeedMod};
use stepcraft_gameplay::{ChartStyle, SongSummary};
use stepcraft_render::{Align, Color, Frame, Rect, Renderer};

use super::{GameplayScreen, Next, PlayRequest, Screen};
use crate::app::{Ctx, Input, Notice, Session};
use crate::library::{MenuPick, SongLibrary};
use crate::theme::{pal, H, W};
use crate::ui;

/// The most played songs it picks from.
const TOP: usize = 40;
/// With fewer songs than this that anybody has played, the game's own songs
/// join in.
const ENOUGH: usize = 10;
/// With fewer than this even so, every song does.
const FEW: usize = 3;
/// A favorite counts as this many more plays.
const FAVORITE: u32 = 5;
/// The longest a song plays, seconds of song time.
const LONGEST: f64 = 300.0;
/// Songs that fail to start before it gives up for now.
const TRIES: usize = 8;
/// The title card fades out this long before the song's first second to
/// this long after it.
const CARD_FADE: (f64, f64) = (-1.0, 0.0);
/// The last seconds of a song that is cut fade to black.
const CUT_FADE: f64 = 1.5;

/// What plays, in turn, as far as the machine offers it. When no song has
/// charts for it, one player plays instead.
const TURNS: [PlayMode; 6] = [
    PlayMode::Solo,
    PlayMode::TwoPlayer,
    PlayMode::Solo,
    PlayMode::Doubles,
    PlayMode::Solo,
    PlayMode::FourPlayer,
];

/// The mode of turn `n` out of the `offered` ones.
fn turn(offered: &[PlayMode], n: usize) -> PlayMode {
    let turns: Vec<PlayMode> = TURNS.into_iter().filter(|m| offered.contains(m)).collect();
    match turns.len() {
        0 => offered.first().copied().unwrap_or(PlayMode::Solo),
        len => turns[n % len],
    }
}

/// How long nobody has been there.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    since: f64,
}

impl Clock {
    pub fn new(now: f64) -> Self {
        Clock { since: now }
    }

    /// `here`: somebody is, or the game is busy with something of theirs.
    /// `after`: seconds until it plays itself (0: never). True once when it
    /// is time; it counts from there again.
    pub fn due(&mut self, now: f64, here: bool, after: f64) -> bool {
        if here {
            self.since = now;
        }
        let due = after > 0.0 && now - self.since >= after;
        if due {
            self.since = now;
        }
        due
    }
}

/// Somebody touched something this frame: any button, mapped or not, a key,
/// or the mouse.
pub fn touched(ctx: &Ctx, inputs: &[Input]) -> bool {
    let p = &ctx.pointer;
    inputs.iter().any(|i| i.pressed)
        || !ctx.raw.is_empty()
        || !ctx.text.is_empty()
        || p.moved
        || p.down
        || p.click.is_some()
        || p.right_click
        || p.wheel_rows != 0
        || p.wheel_x != 0
        || p.spin_rows != 0
}

/// A song it could play.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    song: usize,
    plays: u32,
    favorite: bool,
    /// It came with the game.
    included: bool,
}

/// The songs to pick from and how likely each is: the most played ones, so
/// nothing nobody here likes comes up. Until enough have been played the
/// game's own songs fill in.
fn pool(songs: &[Candidate]) -> Vec<(usize, f64)> {
    let worth = |c: &Candidate| c.plays + if c.favorite { FAVORITE } else { 0 };
    let mut liked: Vec<&Candidate> = songs.iter().filter(|c| worth(c) > 0).collect();
    liked.sort_by_key(|c| (std::cmp::Reverse(worth(c)), c.song));
    liked.truncate(TOP);
    // The square root: a song played 100 times comes up 5 times as often as
    // one played 4 times, not 25 times.
    let mut out: Vec<(usize, f64)> = liked
        .iter()
        .map(|c| (c.song, f64::from(worth(c)).sqrt()))
        .collect();
    let fill = |out: &mut Vec<(usize, f64)>, any: bool| {
        for c in songs
            .iter()
            .filter(|c| worth(c) == 0 && (any || c.included))
        {
            if !out.iter().any(|o| o.0 == c.song) {
                out.push((c.song, 1.0));
            }
        }
    };
    if out.len() < ENOUGH {
        fill(&mut out, false);
    }
    if out.len() < FEW {
        fill(&mut out, true);
    }
    out
}

/// One of `pool` by weight. `roll` is any random number.
fn draw_one(pool: &[(usize, f64)], roll: u64) -> Option<usize> {
    let total: f64 = pool.iter().map(|p| p.1).sum();
    let mut at = (roll >> 11) as f64 / (1u64 << 53) as f64 * total;
    for (song, weight) in pool {
        at -= weight;
        if at < 0.0 {
            return Some(*song);
        }
    }
    pool.last().map(|p| p.0)
}

/// The songs of `library` that may play: with music that works, and none
/// marked as having lyrics (docs/SPEC.md "Lyrics and menu music").
fn candidates(ctx: &Ctx, library: &SongLibrary) -> Vec<Candidate> {
    let profile = ctx.store.profile();
    let included = crate::assets::included_songs();
    library
        .songs
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m.music.is_some()
                && MenuPick::Unmarked.allows(m.lyrics)
                && !ctx.broken_audio.contains(&m.summary.id)
        })
        .map(|(song, m)| Candidate {
            song,
            plays: profile.songs.get(&m.summary.id).map_or(0, |s| s.play_count),
            favorite: profile.favorites.contains(&m.summary.id),
            included: included.as_ref().is_some_and(|d| m.dir.starts_with(d)),
        })
        .collect()
}

fn has_charts(song: &SongSummary, style: ChartStyle) -> bool {
    song.charts.iter().any(|c| c.style == style)
}

/// The levels to show for so many players: different ones side by side, as
/// everybody plays their own.
fn levels(players: usize, roll: u64) -> Vec<i32> {
    match players {
        1 => vec![6 + (roll % 5) as i32],
        2 => vec![5, 9],
        _ => vec![3, 6, 9, 12][..players.min(4)].to_vec(),
    }
}

/// The chart of `style` closest to `level`, its number in the simfile and
/// its own level.
fn chart_near(song: &SongSummary, style: ChartStyle, level: i32) -> Option<(usize, i32)> {
    song.charts
        .iter()
        .filter(|c| c.style == style)
        .min_by_key(|c| ((c.pick_x10() - level * 10).abs(), c.pick_x10()))
        .map(|c| (c.index, c.pick_level()))
}

/// How fast the arrows of a chart of this level come.
fn speed(level: i32) -> SpeedMod {
    SpeedMod::C((250 + 25 * level.clamp(1, 14)) as u32)
}

/// What the game had going on, put back when it is over.
struct Kept {
    session: Option<Session>,
    song_speed: f64,
    nonstop: Option<crate::nonstop::Run>,
    notice: Option<Notice>,
}

pub struct AttractScreen {
    /// The screen it came from.
    from: Box<Screen>,
    kept: Option<Kept>,
    /// The song playing.
    game: Option<Box<GameplayScreen>>,
    turn: usize,
    /// Song ids it played lately, the last one at the end.
    lately: VecDeque<String>,
    /// Profiles or scores changed meanwhile (the player's other PC).
    changed: bool,
    since: f64,
}

impl AttractScreen {
    /// Starts it over `from`; gives that back if there is nothing to play.
    pub fn over(mut from: Screen, ctx: &mut Ctx, renderer: &mut Renderer) -> Screen {
        from.leave(ctx, renderer);
        let mut s = AttractScreen {
            from: Box::new(from),
            kept: Some(Kept {
                session: ctx.session.take(),
                song_speed: std::mem::replace(&mut ctx.song_speed, crate::speed::NORMAL),
                nonstop: ctx.nonstop.take(),
                notice: ctx.notice.take(),
            }),
            game: None,
            // Not the same every time somebody comes by.
            turn: (ctx.random() % TURNS.len() as u64) as usize,
            lately: VecDeque::new(),
            changed: false,
            since: ctx.now,
        };
        if s.next_song(ctx, renderer) {
            log::info!("attract mode: on");
            ctx.set_attract(true);
            Screen::Attract(Box::new(s))
        } else {
            log::info!("attract mode: no song to play");
            s.wake(ctx, renderer)
        }
    }

    /// Somebody is there: back to the screen it came from. In a kiosk that is
    /// always the start, for a new player.
    pub fn wake(mut self, ctx: &mut Ctx, renderer: &mut Renderer) -> Screen {
        self.leave(ctx, renderer);
        log::info!("attract mode: off");
        if ctx.kiosk {
            return Screen::menu(ctx);
        }
        if self.changed {
            return match *self.from {
                Screen::Menu(_) | Screen::Style(_) => Screen::menu(ctx),
                _ => Screen::wheel(ctx),
            };
        }
        match *self.from {
            Screen::Wheel(mut w) => {
                w.resume(ctx);
                Screen::Wheel(w)
            }
            s @ (Screen::Menu(_) | Screen::Style(_)) => s,
            _ => Screen::wheel(ctx),
        }
    }

    /// Stops the song and puts everything back.
    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        self.stop_song(ctx, renderer);
        ctx.set_attract(false);
        if let Some(k) = self.kept.take() {
            ctx.session = k.session;
            ctx.song_speed = k.song_speed;
            ctx.nonstop = k.nonstop;
            ctx.notice = k.notice;
            ctx.refresh_preset();
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], renderer: &mut Renderer) -> Next {
        self.changed |= ctx.launchers_changed;
        // Whatever was pressed does nothing else.
        if touched(ctx, inputs) || ctx.unfocused {
            return Next::Wake;
        }
        let over = match self.game.as_mut() {
            Some(g) => {
                !matches!(g.update(ctx, &[], renderer), Next::Stay) || g.song_time() >= LONGEST
            }
            None => true,
        };
        if over && !self.next_song(ctx, renderer) {
            return Next::Wake;
        }
        Next::Stay
    }

    fn stop_song(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        if let Some(mut g) = self.game.take() {
            g.leave(ctx, renderer);
        }
    }

    /// The next song starts. False: there is none.
    fn next_song(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) -> bool {
        self.stop_song(ctx, renderer);
        for _ in 0..TRIES {
            let Some((song, mode)) = self.pick(ctx) else {
                return false;
            };
            self.turn += 1;
            let meta = &ctx.library.songs[song].summary;
            self.lately.push_back(meta.id.clone());
            let style = ChartStyle::for_mode(mode);
            let roll = ctx.random();
            let meta = &ctx.library.songs[song].summary;
            let picks: Vec<(usize, i32)> = levels(usize::from(mode.players()), roll)
                .into_iter()
                .filter_map(|l| chart_near(meta, style, l))
                .collect();
            let presets = picks.iter().map(|&(_, level)| demo_player(level)).collect();
            ctx.session = Some(Session::new(mode, presets));
            let charts = picks.iter().map(|p| p.0).collect();
            match GameplayScreen::demo(ctx, renderer, PlayRequest { song, charts }) {
                Ok(g) => {
                    self.game = Some(Box::new(g));
                    self.since = ctx.now;
                    return true;
                }
                Err(e) => log::warn!("attract mode: {e:#}"),
            }
            // That was for a player who picked the song.
            ctx.notice = None;
        }
        false
    }

    /// The next song and who plays it.
    fn pick(&mut self, ctx: &mut Ctx) -> Option<(usize, PlayMode)> {
        // Four players are a lot to draw.
        let slow = ctx.quality() == Quality::Low;
        let mut modes = ctx.play_modes();
        modes.retain(|m| !(slow && *m == PlayMode::FourPlayer));
        let mut mode = turn(&modes, self.turn);
        let mut songs = pool(&candidates(ctx, &ctx.library));
        // Never one of the last songs, as long as half of them are left.
        while self.lately.len() > songs.len() / 2 {
            self.lately.pop_front();
        }
        songs.retain(|(s, _)| !self.lately.contains(&ctx.library.songs[*s].summary.id));
        let fits = |s: usize, mode: PlayMode| {
            has_charts(&ctx.library.songs[s].summary, ChartStyle::for_mode(mode))
        };
        if !songs.iter().any(|(s, _)| fits(*s, mode)) {
            mode = PlayMode::Solo;
        }
        songs.retain(|(s, _)| fits(*s, mode));
        let roll = ctx.random();
        Some((draw_one(&songs, roll)?, mode))
    }

    // ---- what the app loop asks ------------------------------------------------------

    pub fn game(&self) -> Option<&GameplayScreen> {
        self.game.as_deref()
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let Some(g) = self.game.as_ref() else {
            return;
        };
        g.draw(ctx, frame);
        // The title card, while the song loads and until it begins.
        let t = if g.started() {
            g.song_time()
        } else {
            f64::NEG_INFINITY
        };
        let (from, to) = CARD_FADE;
        let card = (1.0 - (t - from) / (to - from)).clamp(0.0, 1.0) as f32;
        let cut = ((t - (LONGEST - CUT_FADE)) / CUT_FADE).clamp(0.0, 1.0) as f32;
        if cut > 0.0 {
            frame.rect(Rect::new(0.0, 0.0, W, H), Color::BLACK.with_alpha(cut));
        }
        if card > 0.0 {
            self.draw_card(ctx, frame, g, card);
        } else {
            self.draw_strip(ctx, frame);
        }
    }

    /// 0 to 1 and back, about once a second.
    fn pulse(&self, now: f64) -> f32 {
        let t = (now - self.since) * std::f64::consts::TAU / 1.4;
        (0.5 + 0.5 * t.cos()) as f32
    }

    fn press_start(&self, ctx: &Ctx, frame: &mut Frame<'_>, px: f32, at: [f32; 2], alpha: f32) {
        let k = self.pulse(ctx.now);
        let color = pal().text.with_alpha(alpha * (0.45 + 0.55 * k));
        let glow = pal().accent.with_alpha(0.4 + 0.6 * k);
        let mut n = ui::Neon::new(px, color, glow);
        n.spacing = px * 0.06;
        n.draw(frame, ctx.fonts.heavy, "PRESS START", at);
    }

    fn draw_card(&self, ctx: &Ctx, frame: &mut Frame<'_>, g: &GameplayScreen, alpha: f32) {
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, H), Color::BLACK.with_alpha(alpha));
        ui::brand_logo(
            frame,
            ctx.logo,
            W * 0.5,
            H * 0.36,
            330.0,
            Align::Center,
            alpha,
        );
        self.press_start(ctx, frame, 72.0, [W * 0.5, H * 0.64], alpha);
        let s = g.summary();
        let mut line = |font, text: &str, y: f32, px: f32, color: Color| {
            let text = crate::theme::fit_text(frame, font, text, px, W * 0.8);
            ui::label(
                frame,
                font,
                &text,
                W * 0.5,
                y,
                px,
                color.with_alpha(alpha),
                Align::Center,
            );
        };
        line(f.bold, &s.title, H * 0.81, 40.0, pal().text);
        line(f.semi, &s.artist, H * 0.855, 26.0, pal().text_dim);
    }

    /// Over the game, along the bottom.
    fn draw_strip(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        // From the last row of numbers down, so none is cut in half.
        const STRIP: f32 = 156.0;
        let y = H - STRIP;
        frame.rect(Rect::new(0.0, y, W, STRIP), Color::BLACK);
        frame.rect(Rect::new(0.0, y, W, 3.0), pal().accent);
        let cy = y + STRIP * 0.5 + 1.0;
        ui::brand_logo(frame, ctx.logo, 40.0, cy, 112.0, Align::Left, 1.0);
        self.press_start(ctx, frame, 60.0, [W * 0.5, cy], 1.0);
    }
}

/// A made-up player: a Guest, so nothing is known or shown of anybody.
fn demo_player(level: i32) -> Launcher {
    Launcher {
        speed_mod: speed(level),
        fail: FailSetting::Off,
        ..Launcher::guest_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(song: usize, plays: u32) -> Candidate {
        Candidate {
            song,
            plays,
            favorite: false,
            included: false,
        }
    }

    #[test]
    fn it_starts_once_nobody_has_been_there_long_enough() {
        let mut c = Clock::new(0.0);
        assert!(!c.due(299.0, false, 300.0));
        // Somebody pressed something: from the top.
        assert!(!c.due(299.5, true, 300.0));
        assert!(!c.due(599.0, false, 300.0));
        assert!(c.due(599.5, false, 300.0));
        // Nothing to play: not again on the next frame.
        assert!(!c.due(599.6, false, 300.0));
        assert!(!Clock::new(0.0).due(1e6, false, 0.0));
    }

    #[test]
    fn only_songs_people_play_once_there_are_enough() {
        let mut songs: Vec<Candidate> = (0..100).map(|i| song(i, 0)).collect();
        for (i, s) in songs.iter_mut().enumerate().take(60) {
            s.plays = 60 - i as u32;
        }
        let p = pool(&songs);
        assert_eq!(p.len(), TOP);
        assert!(p.iter().all(|(s, _)| *s < TOP));
        assert!(p.windows(2).all(|w| w[0].1 >= w[1].1));
    }

    #[test]
    fn a_new_library_starts_with_the_games_own_songs() {
        let mut songs: Vec<Candidate> = (0..50).map(|i| song(i, 0)).collect();
        for s in &mut songs[40..] {
            s.included = true;
        }
        songs[7].plays = 4;
        songs[9].favorite = true;
        let of = |p: &[(usize, f64)]| {
            let mut v: Vec<usize> = p.iter().map(|x| x.0).collect();
            v.sort_unstable();
            v
        };
        let mut want = vec![7, 9];
        want.extend(40..50);
        assert_eq!(of(&pool(&songs)), want);
        // Nothing played and none of our own: whatever there is.
        let other: Vec<Candidate> = (0..5).map(|i| song(i, 0)).collect();
        assert_eq!(of(&pool(&other)), [0, 1, 2, 3, 4]);
        assert!(pool(&[]).is_empty());
    }

    #[test]
    fn songs_played_more_come_up_more() {
        let p = pool(&[song(0, 100), song(1, 4), song(2, 4)]);
        let mut n = [0u32; 3];
        for k in 0..14_000u64 {
            let roll = (k * (u64::MAX / 14_000)).wrapping_add(k);
            n[draw_one(&p, roll).unwrap()] += 1;
        }
        // 10 : 2 : 2.
        assert!((9_900..=10_100).contains(&n[0]), "{n:?}");
        assert!((1_900..=2_100).contains(&n[1]), "{n:?}");
        assert_eq!(draw_one(&[], 5), None);
    }

    #[test]
    fn only_modes_the_machine_offers() {
        let of = |offered: &[PlayMode]| (0..6).map(|n| turn(offered, n)).collect::<Vec<_>>();
        assert_eq!(of(&PlayMode::ALL), TURNS);
        assert_eq!(of(&[PlayMode::Solo]), [PlayMode::Solo; 6]);
        assert_eq!(of(&[PlayMode::ThreePlayer]), [PlayMode::ThreePlayer; 6]);
        assert!(!of(&[PlayMode::Solo, PlayMode::TwoPlayer]).contains(&PlayMode::Doubles));
    }

    #[test]
    fn side_by_side_players_show_different_levels() {
        for n in 1..=4 {
            for roll in 0..20 {
                let l = levels(n, roll);
                assert_eq!(l.len(), n);
                assert!(l.windows(2).all(|w| w[0] < w[1]));
                assert!(l.iter().all(|l| (3..=12).contains(l)));
            }
        }
    }
}
