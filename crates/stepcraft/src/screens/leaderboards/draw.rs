//! Drawing the online leaderboards.

use stepcraft_render::{Align, Color, Frame, Rect};

use super::*;
use crate::online::places::ordinal;
use crate::online::score_text;
use crate::screens::menu::look;
use crate::screens::profile::{soft, thousands};
use crate::screens::wheel::menu::{draw_keys, KEYS_H};
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, label as text, Cap, Dir};

const MARGIN: f32 = 64.0;
const TOP: f32 = 124.0;
/// The chosen song and its ranking.
const CARD: Rect = Rect {
    x: MARGIN,
    y: TOP,
    w: 800.0,
    h: 786.0,
};
const LINE_H: f32 = 40.0;
const LIST_Y: f32 = TOP + 246.0;
/// The songs.
const SONGS_X: f32 = 900.0;
const SONGS_W: f32 = W - MARGIN - SONGS_X;
const SONG_H: f32 = 84.0;
const CHOSEN_H: f32 = 108.0;
const SONG_GAP: f32 = 9.0;
/// A row's picture, and the place before it.
const PICTURE_W: f32 = 226.0;
const PLACE_W: f32 = 110.0;

const WHITE: Color = Color::WHITE;
const PANEL: Color = Color::hex(0x0C0C12);
const YOU: Color = Color::hex(0xFF8CCB);
const YOU_BACK: Color = Color::hex(0x3A1230);
const FRIEND: Color = Color::hex(0x7FE3F5);
const FRIEND_BACK: Color = Color::hex(0x10272E);
const LINE_BACK: Color = Color::hex(0x101017);
const CHOSEN: Color = Color::hex(0x12303A);
const CHOSEN_LINE: Color = Color::hex(0x1D4A57);
const EDGE: Color = Color::hex(0x58CFE6);
const QUIET_EDGE: Color = Color::hex(0x77779A);
const PINK: Color = Color::hex(0xD6007F);

fn mid(r: Rect) -> [f32; 2] {
    [r.x + r.w * 0.5, r.y + r.h * 0.5]
}

impl LeaderboardsScreen {
    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        crate::screens::menu::draw_backdrop(ctx, frame);
        let mut spots = Vec::new();
        self.draw_header(ctx, frame, &mut spots);
        self.draw_songs(ctx, frame, &mut spots);
        self.draw_card(ctx, frame, &mut spots);
        self.draw_note(ctx, frame);
        if let Some(over) = &self.over {
            // Nothing under it takes a click.
            spots.clear();
            frame.rect(Rect::new(0.0, 0.0, W, H), Color::BLACK.with_alpha(0.6));
            match over {
                Over::Menu(at) => self.draw_menu(ctx, frame, &mut spots, *at),
                Over::Card(e, at, sure) => {
                    self.draw_player(ctx, frame, &mut spots, e, *at, *sure);
                }
                Over::Typing(t) => draw_typing(ctx, frame, &mut spots, t),
            }
        }
        *self.spots.borrow_mut() = spots;
        self.draw_footer(ctx, frame);
        let menu = self.flow.menu_progress(ctx.now);
        if self.over.is_none() && menu > 0.3 {
            ui::hold_bar(frame, &ctx.fonts, menu, "Keep holding for the menu");
        }
        ui::quit_hold(frame, ctx, self.flow.quit_progress(ctx.now));
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>, spots: &mut Vec<(Rect, Spot)>) {
        let f = &ctx.fonts;
        let cy = 66.0;
        look::text(
            frame,
            f,
            "Leaderboards",
            MARGIN,
            cy,
            60.0,
            WHITE,
            Align::Left,
        );
        let input = if self.keyboard {
            "Keyboard/controller"
        } else {
            "Dance pad"
        };
        let mut right = W - MARGIN;
        let w = frame.measure_text(f.bold, input, 25.0)[0] + 44.0;
        let r = Rect::new(right - w, cy - 25.0, w, 50.0);
        ui::card(frame, r, 12.0, PANEL.with_alpha(0.88), WHITE, 2.0);
        ui::hint_light(ctx, frame, r);
        let c = mid(r);
        text(frame, f.bold, input, c[0], c[1], 25.0, WHITE, Align::Center);
        spots.push((r, Spot::Input));
        right -= w + 24.0;
        for s in Sort::ALL.into_iter().rev() {
            let w = frame.measure_text(f.bold, s.label(), 25.0)[0] + 44.0;
            let r = Rect::new(right - w, cy - 25.0, w, 50.0);
            if s == self.sort {
                frame.round_rect(r, 10.0, PINK);
            } else {
                frame.round_rect(r, 10.0, PANEL.with_alpha(0.6));
                ui::hint_light(ctx, frame, r);
            }
            let c = mid(r);
            text(
                frame,
                f.bold,
                s.label(),
                c[0],
                c[1],
                25.0,
                WHITE,
                Align::Center,
            );
            spots.push((r, Spot::Sort(s)));
            right -= w + 10.0;
        }
        // A list that isn't whole says so.
        let mut narrow = Vec::new();
        if self.only != Only::All {
            narrow.push(self.only.label().to_string());
        }
        if !self.search.is_empty() {
            narrow.push(format!("Search: {}", self.search));
        }
        if self.speed > 0 {
            narrow.push(SPEEDS[self.speed].1.to_string());
        }
        if self.slow {
            narrow.push("Song below 100%".to_string());
        }
        if !narrow.is_empty() {
            let x = MARGIN + 340.0;
            let s = narrow.join(", ");
            let s = theme::fit_text(frame, f.semi, &s, 25.0, right - x - 20.0);
            text(frame, f.semi, &s, x, cy, 25.0, look::YELLOW, Align::Left);
        }
    }

    /// A picture from the player's own folders in `r`, to its right end.
    fn draw_picture(&self, ctx: &Ctx, frame: &mut Frame<'_>, song: &Song, r: Rect) -> bool {
        let tex = self.picture(ctx, song).and_then(|p| self.pictures.peek(&p));
        let Some((tex, size)) = tex else {
            return false;
        };
        let k = (r.w / size[0].max(1) as f32).min(r.h / size[1].max(1) as f32);
        let w = size[0] as f32 * k;
        let r = Rect::new(r.x + r.w - w, r.y, w, r.h);
        ui::banner_sprite(frame, tex, size, r, 1.0, false);
        true
    }

    fn draw_songs(&self, ctx: &Ctx, frame: &mut Frame<'_>, spots: &mut Vec<(Rect, Spot)>) {
        let f = &ctx.fonts;
        let all = Rect::new(SONGS_X, TOP, SONGS_W, CARD.h + 60.0);
        spots.push((all, Spot::Songs));
        if self.songs.is_empty() {
            let shown = ctx.online.shown_list(&self.list_query(1));
            let why = match shown {
                _ if self.needs_account(ctx) => {
                    "Sign in to see your scores: hold Start and choose Online account."
                }
                None => "Loading",
                Some(Err(e)) => e,
                Some(Ok(_)) if !self.search.is_empty() => "No song or artist with that name.",
                Some(Ok(_)) if self.only != Only::All => {
                    "No songs like that. Hold Start to see all songs."
                }
                Some(Ok(_)) if self.sort == Sort::Mine => {
                    "No scores yet. Songs you finish from now on show here."
                }
                Some(Ok(_)) => "Nobody has a score here yet.",
            };
            let r = Rect::new(all.x, all.y, all.w, 160.0);
            ui::card(frame, r, 12.0, PANEL.with_alpha(0.9), QUIET_EDGE, 2.0);
            return centered(ctx, frame, r, why);
        }
        let (first, end) = self.window();
        let mut y = TOP;
        for i in first..end {
            let song = &self.songs[i];
            let on = i == self.sel;
            let (h, w) = if on {
                (CHOSEN_H, SONGS_W)
            } else {
                (SONG_H, SONGS_W * 0.96)
            };
            let r = Rect::new(SONGS_X + SONGS_W - w, y, w, h);
            let hot = hit(ctx.pointer.pos, r) && self.over.is_none();
            if on {
                ui::card(frame, r, 12.0, CHOSEN.with_alpha(0.94), EDGE, 3.0);
            } else {
                let edge = if hot { WHITE } else { QUIET_EDGE };
                ui::card(frame, r, 12.0, PANEL.with_alpha(0.9), edge, 2.0);
            }
            spots.push((r, Spot::Song(i)));
            let cy = r.y + h * 0.5;
            let picture = Rect::new(r.x + w - PICTURE_W - 8.0, r.y + 6.0, PICTURE_W, h - 12.0);
            let shown = self.draw_picture(ctx, frame, song, picture);
            let rank = self.rank(ctx, song);
            if let Some(rank) = rank {
                let ink = if rank <= 3 { look::YELLOW } else { WHITE };
                let x = picture.x - PLACE_W * 0.5 - 6.0;
                look::text(frame, f, &ordinal(rank), x, cy, 42.0, ink, Align::Center);
            }
            let x = r.x + 24.0;
            // The words go as far as nothing else is there.
            let end = match (rank, shown) {
                (Some(_), _) => picture.x - PLACE_W,
                (None, true) => picture.x,
                (None, false) => r.x + r.w,
            };
            let room = end - 16.0 - x;
            let title = theme::fit_text(frame, f.bold, &song.title, 29.0, room);
            text(
                frame,
                f.bold,
                &title,
                x,
                cy - 17.0,
                29.0,
                WHITE,
                Align::Left,
            );
            let l = &song.level;
            let level = format!("{} {}", l.name, l.meter);
            let ink = theme::difficulty_color(l.difficulty);
            text(frame, f.bold, &level, x, cy + 20.0, 23.0, ink, Align::Left);
            let mut x = x + frame.measure_text(f.bold, &level, 23.0)[0];
            // Which version, before the name: a long name gets cut off, not this.
            if !l.version.is_empty() {
                let day = format!(" \u{b7} {}", l.version);
                text(frame, f.medium, &day, x, cy + 20.0, 22.0, ink, Align::Left);
                x += frame.measure_text(f.medium, &day, 22.0)[0];
            }
            let x = x + 16.0;
            let more = about(song, self.sort, self.scoring);
            let more = theme::fit_text(frame, f.medium, &more, 22.0, room + r.x + 24.0 - x);
            text(
                frame,
                f.medium,
                &more,
                x,
                cy + 20.0,
                22.0,
                soft(),
                Align::Left,
            );
            y += h + SONG_GAP;
        }
    }

    /// The player's place on the level a row is about.
    fn rank(&self, ctx: &Ctx, song: &Song) -> Option<u32> {
        let known = || {
            ctx.online
                .place(self.profile(), self.keyboard, &song.level.steps)
        };
        let itg = self.scoring == Scoring::Itg;
        song.rank
            .or_else(|| known().filter(|_| itg).map(|p| p.rank))
    }

    fn draw_card(&self, ctx: &Ctx, frame: &mut Frame<'_>, spots: &mut Vec<(Rect, Spot)>) {
        let f = &ctx.fonts;
        frame.round_rect(CARD, 16.0, PANEL.with_alpha(0.92));
        let Some(song) = self.song() else {
            return centered(ctx, frame, CARD, "Choose a song to see its scores.");
        };
        let x = CARD.x + 26.0;
        let w = CARD.w - 52.0;
        let picture = Rect::new(x + w - 200.0, TOP + 18.0, 200.0, 78.0);
        let shown = self.draw_picture(ctx, frame, song, picture);
        let room = if shown { w - 220.0 } else { w };
        // The title in full, on two lines if it needs them.
        let mut px = 40.0;
        let mut lines = ui::wrap(frame, f.xbold, &song.title, px, room);
        if lines.len() > 1 {
            px = 29.0;
            lines = ui::wrap(frame, f.xbold, &song.title, px, room);
        }
        let two = lines.len() > 1;
        if lines.len() > 2 {
            lines[1] = theme::fit_text(frame, f.xbold, &lines[1..].join(" "), px, room);
            lines.truncate(2);
        }
        let mut cy = TOP + if two { 32.0 } else { 40.0 };
        for l in &lines {
            text(frame, f.xbold, l, x, cy, px, WHITE, Align::Left);
            cy += 32.0;
        }
        // The chosen level's, once the server told; the row's until then.
        let version = match self.board(ctx) {
            Some(Ok(b)) => &b.version,
            _ => &song.level.version,
        };
        let artist = with_version(&song.artist, version);
        let artist = theme::fit_text(frame, f.medium, &artist, 23.0, room);
        let cy = TOP + if two { 94.0 } else { 80.0 };
        text(frame, f.medium, &artist, x, cy, 23.0, soft(), Align::Left);

        self.draw_levels(ctx, frame, spots, Rect::new(x, TOP + 114.0, w, 66.0));

        let board = self.board(ctx);
        let known = board.and_then(|b| b.as_ref().ok());
        let mut tx = x;
        for (only, name) in [(false, "Everyone"), (true, "Friends")] {
            let n = known.map(|b| if only { b.friends } else { b.total });
            let n = n.map(|n| thousands(n.into())).unwrap_or_default();
            let nw = frame.measure_text(f.bold, name, 24.0)[0];
            let w = nw + frame.measure_text(f.medium, &n, 24.0)[0] + 50.0;
            let r = Rect::new(tx, TOP + 192.0, w, 42.0);
            let back = if only == self.friends {
                PINK
            } else {
                Color::hex(0x242424)
            };
            frame.round_rect(r, 8.0, back);
            let cy = r.y + r.h * 0.5;
            text(frame, f.bold, name, tx + 20.0, cy, 24.0, WHITE, Align::Left);
            let at = tx + 30.0 + nw;
            text(frame, f.medium, &n, at, cy, 24.0, WHITE, Align::Left);
            spots.push((r, Spot::Everyone(!only)));
            tx += w + 10.0;
        }
        let mut right = x + w;
        for s in Scoring::OFFERED.into_iter().rev() {
            let w = frame.measure_text(f.bold, s.label(), 24.0)[0] + 32.0;
            let r = Rect::new(right - w, TOP + 192.0, w, 42.0);
            let back = if s == self.scoring {
                PINK
            } else {
                Color::hex(0x242424)
            };
            frame.round_rect(r, 8.0, back);
            let [cx, cy] = mid(r);
            text(frame, f.bold, s.label(), cx, cy, 24.0, WHITE, Align::Center);
            spots.push((r, Spot::Scoring(s)));
            right -= w + 8.0;
        }

        let list = Rect::new(CARD.x + 10.0, LIST_Y, CARD.w - 20.0, LINE_H * LINES as f32);
        spots.push((list, Spot::Scores));
        let why = match board {
            None => "Loading",
            Some(Err(e)) => e,
            Some(Ok(b)) if !b.top.is_empty() => "",
            Some(Ok(_)) if self.friends && ctx.online.account(self.profile()).is_none() => {
                "Sign in to have friends here: hold Start and choose Online account."
            }
            Some(Ok(_)) if self.friends => "None of your friends has a score here yet.",
            Some(Ok(_)) => "No scores yet. Be the first!",
        };
        if !why.is_empty() {
            return centered(ctx, frame, list, why);
        }
        let lines = self.lines(ctx);
        let kept = kept(&lines);
        // Browsing songs, the best ten show.
        let line = if self.scores { self.line } else { 0 };
        for (i, at) in layout(lines.len(), &kept, line) {
            let r = Rect::new(list.x, list.y + at as f32 * LINE_H, list.w, LINE_H);
            let on = self.scores && i == self.line;
            draw_line(ctx, frame, r, lines[i], self.scoring, on);
            spots.push((r, Spot::Line(i)));
        }
    }

    fn draw_levels(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        spots: &mut Vec<(Rect, Spot)>,
        r: Rect,
    ) {
        let f = &ctx.fonts;
        // A song with more levels than fit shows those around the chosen one.
        const MOST: usize = 7;
        let n = self.levels.len();
        let first = self.level.saturating_sub(MOST / 2);
        let first = first.min(n.saturating_sub(MOST));
        let shown = n.min(MOST);
        let gap = 8.0;
        let w = (r.w - gap * (shown.max(1) - 1) as f32) / shown.max(1) as f32;
        let w = w.min(220.0);
        for (k, l) in self.levels.iter().skip(first).take(MOST).enumerate() {
            let i = first + k;
            let b = Rect::new(r.x + k as f32 * (w + gap), r.y, w, r.h);
            let color = theme::difficulty_color(l.difficulty);
            let (back, ink) = if i == self.level {
                (color, ui::text_on(color, 0.4))
            } else {
                (Color::hex(0x1D1D24), color)
            };
            frame.round_rect(b, 8.0, back);
            let cx = b.x + w * 0.5;
            // Two of the same name say which version they are, below the number.
            let up = if l.version.is_empty() { 0.0 } else { 1.0 };
            if up > 0.0 {
                // "20270101_0527" on a narrow tile: the year goes first.
                let wide = frame.measure_text(f.medium, &l.version, 15.0)[0] > w - 6.0;
                let day = l.version.get(4..).filter(|_| wide);
                let day = day.unwrap_or(&l.version);
                let day = theme::fit_text(frame, f.medium, day, 15.0, w - 6.0);
                let y = b.y + 55.0;
                text(frame, f.medium, &day, cx, y, 15.0, ink, Align::Center);
            }
            let name = theme::fit_text(frame, f.semi, &l.name, 19.0, w - 10.0);
            text(
                frame,
                f.semi,
                &name,
                cx,
                b.y + 19.0 - 5.0 * up,
                19.0,
                ink,
                Align::Center,
            );
            let meter = l.meter.to_string();
            text(
                frame,
                f.xbold,
                &meter,
                cx,
                b.y + 45.0 - 10.0 * up,
                29.0 - 3.0 * up,
                ink,
                Align::Center,
            );
            spots.push((b, Spot::Level(i)));
        }
    }

    /// What was just done, or how to get on the leaderboards.
    fn draw_note(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let account = ctx.online.account(self.profile());
        let (note, ink) = match &ctx.online.note {
            Some(n) => (n.as_str(), look::YELLOW),
            None if self.profiles.is_empty() => return,
            None if account.is_none() => (
                "Want to be on here? Hold Start and choose Online account.",
                WHITE,
            ),
            None if account.is_some_and(|a| !a.ranks()) => (
                "Your scores aren't on the leaderboards. Hold Start and choose Online account to join.",
                WHITE,
            ),
            None => return,
        };
        let r = Rect::new(CARD.x, CARD.y + CARD.h + 10.0, CARD.w, 58.0);
        frame.round_rect(r, 12.0, PANEL.with_alpha(0.92));
        let lines = ui::wrap(frame, f.medium, note, 20.0, r.w - 40.0);
        let n = lines.len().min(2);
        let mut cy = r.y + r.h * 0.5 - (n as f32 - 1.0) * 12.0;
        for l in lines.iter().take(2) {
            text(frame, f.medium, l, r.x + 20.0, cy, 20.0, ink, Align::Left);
            cy += 24.0;
        }
    }

    /// A menu row's name, its value, and whether Left/Right change it.
    fn item(&self, ctx: &Ctx, item: Item) -> (&'static str, String, bool) {
        match item {
            Item::Play => ("Play this song", String::new(), false),
            Item::List => ("List", self.sort.label().into(), true),
            Item::Only => ("Songs", self.only.label().into(), true),
            Item::Who => {
                let v = if self.friends { "Friends" } else { "Everyone" };
                ("Scores of", v.into(), true)
            }
            Item::Scoring => ("Scoring", self.scoring.label().into(), true),
            Item::Input => {
                let v = if self.keyboard {
                    "Keyboard/controller"
                } else {
                    "Dance pad"
                };
                ("Played on", v.into(), true)
            }
            Item::Speed => ("Arrow speed", SPEEDS[self.speed].1.into(), true),
            Item::SongSpeed => {
                let v = if self.slow {
                    "Below 100%"
                } else {
                    "100% and faster"
                };
                ("Song speed", v.into(), true)
            }
            Item::Player => ("Player", self.profile().into(), true),
            Item::Search => ("Search", self.search.clone(), false),
            Item::AddFriend => ("Add a friend by name", String::new(), false),
            Item::Account => {
                let v = match ctx.online.account(self.profile()) {
                    None => "Not signed in".into(),
                    Some(a) if !a.on => "Off".into(),
                    Some(a) => a.name.clone(),
                };
                ("Online account", v, false)
            }
        }
    }

    fn draw_menu(&self, ctx: &Ctx, frame: &mut Frame<'_>, spots: &mut Vec<(Rect, Spot)>, at: Item) {
        let rows: Vec<Row> = self
            .items(ctx)
            .into_iter()
            .map(|i| {
                let (name, value, turns) = self.item(ctx, i);
                Row {
                    name: name.into(),
                    value,
                    turns,
                    on: i == at,
                    spot: Spot::Item(i),
                }
            })
            .collect();
        draw_rows(ctx, frame, spots, "Leaderboards", &[], &rows);
    }

    fn draw_player(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        spots: &mut Vec<(Rect, Spot)>,
        e: &Entry,
        at: Deed,
        sure: bool,
    ) {
        let rate = e.rate.map(|r| format!(", song at {:.0}%", r * 100.0));
        let mut about = vec![format!(
            "{}, {}, {}. Arrow speed {}{}",
            ordinal(e.rank),
            score_text(self.scoring, e.score),
            if e.full_combo {
                format!("{} with a full combo", e.grade)
            } else {
                e.grade.clone()
            },
            e.speed,
            rate.unwrap_or_default(),
        )];
        let deeds = self.deeds(ctx, e);
        if deeds.contains(&Deed::Friend) {
            about.push(format!(
                "Friends always show in your lists. {} isn't told.",
                e.name
            ));
        }
        let rows: Vec<Row> = deeds
            .into_iter()
            .map(|d| Row {
                name: match d {
                    Deed::Friend if e.friend => "Remove friend",
                    Deed::Friend => "Add friend",
                    Deed::SignIn => "Sign in to add friends",
                    Deed::Result => "See this result on the website",
                    Deed::Report => "Report this name",
                }
                .into(),
                value: if d == Deed::Report && sure && at == d {
                    "Press Start again".into()
                } else {
                    String::new()
                },
                turns: false,
                on: d == at,
                spot: Spot::Deed(d),
            })
            .collect();
        draw_rows(ctx, frame, spots, &e.name, &about, &rows);
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let start = Cap::Text("START");
        let back = Cap::Text("BACK");
        let items: Vec<(Cap<'_>, bool, &str)> = match &self.over {
            Some(Over::Typing(t)) => vec![
                (Cap::LeftRight, false, "Letter"),
                (Cap::UpDown, false, "Row"),
                (start, true, "Type"),
                (
                    back,
                    false,
                    match t.what {
                        Asked::Search => "Keep the old search",
                        Asked::Friend => "Cancel",
                    },
                ),
            ],
            Some(Over::Menu(at)) => {
                let mut v = vec![(Cap::UpDown, false, "Choose")];
                if self.item(ctx, *at).2 {
                    v.push((Cap::LeftRight, false, "Change"));
                }
                v.extend([(start, true, "Select"), (back, false, "Close")]);
                v
            }
            Some(Over::Card(..)) => vec![
                (Cap::UpDown, false, "Choose"),
                (start, true, "Select"),
                (back, false, "Close"),
            ],
            None if self.scores => vec![
                (Cap::UpDown, false, "Player"),
                (Cap::LeftRight, false, "10 up or down"),
                (start, true, "Add friend, see the result"),
                (back, false, "Songs"),
            ],
            None => vec![
                (Cap::LeftRight, false, "Song"),
                (Cap::UpDown, false, "Level"),
                (start, true, "Open the scores"),
                (
                    Cap::Text("HOLD START"),
                    false,
                    "My Scores, scoring, search, play",
                ),
                (back, false, "Song menu"),
            ],
        };
        let foot = Rect::new(0.0, H - 66.0, W, 66.0);
        frame.rect(foot, look::NEAR_BLACK.with_alpha(0.8));
        let mut x = MARGIN;
        for i in items {
            x = ui::key_hint(ctx, frame, &look::HINTS, x, H - 33.0, i) + 40.0;
        }
    }
}

/// What a row says after its level.
fn about(song: &Song, sort: Sort, scoring: Scoring) -> String {
    let players = match song.players {
        0 => String::new(),
        1 => "1 player".into(),
        n => format!("{} players", thousands(n.into())),
    };
    match (sort, &song.by, song.mine) {
        (Sort::Latest, Some((name, score)), _) => {
            format!("{} by {name}", score_text(scoring, *score))
        }
        (Sort::Mine, _, Some(mine)) => format!("{}, {players}", score_text(scoring, mine)),
        _ if song.players == 0 => song.artist.clone(),
        _ => players,
    }
}

/// A level that is there with other steps too says which version it is.
fn with_version(words: &str, version: &str) -> String {
    match version {
        "" => words.into(),
        v => format!("{words} \u{b7} version {v}"),
    }
}

fn draw_line(ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, e: &Entry, scoring: Scoring, on: bool) {
    let f = &ctx.fonts;
    let (back, ink) = match (e.me, e.friend) {
        (true, _) => (YOU_BACK, YOU),
        (_, true) => (FRIEND_BACK, FRIEND),
        _ => (LINE_BACK, WHITE),
    };
    if on {
        ui::card(frame, r, 0.0, CHOSEN_LINE, EDGE, 2.0);
    } else {
        frame.rect(r, back);
        frame.rect(Rect::new(r.x, r.y, r.w, 1.0), Color::hex(0x2C2C34));
        ui::hint_light(ctx, frame, r);
    }
    let cy = r.y + r.h * 0.5;
    let rank = thousands(e.rank.into());
    let gold = if e.rank <= 3 { look::YELLOW } else { soft() };
    look::text(frame, f, &rank, r.x + 74.0, cy, 32.0, gold, Align::Right);
    if e.friend {
        person(frame, [r.x + 104.0, cy], FRIEND);
    }
    let right = r.x + r.w - 16.0;
    let score = score_text(scoring, e.score);
    text(frame, f.bold, &score, right, cy, 25.0, WHITE, Align::Right);
    let grade = right - 178.0;
    // ITG's stars aren't in the display font.
    let (font, px) = if e.grade.contains('\u{2605}') {
        (f.heavy, 21.0)
    } else {
        (f.display, 32.0)
    };
    let w = frame.measure_text(font, &e.grade, px)[0];
    let colors = [
        (0.0, Color::hex(0xFF2BA6)),
        (0.5, Color::hex(0x9B5CFF)),
        (1.0, Color::hex(0x3FD4E8)),
    ];
    ui::gradient_label(frame, font, &e.grade, grade - w * 0.5, cy, px, 0.0, &colors);
    let mut end = grade - 50.0;
    if e.full_combo {
        text(
            frame,
            f.bold,
            "FC",
            end,
            cy,
            20.0,
            look::YELLOW,
            Align::Right,
        );
        end -= 40.0;
    }
    let x = r.x + 130.0;
    let name = if e.me { "You" } else { &e.name };
    let name = theme::fit_text(frame, f.semi, name, 25.0, end - x);
    text(frame, f.semi, &name, x, cy, 25.0, ink, Align::Left);
}

/// A head and shoulders: a friend.
fn person(frame: &mut Frame<'_>, [x, cy]: [f32; 2], color: Color) {
    frame.round_rect(Rect::new(x - 5.5, cy - 12.0, 11.0, 11.0), 5.5, color);
    frame.round_rect(Rect::new(x - 10.0, cy + 1.0, 20.0, 11.0), 5.5, color);
}

/// Why there is nothing in `r`.
fn centered(ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, why: &str) {
    let font = ctx.fonts.medium;
    let lines = ui::wrap(frame, font, why, 25.0, r.w - 80.0);
    let [x, y] = mid(r);
    let mut cy = y - 17.0 * (lines.len() as f32 - 1.0);
    for l in lines {
        text(frame, font, &l, x, cy, 25.0, soft(), Align::Center);
        cy += 34.0;
    }
}

struct Row {
    name: String,
    value: String,
    /// Left and Right change it.
    turns: bool,
    on: bool,
    spot: Spot,
}

/// A card in the middle with things to choose from.
fn draw_rows(
    ctx: &Ctx,
    frame: &mut Frame<'_>,
    spots: &mut Vec<(Rect, Spot)>,
    title: &str,
    about: &[String],
    rows: &[Row],
) {
    const ROW_H: f32 = 62.0;
    let f = &ctx.fonts;
    let w = 860.0;
    let mut said = Vec::new();
    for a in about {
        said.extend(ui::wrap(frame, f.medium, a, 23.0, w - 72.0));
    }
    let head = 96.0 + 32.0 * said.len() as f32;
    let h = head + ROW_H * rows.len() as f32 + 24.0;
    let r = Rect::new((W - w) * 0.5, (H - h) * 0.5, w, h);
    ui::card(frame, r, 18.0, PANEL.with_alpha(0.98), pal().accent, 3.0);
    let (_, name) = look::fit(frame, f, title, &[46.0], w - 72.0);
    let (x, y) = (r.x + 36.0, r.y + 48.0);
    look::text(frame, f, &name, x, y, 46.0, WHITE, Align::Left);
    let mut cy = r.y + 96.0;
    for l in &said {
        text(frame, f.medium, l, x, cy, 23.0, soft(), Align::Left);
        cy += 32.0;
    }
    for (i, row) in rows.iter().enumerate() {
        let y = r.y + head + i as f32 * ROW_H;
        let b = Rect::new(r.x + 16.0, y, w - 32.0, ROW_H - 6.0);
        let cy = b.y + b.h * 0.5;
        if row.on {
            frame.round_rect(b, 12.0, pal().accent);
        } else if hit(ctx.pointer.pos, b) {
            frame.round_rect(b, 12.0, WHITE.with_alpha(0.1));
        }
        text(
            frame,
            f.semi,
            &row.name,
            b.x + 20.0,
            cy,
            25.0,
            WHITE,
            Align::Left,
        );
        let mut right = b.x + b.w - 20.0;
        let turns = row.turns && row.on;
        if turns {
            ui::tri(frame, [right - 8.0, cy], 20.0, Dir::Right, WHITE);
            right -= 30.0;
        }
        let used = frame.measure_text(f.semi, &row.name, 25.0)[0];
        let value = theme::fit_text(frame, f.medium, &row.value, 24.0, b.w - used - 110.0);
        let ink = if row.on { WHITE } else { soft() };
        text(frame, f.medium, &value, right, cy, 24.0, ink, Align::Right);
        if turns {
            let vw = frame.measure_text(f.medium, &value, 24.0)[0];
            let x = right - vw - 22.0;
            ui::tri(frame, [x, cy], 20.0, Dir::Left, WHITE);
            // The rest of the row is the next one.
            let less = Rect::new(x - 26.0, b.y, 44.0, b.h);
            ctx.hints.add(less, crate::hints::Press::Tap(Action::Left));
        }
        spots.push((b, row.spot));
    }
}

fn draw_typing(ctx: &Ctx, frame: &mut Frame<'_>, spots: &mut Vec<(Rect, Spot)>, t: &Typing) {
    let f = &ctx.fonts;
    let w = 1000.0;
    let h = KEYS_H + 190.0;
    let r = Rect::new((W - w) * 0.5, (H - h) * 0.5, w, h);
    ui::card(frame, r, 18.0, PANEL.with_alpha(0.98), pal().accent, 3.0);
    let (title, hint) = match t.what {
        Asked::Search => ("Search", "A song or an artist"),
        Asked::Friend => ("Add a friend", "Their name on the leaderboards"),
    };
    let x = r.x + 36.0;
    look::text(frame, f, title, x, r.y + 46.0, 46.0, WHITE, Align::Left);
    let field = Rect::new(x, r.y + 90.0, w - 72.0, 70.0);
    ui::card(frame, field, 10.0, Color::BLACK, QUIET_EDGE, 2.0);
    let (x, cy) = (field.x + 20.0, field.y + 35.0);
    if t.text.is_empty() {
        text(frame, f.medium, hint, x, cy, 28.0, soft(), Align::Left);
    } else {
        text(frame, f.semi, &t.text, x, cy, 32.0, WHITE, Align::Left);
        let end = x + frame.measure_text(f.semi, &t.text, 32.0)[0] + 5.0;
        frame.rect(Rect::new(end, cy - 20.0, 3.0, 40.0), pal().accent);
    }
    let keys = Rect::new(r.x + 20.0, r.y + 172.0, w - 40.0, KEYS_H);
    let keys = draw_keys(ctx, frame, keys, t.grid);
    spots.extend(keys.into_iter().map(|(r, k)| (r, Spot::Key(k))));
}
