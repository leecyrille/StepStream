//! A profile's connection to the online leaderboards (docs/ONLINE.md). Opened
//! from the leaderboards ([`super::leaderboards`]) and the profile editor.
//!
//! Left: rows to pick with Up/Down and change with Left/Right, so all of it
//! works on a dance pad. Right: what they mean, or how to connect: the website
//! opens in this PC's browser, and there is a code to scan with a phone,
//! because a pad can't type.
//!
//! Every profile on the PC has its own switch here, so a parent can keep a
//! child's scores off the rankings (Lee, Dec 26).

use stepcraft_config::bindings::Action;
use stepcraft_config::PlayStyle;
use stepcraft_gameplay::flow::FlowConfig;
use stepcraft_gameplay::{ChartStyle, FlowCommand, FlowController, Screen as FlowScreen};
use stepcraft_render::{Align, Color, Frame, Rect, Renderer};

use super::menu::look::{self, YELLOW};
use super::profile::{empty, panel, soft, FOOT_H, HEAD_H, MARGIN, PAD, SHADE};
use super::Next;
use crate::app::{Ctx, Input};
use crate::hints::Press;
use crate::library::SongMeta;
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, label as text, Cap, Dir};

const GAP: f32 = 24.0;
const LEFT_W: f32 = 660.0;
const ROW_H: f32 = 74.0;
const WHITE: Color = Color::WHITE;
/// How long a new profile waits for its settings here (s). They still come in
/// after that.
const PATIENCE: f64 = 8.0;
/// The song whose ranking is shown.
#[derive(Debug, Clone)]
pub struct Target {
    pub meta: SongMeta,
    /// Simfile index of player 1's chart.
    pub chart: usize,
    pub style: ChartStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Player,
    Connect,
    /// What goes online: asked once after connecting.
    RankMe,
    OnlySync,
    Online,
    Ranked,
    /// Turned off: what is online already goes, or stays.
    Remove,
    Leave,
    Sharing,
    UseSaved,
    KeepMine,
    Follow,
    /// "Somebody passed you" in a top 3.
    Notices,
    /// The player's online places on the song wheel.
    OnWheel,
    /// The website knows which songs this PC has.
    Songs,
    /// Songs that aren't ranked are sent too.
    Tries,
    GoBack,
    SignOut,
    Rankings,
}

pub struct OnlineScreen {
    target: Option<Target>,
    profiles: Vec<String>,
    who: usize,
    /// Start was pressed once.
    sure: bool,
    version: usize,
    /// Opened from the launcher: Back goes there.
    launcher: bool,
    /// Signing in to get a profile: none of those here is meant, until it is
    /// there.
    new: Option<PlayStyle>,
    /// Since when that profile waits for its settings, and whether it was made
    /// just now.
    waits: Option<(f64, bool)>,
    /// Something was turned off while there is something online: the rankings,
    /// or everything (`true`).
    leaving: Option<bool>,
    sel: Row,
    qr: Option<(String, qrcodegen::QrCode)>,
    flow: FlowController,
    rows_at: std::cell::RefCell<Vec<(Rect, Row)>>,
}

impl OnlineScreen {
    pub fn new(ctx: &mut Ctx, target: Option<Target>) -> Self {
        // Who plays now comes first, then everybody else on this PC.
        let playing = ctx.session.iter().filter(|s| !s.traditional);
        let mut profiles: Vec<String> = Vec::new();
        for p in playing
            .flat_map(|s| &s.presets)
            .chain(&ctx.store.launchers().launchers)
        {
            if !p.session_only && !p.guest() && !profiles.contains(&p.name) {
                profiles.push(p.name.clone());
            }
        }
        let mut s = OnlineScreen {
            target,
            profiles,
            who: 0,
            sure: false,
            version: 0,
            launcher: false,
            new: None,
            waits: None,
            leaving: None,
            sel: Row::Connect,
            qr: None,
            flow: FlowController::new(FlowConfig::default()),
            rows_at: Default::default(),
        };
        s.sel = s.first(ctx);
        s
    }

    /// One profile's account, without a song. `sign_in`: they said yes already.
    pub fn account_of(ctx: &mut Ctx, name: &str, sign_in: bool) -> Self {
        let mut s = Self::new(ctx, None);
        s.launcher = true;
        s.who = s.profiles.iter().position(|p| p == name).unwrap_or(0);
        s.sel = s.first(ctx);
        if sign_in && s.profile() == name && ctx.online.account(name).is_none() {
            ctx.online.connect(name);
        }
        s
    }

    /// Signing in first: the account brings its profile along, or makes a new
    /// one (Lee, Jan 2, 2027: "the way you need to create settings for profile
    /// BEFORE offer to login to an account makes no sense").
    pub fn sign_in(ctx: &mut Ctx, side: PlayStyle) -> Self {
        let mut s = Self::new(ctx, None);
        s.launcher = true;
        s.new = Some(side);
        s.sel = Row::Connect;
        ctx.online.connect_new(side);
        s
    }

    /// Goes on once the account is there, and its settings: to the launcher,
    /// or for somebody new to the profile's settings.
    fn follow_new(&mut self, ctx: &mut Ctx) -> Next {
        if self.new.is_some() {
            let Some(name) = ctx.online.came.take() else {
                return Next::Stay;
            };
            self.new = None;
            let known = self.profiles.iter().position(|p| *p == name);
            self.who = known.unwrap_or(self.profiles.len());
            if known.is_none() {
                self.profiles.push(name.clone());
            }
            self.sel = self.first(ctx);
            ctx.menu_focus = Some(name);
            self.waits = Some((ctx.now, known.is_none()));
        }
        let Some((since, made)) = self.waits else {
            return Next::Stay;
        };
        let me = self.profile().to_string();
        let asked = ctx.online.account(&me).is_none_or(|a| a.ranked.is_none());
        if asked || ctx.online.question(&me).is_some() {
            self.waits = Some((ctx.now, made));
            return Next::Stay;
        }
        let late = ctx.now - since > PATIENCE;
        if ctx.online.arriving(&me) && !late {
            return Next::Stay;
        }
        ctx.online.note = None;
        if late || !made || ctx.online.has_settings(&me) {
            ctx.online.welcome = Some(format!("Signed in as {me}"));
            return Next::Menu;
        }
        Next::EditPreset(Some(me))
    }

    fn profile(&self) -> &str {
        if self.new.is_some() {
            return "";
        }
        self.profiles.get(self.who).map_or("", String::as_str)
    }

    fn rows(&self, ctx: &Ctx) -> Vec<Row> {
        let mut v = Vec::new();
        if self.new.is_some() {
            return vec![Row::Connect];
        }
        if self.profiles.len() > 1 && self.waits.is_none() {
            v.push(Row::Player);
        }
        let me = self.profile();
        match ctx.online.account(me) {
            _ if self.leaving.is_some() => return vec![Row::Leave, Row::Remove],
            None if self.profiles.is_empty() => {}
            None => v.push(Row::Connect),
            Some(a) if a.ranked.is_none() => v.extend([Row::RankMe, Row::OnlySync, Row::SignOut]),
            Some(_) if ctx.online.question(me).is_some() => {
                return vec![Row::UseSaved, Row::KeepMine]
            }
            Some(a) => {
                v.push(Row::Online);
                if a.on {
                    v.push(Row::Ranked);
                    if a.ranks() {
                        v.extend([
                            Row::Sharing,
                            Row::OnWheel,
                            Row::Notices,
                            Row::Songs,
                            Row::Tries,
                        ]);
                    }
                    if ctx.online.kept_by(me).is_none() {
                        v.push(Row::Follow);
                        if ctx.online.versions(me).len() > 1 {
                            v.push(Row::GoBack);
                        }
                    }
                }
                v.push(Row::SignOut);
            }
        }
        if !self.launcher {
            v.push(Row::Rankings);
        }
        v
    }

    /// Where the highlight starts: not on the player.
    fn first(&self, ctx: &Ctx) -> Row {
        let rows = self.rows(ctx);
        let skip = usize::from(rows.len() > 1 && rows[0] == Row::Player);
        rows.get(skip).copied().unwrap_or(Row::Rankings)
    }

    fn change(&mut self, ctx: &mut Ctx, row: Row, by: isize) {
        let turn = |at: usize, n: usize| (at as isize + by).rem_euclid(n.max(1) as isize) as usize;
        match row {
            Row::Player => {
                self.who = turn(self.who, self.profiles.len());
                ctx.online.link = None;
                self.version = 0;
            }
            Row::GoBack => {
                self.version = turn(
                    self.version,
                    ctx.online.versions(self.profile()).len().saturating_sub(1),
                );
            }
            Row::Online
            | Row::Ranked
            | Row::Sharing
            | Row::Follow
            | Row::Songs
            | Row::Tries
            | Row::Notices
            | Row::OnWheel => {
                self.pick(ctx, row);
            }
            _ => return,
        }
        self.sure = false;
    }

    fn pick(&mut self, ctx: &mut Ctx, row: Row) {
        let me = self.profile().to_string();
        let sure = std::mem::take(&mut self.sure);
        match row {
            Row::Connect => match self.new {
                Some(side) => ctx.online.connect_new(side),
                None => ctx.online.connect(&me),
            },
            Row::RankMe | Row::OnlySync => {
                ctx.online.set_ranked(&ctx.store, &me, row == Row::RankMe);
                self.sel = self.first(ctx);
            }
            Row::Online | Row::Ranked => {
                let Some(a) = ctx.online.account(&me) else {
                    return;
                };
                let all = row == Row::Online;
                let on = !if all { a.on } else { a.ranks() };
                // Synced results are there as soon as it was on.
                let there = all || a.has_scores;
                if all {
                    ctx.online.set_on(&me, on);
                } else {
                    ctx.online.set_ranked(&ctx.store, &me, on);
                }
                if !on && there {
                    self.leaving = Some(all);
                    self.sel = Row::Leave;
                }
            }
            Row::Leave => {
                self.leaving = None;
                self.sel = self.first(ctx);
            }
            Row::Sharing => {
                let on = ctx.online.account(&me).is_some_and(|a| a.share);
                ctx.online.set_share(&ctx.store, &me, !on);
            }
            Row::Follow => {
                let on = ctx.online.account(&me).is_some_and(|a| a.settings.on);
                ctx.online.set_follow(&me, !on);
            }
            Row::OnWheel => {
                let on = ctx.online.shows_places(&me);
                ctx.online.set_places(&me, !on);
            }
            Row::Notices => {
                let on = ctx.online.account(&me).is_some_and(|a| a.notices);
                ctx.online.set_notices(&me, !on);
            }
            Row::Songs => {
                let on = ctx.online.account(&me).is_some_and(|a| a.sends_songs());
                ctx.online.set_songs(&me, !on);
            }
            Row::Tries => {
                let on = ctx.online.account(&me).is_some_and(|a| a.sends_tries());
                ctx.online.set_tries(&me, !on);
            }
            Row::UseSaved | Row::KeepMine => {
                ctx.online.answer(&mut ctx.store, &me, row == Row::UseSaved);
                self.sel = self.first(ctx);
            }
            // These want Start twice.
            Row::GoBack | Row::SignOut | Row::Remove if !sure => self.sure = true,
            Row::Remove => {
                ctx.online.remove(&me, self.leaving == Some(true));
                self.leaving = None;
                self.sel = self.first(ctx);
            }
            Row::GoBack => {
                if let Some((v, ..)) = ctx.online.versions(&me).get(self.version + 1).cloned() {
                    ctx.online.go_back_to(&me, v);
                }
            }
            Row::SignOut => {
                ctx.online.sign_out(&me);
                self.sel = self.first(ctx);
            }
            _ => self.change(ctx, row, 1),
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], r: &mut Renderer) -> Next {
        ctx.update_visualizer(r);
        if ctx.pointer.take_right_click() {
            return self.back(ctx);
        }
        for i in inputs {
            match self
                .flow
                .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                Some(FlowCommand::QuitGame) => return Next::Quit,
                Some(FlowCommand::Back) => return self.back(ctx),
                _ => {}
            }
            if !i.pressed {
                continue;
            }
            let rows = self.rows(ctx);
            let at = rows.iter().position(|r| *r == self.sel).unwrap_or(0);
            let n = rows.len().max(1);
            match i.action {
                Action::Up | Action::Down => {
                    let by = if i.action == Action::Down { 1 } else { n - 1 };
                    if let Some(row) = rows.get((at + by) % n) {
                        self.sel = *row;
                    }
                    self.sure = false;
                    ctx.online.note = None;
                }
                Action::Left => self.change(ctx, self.sel, -1),
                Action::Right => self.change(ctx, self.sel, 1),
                Action::Start => {
                    self.flow.consume_start(i.player);
                    if self.sel == Row::Rankings {
                        return self.back(ctx);
                    }
                    self.pick(ctx, self.sel);
                }
                _ => {}
            }
        }
        if let Some(FlowCommand::QuitGame) = self.flow.update(FlowScreen::Wheel, ctx.now) {
            return Next::Quit;
        }
        if let Some(c) = ctx.pointer.take_click() {
            let row = self
                .rows_at
                .borrow()
                .iter()
                .find(|(r, _)| r.contains(c))
                .copied();
            if let Some((_, row)) = row {
                if row != self.sel {
                    self.sure = false;
                }
                self.sel = row;
                if row == Row::Rankings {
                    return self.back(ctx);
                }
                self.pick(ctx, row);
            }
        }
        let next = self.follow_new(ctx);
        if !matches!(next, Next::Stay) {
            return next;
        }
        // Rows come and go: connected, or a question from another PC.
        if self.leaving.is_some() && ctx.online.account(self.profile()).is_none() {
            self.leaving = None;
        }
        if !self.rows(ctx).contains(&self.sel) {
            self.sel = self.first(ctx);
        }
        Self::open_page(ctx);
        self.follow_code(ctx);
        Next::Stay
    }

    fn back(&mut self, ctx: &mut Ctx) -> Next {
        ctx.online.link = None;
        ctx.online.note = None;
        if self.launcher {
            return Next::Menu;
        }
        Next::Leaderboards(self.target.take().map(Box::new))
    }

    /// Signing in goes on in the browser, already with the code. A public
    /// cabinet has only the code.
    fn open_page(ctx: &mut Ctx) {
        let kiosk = ctx.kiosk;
        if let Some(l) = ctx.online.page_to_open() {
            let done = !kiosk
                && sdl3::url::open_url(&l.url)
                    .map_err(|e| log::info!("no browser to sign in with: {e}"))
                    .is_ok();
            l.opened = Some(done);
        }
    }

    fn follow_code(&mut self, ctx: &Ctx) {
        let url = ctx.online.link.as_ref().map(|l| l.url.clone());
        match url.filter(|u| !u.is_empty()) {
            None => self.qr = None,
            Some(u) if self.qr.as_ref().is_some_and(|(of, _)| *of == u) => {}
            Some(u) => {
                self.qr = qrcodegen::QrCode::encode_text(&u, qrcodegen::QrCodeEcc::Medium)
                    .ok()
                    .map(|q| (u, q));
            }
        }
    }

    // ---- drawing ---------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        super::menu::draw_backdrop(ctx, frame);
        self.draw_header(ctx, frame);
        let top = HEAD_H + GAP;
        let h = H - FOOT_H - GAP - top;
        let left = Rect::new(MARGIN, top, LEFT_W, h);
        let x = left.x + LEFT_W + GAP;
        let right = Rect::new(x, top, W - MARGIN - x, h);
        self.draw_rows(ctx, frame, left);
        self.draw_account(ctx, frame, right);
        self.draw_footer(ctx, frame);
        ui::quit_hold(frame, ctx, self.flow.quit_progress(ctx.now));
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        frame.rect(
            Rect::new(0.0, 0.0, W, HEAD_H),
            look::NEAR_BLACK.with_alpha(SHADE),
        );
        let cy = HEAD_H * 0.5;
        look::text(
            frame,
            f,
            "Online account",
            MARGIN,
            cy,
            84.0,
            WHITE,
            Align::Left,
        );
    }

    /// A row's name, its value, and whether Left/Right change it.
    fn row(&self, ctx: &Ctx, row: Row) -> (String, String, bool) {
        let me = self.profile();
        let on = |b: bool| if b { "On" } else { "Off" }.to_string();
        let account = ctx.online.account(me);
        let again = |s: &str| {
            if self.sure && self.sel == row {
                "Press Start again".to_string()
            } else {
                s.to_string()
            }
        };
        let (name, value, turns) = match row {
            Row::Player => ("Player", me.to_string(), true),
            Row::Connect => {
                let waiting = ctx.online.link.is_some();
                let v = if waiting { "Try again" } else { "" };
                return ("Sign in".into(), v.into(), false);
            }
            Row::RankMe => ("Join the leaderboards", String::new(), false),
            Row::OnlySync => ("Sync only", String::new(), false),
            Row::Online => {
                let v = on(account.is_some_and(|a| a.on));
                return ("Online on this PC".into(), v, true);
            }
            Row::Ranked => (
                "Show on leaderboards",
                on(account.is_some_and(|a| a.ranks())),
                true,
            ),
            Row::Leave => ("Keep it online", String::new(), false),
            Row::Remove => ("Delete it", again(""), false),
            Row::Sharing => {
                let v = if account.is_some_and(|a| a.share) {
                    "Name, scores, skill"
                } else {
                    "Name and scores"
                };
                ("Others see", v.into(), true)
            }
            Row::UseSaved => ("Use the saved settings", String::new(), false),
            Row::KeepMine => ("Keep this PC's settings", String::new(), false),
            Row::Follow => (
                "Sync settings",
                on(account.is_some_and(|a| a.settings.on)),
                true,
            ),
            Row::OnWheel => (
                "My place on the song wheel",
                on(ctx.online.shows_places(me)),
                true,
            ),
            Row::Notices => (
                "Tell me when I'm passed",
                on(account.is_some_and(|a| a.notices)),
                true,
            ),
            Row::Songs => (
                "Send My Collection",
                on(account.is_some_and(|a| a.sends_songs())),
                true,
            ),
            Row::Tries => (
                "Help song makers",
                on(account.is_some_and(|a| a.sends_tries())),
                true,
            ),
            Row::GoBack => {
                let v = ctx.online.versions(me);
                let s = v.get(self.version + 1);
                let s = s.map(|(_, at, pc)| format!("{}, {pc}", ago(*at)));
                (
                    "Earlier settings",
                    again(&s.unwrap_or_default()),
                    v.len() > 2,
                )
            }
            Row::SignOut => ("Sign out", again(""), false),
            Row::Rankings => ("Leaderboards", String::new(), false),
        };
        (name.into(), value, turns)
    }

    fn draw_rows(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let f = &ctx.fonts;
        frame.rect(r, Color::BLACK.with_alpha(SHADE));
        let mut hits = Vec::new();
        let rows = self.rows(ctx);
        // With every row there is, they stand closer.
        let each = ROW_H.min((r.h - 20.0) / rows.len().max(1) as f32);
        for (k, row) in rows.into_iter().enumerate() {
            let b = Rect::new(
                r.x + 12.0,
                r.y + 14.0 + k as f32 * each,
                r.w - 24.0,
                each - 8.0,
            );
            let cy = b.y + b.h * 0.5;
            let sel = row == self.sel;
            if sel {
                frame.rect(b, pal().accent);
            } else if hit(ctx.pointer.pos, b) {
                frame.rect(b, WHITE.with_alpha(0.1));
            }
            let (name, value, turns) = self.row(ctx, row);
            let x = b.x + 18.0;
            text(frame, f.semi, &name, x, cy, 25.0, WHITE, Align::Left);
            let mut right = b.x + b.w - 18.0;
            if turns && sel {
                ui::tri(frame, [right - 8.0, cy], 20.0, Dir::Right, WHITE);
                right -= 30.0;
            }
            let room = right - x - frame.measure_text(f.semi, &name, 25.0)[0] - 60.0;
            let value = theme::fit_text(frame, f.medium, &value, 23.0, room);
            let c = if sel { WHITE } else { soft() };
            text(frame, f.medium, &value, right, cy, 23.0, c, Align::Right);
            if turns && sel {
                let w = frame.measure_text(f.medium, &value, 23.0)[0];
                let x = right - w - 22.0;
                ui::tri(frame, [x, cy], 20.0, Dir::Left, WHITE);
                // The rest of the row is the next one.
                let less = Rect::new(x - 26.0, b.y, 44.0, b.h);
                ctx.hints.add(less, Press::Tap(Action::Left));
            }
            hits.push((b, row));
        }
        *self.rows_at.borrow_mut() = hits;
        if let Some(note) = &ctx.online.note {
            let lines = ui::wrap(frame, f.medium, note, 21.0, r.w - 2.0 * PAD);
            let mut y = r.y + r.h - 20.0 - 28.0 * lines.len() as f32;
            for l in lines {
                text(frame, f.medium, &l, r.x + PAD, y, 21.0, YELLOW, Align::Left);
                y += 28.0;
            }
        }
    }

    /// What the chosen switch changes, and when you'd want that.
    fn about(&self) -> Option<(&'static str, String)> {
        let (head, body) = match self.sel {
            Row::Online => ("Online on this PC", "Off: this PC doesn't send or get anything for you. Turn it off to play without saving online."),
            Row::Ranked => ("Show on leaderboards", "On: other players see your name and best scores. Turn it off to keep new scores to yourself, on all your PCs."),
            Row::Sharing => ("Others see", "Choose if other players also see your skill level, how fast you can play, and how many songs and steps you have played."),
            Row::Follow => ("Sync settings", "On: this PC uses the same settings as your other PCs. Turn it off if this PC needs its own."),
            Row::OnWheel => ("My place on the song wheel", "On: each song shows your place on its leaderboard, if you have a score there."),
            Row::Notices => ("Tell me when I'm passed", "On: when somebody takes your place in a top 3, the game tells you while you choose a song, never during one. The website shows it too. You never get an email."),
            Row::Songs => ("Send My Collection", "On: you can filter the leaderboards to the songs you have. The game keeps the list up to date by itself. Nobody else sees it, and it has no file or folder names. Off: the list is deleted from the website."),
            Row::Tries => ("Help song makers", "On: songs you pause, leave early or don't pass are sent too. The maker of a song sees which steps trip players, not who. These songs never go on the leaderboards."),
            Row::GoBack => ("Earlier settings", "Brings back your settings from the time shown. Use it when a change from another PC isn't what you want."),
            Row::SignOut => ("Sign out", "This PC stops sending your scores and settings. What is already online stays there."),
            _ => return None,
        };
        Some((head, body.into()))
    }

    fn draw_account(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let me = self.profile();
        if let Some(l) = ctx.online.link.as_ref().filter(|l| l.profile == me) {
            return self.draw_code(ctx, frame, r, l);
        }
        if me.is_empty() {
            let y = panel(ctx, frame, r, "ACCOUNT", "");
            let why = "Guests can't go on the leaderboards. Choose your own profile to sign in.";
            return empty(ctx, frame, Rect::new(r.x, y, r.w, r.y + r.h - y), why);
        }
        let mut say: Vec<(&str, String)> = Vec::new();
        match ctx.online.account(me) {
            Some(_) if self.leaving == Some(true) => {
                say.push((
                    "You are offline",
                    format!("This PC no longer sends anything for {me}."),
                ));
                say.push((
                    "Delete what is online?",
                    format!("This deletes {me}'s scores and settings online. You can't undo it. Everything on this PC stays."),
                ));
                say.push((
                    "No online backup after that",
                    "Your old scores won't be sent again, even if you go back online.".into(),
                ));
            }
            Some(_) if self.leaving.is_some() => {
                say.push((
                    "You left the leaderboards",
                    format!("New scores by {me} won't go on them, on any PC."),
                ));
                say.push((
                    "Delete your old scores from them?",
                    "You can't undo this. The scores on your PCs stay.".into(),
                ));
            }
            Some(a) if a.ranked.is_none() => {
                say.push(("Signed in as", a.name.clone()));
                say.push((
                    "Join the leaderboards",
                    "Other players can see your name and best scores. Your scores and settings also sync between your PCs. The website learns which songs you have, so you can filter the leaderboards to them. Only you see that list. Songs you don't finish are sent too, so their makers see which steps trip players, not who.".into(),
                ));
                say.push((
                    "Sync only",
                    "Your scores and settings sync between your PCs. Other players can't see them."
                        .into(),
                ));
                say.push((
                    "You can change this later",
                    "Only songs you play from now on can go on the leaderboards.".into(),
                ));
            }
            None => {
                say.push((
                    "No account needed",
                    "Every part of the game works offline. Sign in if you want to:".into(),
                ));
                for what in [
                    "Compete on the leaderboards",
                    "Keep your scores and settings in sync between PCs",
                    "Back up your data",
                ] {
                    say.push(("", format!("\u{2022}  {what}")));
                }
                say.push((
                    "How to sign in",
                    if ctx.kiosk {
                        "Press Start to get a code. Scan it with your phone and sign in there."
                    } else {
                        "Press Start. The website opens in your browser, and you sign in with Google. You can also use your phone. Your family can share one account, and each person gets their own name."
                    }
                    .into(),
                ));
                say.push((
                    "What others see",
                    "Your name, scores and the timing of your steps, also on the website. Only if you join the leaderboards.".into(),
                ));
                say.push((
                    "Back up without an account",
                    format!(
                        "Close the game and copy this folder: {}",
                        ctx.store.dir().display()
                    ),
                ));
            }
            Some(a) => {
                if let Some(s) = ctx.online.question(me) {
                    say.push((
                        "Use your saved settings?",
                        format!("They were saved on {}, {}.", s.label, ago(s.at)),
                    ));
                    say.push((
                        "What changes on this PC",
                        if s.shared_only {
                            "Timing, scoring, noteskin, theme and favorites, for everybody who plays here. Your speed, levels and modifiers are here already. Graphics, sound and controls stay as they are."
                        } else {
                            "Arrow speed, levels, modifiers, noteskin, timing, theme and favorites. Graphics, sound and controls stay as they are."
                        }
                        .into(),
                    ));
                } else {
                    if a.rename {
                        say.push((
                            "Choose a new name",
                            format!(
                                "Your name isn't allowed. Pick a new one at {}/account to get back on the leaderboards.",
                                ctx.online.address()
                            ),
                        ));
                    }
                    say.push(("Signed in as", a.name.clone()));
                    if let Some(about) = self.about() {
                        say.push(about);
                    }
                    let kept = ctx.online.kept_by(me);
                    if !a.on {
                        say.push((
                            "Online is off",
                            format!(
                                "This PC sends nothing for {me}. You can still play everything."
                            ),
                        ));
                    } else if let Some(k) = kept {
                        say.push((
                            "Scores and settings",
                            format!("They are saved online by {k}, who uses the same online name."),
                        ));
                    } else {
                        say.push((
                            "Scores and settings",
                            if a.settings.on {
                                "They are saved online and sync between your PCs. Graphics, sound and controls are separate on each PC."
                            } else {
                                "Your scores sync between your PCs. Your settings stay on this PC."
                            }
                            .into(),
                        ));
                        say.push((
                            "Not backed up online",
                            format!("Your songs, the full record of every play, and your graphics, sound and controls. To back those up, copy this folder: {}", ctx.store.dir().display()),
                        ));
                    }
                    say.push((
                        "Your account",
                        format!(
                            "Go to {}/account to change your name, download your data or delete your account.",
                            ctx.online.address()
                        ),
                    ));
                }
            }
        }
        let f = &ctx.fonts;
        let mut y = panel(ctx, frame, r, &me.to_uppercase(), "") + 24.0;
        for (head, body) in say {
            // Without a heading it is a line of the list above.
            if head.is_empty() {
                y -= 24.0;
            } else {
                text(frame, f.bold, head, r.x + PAD, y, 28.0, WHITE, Align::Left);
                y += 40.0;
            }
            for l in ui::wrap(frame, f.medium, &body, 24.0, r.w - 2.0 * PAD) {
                text(frame, f.medium, &l, r.x + PAD, y, 24.0, soft(), Align::Left);
                y += 34.0;
            }
            y += 30.0;
        }
    }

    fn draw_code(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, l: &crate::online::Link) {
        let f = &ctx.fonts;
        let opened = l.opened == Some(true);
        let title = if opened {
            "SIGN IN"
        } else {
            "SCAN WITH YOUR PHONE"
        };
        let mut y = panel(ctx, frame, r, title, "");
        let rest = Rect::new(r.x, y, r.w, r.y + r.h - y);
        if let Some(e) = &l.error {
            return empty(ctx, frame, rest, e);
        }
        let Some((_, qr)) = &self.qr else {
            return empty(ctx, frame, rest, "One moment");
        };
        let cx = r.x + r.w * 0.5;
        if opened {
            let head = "Continue in your browser";
            text(
                frame,
                f.bold,
                head,
                cx,
                y + 26.0,
                34.0,
                WHITE,
                Align::Center,
            );
            let or = "Or scan this with your phone:";
            text(
                frame,
                f.medium,
                or,
                cx,
                y + 68.0,
                24.0,
                soft(),
                Align::Center,
            );
            y += 84.0;
        }
        // Whole pixels per module, with the quiet border scanners need.
        let n = qr.size() + 8;
        let px = (440.0 / n as f32).floor();
        let size = px * n as f32;
        let (x0, y0) = ((cx - size * 0.5).round(), y + 16.0);
        frame.rect(Rect::new(x0, y0, size, size), WHITE);
        for row in 0..qr.size() {
            let mut col = 0;
            while col < qr.size() {
                // One rectangle per run of dark modules: no seams.
                let from = col;
                while col < qr.size() && qr.get_module(col, row) {
                    col += 1;
                }
                if col > from {
                    let at = |k: i32| (k + 4) as f32 * px;
                    let w = (col - from) as f32 * px;
                    frame.rect(Rect::new(x0 + at(from), y0 + at(row), w, px), Color::BLACK);
                }
                col += 1;
            }
        }
        let mut cy = y0 + size + 50.0;
        let or = format!("or open {}/link and type", ctx.online.address());
        text(frame, f.medium, &or, cx, cy, 24.0, soft(), Align::Center);
        cy += 62.0;
        ui::spaced(
            frame,
            f.heavy,
            &l.code,
            cx,
            cy,
            64.0,
            6.0,
            WHITE,
            Align::Center,
        );
        cy += 70.0;
        let what = if opened {
            "Your browser shows the same code. When you're done there, this screen continues."
        } else {
            "Sign in on your phone and choose your name. This screen then continues."
        };
        text(frame, f.medium, what, cx, cy, 24.0, soft(), Align::Center);
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        frame.rect(
            Rect::new(0.0, H - FOOT_H, W, FOOT_H),
            look::NEAR_BLACK.with_alpha(SHADE),
        );
        let cy = H - FOOT_H * 0.5;
        let mut x = MARGIN;
        for (cap, what) in [
            (Cap::UpDown, "Choose"),
            (Cap::LeftRight, "Change"),
            (Cap::Text("START"), "Select"),
            (
                Cap::Text("BACK"),
                if self.launcher {
                    "Profiles"
                } else {
                    "Leaderboards"
                },
            ),
        ] {
            x = ui::key_hint(ctx, frame, &look::HINTS, x, cy, (cap, false, what)) + 40.0;
        }
    }
}

/// "3 hours ago".
fn ago(at: u64) -> String {
    let s = stepcraft_config::now_unix().saturating_sub(at);
    let (n, unit) = match s {
        0..=89 => return "just now".into(),
        90..=5_399 => ((s + 30) / 60, "minute"),
        5_400..=129_599 => ((s + 1_800) / 3_600, "hour"),
        _ => ((s + 43_200) / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_well() {
        let now = stepcraft_config::now_unix();
        assert_eq!(ago(now), "just now");
        assert_eq!(ago(now - 100), "2 minutes ago");
        assert_eq!(ago(now - 3 * 3600), "3 hours ago");
        assert_eq!(ago(now - 49 * 3600), "2 days ago");
    }
}
