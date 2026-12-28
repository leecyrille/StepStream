//! What the game does with a link: the wheel opens on the song and level, with
//! the player's profile. Never in the middle of something: a link that comes
//! during a song waits until the player leaves its results.

use std::path::Path;

use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::{ConfigStore, Launcher};
use stepcraft_gameplay::wheel::fold;
use stepcraft_gameplay::ChartStyle;
use stepcraft_render::{Align, Frame, Rect};

use super::handover::Inbox;
use super::{register, Link};
use crate::app::{Ctx, Input, Jump, Notice, Request, Session};
use crate::cli::PlayArgs;
use crate::library::SongLibrary;
use crate::screens::{question, Next, Screen};
use crate::theme::{self, pal, H, W};
use crate::ui;

/// Where the website is when this build has no server of its own.
const SITE: &str = "stepstreamgame.com";

/// A link on its way to the wheel.
struct Pending {
    link: Link,
    /// It came during a song: it waits for the wheel or a menu.
    held: bool,
    /// The song folders were read since it came, so a song that isn't in the
    /// library isn't there.
    scanned: bool,
    /// Said on screen while it waits.
    tag: Option<String>,
}

impl Pending {
    fn new(link: Link, scanned: bool) -> Self {
        Pending {
            link,
            held: false,
            scanned,
            tag: None,
        }
    }
}

/// "You don't have this song yet."
struct Missing {
    link: Link,
    focus: usize,
}

const MISSING_BUTTONS: [&str; 2] = ["Open its page", "Close"];

pub struct Links {
    inbox: Inbox,
    pending: Option<Pending>,
    missing: Option<Missing>,
}

/// Whether the screen can be left for a song from a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busy {
    No,
    /// Something is open that would be lost: a moment later is fine.
    Moment,
    /// A song: also wait until its results are left.
    Song,
}

impl Links {
    /// `args.open` is the link the game was started with.
    pub fn start(args: &PlayArgs, config: &Path) -> Links {
        if !args.unattended() {
            register::started(args, config);
        }
        let link = args.open.as_deref().and_then(Link::parse);
        Links {
            inbox: Inbox::open(config),
            // The scan at the start is still to come.
            pending: link.map(|l| Pending::new(l, true)),
            missing: None,
        }
    }

    /// Looks for a clicked link. True when one came: the window should come to
    /// the front.
    pub fn look(&mut self, now: f64, kiosk: bool) -> bool {
        let Some(link) = self.inbox.take(now) else {
            return false;
        };
        if kiosk {
            log::info!("a kiosk opens no links");
            return false;
        }
        log::info!("link to {}", link.steps);
        // The last click counts.
        self.missing = None;
        self.pending = Some(Pending::new(link, false));
        true
    }

    /// A song the player picked in the game, from a leaderboard notice.
    pub fn open(&mut self, link: Link) {
        self.missing = None;
        self.pending = Some(Pending::new(link, false));
    }

    fn busy(screen: &Screen, ctx: &Ctx) -> Busy {
        match screen {
            Screen::Gameplay(_) => Busy::Song,
            Screen::Results(_) if ctx.nonstop.is_some() => Busy::Song,
            Screen::Training(t) if t.playing() => Busy::Song,
            Screen::Results(r) if r.asking().is_some() => Busy::Moment,
            // A profile that isn't saved yet.
            Screen::Preset(_) => Busy::Moment,
            _ => Busy::No,
        }
    }

    /// Takes the link where it goes once nothing is in the way.
    pub fn follow(&mut self, screen: &Screen, ctx: &mut Ctx) -> Next {
        let Some(p) = self.pending.as_mut() else {
            return Next::Stay;
        };
        p.tag = None;
        if matches!(screen, Screen::Attract(_)) {
            // It puts back who was playing before anything else happens.
            return Next::Wake;
        }
        let busy = Self::busy(screen, ctx);
        p.held |= busy == Busy::Song;
        let after_song = p.held && matches!(screen, Screen::Results(_) | Screen::Options(_));
        if busy != Busy::No || after_song {
            let song = find(&ctx.library, &p.link).map_or("The song from the website", |(i, _)| {
                &ctx.library.songs[i].summary.title
            });
            p.tag = Some(match busy {
                Busy::Song => format!("Next: {song}. It opens after this song"),
                _ => format!("Next: {song}. It opens when you leave this screen"),
            });
            return Next::Stay;
        }
        let Some((song, chart)) = find(&ctx.library, &p.link) else {
            if ctx.scan.is_some() {
                p.tag = Some("Looking for the song from the website\u{2026}".into());
                // Results and modifiers keep the song list they came with.
                return match screen.takes_library() || ctx.session.is_none() {
                    true => Next::Stay,
                    false => Next::Wheel,
                };
            }
            if !p.scanned {
                // Its pack may have been added a minute ago.
                p.scanned = true;
                ctx.requests.push(Request::Rescan);
                return Next::Stay;
            }
            log::info!("link: no song here has these steps");
            let link = self.pending.take().expect("pending").link;
            self.missing = Some(Missing { link, focus: 0 });
            return Next::Stay;
        };
        let summary = &ctx.library.songs[song].summary;
        let (id, title) = (summary.id.clone(), summary.title.clone());
        let style = summary.charts.iter().find(|c| c.index == chart);
        let style = style.map_or(ChartStyle::Single, |c| c.style);

        let in_menu = matches!(screen, Screen::Menu(_) | Screen::Style(_));
        let player = p.link.player.as_deref();
        let Some(session) = seat(ctx, player, style, in_menu) else {
            p.tag = Some(format!("Pick who plays. Then {title} opens"));
            return Next::Stay;
        };
        let whose = connected(ctx, player).map(|l| l.name.clone());
        self.pending = None;
        let playable = ChartStyle::for_mode(session.mode) == style;
        if !playable {
            ctx.notice = Some(Notice {
                title: match style {
                    ChartStyle::Double => "This level is for two pads",
                    ChartStyle::Single => "This level is for one pad",
                }
                .into(),
                detail: format!("{title}: pick another play mode to play it"),
                until: ctx.now + Notice::SECONDS,
            });
        }
        log::info!("link: {id}, chart {chart}");
        let player = whose
            .and_then(|n| session.presets.iter().position(|l| l.name == n))
            .unwrap_or(0);
        if ctx.session.as_ref() != Some(&session) {
            let same_people = ctx.session.as_ref().is_some_and(|old| {
                old.traditional == session.traditional
                    && old
                        .presets
                        .iter()
                        .map(|l| &l.name)
                        .eq(session.presets.iter().map(|l| &l.name))
            });
            if !same_people {
                // As when players are picked on the menu.
                ctx.new_players();
                ctx.stays = [false; 4];
                ctx.played.clear();
                ctx.song_speed = crate::speed::NORMAL;
                ctx.wheel_memory.range = None;
            }
            ctx.session = Some(session);
        }
        ctx.wheel_memory.jump = Some(Jump {
            song_id: id,
            player,
            // The song may still have levels for these players.
            chart: playable.then_some(chart),
        });
        Next::Wheel
    }

    /// Input for the "you don't have it" card. True: the card is up, and the
    /// screen behind it gets nothing.
    pub fn card_input(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> bool {
        let Some(m) = self.missing.as_mut() else {
            return false;
        };
        let n = MISSING_BUTTONS.len();
        let mut answer = question::clicked(ctx, n);
        if ctx.pointer.take_right_click() {
            answer = Some(1);
        }
        ctx.pointer.take_scroll();
        ctx.text.clear();
        for i in inputs.iter().filter(|i| i.pressed) {
            answer = match i.action {
                Action::Back => Some(1),
                a => question::pressed(&mut m.focus, n, a).or(answer),
            };
        }
        if let Some(a) = answer {
            if a == 0 {
                let url = page(ctx, &m.link);
                if let Err(e) = sdl3::url::open_url(&url) {
                    log::warn!("can't open {url}: {e}");
                    ctx.vis_tag = Some((format!("Open {url}"), true, ctx.now + 15.0));
                }
            }
            self.missing = None;
        }
        true
    }

    pub fn draw(&self, screen: &Screen, ctx: &Ctx, frame: &mut Frame<'_>) {
        if let Some(m) = &self.missing {
            question::draw(
                ctx,
                frame,
                &question::Card {
                    sides: &[],
                    title: "You don't have this song yet",
                    text: "Its page on the website shows where its song pack is, if we know. Add the pack to your song folder, then press the button on the website again.",
                    buttons: &MISSING_BUTTONS,
                    focus: m.focus,
                    color: pal().accent,
                },
            );
            return;
        }
        // Nothing over the arrows while they move.
        let moving = screen.song_shown().is_some_and(|g| g.moving());
        let tag = self.pending.as_ref().and_then(|p| p.tag.as_deref());
        if let Some(t) = tag.filter(|_| !moving) {
            draw_tag(t, ctx, frame);
        }
    }
}

/// What a waiting link waits for, above the key hints.
fn draw_tag(text: &str, ctx: &Ctx, frame: &mut Frame<'_>) {
    let (font, px, h) = (ctx.fonts.semi, 24.0, 56.0);
    let text = theme::fit_text(frame, font, text, px, W * 0.7);
    let w = frame.measure_text(font, &text, px)[0] + 64.0;
    let r = Rect::new((W - w) * 0.5, H - 160.0, w, h);
    ui::card(frame, r, h * 0.5, pal().card, pal().accent, 3.0);
    let y = r.y + h * 0.5;
    ui::label(
        frame,
        font,
        &text,
        W * 0.5,
        y,
        px,
        pal().text,
        Align::Center,
    );
}

/// The level's page on the website. The address is ours: a link only gives
/// the hash and the title.
fn page(ctx: &Ctx, link: &Link) -> String {
    let site = match ctx.online.address() {
        "" => SITE,
        a => a,
    };
    link.page(site)
}

/// The song with these steps and the chart's simfile index. Where several songs
/// have them, the one with the link's title.
fn find(library: &SongLibrary, link: &Link) -> Option<(usize, usize)> {
    let mut all = library.songs.iter().enumerate().filter_map(|(i, m)| {
        let chart = m.steps.iter().position(|s| *s == link.steps)?;
        // Charts the wheel can't show (solo, pump) aren't in the summary.
        let shown = m.summary.charts.iter().any(|c| c.index == chart);
        shown.then_some((i, chart))
    });
    let first = all.next()?;
    let Some(title) = link.title.as_deref().map(fold) else {
        return Some(first);
    };
    let named = |&(i, _): &(usize, usize)| fold(&library.songs[i].summary.title) == title;
    Some(first)
        .filter(named)
        .or_else(|| all.find(named))
        .or(Some(first))
}

/// The profile on this PC that plays online as `player`.
fn connected<'a>(ctx: &'a Ctx, player: Option<&str>) -> Option<&'a Launcher> {
    let player = player?.to_lowercase();
    ctx.store.launchers_sorted().into_iter().find(|l| {
        ctx.online
            .account(&l.name)
            .is_some_and(|a| a.name.to_lowercase() == player)
    })
}

/// Who played last on this PC, or the only profile there is.
fn last_player(store: &ConfigStore) -> Option<&Launcher> {
    let all: Vec<&Launcher> = store.launchers_sorted();
    let own = || all.iter().copied().filter(|l| !l.guest());
    let played = |l: &&Launcher| {
        let stats = store.profile().players.get(&l.name);
        stats.map_or(0, |s| s.last_play)
    };
    match own().max_by_key(played) {
        Some(l) if played(&l) > 0 || own().count() == 1 => Some(l),
        _ => None,
    }
}

/// `mode` for the same number of players on charts of `style`, if the pads
/// can play it.
fn mode_for(mode: PlayMode, style: ChartStyle, can: &[PlayMode]) -> PlayMode {
    let fits = |m: &PlayMode| m.players() == mode.players() && ChartStyle::for_mode(*m) == style;
    if fits(&mode) {
        return mode;
    }
    can.iter().copied().find(fits).unwrap_or(mode)
}

/// Who plays the song: the players who are playing, but one player alone gives
/// way to the profile `player` is connected to. With nobody there (or somebody
/// just picking, `in_menu`) that profile, or the one that played last. `None`:
/// can't tell.
fn seat(ctx: &Ctx, player: Option<&str>, style: ChartStyle, in_menu: bool) -> Option<Session> {
    let can = ctx.args.pads.modes();
    let current = ctx
        .session
        .as_ref()
        .filter(|s| !in_menu || s.players() == 1);
    if ctx.traditional_menu() {
        let now = current.map_or(PlayMode::Solo, |s| s.mode);
        let mode = mode_for(now, style, can);
        return Some(match current {
            Some(s) if s.mode == mode => s.clone(),
            _ => ctx.traditional_session(mode),
        });
    }
    let wanted = connected(ctx, player);
    if let Some(s) = current {
        let stays = s.players() > 1 || wanted.is_none_or(|w| w.name == s.p1().name);
        if stays {
            let mode = mode_for(s.mode, style, can);
            return Some(Session { mode, ..s.clone() });
        }
    }
    let who = wanted.or_else(|| last_player(&ctx.store))?;
    let who = crate::skill::effective(ctx.store.profile(), who);
    let mode = mode_for(PlayMode::Solo, style, can);
    Some(Session::new(mode, vec![who]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_follows_the_level_where_the_pads_allow() {
        use PlayMode::*;
        let all = &PlayMode::ALL[..];
        for (mode, style, can, want) in [
            (Solo, ChartStyle::Single, all, Solo),
            (Solo, ChartStyle::Double, all, Doubles),
            (Doubles, ChartStyle::Single, all, Solo),
            (Doubles, ChartStyle::Double, all, Doubles),
            (TwoPlayer, ChartStyle::Double, all, TwoPlayerDouble),
            (ThreePlayer, ChartStyle::Double, all, ThreePlayer),
            (Solo, ChartStyle::Double, &[Solo][..], Solo),
        ] {
            assert_eq!(mode_for(mode, style, can), want, "{mode:?} {style:?}");
        }
    }
}
