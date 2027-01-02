//! The online leaderboards (docs/ONLINE.md "Online leaderboards screen"), laid
//! out like the song wheel, as Lee picked it for the game and the website
//! (Dec 28): on the right the songs, on the left the chosen song with its
//! levels and ten players of its ranking. The player's own score and the
//! nearest friends stay in view while the ranking scrolls.
//!
//! All of it works on a dance pad: the arrows go through songs and levels,
//! Start goes to the scores, and holding Start opens everything else.
//! Pictures come from the player's own song folders, never from the server.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use stepcraft_config::bindings::Action;
use stepcraft_config::Scoring;
use stepcraft_gameplay::flow::FlowConfig;
use stepcraft_gameplay::{ChartStyle, FlowCommand, FlowController, Screen as FlowScreen};
use stepcraft_render::{Rect, Renderer};

use super::online::Target;
use super::wheel::menu::{Key, KeyGrid, HOLD};
use super::wheel::style_name;
use super::Next;
use crate::app::{Ctx, Input, TextKey};
use crate::images::{Decode, ImageLoader, Job, TextureCache};
use crate::library::SongMeta;
use crate::online::lists::{Level, ListQuery, Only, Song, Sort, LAST_PAGE};
use crate::online::{Board, Entry, Query};

mod draw;

/// Speed filters: what the server calls them, and their names here.
const SPEEDS: [(&str, &str); 3] = [("any", "Any"), ("x", "Multipliers only"), ("1x", "1X only")];
/// Songs on screen at once.
const SONGS: usize = 9;
/// Lines of the ranking on screen: ten players, and the three kept in view.
const LINES: usize = 13;
/// The next page is asked for this many songs before the end.
const AHEAD: usize = 12;
/// A song rests this long before its ranking is asked for.
const REST: f64 = 0.25;
/// Held arrows: the first repeat after, then every.
const REPEAT_DELAY: f64 = 0.40;
const REPEAT_EVERY: f64 = 0.09;
/// The longest search or name.
const TEXT_MAX: usize = 32;

/// Opens the leaderboards from the wheel. Something that has to be answered
/// first, right after signing in, comes before them.
pub fn opens(ctx: &Ctx, target: Option<Box<Target>>) -> Next {
    let open = ctx.session.iter().flat_map(|s| s.names()).any(|name| {
        let a = ctx.online.account(name);
        a.is_some_and(|a| a.ranked.is_none()) || ctx.online.question(name).is_some()
    });
    if open {
        Next::Online(target)
    } else {
        Next::Leaderboards(target)
    }
}

/// A row of the menu that holding Start opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Play,
    List,
    Only,
    Who,
    Scoring,
    Input,
    Speed,
    SongSpeed,
    Player,
    Search,
    AddFriend,
    Account,
}

/// What can be done with one player of the ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deed {
    Friend,
    /// Friends need an account.
    SignIn,
    Result,
    Report,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Search,
    Friend,
}

#[derive(Debug, Clone)]
struct Typing {
    what: Asked,
    text: String,
    grid: KeyGrid,
}

#[derive(Debug, Clone)]
enum Over {
    Menu(Item),
    /// One player of the ranking, and whether Start was pressed once on what
    /// wants it twice.
    Card(Box<Entry>, Deed, bool),
    Typing(Typing),
}

/// Something the mouse can press.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Spot {
    Song(usize),
    Level(usize),
    Everyone(bool),
    Scoring(Scoring),
    Line(usize),
    Sort(Sort),
    Input,
    Item(Item),
    Deed(Deed),
    Key(Key),
    /// The songs or the ranking, for the scroll wheel.
    Songs,
    Scores,
}

#[derive(Clone, Copy)]
struct Repeat {
    player: u8,
    action: Action,
    next: f64,
}

pub struct LeaderboardsScreen {
    target: Option<Target>,
    /// The wheel's song, first in the list until another list is chosen.
    here: Option<Song>,
    profiles: Vec<String>,
    who: usize,
    keyboard: bool,
    speed: usize,
    slow: bool,
    friends: bool,
    /// The rankings go by ITG's percent until another one is chosen here,
    /// whatever the game shows (Lee, Jan 1 2027).
    scoring: Scoring,
    sort: Sort,
    only: Only,
    search: String,
    /// How many pages of the list are wanted.
    pages: u32,
    songs: Vec<Song>,
    /// The state of the list `songs` was made from.
    songs_of: Option<u32>,
    /// The same rows are on their way by another scoring: those here stay
    /// until then, so that the chosen one stays chosen.
    rows_stay: bool,
    sel: usize,
    /// The levels of the chosen song, and which one is shown.
    levels: Vec<Level>,
    level: usize,
    /// Since when this level is chosen.
    since: f64,
    /// The arrows move in the ranking, not in the songs.
    scores: bool,
    line: usize,
    over: Option<Over>,
    /// The songs here by steps hash.
    library: HashMap<String, Vec<usize>>,
    library_gen: u64,
    loader: ImageLoader<PathBuf>,
    pictures: TextureCache<PathBuf>,
    repeat: Option<Repeat>,
    flow: FlowController,
    spots: RefCell<Vec<(Rect, Spot)>>,
}

impl LeaderboardsScreen {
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
        let mut s = LeaderboardsScreen {
            here: target.as_ref().and_then(of_wheel),
            target,
            profiles,
            who: 0,
            keyboard: false,
            speed: 0,
            slow: false,
            friends: false,
            scoring: ctx.online.scoring,
            sort: Sort::default(),
            only: Only::default(),
            search: String::new(),
            pages: 1,
            songs: Vec::new(),
            songs_of: None,
            rows_stay: false,
            sel: 0,
            levels: Vec::new(),
            level: 0,
            since: f64::MIN,
            scores: false,
            line: 0,
            over: None,
            library: HashMap::new(),
            library_gen: 0,
            loader: ImageLoader::new(2),
            pictures: TextureCache::new(48),
            repeat: None,
            flow: FlowController::new(FlowConfig {
                hold_menu_seconds: HOLD,
                ..FlowConfig::default()
            }),
            spots: RefCell::default(),
        };
        ctx.online.note = None;
        s.index(ctx);
        s.whose(ctx);
        s.new_list(ctx);
        s.since = f64::MIN;
        s
    }

    fn profile(&self) -> &str {
        self.profiles.get(self.who).map_or("", String::as_str)
    }

    /// The leaderboards open on what the profile plays on.
    fn whose(&mut self, ctx: &Ctx) {
        if let Some(l) = ctx.store.launchers().get(self.profile()) {
            self.keyboard = crate::skill::on_keyboard(l);
        }
    }

    fn index(&mut self, ctx: &Ctx) {
        self.library.clear();
        self.library_gen = ctx.library_gen;
        for (i, m) in ctx.library.songs.iter().enumerate() {
            for s in m.steps.iter().filter(|s| !s.is_empty()) {
                let all = self.library.entry(s.clone()).or_default();
                if all.last() != Some(&i) {
                    all.push(i);
                }
            }
        }
    }

    /// This song in the player's own folders. Where several songs have the
    /// same steps, the one with the same title.
    fn own<'a>(&self, ctx: &'a Ctx, song: &Song) -> Option<&'a SongMeta> {
        let all = self.library.get(&song.level.steps)?;
        let metas = || all.iter().filter_map(|i| ctx.library.songs.get(*i));
        let title = song.title.to_lowercase();
        metas()
            .find(|m| m.summary.title.to_lowercase() == title)
            .or_else(|| metas().next())
    }

    // ---- the songs -------------------------------------------------------------

    fn list_query(&self, page: u32) -> ListQuery {
        ListQuery {
            sort: self.sort,
            only: self.only,
            keyboard: self.keyboard,
            scoring: self.scoring,
            search: self.search.clone(),
            page,
            profile: self.profile().to_string(),
        }
    }

    /// My Scores are only there for who is on the leaderboards.
    fn needs_account(&self, ctx: &Ctx) -> bool {
        self.sort == Sort::Mine && ctx.online.account(self.profile()).is_none()
    }

    /// Another list: from its start, and as it is now.
    fn new_list(&mut self, ctx: &mut Ctx) {
        self.pages = 1;
        self.sel = 0;
        self.songs_of = None;
        self.rows_stay = false;
        self.scores = false;
        if !self.needs_account(ctx) {
            ctx.online.list(&self.list_query(1), ctx.now);
        }
        self.fill(ctx);
        self.new_song(ctx);
    }

    /// Takes the pages that came in, and asks for those still missing. Known
    /// pages stay as they are, so that the list doesn't move under the player.
    fn fill(&mut self, ctx: &mut Ctx) {
        if self.needs_account(ctx) {
            self.songs.clear();
            return;
        }
        self.rows_stay &= (1..=self.pages).any(|page| {
            let q = self.list_query(page);
            ctx.online.shown_list(&q).is_none()
        });
        if !self.rows_stay && self.songs_of != Some(ctx.online.lists_seen) {
            self.songs_of = Some(ctx.online.lists_seen);
            self.songs.clear();
            self.songs.extend(self.here.clone());
            for page in 1..=self.pages {
                let q = self.list_query(page);
                match ctx.online.shown_list(&q) {
                    Some(Ok(p)) => self.songs.extend(p.songs.iter().cloned()),
                    _ => break,
                }
            }
        }
        let last = self.list_query(self.pages);
        match ctx.online.shown_list(&last) {
            Some(Ok(p)) => {
                if p.more && self.pages < LAST_PAGE && self.sel + AHEAD > self.songs.len() {
                    self.pages += 1;
                    self.songs_of = None;
                    ctx.online.list(&self.list_query(self.pages), ctx.now);
                }
            }
            _ => {
                for page in 1..=self.pages {
                    let q = self.list_query(page);
                    if !matches!(ctx.online.shown_list(&q), Some(Ok(_))) {
                        ctx.online.list(&q, ctx.now);
                    }
                }
            }
        }
    }

    fn song(&self) -> Option<&Song> {
        self.songs.get(self.sel)
    }

    /// Another song is chosen: on the level its row is about.
    fn new_song(&mut self, ctx: &Ctx) {
        let Some(song) = self.song().cloned() else {
            self.levels.clear();
            return;
        };
        self.levels = match self.own(ctx, &song) {
            Some(m) => levels_of(m, &song.level.style),
            None => Vec::new(),
        };
        let at = self.levels.iter().position(|l| l.steps == song.level.steps);
        self.level = at.unwrap_or(0);
        if at.is_none() {
            self.levels = vec![song.level];
        }
        self.new_level(ctx);
    }

    fn new_level(&mut self, ctx: &Ctx) {
        self.line = 0;
        self.since = ctx.now;
    }

    /// The website may know the levels of a song that isn't here.
    fn learn_levels(&mut self, ctx: &Ctx) {
        let Some(song) = self.song().filter(|_| self.levels.len() < 2) else {
            return;
        };
        let Some(Ok(b)) = self.query().and_then(|q| ctx.online.shown_board(&q)) else {
            return;
        };
        let same: Vec<Level> = b
            .levels
            .iter()
            .filter(|l| l.style == song.level.style)
            .cloned()
            .collect();
        if let Some(i) = same.iter().position(|l| l.steps == song.level.steps) {
            self.levels = same;
            self.level = i;
        }
    }

    // ---- the ranking -----------------------------------------------------------

    fn query(&self) -> Option<Query> {
        let steps = &self.levels.get(self.level)?.steps;
        Some(Query {
            steps: steps.clone(),
            keyboard: self.keyboard,
            speed: SPEEDS[self.speed].0,
            slow: self.slow,
            friends: self.friends,
            scoring: self.scoring,
            profile: self.profile().to_string(),
            title: self.song()?.title.clone(),
        })
    }

    fn board<'a>(&self, ctx: &'a Ctx) -> Option<&'a Result<Board, String>> {
        ctx.online.shown_board(&self.query()?)
    }

    /// Everyone in the ranking as far as it is known, best first.
    fn lines<'a>(&self, ctx: &'a Ctx) -> Vec<&'a Entry> {
        match self.board(ctx) {
            Some(Ok(b)) => b.top.iter().chain(&b.near).collect(),
            _ => Vec::new(),
        }
    }

    // ---- what the buttons do ---------------------------------------------------

    fn items(&self, ctx: &Ctx) -> Vec<Item> {
        let mut v = Vec::new();
        if self.song().is_some() {
            v.push(Item::Play);
        }
        v.push(Item::List);
        if self.filters(ctx).len() > 1 {
            v.push(Item::Only);
        }
        v.extend([
            Item::Who,
            Item::Scoring,
            Item::Input,
            Item::Speed,
            Item::SongSpeed,
        ]);
        if self.profiles.len() > 1 {
            v.push(Item::Player);
        }
        v.push(Item::Search);
        if ctx.online.account(self.profile()).is_some() {
            v.push(Item::AddFriend);
        }
        if !self.profiles.is_empty() {
            v.push(Item::Account);
        }
        v
    }

    /// The ways to narrow a list down that this player has.
    fn filters(&self, ctx: &Ctx) -> Vec<Only> {
        let mut v = vec![Only::All];
        if let Some(a) = ctx.online.account(self.profile()).filter(|a| a.ranks()) {
            if a.sends_songs() {
                v.push(Only::Mine);
            }
            v.push(Only::Reach);
        }
        v
    }

    fn deeds(&self, ctx: &Ctx, e: &Entry) -> Vec<Deed> {
        let signed_in = ctx.online.account(self.profile()).is_some();
        let mut v = Vec::new();
        if !e.me && signed_in {
            v.push(Deed::Friend);
        } else if !e.me && !self.profiles.is_empty() {
            v.push(Deed::SignIn);
        }
        // A public cabinet opens no browser.
        if e.play > 0 && !ctx.kiosk {
            v.push(Deed::Result);
        }
        if !e.me && signed_in {
            v.push(Deed::Report);
        }
        v
    }

    fn set_sort(&mut self, ctx: &mut Ctx, sort: Sort) {
        self.sort = sort;
        self.here = None;
        self.new_list(ctx);
    }

    /// Ranks by another scoring: the same songs, from the same place.
    fn set_scoring(&mut self, ctx: &mut Ctx, scoring: Scoring) {
        self.scoring = scoring;
        ctx.online.scoring = scoring;
        self.songs_of = None;
        self.rows_stay = true;
        for s in &mut self.songs {
            (s.by, s.mine) = (None, None);
        }
        self.fill(ctx);
        self.new_level(ctx);
    }

    fn change(&mut self, ctx: &mut Ctx, item: Item, by: isize) {
        let turn = |at: usize, n: usize| (at as isize + by).rem_euclid(n.max(1) as isize) as usize;
        match item {
            Item::List => {
                let at = Sort::ALL.iter().position(|s| *s == self.sort);
                self.set_sort(ctx, Sort::ALL[turn(at.unwrap_or(0), Sort::ALL.len())]);
            }
            Item::Only => {
                self.only = step(&self.filters(ctx), self.only, by);
                self.here = None;
                self.new_list(ctx);
            }
            Item::Who => {
                self.friends = !self.friends;
                self.new_level(ctx);
            }
            Item::Scoring => {
                self.set_scoring(ctx, step(&Scoring::OFFERED, self.scoring, by));
            }
            Item::Input => {
                self.keyboard = !self.keyboard;
                self.new_list(ctx);
            }
            Item::Speed => {
                self.speed = turn(self.speed, SPEEDS.len());
                self.new_level(ctx);
            }
            Item::SongSpeed => {
                self.slow = !self.slow;
                self.new_level(ctx);
            }
            Item::Player => {
                self.who = turn(self.who, self.profiles.len());
                self.only = Only::All;
                self.whose(ctx);
                self.new_list(ctx);
            }
            Item::Play | Item::Search | Item::AddFriend | Item::Account => {}
        }
    }

    fn pick(&mut self, ctx: &mut Ctx, item: Item) -> Next {
        match item {
            Item::Play => {
                self.over = None;
                self.play(ctx);
            }
            Item::Search => self.ask(ctx, Asked::Search),
            Item::AddFriend => self.ask(ctx, Asked::Friend),
            Item::Account => return Next::Online(self.target.take().map(Box::new)),
            _ => self.change(ctx, item, 1),
        }
        Next::Stay
    }

    /// Goes to the level on the song wheel, as a link on the website does: it
    /// also says what to do when the song isn't here.
    fn play(&self, ctx: &mut Ctx) {
        let (Some(song), Some(level)) = (self.song(), self.levels.get(self.level)) else {
            return;
        };
        ctx.online.go_to = Some(crate::song_link::Link {
            steps: level.steps.clone(),
            player: None,
            title: Some(song.title.clone()),
        });
    }

    fn act(&mut self, ctx: &mut Ctx, deed: Deed) -> Next {
        let Some(Over::Card(e, at, sure)) = &mut self.over else {
            return Next::Stay;
        };
        *at = deed;
        let e = e.clone();
        match deed {
            Deed::Friend => ctx.online.set_friend(self.profile(), &e.name, !e.friend),
            Deed::SignIn => return Next::Online(self.target.take().map(Box::new)),
            Deed::Result => {
                let url = format!("{}/result/{}", ctx.online.site(), e.play);
                if let Err(err) = sdl3::url::open_url(&url) {
                    log::warn!("can't open {url}: {err}");
                    ctx.online.note = Some(format!("The result is at {url}"));
                }
            }
            // This wants Start twice.
            Deed::Report if !*sure => {
                *sure = true;
                return Next::Stay;
            }
            Deed::Report => ctx.online.report(self.profile(), &e.name),
        }
        self.over = None;
        Next::Stay
    }

    // ---- typing ----------------------------------------------------------------

    fn ask(&mut self, ctx: &mut Ctx, what: Asked) {
        let text = match what {
            Asked::Search => self.search.clone(),
            Asked::Friend => String::new(),
        };
        self.over = Some(Over::Typing(Typing {
            what,
            text,
            grid: KeyGrid::default(),
        }));
        ctx.set_text_input(true);
    }

    fn close(&mut self, ctx: &mut Ctx) {
        if matches!(self.over, Some(Over::Typing(_))) {
            ctx.set_text_input(false);
        }
        self.over = None;
    }

    fn press(&mut self, ctx: &mut Ctx, key: Key) {
        let Some(Over::Typing(t)) = &mut self.over else {
            return;
        };
        let room = t.text.chars().count() < TEXT_MAX;
        match key {
            Key::Char(c) if room => t.text.push(c.to_ascii_lowercase()),
            Key::Space if room && !t.text.is_empty() => t.text.push(' '),
            Key::Char(_) | Key::Space => {}
            Key::Delete => {
                t.text.pop();
            }
            Key::Clear => t.text.clear(),
            Key::Done => self.typed(ctx),
        }
    }

    fn typed(&mut self, ctx: &mut Ctx) {
        let Some(Over::Typing(t)) = self.over.clone() else {
            return;
        };
        self.close(ctx);
        let text = t.text.trim();
        match t.what {
            Asked::Search if text != self.search => {
                self.search = text.to_string();
                self.here = None;
                self.new_list(ctx);
            }
            Asked::Friend if !text.is_empty() => ctx.online.set_friend(self.profile(), text, true),
            _ => {}
        }
    }

    fn type_keys(&mut self, ctx: &mut Ctx) {
        for k in std::mem::take(&mut ctx.text) {
            let Some(Over::Typing(t)) = &mut self.over else {
                return;
            };
            match k {
                TextKey::Char(s) => {
                    for c in s.chars().filter(|c| !c.is_control()) {
                        if t.text.chars().count() < TEXT_MAX {
                            t.text.push(c);
                        }
                    }
                }
                TextKey::Backspace => {
                    t.text.pop();
                }
                TextKey::Left => t.grid.step(Action::Left),
                TextKey::Right => t.grid.step(Action::Right),
                TextKey::Up => t.grid.step(Action::Up),
                TextKey::Down => t.grid.step(Action::Down),
                // The Enter that opened this may still repeat.
                TextKey::Enter if t.text.is_empty() && t.what == Asked::Friend => {}
                TextKey::Enter => self.typed(ctx),
                TextKey::Escape => self.close(ctx),
                _ => {}
            }
        }
    }

    // ---- moving ----------------------------------------------------------------

    fn move_song(&mut self, ctx: &mut Ctx, by: isize) {
        ctx.online.note = None;
        let to = self.sel.saturating_add_signed(by);
        let to = to.min(self.songs.len().saturating_sub(1));
        if to != self.sel {
            self.sel = to;
            self.new_song(ctx);
        }
    }

    fn move_level(&mut self, ctx: &Ctx, by: isize) {
        let to = self.level.saturating_add_signed(by);
        let to = to.min(self.levels.len().saturating_sub(1));
        if to != self.level {
            self.level = to;
            self.new_level(ctx);
        }
    }

    fn move_line(&mut self, ctx: &Ctx, by: isize) {
        let last = self.lines(ctx).len().saturating_sub(1);
        self.line = self.line.saturating_add_signed(by).min(last);
    }

    /// Into the ranking: at the player's own score.
    fn open_scores(&mut self, ctx: &Ctx) {
        let lines = self.lines(ctx);
        if !lines.is_empty() {
            self.line = lines.iter().position(|e| e.me).unwrap_or(0);
            self.scores = true;
        }
    }

    fn open_card(&mut self, ctx: &Ctx) {
        let Some(e) = self.lines(ctx).get(self.line).map(|e| (*e).clone()) else {
            return;
        };
        if let Some(d) = self.deeds(ctx, &e).first() {
            self.over = Some(Over::Card(Box::new(e), *d, false));
        }
    }

    /// An arrow, pressed or held.
    fn arrow(&mut self, ctx: &mut Ctx, a: Action) {
        let by = if matches!(a, Action::Left | Action::Up) {
            -1
        } else {
            1
        };
        let across = matches!(a, Action::Left | Action::Right);
        match &mut self.over {
            Some(Over::Typing(t)) => t.grid.step(a),
            Some(Over::Menu(item)) if across => {
                let item = *item;
                self.change(ctx, item, by);
            }
            Some(Over::Menu(item)) => {
                let at = *item;
                let next = step(&self.items(ctx), at, by);
                self.over = Some(Over::Menu(next));
            }
            Some(Over::Card(e, at, _)) => {
                let (e, at) = (e.clone(), *at);
                let next = step(&self.deeds(ctx, &e), at, by);
                self.over = Some(Over::Card(e, next, false));
            }
            None if self.scores && across => self.move_line(ctx, by * 10),
            None if self.scores => self.move_line(ctx, by),
            None if across => self.move_song(ctx, by),
            None => self.move_level(ctx, by),
        }
    }

    fn start(&mut self, ctx: &mut Ctx) -> Next {
        match &self.over {
            Some(Over::Menu(item)) => {
                let item = *item;
                return self.pick(ctx, item);
            }
            Some(Over::Card(_, deed, _)) => {
                let deed = *deed;
                return self.act(ctx, deed);
            }
            Some(Over::Typing(t)) => {
                let key = t.grid.key();
                self.press(ctx, key);
            }
            None if self.scores => self.open_card(ctx),
            None => self.open_scores(ctx),
        }
        Next::Stay
    }

    fn back(&mut self, ctx: &mut Ctx) -> Next {
        if self.over.is_some() {
            self.close(ctx);
        } else if self.scores {
            self.scores = false;
        } else {
            ctx.online.note = None;
            return Next::Wheel;
        }
        Next::Stay
    }

    fn mouse(&mut self, ctx: &mut Ctx) -> Next {
        let spots = self.spots.borrow().clone();
        let at = |p: [f32; 2]| {
            let mut all = spots.iter().rev();
            all.find(|(r, _)| r.contains(p)).map(|(_, s)| *s)
        };
        ctx.pointer.wheel_x = 0;
        let scroll = ctx.pointer.take_scroll() as isize;
        if scroll != 0 {
            match (&self.over, ctx.pointer.pos.and_then(at)) {
                (Some(Over::Typing(_)), _) => {}
                (Some(_), _) => {
                    let a = if scroll < 0 { Action::Up } else { Action::Down };
                    self.arrow(ctx, a);
                }
                (None, Some(Spot::Scores | Spot::Line(_))) => {
                    self.scores |= !self.lines(ctx).is_empty();
                    self.move_line(ctx, scroll);
                }
                (None, _) => {
                    self.scores = false;
                    self.move_song(ctx, scroll);
                }
            }
        }
        if ctx.pointer.take_right_click() {
            return self.back(ctx);
        }
        let Some(p) = ctx.pointer.take_click() else {
            return Next::Stay;
        };
        let Some(spot) = at(p) else {
            // Beside a card or the menu.
            if self.over.is_some() {
                self.close(ctx);
            }
            return Next::Stay;
        };
        match spot {
            Spot::Song(i) if i == self.sel => self.open_scores(ctx),
            Spot::Song(i) => {
                self.scores = false;
                self.sel = i.min(self.songs.len().saturating_sub(1));
                self.new_song(ctx);
            }
            Spot::Level(i) => {
                self.level = i;
                self.new_level(ctx);
            }
            Spot::Everyone(all) if self.friends == all => self.change(ctx, Item::Who, 1),
            Spot::Scoring(s) if s != self.scoring => self.set_scoring(ctx, s),
            Spot::Line(i) => {
                self.scores = true;
                self.line = i;
                self.open_card(ctx);
            }
            Spot::Sort(s) => self.set_sort(ctx, s),
            Spot::Input => self.change(ctx, Item::Input, 1),
            Spot::Item(i) => {
                self.over = Some(Over::Menu(i));
                return self.pick(ctx, i);
            }
            Spot::Deed(d) => {
                if let Some(Over::Card(_, at, sure)) = &mut self.over {
                    *sure &= *at == d;
                }
                return self.act(ctx, d);
            }
            Spot::Key(k) => self.press(ctx, k),
            Spot::Everyone(_) | Spot::Scoring(_) | Spot::Songs | Spot::Scores => {}
        }
        Next::Stay
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], r: &mut Renderer) -> Next {
        ctx.update_visualizer(r);
        if self.library_gen != ctx.library_gen {
            self.index(ctx);
        }
        self.type_keys(ctx);
        for i in inputs {
            // The same button closes what is open before it leaves.
            let cmd = self
                .flow
                .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time);
            let next = match cmd {
                Some(FlowCommand::QuitGame) => return Next::Quit,
                Some(FlowCommand::Back) => self.back(ctx),
                Some(FlowCommand::PlaySong) => self.start(ctx),
                _ => Next::Stay,
            };
            if !matches!(next, Next::Stay) {
                return next;
            }
            let held = |r: Repeat| r.player == i.player && r.action == i.action;
            if !i.pressed {
                self.repeat = self.repeat.filter(|r| !held(*r));
                continue;
            }
            match i.action {
                Action::Up | Action::Down | Action::Left | Action::Right => {
                    self.arrow(ctx, i.action);
                    self.repeat = Some(Repeat {
                        player: i.player,
                        action: i.action,
                        next: i.time + REPEAT_DELAY,
                    });
                }
                // Over the lists Start waits for its release: held, it opens
                // the menu.
                Action::Start if self.over.is_some() => {
                    self.flow.consume_start(i.player);
                    let next = self.start(ctx);
                    if !matches!(next, Next::Stay) {
                        return next;
                    }
                }
                _ => {}
            }
        }
        match self.flow.update(FlowScreen::Wheel, ctx.now) {
            Some(FlowCommand::QuitGame) => return Next::Quit,
            Some(FlowCommand::OpenMenu) if self.over.is_none() => {
                self.repeat = None;
                self.over = Some(Over::Menu(self.items(ctx)[0]));
            }
            _ => {}
        }
        if let Some(r) = self.repeat.filter(|r| ctx.now >= r.next) {
            self.repeat = Some(Repeat {
                next: r.next.max(ctx.now - REPEAT_EVERY) + REPEAT_EVERY,
                ..r
            });
            if !matches!(self.over, Some(Over::Menu(_) | Over::Card(..))) {
                self.arrow(ctx, r.action);
            }
        }
        let next = self.mouse(ctx);
        if !matches!(next, Next::Stay) {
            return next;
        }
        self.follow(ctx);
        self.load_pictures(ctx, r);
        Next::Stay
    }

    /// Keeps up with what came in from the server.
    fn follow(&mut self, ctx: &mut Ctx) {
        let before = self.song().cloned();
        self.fill(ctx);
        self.sel = self.sel.min(self.songs.len().saturating_sub(1));
        if self.song() != before.as_ref() {
            self.new_song(ctx);
        }
        self.learn_levels(ctx);
        if let Some(q) = self.query() {
            if ctx.now - self.since >= REST {
                ctx.online.board(&q, ctx.now);
            }
        }
        let n = self.lines(ctx).len();
        if n > 0 {
            self.line = self.line.min(n - 1);
        }
    }

    /// The songs on screen, the first of them and one past the last.
    fn window(&self) -> (usize, usize) {
        let n = self.songs.len();
        let first = self.sel.saturating_sub(SONGS / 2);
        let first = first.min(n.saturating_sub(SONGS));
        (first, (first + SONGS).min(n))
    }

    fn picture(&self, ctx: &Ctx, song: &Song) -> Option<PathBuf> {
        let m = self.own(ctx, song)?;
        m.banner.clone().or_else(|| m.jacket.clone())
    }

    fn load_pictures(&mut self, ctx: &Ctx, renderer: &mut Renderer) {
        self.pictures.next_frame();
        let (first, end) = self.window();
        let mut want: Vec<PathBuf> = Vec::new();
        want.extend(self.song().and_then(|s| self.picture(ctx, s)));
        for s in &self.songs[first..end] {
            want.extend(self.picture(ctx, s));
        }
        let mut jobs: Vec<Job<PathBuf>> = Vec::new();
        for p in want {
            self.pictures.get(&p);
            if !self.pictures.settled(&p) && jobs.iter().all(|j| j.key != p) {
                jobs.push(Job {
                    key: p.clone(),
                    path: p,
                    decode: Decode::Fit {
                        max_w: 512,
                        max_h: 256,
                    },
                });
            }
        }
        self.loader.set_jobs(jobs);
        for (key, image) in self.loader.finished().into_iter().take(4) {
            match image {
                Ok(i) => self.pictures.insert(renderer, key, &i),
                Err(e) => {
                    log::debug!("picture {}: {e:#}", key.display());
                    self.pictures.mark_failed(key);
                }
            }
        }
    }

    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        self.close(ctx);
        self.loader.set_jobs(Vec::new());
        self.pictures.clear(renderer);
    }
}

/// The row `by` below `at`, wrapping; the first if `at` is gone.
fn step<T: Copy + PartialEq>(rows: &[T], at: T, by: isize) -> T {
    match rows.iter().position(|r| *r == at) {
        Some(i) => rows[(i as isize + by).rem_euclid(rows.len() as isize) as usize],
        None => rows.first().copied().unwrap_or(at),
    }
}

/// The levels of a song here in one style, easy to hard.
fn levels_of(m: &SongMeta, style: &str) -> Vec<Level> {
    let mut charts: Vec<_> = m.summary.charts.iter().collect();
    charts.retain(|c| style_name(c.style) == style && !m.chart_steps(c.index).is_empty());
    charts.sort_by_key(|c| (c.difficulty, c.meter));
    let level = |c: &&stepcraft_gameplay::ChartSummary| Level {
        steps: m.chart_steps(c.index).to_string(),
        name: c.name().to_string(),
        meter: c.meter.max(0) as u32,
        difficulty: c.difficulty,
        style: style.to_string(),
        version: String::new(),
    };
    charts.iter().map(level).collect()
}

/// The wheel's song as a row of the list.
fn of_wheel(t: &Target) -> Option<Song> {
    let style: ChartStyle = t.style;
    let steps = t.meta.chart_steps(t.chart);
    let levels = levels_of(&t.meta, style_name(style));
    Some(Song {
        title: t.meta.summary.title.clone(),
        artist: t.meta.summary.artist.clone(),
        level: levels.into_iter().find(|l| l.steps == steps)?,
        ..Song::default()
    })
}

/// Which lines of the ranking stay in view: the player's own, and the nearest
/// friend above and below. Without a score of their own, the best two friends.
fn kept(lines: &[&Entry]) -> Vec<usize> {
    let friend = |i: &usize| lines[*i].friend;
    match lines.iter().position(|e| e.me) {
        Some(me) => (0..me)
            .rev()
            .find(friend)
            .into_iter()
            .chain([me])
            .chain((me + 1..lines.len()).find(friend))
            .collect(),
        None => (0..lines.len()).filter(friend).take(2).collect(),
    }
}

/// Where each line shows: its number and its place on screen (0 at the top),
/// those kept in view last, over the others.
fn layout(n: usize, kept: &[usize], line: usize) -> Vec<(usize, usize)> {
    let first = line.saturating_sub(LINES / 2).min(n.saturating_sub(LINES));
    let mut v: Vec<(usize, usize)> = (first..(first + LINES).min(n))
        .filter(|i| !kept.contains(i))
        .map(|i| (i, i - first))
        .collect();
    let shown = LINES.min(n);
    for (k, &i) in kept.iter().enumerate() {
        let (top, bottom) = (k, shown - (kept.len() - k));
        v.push((i, i.saturating_sub(first).clamp(top, bottom)));
    }
    v
}

#[cfg(test)]
mod tests;
