//! The online leaderboard, the game's side of it (docs/ONLINE.md).
//!
//! Optional, and per profile: nothing is sent before a player connects their
//! profile ([`crate::screens::online`]) and says what goes online. Results
//! and settings are kept the same on the player's PCs; with the rankings on,
//! finished songs go up as presses, which the server scores itself.
//!
//! Everything goes through one background thread, and plays wait as files in
//! `<config>/online/queue/` until the server has them, so a song never waits
//! for the network and nothing is lost without one.

pub mod account;
pub mod lists;
mod net;
pub mod passed;
pub mod places;
pub mod results;
mod worker;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};

use serde_json::{json, Value};
use stepcraft_config::{now_unix, ConfigStore, Launcher, PlayStyle, Scoring};

use account::{Account, Accounts};
pub use net::Failure;
use worker::{Event, Job, Key, Queued};

/// The server's address: given when the game is built, or in the
/// environment. Without one there is nothing online in the game.
pub const SERVER_ENV: &str = "STEPCRAFT_ONLINE_SERVER";

/// How often settings are looked at for changes, how long they have to rest
/// before they are sent, and how often other PCs' news is asked for (s).
const LOOK_EVERY: f64 = 2.0;
const REST: f64 = 4.0;
const ASK_EVERY: f64 = 600.0;
/// Rankings are asked for again after this long.
const BOARD_KEEPS: f64 = 60.0;
/// How long closing the game waits for the last things to be sent.
const CLOSING: std::time::Duration = std::time::Duration::from_millis(2500);

/// A play to be ranked.
#[derive(Debug, Clone)]
pub struct Play {
    /// What the server is sent (`/api/play`).
    pub body: Value,
    /// The chart, in case nobody has played it before (`/api/chart`).
    pub chart: Value,
}

/// How a play of this run is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayState {
    Sending,
    /// No connection: it is sent later.
    Waiting,
    Ranked(Ranked),
    Refused(String),
}

/// Where a play got its player.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ranked {
    /// ITG's percent times 10,000, whatever the game shows.
    pub score: u32,
    pub best: u32,
    pub previous_best: Option<u32>,
    pub rank: u32,
    pub total: u32,
    /// The place their best before this play would have now.
    pub was: Option<u32>,
    /// The next player above: name and score.
    pub above: Option<(String, u32)>,
}

/// Which ranking.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Query {
    pub steps: String,
    pub keyboard: bool,
    /// `any`, `x` or `1x`.
    pub speed: &'static str,
    pub slow: bool,
    /// Only the profile's friends and themselves.
    pub friends: bool,
    pub scoring: Scoring,
    /// Asked as this profile's account.
    pub profile: String,
    /// The song's title: easy levels of two songs can have the same steps.
    pub title: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board {
    pub top: Vec<Entry>,
    /// The player and their neighbours, when they aren't in the top.
    pub near: Vec<Entry>,
    pub total: u32,
    /// How many of them are friends.
    pub friends: u32,
    /// Which version of the level it is ([`lists::Level::version`]).
    pub version: String,
    /// The song's levels, as far as the server knows them.
    pub levels: Vec<lists::Level>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub rank: u32,
    pub name: String,
    /// By the ranking's scoring ([`score_text`]).
    pub score: u32,
    pub grade: String,
    pub full_combo: bool,
    pub speed: String,
    /// The song's speed, when it wasn't normal.
    pub rate: Option<f64>,
    pub me: bool,
    pub friend: bool,
    /// The number of its result's page on the website.
    pub play: u64,
}

/// What a ranking is up to: `None` while it loads.
type Loaded = Option<Result<Board, String>>;

/// A profile being connected: the page to open in the browser, or by code on
/// a phone.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// Empty: signing in makes the profile ([`Online::connect_new`]).
    pub profile: String,
    /// The side a profile that is made starts with.
    side: PlayStyle,
    /// Empty until the server gave one.
    pub code: String,
    pub url: String,
    /// The page was opened in this PC's browser; `None`: not tried yet.
    pub opened: Option<bool>,
    secret: String,
    until: f64,
    next_poll: f64,
    pub error: Option<String>,
}

/// Saved settings that are newer than, or not from, this PC.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub version: u64,
    pub at: u64,
    /// The PC they come from.
    pub label: String,
    /// The profile's own part is in use already; the question is only about
    /// what everybody on this PC shares.
    pub shared_only: bool,
    data: Value,
}

/// Following one account's settings while the game runs.
#[derive(Default)]
struct Watch {
    /// The server's were asked for and answered.
    known: bool,
    busy: bool,
    /// Last seen here, and since when it is like that.
    seen: Value,
    since: f64,
    /// On this PC for the first time: which settings to use?
    ask: Option<Saved>,
    /// Kept versions: number, when, PC.
    versions: Vec<(u64, u64, String)>,
    asked_at: f64,
}

pub struct Online {
    server: Option<String>,
    dir: PathBuf,
    accounts: Accounts,
    jobs: Option<Sender<Job>>,
    events: Option<Receiver<Event>>,
    pub link: Option<Link>,
    boards: HashMap<Query, (f64, Loaded)>,
    lists: HashMap<lists::ListQuery, (f64, Option<Result<lists::Page, String>>)>,
    /// Changes when a list came in or went.
    pub lists_seen: u32,
    plays: HashMap<String, PlayState>,
    /// The player each of those plays is by.
    senders: HashMap<String, u64>,
    watch: BTreeMap<String, Watch>,
    looked_at: f64,
    /// The library the list of songs was last made from, and when it may be
    /// sent again.
    songs_of: Option<u64>,
    songs_at: f64,
    /// Said on the Online screen.
    pub note: Option<String>,
    /// Settings or results came in from another PC: screens look again.
    pub changed: bool,
    /// Somebody signed in, maybe in this PC's browser: back to the game.
    pub joined: bool,
    /// The profile somebody signed in to, or got by signing in.
    pub came: Option<String>,
    /// Said on the launcher, once.
    pub welcome: Option<String>,
    count: u32,
    /// Places the players lost, the newest first, and what the wheel says.
    passed: Vec<passed::Passed>,
    pub passed_card: Option<passed::Card>,
    /// A song to open on the wheel.
    pub go_to: Option<crate::song_link::Link>,
    places: places::Places,
    /// What the leaderboards screen ranks by, until the game is closed.
    pub scoring: Scoring,
}

/// An online score as text: a percent times 10,000, or DDR's points.
pub fn score_text(scoring: Scoring, score: u32) -> String {
    crate::scoring::text_by(scoring, f64::from(score) / 1e4)
}

/// "1.23%" between two scores.
fn percent_apart(n: u32) -> String {
    format!("{:.2}%", f64::from(n) / 10_000.0)
}

/// The most charts the server takes in a list.
const MOST_SONGS: usize = 60_000;

/// The first 16 digits of each steps hash: enough to find a chart, and
/// nothing else about the files.
fn songs<'a>(steps: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut v: Vec<&str> = steps
        .filter_map(|s| s.strip_prefix("s1:")?.get(..16))
        .collect();
    v.sort_unstable();
    v.dedup();
    v.truncate(MOST_SONGS);
    v
}

fn digest(list: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(list.join(","));
    hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

impl Online {
    /// Nothing online: scripted runs, tests, builds without a server.
    pub fn disabled() -> Online {
        Online {
            server: None,
            dir: PathBuf::new(),
            accounts: Accounts::default(),
            jobs: None,
            events: None,
            link: None,
            boards: HashMap::new(),
            lists: HashMap::new(),
            lists_seen: 0,
            plays: HashMap::new(),
            senders: HashMap::new(),
            watch: BTreeMap::new(),
            looked_at: f64::MIN,
            songs_of: None,
            songs_at: f64::MIN,
            note: None,
            changed: false,
            joined: false,
            came: None,
            welcome: None,
            count: 0,
            passed: Vec::new(),
            passed_card: None,
            go_to: None,
            places: Default::default(),
            scoring: Scoring::Itg,
        }
    }

    pub fn start(config: &Path) -> Online {
        let server = std::env::var(SERVER_ENV)
            .ok()
            .or_else(|| option_env!("STEPCRAFT_ONLINE_SERVER").map(Into::into))
            .map(|s| s.trim_end_matches('/').to_string())
            .filter(|s| s.starts_with("https://") || s.starts_with("http://127.0.0.1:"));
        let Some(server) = server else {
            return Online::disabled();
        };
        let dir = config.join("online");
        if let Err(e) = std::fs::create_dir_all(dir.join(worker::QUEUE)) {
            log::warn!("online: {e}");
            return Online::disabled();
        }
        let accounts = Accounts::load(&dir);
        let (jobs, events) = worker::spawn(server.clone(), dir.clone());
        let o = Online {
            server: Some(server),
            dir,
            accounts,
            jobs: Some(jobs),
            events: Some(events),
            ..Online::disabled()
        };
        o.tell_tokens();
        o
    }

    /// There is a server.
    pub fn on(&self) -> bool {
        self.server.is_some()
    }

    /// The server's name, to show where a code is typed.
    pub fn address(&self) -> &str {
        let s = self.server.as_deref().unwrap_or_default();
        s.split_once("://").map_or(s, |(_, rest)| rest)
    }

    /// The server's address in full, for its pages.
    pub fn site(&self) -> &str {
        self.server.as_deref().unwrap_or_default()
    }

    pub fn account(&self, profile: &str) -> Option<&Account> {
        self.accounts.profiles.get(profile)
    }

    fn save(&self) {
        self.accounts.save(&self.dir);
    }

    fn tell_tokens(&self) {
        let list = self
            .accounts
            .profiles
            .values()
            // What was asked of the server comes first: no new play goes up
            // before a removal.
            .filter(|a| !a.rename && a.live() && a.asked.is_null())
            .map(|a| (a.user, a.token.clone()))
            .collect();
        self.job(Job::Tokens(list));
    }

    fn job(&self, j: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(j);
        }
    }

    fn call(&self, key: Key, path: &'static str, profile: Option<&str>, body: Value) {
        let token = profile
            .and_then(|p| self.accounts.profiles.get(p))
            .map(|a| a.token.clone());
        self.job(Job::Call {
            key,
            path,
            token,
            body,
        });
    }

    // ---- connecting ------------------------------------------------------------

    /// Asks for a code to connect `profile` with.
    pub fn connect(&mut self, profile: &str) {
        self.ask_for_code(profile, PlayStyle::default());
    }

    /// Asks for a code to sign in with before there is a profile: it is made
    /// afterwards, with the account's name, settings and results. `side`: what
    /// it plays with if the account has no settings yet.
    pub fn connect_new(&mut self, side: PlayStyle) {
        self.ask_for_code("", side);
    }

    fn ask_for_code(&mut self, profile: &str, side: PlayStyle) {
        self.came = None;
        self.link = Some(Link {
            profile: profile.into(),
            side,
            code: String::new(),
            url: String::new(),
            opened: None,
            secret: String::new(),
            until: f64::MAX,
            next_poll: f64::MAX,
            error: None,
        });
        let pc = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .ok()
            .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "This PC".into());
        let label = if profile.is_empty() {
            pc
        } else {
            format!("{pc} ({profile})")
        };
        self.call(
            Key::Link(profile.into()),
            "/api/link/new",
            None,
            json!({ "label": label }),
        );
    }

    /// Connects the account `me` without a profile picked for it: with the one
    /// it has here, or else with a new one under its name.
    fn connect_any(
        &mut self,
        store: &mut ConfigStore,
        side: PlayStyle,
        token: &str,
        me: &Value,
    ) -> stepcraft_config::Result<String> {
        let had = self.accounts.of_user(me["id"].as_u64().unwrap_or(0));
        if let Some(name) = had.filter(|n| store.launchers().get(n).is_some()) {
            let name = name.to_string();
            if let Some(old) = self.accounts.disconnect(&name) {
                self.sign_out_token(old);
            }
            self.accounts.connect(&name, token, me, now_unix());
            return Ok(name);
        }
        let name = free_name(store, me["name"].as_str().unwrap_or_default());
        store.launcher_create(Launcher::starter(&name, side))?;
        self.accounts.connect_made(&name, token, me, now_unix());
        Ok(name)
    }

    /// Whether the settings of a profile somebody just signed in with are still
    /// on their way.
    pub fn arriving(&self, profile: &str) -> bool {
        let known = self.watch.get(profile).is_some_and(|w| w.known);
        self.accounts.syncs(profile)
            && self.account(profile).is_some_and(|a| {
                a.settings.made || (a.settings.on && a.settings.version == 0 && !known)
            })
    }

    /// Whether `profile` has settings saved online.
    pub fn has_settings(&self, profile: &str) -> bool {
        self.account(profile)
            .is_some_and(|a| a.settings.version > 0)
    }

    /// The page to sign in on, once, when there is one to open. Only ever the
    /// server's own.
    pub fn page_to_open(&mut self) -> Option<&mut Link> {
        let home = format!("{}/", self.server.as_deref()?);
        self.link
            .as_mut()
            .filter(|l| l.opened.is_none() && l.url.starts_with(&home))
    }

    // ---- what goes online ------------------------------------------------------

    /// The profile's switch on this PC. Off: nothing of it is sent.
    pub fn set_on(&mut self, profile: &str, on: bool) {
        let Some(a) = self.accounts.profiles.get_mut(profile) else {
            return;
        };
        a.on = on;
        let user = a.user;
        if !on {
            self.job(Job::Drop { user, all: false });
        }
        self.changed_mind(profile);
    }

    /// The rankings, for this player on every PC.
    pub fn set_ranked(&mut self, store: &ConfigStore, profile: &str, on: bool) {
        let Some(user) = self.account(profile).map(|a| a.user) else {
            return;
        };
        for a in self.accounts.profiles.values_mut() {
            if a.user == user {
                a.ranked = Some(on);
            }
        }
        if !on {
            self.job(Job::Drop { user, all: false });
        }
        self.changed_mind(profile);
        self.ask_for(profile, "ranked", json!(on));
        self.send_details(store, profile);
    }

    /// Takes the player's plays off the server; `all`: also the results and
    /// settings kept there. What is on this PC stays, and isn't sent again.
    pub fn remove(&mut self, profile: &str, all: bool) {
        let Some(a) = self.accounts.profiles.get_mut(profile) else {
            return;
        };
        a.has_scores = false;
        if all {
            a.settings = account::Settings {
                on: a.settings.on,
                ..Default::default()
            };
            a.songs = Default::default();
        }
        let user = a.user;
        self.job(Job::Drop { user, all });
        self.boards.clear();
        self.lists.clear();
        self.lists_seen += 1;
        self.forget_places();
        self.ask_for(profile, "remove", json!(if all { "all" } else { "scores" }));
    }

    /// The website's "Songs in My Collection": whether it gets the list.
    pub fn set_songs(&mut self, profile: &str, on: bool) {
        if let Some(a) = self.accounts.profiles.get_mut(profile) {
            a.songs.off = !on;
            self.songs_of = None;
            self.songs_at = f64::MIN;
            self.save();
        }
    }

    /// Keeps the lists of songs on the server right. `steps`: the steps
    /// hashes of the library, which is number `library`; only read when
    /// something may have changed.
    pub fn follow_songs<'a>(
        &mut self,
        library: u64,
        steps: impl Iterator<Item = &'a str>,
        now: f64,
    ) {
        if self.songs_of == Some(library) || now < self.songs_at || !self.on() {
            return;
        }
        let wanted = |a: &Account| a.sends_songs() || (a.on && !a.songs.sent.is_empty());
        let all = &self.accounts.profiles;
        let names: Vec<String> = all
            .iter()
            .filter(|(n, a)| wanted(a) && self.accounts.syncs(n))
            .map(|(n, _)| n.clone())
            .collect();
        self.songs_of = Some(library);
        if names.is_empty() {
            return;
        }
        let list = songs(steps);
        let now_have = digest(&list);
        for name in names {
            let a = &self.accounts.profiles[&name];
            let on = a.sends_songs();
            // A library that isn't there (a drive that is off) says nothing.
            if on && list.is_empty() {
                continue;
            }
            let want = if on { now_have.as_str() } else { "" };
            if a.songs.sent != want {
                let body = json!({ "charts": on.then_some(&list) });
                let key = Key::Songs(name.clone(), want.into());
                self.call(key, "/api/collection", Some(&name), body);
            }
        }
    }

    fn changed_mind(&mut self, profile: &str) {
        self.songs_of = None;
        self.watch.remove(profile);
        self.tell_tokens();
        self.save();
        self.looked_at = f64::MIN;
    }

    /// Tells the server, now or as soon as it is reached.
    fn ask_for(&mut self, profile: &str, what: &str, value: Value) {
        let Some(a) = self.accounts.profiles.get_mut(profile) else {
            return;
        };
        if !a.asked.is_object() {
            a.asked = json!({});
        }
        // Everything is more than the scores.
        if a.asked[what] != "all" {
            a.asked[what] = value;
        }
        let body = a.asked.clone();
        self.tell_tokens();
        self.save();
        let key = Key::Online(profile.into(), body.clone());
        self.call(key, "/api/online", Some(profile), body);
    }

    /// The profile here that keeps the results and settings of the player
    /// `profile` plays as, when that is another one.
    pub fn kept_by(&self, profile: &str) -> Option<&str> {
        self.accounts.keeper(profile).filter(|k| *k != profile)
    }

    fn sign_out_token(&self, token: String) {
        self.job(Job::Call {
            key: Key::Nothing,
            path: "/api/sign-out",
            token: Some(token),
            body: json!({}),
        });
    }

    pub fn sign_out(&mut self, profile: &str) {
        if let Some(token) = self.accounts.disconnect(profile) {
            self.sign_out_token(token);
        }
        self.watch.remove(profile);
        self.boards.clear();
        self.lists.clear();
        self.lists_seen += 1;
        self.forget_places();
        self.tell_tokens();
        self.save();
    }

    /// Show the skill profile to others, or don't.
    pub fn set_share(&mut self, store: &ConfigStore, profile: &str, share: bool) {
        self.call(
            Key::Me(profile.into()),
            "/api/details",
            Some(profile),
            json!({ "share": share }),
        );
        if let Some(a) = self.accounts.profiles.get_mut(profile) {
            a.share = share;
        }
        self.send_details(store, profile);
        self.save();
    }

    /// The skill profile, for those who chose to share it.
    fn send_details(&self, store: &ConfigStore, profile: &str) {
        if self.account(profile).is_some_and(|a| a.share && a.ranks()) {
            if let Some(d) = details(store, profile) {
                self.call(Key::Nothing, "/api/details", Some(profile), d);
            }
        }
    }

    pub fn report(&mut self, profile: &str, name: &str) {
        self.call(
            Key::Report(name.into()),
            "/api/report",
            Some(profile),
            json!({ "name": name, "reason": "name" }),
        );
    }

    // ---- plays -----------------------------------------------------------------

    /// Queues a play of `profile`'s; the id finds its [`PlayState`].
    pub fn send_play(&mut self, profile: &str, play: Play) -> Option<String> {
        let a = self.accounts.profiles.get(profile).filter(|a| a.ranks())?;
        if a.rename {
            let id = self.new_id();
            self.plays
                .insert(id.clone(), PlayState::Refused(RENAME.into()));
            return Some(id);
        }
        let user = a.user;
        let id = self.new_id();
        self.queue(
            &id,
            &Queued {
                user,
                path: worker::PLAY.into(),
                body: play.body,
                chart: Some(play.chart),
            },
        );
        self.plays.insert(id.clone(), PlayState::Sending);
        self.senders.insert(id.clone(), user);
        Some(id)
    }

    /// Whether `profile`'s songs that aren't ranked are sent.
    pub fn sends_tries(&self, profile: &str) -> bool {
        let a = self.account(profile);
        a.is_some_and(|a| a.sends_tries() && a.tries.told && !a.rename)
    }

    /// Queues a song of `profile`'s that isn't ranked. Nobody hears how it
    /// went: it is only for the person who made the song.
    pub fn send_try(&mut self, profile: &str, play: Play) {
        if !self.sends_tries(profile) {
            return;
        }
        let user = self.accounts.profiles[profile].user;
        let id = self.new_id();
        self.queue(
            &id,
            &Queued {
                user,
                path: worker::TRY.into(),
                body: play.body,
                chart: Some(play.chart),
            },
        );
    }

    /// The switch "Help song makers".
    pub fn set_tries(&mut self, profile: &str, on: bool) {
        let Some(a) = self.accounts.profiles.get_mut(profile) else {
            return;
        };
        // Whoever finds the switch knows about it.
        a.tries = account::Tries {
            off: !on,
            told: true,
        };
        let user = a.user;
        if !on {
            self.job(Job::DropTries(user));
        }
        self.save();
    }

    /// Call from the wheel with the names of who plays: says once that songs
    /// that aren't ranked are sent too. It counts as said after a while in
    /// view.
    pub fn show_tries(&mut self, who: &[&str], now: f64) {
        if let Some(c) = self.passed_card.as_ref().filter(|c| now < c.until) {
            if c.tells && now > c.until - passed::SHOWN * 0.5 {
                self.told_tries(who);
            }
            return;
        }
        if who.iter().any(|p| self.untold(p)) {
            self.passed_card = Some(passed::Card {
                title: "Songs you don't finish now help song makers".into(),
                detail: "They see which steps trip players, not who. \
                         Turn it off in your online account."
                    .into(),
                until: now + passed::SHOWN,
                tells: true,
            });
        }
    }

    fn untold(&self, profile: &str) -> bool {
        let a = self.account(profile);
        a.is_some_and(|a| a.sends_tries() && !a.tries.told)
    }

    fn told_tries(&mut self, who: &[&str]) {
        let names: Vec<&str> = who.iter().copied().filter(|p| self.untold(p)).collect();
        if names.is_empty() {
            return;
        }
        for p in names {
            if let Some(a) = self.accounts.profiles.get_mut(p) {
                a.tries.told = true;
            }
        }
        self.save();
    }

    /// The play with this id was on a keyboard, though it was sent as one on a
    /// dance pad. (Not the other way around: pads have the harder ranking.)
    pub fn played_on_keyboard(&mut self, id: &str) {
        let user = self
            .plays
            .contains_key(id)
            .then(|| self.senders.get(id).copied());
        if let Some(user) = user.flatten() {
            self.job(Job::ToKeyboard(id.into(), user));
        }
    }

    fn new_id(&mut self) -> String {
        self.count += 1;
        format!("{:010}-{:03}-play", now_unix(), self.count)
    }

    pub fn play_state(&self, id: &str) -> Option<&PlayState> {
        self.plays.get(id)
    }

    fn queue(&self, id: &str, q: &Queued) {
        let path = self.dir.join(worker::QUEUE).join(format!("{id}.json"));
        let text = serde_json::to_vec(q).unwrap_or_default();
        match stepcraft_config::atomic_write(&path, &text) {
            Ok(()) => self.job(Job::Queue),
            Err(e) => log::warn!("online: {e}"),
        }
    }

    /// The profiles whose results and settings are kept online.
    fn kept(&self) -> Vec<String> {
        let all = self.accounts.profiles.keys();
        all.filter(|n| self.accounts.syncs(n)).cloned().collect()
    }

    /// Sends what is new in the connected profiles' results.
    pub fn send_results(&mut self, store: &ConfigStore) {
        let mut any = false;
        for name in self.kept() {
            let Some(a) = self.accounts.profiles.get_mut(&name) else {
                continue;
            };
            // What came with a profile that was joined into this one is older
            // than what was sent last.
            let l = store.launchers().get(&name);
            let joined = l.map_or(&[][..], |l| &l.joined);
            if a.joined != joined {
                if joined.iter().any(|j| !a.joined.contains(j)) {
                    (a.sent.skill_to, a.sent.scores_to) = (0, 0);
                }
                a.joined = joined.to_vec();
            }
            let before = a.sent.clone();
            let items = results::news(store.profile(), &name, &mut a.sent);
            if items.is_empty() {
                continue;
            }
            any = true;
            let user = a.user;
            let ids: Vec<String> = (0..)
                .zip(&items)
                .map(|(n, i)| results::id(user, &before, i, n))
                .collect();
            a.sent.mine.extend(ids.iter().cloned());
            for (n, (id, item)) in ids.iter().zip(&items).enumerate() {
                let q = Queued {
                    user,
                    path: "/api/results/add".into(),
                    body: json!({ "results": [{ "id": id, "data": results::sent_as(item) }] }),
                    chart: None,
                };
                // Written before the count moves on: after a crash in between
                // the same item is made again.
                self.queue(&format!("{:010}-{n:03}-{id}", now_unix()), &q);
            }
            self.send_details(store, &name);
        }
        if any {
            self.save();
        }
    }

    // ---- rankings --------------------------------------------------------------

    /// The ranking for `q`, asked for when it isn't known or is old.
    pub fn board(&mut self, q: &Query, now: f64) {
        if !self.on() {
            return;
        }
        let old = self.boards.get(q);
        if old.is_some_and(|(at, _)| now - at < BOARD_KEEPS) {
            return;
        }
        let shown = old.and_then(|(_, b)| b.clone());
        self.boards.insert(q.clone(), (now, shown));
        self.call(
            Key::Board(q.clone()),
            "/api/level",
            Some(&q.profile),
            json!({
                "steps": q.steps,
                "input": if q.keyboard { "keyboard" } else { "pad" },
                "speed": q.speed,
                "slow": q.slow,
                "who": if q.friends { "friends" } else { "all" },
                "scoring": q.scoring.key(),
                "title": q.title,
            }),
        );
    }

    pub fn shown_board(&self, q: &Query) -> Option<&Result<Board, String>> {
        self.boards.get(q)?.1.as_ref()
    }

    // ---- settings --------------------------------------------------------------

    /// Settings from another PC that wait for an answer: use them?
    pub fn question(&self, profile: &str) -> Option<&Saved> {
        self.watch.get(profile)?.ask.as_ref()
    }

    /// Answers [`question`](Self::question).
    pub fn answer(&mut self, store: &mut ConfigStore, profile: &str, use_saved: bool) {
        let Some(saved) = self.watch.get_mut(profile).and_then(|w| w.ask.take()) else {
            return;
        };
        if use_saved {
            self.apply(store, profile, &saved);
        } else if let Some(a) = self.accounts.profiles.get_mut(profile) {
            // These become the newest.
            a.settings.version = saved.version;
            a.settings.base = json!({});
            a.settings.changed_at = Some(now_unix());
            self.save();
        }
    }

    /// Kept versions to go back to, newest first: number, when, PC.
    pub fn versions(&self, profile: &str) -> &[(u64, u64, String)] {
        self.watch.get(profile).map_or(&[], |w| &w.versions)
    }

    pub fn go_back_to(&mut self, profile: &str, version: u64) {
        self.call(
            Key::Version(profile.into()),
            "/api/settings/get",
            Some(profile),
            json!({ "version": version }),
        );
    }

    pub fn set_follow(&mut self, profile: &str, on: bool) {
        if let Some(a) = self.accounts.profiles.get_mut(profile) {
            a.settings.on = on;
            self.save();
        }
        self.watch.remove(profile);
    }

    fn apply(&mut self, store: &mut ConfigStore, profile: &str, saved: &Saved) {
        let main = self.accounts.main() == Some(profile);
        let data = if main {
            saved.data.clone()
        } else {
            json!({ "preset": saved.data["preset"] })
        };
        if let Err(e) = store.apply_followed(profile, &data) {
            log::warn!("settings from another PC: {e}");
            return;
        }
        log::info!("{profile}: settings {} from {}", saved.version, saved.label);
        let mut base = numbers(saved.data.clone());
        // What didn't fit here stays as it is here, and isn't a change.
        if let Some(l) = local(store, profile, main, &base) {
            base = l;
        }
        if let Some(a) = self.accounts.profiles.get_mut(profile) {
            a.settings.version = saved.version;
            a.settings.base = base.clone();
            a.settings.changed_at = None;
        }
        if let Some(w) = self.watch.get_mut(profile) {
            w.seen = base;
        }
        self.changed = true;
        self.save();
    }

    /// Notices changed settings and sends them once they rest.
    fn follow_settings(&mut self, store: &ConfigStore, now: f64) {
        let main = self.accounts.main().map(String::from);
        let mut calls = Vec::new();
        let mut dirty = false;
        let kept = self.kept();
        for (name, a) in &mut self.accounts.profiles {
            if !a.settings.on || a.rename || !kept.contains(name) {
                continue;
            }
            let w = self.watch.entry(name.clone()).or_default();
            if !w.known || w.busy || w.ask.is_some() {
                continue;
            }
            let Some(l) = local(store, name, main.as_deref() == Some(name), &a.settings.base)
            else {
                continue;
            };
            if l != w.seen {
                w.seen = l;
                w.since = now;
            }
            if w.seen == a.settings.base {
                dirty |= a.settings.changed_at.take().is_some();
                continue;
            }
            if a.settings.changed_at.is_none() {
                a.settings.changed_at = Some(now_unix());
                dirty = true;
            }
            if now - w.since >= REST {
                w.busy = true;
                calls.push((name.clone(), w.seen.clone()));
            }
        }
        for (name, data) in calls {
            self.put_settings(&name, data);
        }
        if dirty {
            self.save();
        }
    }

    fn put_settings(&self, name: &str, data: Value) {
        let label = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "another PC".into());
        let body = json!({ "label": label, "data": data });
        self.call(
            Key::Put(name.into(), data),
            "/api/settings/put",
            Some(name),
            body,
        );
    }

    /// Asks for what other PCs sent.
    fn ask_for_news(&mut self, now: f64) {
        let mut later = Vec::new();
        let mut calls = Vec::new();
        for (name, a) in &self.accounts.profiles {
            let w = self.watch.entry(name.clone()).or_insert(Watch {
                asked_at: f64::MIN,
                ..Watch::default()
            });
            let every = if a.asked.is_null() {
                ASK_EVERY
            } else {
                BOARD_KEEPS
            };
            if now - w.asked_at < every {
                continue;
            }
            w.asked_at = now;
            if a.asked.is_object() {
                let key = Key::Online(name.clone(), a.asked.clone());
                later.push((name.clone(), key, a.asked.clone()));
            } else if a.on {
                later.push((name.clone(), Key::Me(name.clone()), Value::Null));
            }
            if self.accounts.syncs(name) {
                calls.push((name.clone(), a.read_to, a.settings.on, a.settings.version));
            }
        }
        for (name, key, body) in later {
            if body.is_null() {
                self.call(key, "/api/me", Some(&name), json!({}));
            } else {
                self.call(key, "/api/online", Some(&name), body);
            }
        }
        for (name, since, follow, version) in calls {
            self.call(
                Key::Results(name.clone()),
                "/api/results/get",
                Some(&name),
                json!({ "since": since }),
            );
            if follow {
                self.call(
                    Key::Settings(name.clone()),
                    "/api/settings/get",
                    Some(&name),
                    json!({ "known": version }),
                );
            }
        }
    }

    // ---- each frame ------------------------------------------------------------

    /// Follows the background thread; call once a frame. `playing`: a song is
    /// on, and anything that changes the player's files waits.
    pub fn update(&mut self, store: &mut ConfigStore, now: f64, playing: bool) {
        self.changed = false;
        if !self.on() || playing {
            return;
        }
        self.follow_presets(store);
        let events: Vec<Event> = self
            .events
            .as_ref()
            .map(|e| e.try_iter().collect())
            .unwrap_or_default();
        for e in events {
            self.take(store, e, now);
        }
        self.follow_link(now);
        if now - self.looked_at >= LOOK_EVERY {
            self.looked_at = now;
            self.ask_for_news(now);
            self.send_results(store);
            self.follow_settings(store, now);
        }
    }

    /// A deleted profile takes its connection with it. Of two that were joined
    /// into one, that one keeps the connection, and sends what came with the
    /// other.
    fn follow_presets(&mut self, store: &ConfigStore) {
        let gone: Vec<String> = self
            .accounts
            .profiles
            .keys()
            .filter(|n| store.launchers().index_of(n).is_none())
            .cloned()
            .collect();
        for name in gone {
            if let Some(l) = store.launchers().find(&name) {
                log::info!("online: profile {name} is part of {} now", l.name);
                for token in self.accounts.join(&name, &l.name) {
                    self.sign_out_token(token);
                }
                self.changed_mind(&name);
                self.watch.remove(&l.name);
                continue;
            }
            log::info!("online: profile {name} is gone, signed out");
            self.sign_out(&name);
        }
    }

    /// A renamed profile stays connected.
    pub fn renamed(&mut self, from: &str, to: &str) {
        if from != to {
            if let Some(a) = self.accounts.profiles.remove(from) {
                self.accounts.profiles.insert(to.into(), a);
                self.watch.remove(from);
                self.save();
            }
        }
    }

    fn follow_link(&mut self, now: f64) {
        let Some(l) = self.link.as_mut() else {
            return;
        };
        if now >= l.until {
            l.until = f64::MAX;
            l.next_poll = f64::MAX;
            l.error = Some("The code is too old. Press Start to get a new one.".into());
        } else if now >= l.next_poll {
            // The answer sets the next one.
            l.next_poll = f64::MAX;
            let body = json!({ "secret": l.secret });
            let key = Key::Poll(l.profile.clone(), l.secret.clone());
            self.call(key, "/api/link/poll", None, body);
        }
    }

    fn take(&mut self, store: &mut ConfigStore, e: Event, now: f64) {
        match e {
            Event::Sent { id, user, result } => self.sent(&id, user, result),
            Event::Answer { key, result } => {
                if let (Err(f), Some(p)) = (&result, key.profile()) {
                    if f.status == 401 && self.account(p).is_some() {
                        self.note = Some(format!(
                            "{p} was signed out on the website. Sign in again to go back online."
                        ));
                        let p = p.to_string();
                        self.sign_out(&p);
                        return;
                    }
                }
                self.answered(store, key, result, now);
            }
        }
    }

    fn sent(&mut self, id: &str, user: u64, result: Result<Value, Failure>) {
        let state = match result {
            // Moved to the keyboard ranking: another place, the same score.
            Ok(v) if v["score"].is_null() => {
                if let Some(PlayState::Ranked(r)) = self.plays.get_mut(id) {
                    r.rank = number(&v["rank"]);
                    r.total = number(&v["total"]);
                    r.above = above(&v);
                    r.was = None;
                    self.boards.clear();
                    self.lists.clear();
                    self.lists_seen += 1;
                    self.forget_places();
                }
                return;
            }
            Ok(v) => PlayState::Ranked(Ranked {
                score: number(&v["score"]),
                best: number(&v["best"]),
                previous_best: v["previous_best"].as_u64().map(|n| n as u32),
                rank: number(&v["rank"]),
                total: number(&v["total"]),
                was: v["previous_rank"].as_u64().map(|n| n as u32),
                above: above(&v),
            }),
            Err(f) if f.passing() || f.status == 401 => PlayState::Waiting,
            Err(f) => {
                log::info!("online: {id}: {} {}", f.status, f.message);
                if f.rename {
                    for a in self.accounts.profiles.values_mut() {
                        a.rename |= a.user == user;
                    }
                    self.tell_tokens();
                    self.save();
                }
                PlayState::Refused(if f.rename { RENAME.into() } else { f.message })
            }
        };
        if let PlayState::Ranked(_) = state {
            for a in self.accounts.profiles.values_mut() {
                a.has_scores |= a.user == user;
            }
            self.boards.clear();
            self.lists.clear();
            self.lists_seen += 1;
            self.forget_places();
        }
        if let Some(p) = self.plays.get_mut(id) {
            *p = state;
        }
    }

    fn answered(
        &mut self,
        store: &mut ConfigStore,
        key: Key,
        result: Result<Value, Failure>,
        now: f64,
    ) {
        match key {
            Key::Nothing => {}
            Key::Link(profile) => {
                let Some(l) = self.link.as_mut().filter(|l| l.profile == profile) else {
                    return;
                };
                match result {
                    Ok(v) => {
                        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
                        l.code = s("code");
                        l.url = s("url");
                        l.secret = s("secret");
                        l.until = now + v["seconds"].as_f64().unwrap_or(600.0) - 5.0;
                        l.next_poll = now + 4.0;
                    }
                    Err(f) => l.error = Some(f.message),
                }
            }
            Key::Poll(profile, secret) => {
                let Some(l) = self.link.as_mut().filter(|l| l.secret == secret) else {
                    return;
                };
                match result {
                    Ok(v) => match v["token"].as_str() {
                        Some(token) => {
                            self.joined = l.opened == Some(true);
                            let side = l.side;
                            self.link = None;
                            let profile = if profile.is_empty() {
                                match self.connect_any(store, side, token, &v["me"]) {
                                    Ok(name) => name,
                                    Err(e) => {
                                        self.note = Some(e.to_string());
                                        self.sign_out_token(token.into());
                                        return;
                                    }
                                }
                            } else {
                                self.accounts.connect(&profile, token, &v["me"], now_unix());
                                profile
                            };
                            self.came = Some(profile.clone());
                            // The players are another list now.
                            self.changed = true;
                            self.note = self.account(&profile).and_then(|a| a.ranked).map(|r| {
                                if r {
                                    "You're signed in. Songs you play from now on go on the leaderboards."
                                } else {
                                    "You're signed in. Your scores and settings now sync between your PCs."
                                }
                                .into()
                            });
                            self.watch.remove(&profile);
                            self.boards.clear();
                            self.lists.clear();
                            self.lists_seen += 1;
                            self.forget_places();
                            self.tell_tokens();
                            self.save();
                            self.looked_at = f64::MIN;
                        }
                        None => l.next_poll = now + 3.0,
                    },
                    Err(f) if f.passing() => l.next_poll = now + 6.0,
                    Err(f) => {
                        l.until = f64::MAX;
                        l.error = Some(f.message);
                    }
                }
            }
            Key::Me(profile) => {
                if let Ok(v) = result {
                    self.take_me(&profile, &v);
                }
            }
            Key::Online(profile, body) => match result {
                Ok(v) => {
                    if let Some(a) = self.accounts.profiles.get_mut(&profile) {
                        if a.asked == body {
                            a.asked = Value::Null;
                        }
                    }
                    self.take_me(&profile, &v);
                    if !body["remove"].is_null() {
                        self.note = Some(format!("Deleted what was online for {profile}."));
                    }
                }
                Err(f) if f.passing() => {
                    self.note = Some(format!("{} The game will keep trying.", f.message));
                }
                Err(f) => {
                    // Asking again wouldn't help.
                    if let Some(a) = self.accounts.profiles.get_mut(&profile) {
                        a.asked = Value::Null;
                    }
                    self.note = Some(f.message);
                    self.tell_tokens();
                    self.save();
                }
            },
            Key::Report(name) => {
                self.note = Some(match result {
                    Ok(_) => format!("Thanks. We will check the name \"{name}\"."),
                    Err(f) => f.message,
                });
            }
            Key::Board(q) => {
                let b = result.map(|v| board(&v)).map_err(|f| f.message);
                self.boards.insert(q, (now, Some(b)));
            }
            Key::List(q) => {
                let p = result.map(|v| lists::page(&v)).map_err(|f| f.message);
                self.lists.insert(q, (now, Some(p)));
                self.lists_seen += 1;
            }
            Key::Friend(name, on) => self.friend_set(&name, on, result.err().map(|f| f.message)),
            Key::Places(profile, keyboard, charts) => {
                self.take_places(profile, keyboard, charts, result.ok().as_ref());
            }
            Key::Results(profile) => {
                if let Ok(v) = result {
                    self.take_results(store, &profile, &v);
                }
            }
            Key::Settings(profile) => {
                if let Ok(v) = result {
                    self.take_settings(store, &profile, &v);
                }
            }
            Key::Version(profile) => match result {
                Ok(v) if v["data"].is_object() => {
                    let saved = saved(&v);
                    // Going back is a change like any other: it becomes the
                    // newest version.
                    let main = self.accounts.main() == Some(&profile);
                    let data = if main {
                        saved.data.clone()
                    } else {
                        json!({ "preset": saved.data["preset"] })
                    };
                    match store.apply_followed(&profile, &data) {
                        Ok(()) => {
                            self.changed = true;
                            self.note = Some("Your earlier settings are back.".into());
                        }
                        Err(e) => self.note = Some(e.to_string()),
                    }
                }
                Ok(_) => self.note = Some("Those settings are no longer saved online.".into()),
                Err(f) => self.note = Some(f.message),
            },
            Key::Songs(profile, sent) => match result {
                Ok(_) => {
                    if let Some(a) = self.accounts.profiles.get_mut(&profile) {
                        a.songs.sent = sent;
                    }
                    self.save();
                }
                // Try again in a while.
                Err(_) => {
                    self.songs_of = None;
                    self.songs_at = now + ASK_EVERY;
                }
            },
            Key::Put(profile, data) => {
                let Some(w) = self.watch.get_mut(&profile) else {
                    return;
                };
                w.busy = false;
                match result {
                    Ok(v) => {
                        if let Some(a) = self.accounts.profiles.get_mut(&profile) {
                            a.settings.version = v["version"].as_u64().unwrap_or(0);
                            a.settings.base = data;
                            a.settings.changed_at = None;
                        }
                        self.save();
                    }
                    // Try again in a while.
                    Err(_) => w.since = now + 60.0,
                }
            }
        }
    }

    /// What the server says of a profile's player.
    fn take_me(&mut self, profile: &str, v: &Value) {
        // Not while the server hasn't heard what another profile that plays
        // under this name chose.
        let user = self.account(profile).map(|a| a.user);
        let mut all = self.accounts.profiles.iter();
        if all.any(|(n, a)| n != profile && Some(a.user) == user && a.asked.is_object()) {
            return;
        }
        // Only `/api/me` and `/api/online` say it all.
        let Some(a) = self.accounts.profiles.get_mut(profile) else {
            return;
        };
        if !v["id"].is_u64() {
            return;
        }
        let before = a.live();
        let songs = (a.sends_songs(), a.songs.sent.clone());
        a.take(v);
        if songs != (a.sends_songs(), a.songs.sent.clone()) {
            self.songs_of = None;
        }
        if a.notices {
            self.take_passed(profile, &v["passed"]);
        }
        let Some(a) = self.accounts.profiles.get(profile) else {
            return;
        };
        let (user, live, off) = (a.user, a.live(), a.ranked == Some(false));
        if off {
            // Turned off on another PC or on the website.
            self.job(Job::Drop { user, all: false });
        }
        if live && !before {
            self.watch.remove(profile);
            self.looked_at = f64::MIN;
        }
        self.tell_tokens();
        self.save();
    }

    fn take_results(&mut self, store: &mut ConfigStore, profile: &str, v: &Value) {
        if !self.accounts.syncs(profile) {
            return;
        }
        // First what is new here, or it couldn't be told from what comes in.
        self.send_results(store);
        let Some(a) = self.accounts.profiles.get_mut(profile) else {
            return;
        };
        let mine = &mut a.sent.mine;
        let mut sent_here = |id: &str| {
            let at = mine.iter().position(|m| m == id);
            at.map(|i| mine.remove(i)).is_some()
        };
        let items: Vec<results::Item> = v["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["id"].as_str().is_some_and(|id| !sent_here(id)))
            .filter_map(|r| {
                serde_json::from_value(r["data"].clone())
                    .map_err(|e| log::warn!("a result from another PC: {e}"))
                    .ok()
            })
            .collect();
        if !items.is_empty() {
            log::info!("{profile}: {} results from another PC", items.len());
            let mut sent = a.sent.clone();
            let done = store.update_results(|p| {
                for i in items {
                    results::take_in(p, profile, i, &mut sent);
                }
            });
            if let Err(e) = done {
                log::warn!("results from another PC: {e}");
                return;
            }
            a.sent = sent;
            self.changed = true;
        }
        a.read_to = v["next"].as_u64().unwrap_or(a.read_to).max(a.read_to);
        let since = a.read_to;
        self.save();
        if v["more"] == true && !v["results"].as_array().is_none_or(Vec::is_empty) {
            self.call(
                Key::Results(profile.into()),
                "/api/results/get",
                Some(profile),
                json!({ "since": since }),
            );
        }
    }

    fn take_settings(&mut self, store: &mut ConfigStore, profile: &str, v: &Value) {
        if !self.accounts.syncs(profile) {
            return;
        }
        let main = self.accounts.main() == Some(profile);
        let (Some(a), Some(w)) = (
            self.accounts.profiles.get(profile),
            self.watch.get_mut(profile),
        ) else {
            return;
        };
        w.known = true;
        let made = a.settings.made;
        w.versions = v["versions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| {
                (
                    s["version"].as_u64().unwrap_or(0),
                    s["at"].as_u64().unwrap_or(0),
                    s["label"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        if v["same"] == true || !v["data"].is_object() || w.busy {
            self.settled(profile);
            return;
        }
        let mut saved = saved(v);
        let base = &a.settings.base;
        let Some(here) = local(store, profile, main, base) else {
            return;
        };
        if made {
            // Nothing of the player's own to lose. What the PC shares may be
            // somebody else's.
            let there = numbers(saved.data.clone());
            let same = |k: &str| here[k] == there[k];
            if !main || store.shared_untouched() || SHARED.iter().all(|k| same(k)) {
                self.apply(store, profile, &saved);
            } else {
                let own = json!({ "preset": saved.data["preset"] });
                if let Err(e) = store.apply_followed(profile, &own) {
                    log::warn!("settings from another PC: {e}");
                }
                saved.shared_only = true;
                w.ask = Some(saved);
                self.changed = true;
            }
            self.settled(profile);
            return;
        }
        if base.is_null() {
            // New on this PC.
            let there = numbers(saved.data.clone());
            let same = if main {
                here == there
            } else {
                here["preset"] == there["preset"]
            };
            if same {
                self.apply(store, profile, &saved);
            } else {
                w.ask = Some(saved);
            }
            return;
        }
        // The newest change counts.
        let changed_here = here != *base;
        let when = a.settings.changed_at.unwrap_or(0);
        if !changed_here || saved.at >= when {
            self.apply(store, profile, &saved);
        }
    }

    /// The settings of a profile that was made by signing in are here, or
    /// there are none.
    fn settled(&mut self, profile: &str) {
        if let Some(a) = self.accounts.profiles.get_mut(profile) {
            if std::mem::take(&mut a.settings.made) {
                self.save();
            }
        }
    }

    /// Sends the last changes when the game closes; waits a moment for them.
    pub fn finish(&mut self, store: &ConfigStore) {
        if !self.on() {
            return;
        }
        self.send_results(store);
        let main = self.accounts.main().map(String::from);
        for (name, a) in &self.accounts.profiles {
            let ready = self
                .watch
                .get(name)
                .is_some_and(|w| w.known && !w.busy && w.ask.is_none());
            if !ready || !a.settings.on || a.rename || !self.accounts.syncs(name) {
                continue;
            }
            let l = local(store, name, main.as_deref() == Some(name), &a.settings.base);
            if let Some(l) = l.filter(|l| *l != a.settings.base) {
                self.put_settings(name, l);
            }
        }
        self.job(Job::Stop);
        // The thread hangs up when it's done.
        let until = std::time::Instant::now() + CLOSING;
        let mut puts = Vec::new();
        if let Some(events) = &self.events {
            loop {
                let left = until.saturating_duration_since(std::time::Instant::now());
                match events.recv_timeout(left) {
                    Ok(Event::Answer {
                        key: Key::Put(name, data),
                        result: Ok(v),
                    }) => puts.push((name, data, v)),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
        for (name, data, v) in puts {
            if let Some(a) = self.accounts.profiles.get_mut(&name) {
                a.settings.version = v["version"].as_u64().unwrap_or(0);
                a.settings.base = data;
                a.settings.changed_at = None;
            }
        }
        self.save();
    }
}

/// The parts of the settings everybody on a PC shares
/// ([`ConfigStore::followed`]).
const SHARED: [&str; 5] = [
    "gameplay",
    "accuracy_position",
    "theme",
    "favorites",
    "collections",
];

/// A profile's name for the player called `online`: the same where it can be,
/// but never one that results are saved under here.
fn free_name(store: &ConfigStore, online: &str) -> String {
    use stepcraft_config::launchers::{validate_name, MAX_NAME_LEN};
    let fits: String = online
        .chars()
        .filter(|c| validate_name(&format!("a{c}a")).is_ok())
        .take(MAX_NAME_LEN - 4)
        .collect();
    let stem = match fits.trim() {
        "" => "Player",
        s => s,
    };
    let free = |n: &String| !store.launchers().name_taken(n, None) && !store.profile().knows(n);
    let mut names = (1..).map(|k| match k {
        1 => stem.to_string(),
        k => format!("{stem} {k}"),
    });
    names.find(free).unwrap_or_default()
}

/// What a player sees after their name was taken away.
const RENAME: &str = "Your name isn't allowed. Choose a new one on the website.";

/// The next player above, in a play's answer.
fn above(v: &Value) -> Option<(String, u32)> {
    let name = v["above"]["name"].as_str()?;
    Some((name.to_string(), number(&v["above"]["score"])))
}

fn number(v: &Value) -> u32 {
    v.as_u64().unwrap_or(0) as u32
}

fn saved(v: &Value) -> Saved {
    Saved {
        version: v["version"].as_u64().unwrap_or(0),
        at: v["at"].as_u64().unwrap_or(0),
        label: v["label"].as_str().unwrap_or_default().to_string(),
        shared_only: false,
        data: v["data"].clone(),
    }
}

fn board(v: &Value) -> Board {
    let list = |k: &str| -> Vec<Entry> {
        v[k].as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                let s = |k: &str| e[k].as_str().unwrap_or_default().to_string();
                Entry {
                    rank: number(&e["rank"]),
                    name: s("name"),
                    score: number(&e["score"]),
                    grade: s("grade"),
                    full_combo: e["full_combo"] == true,
                    speed: s("speed"),
                    rate: e["rate"].as_f64(),
                    me: e["me"] == true,
                    friend: e["friend"] == true,
                    play: e["play"].as_u64().unwrap_or(0),
                }
            })
            .collect()
    };
    Board {
        top: list("top"),
        near: list("near"),
        total: number(&v["total"]),
        friends: number(&v["friends"]),
        version: v["version"].as_str().unwrap_or_default().into(),
        levels: v["levels"]
            .as_array()
            .into_iter()
            .flatten()
            .map(lists::level)
            .collect(),
    }
}

/// Every number as the same kind, so that `1` and `1.0` compare alike after
/// the trip through the server.
fn numbers(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64()),
        Value::Array(a) => a.into_iter().map(numbers).collect(),
        Value::Object(o) => o.into_iter().map(|(k, v)| (k, numbers(v))).collect(),
        v => v,
    }
}

/// `profile`'s settings here. A PC has one theme and one set of gameplay
/// settings, so only the main profile sends those; for others they stay as
/// the server has them.
fn local(store: &ConfigStore, profile: &str, main: bool, base: &Value) -> Option<Value> {
    let mut v = numbers(store.followed(profile)?);
    if !main {
        let preset = v["preset"].take();
        v = if base.is_object() {
            base.clone()
        } else {
            json!({})
        };
        v["preset"] = preset;
    }
    Some(v)
}

/// What a player who shares their skill profile shows (`/api/details`).
fn details(store: &ConfigStore, profile: &str) -> Option<Value> {
    use stepcraft_gameplay::abilities::{self, Known};
    let l = &store.launchers().launchers[store.launchers().index_of(profile)?];
    let p = store.profile();
    let mut out = json!({});
    for keyboard in [false, true] {
        let e = crate::skill::estimate(p, l, keyboard);
        if e.skill.songs == 0 {
            continue;
        }
        let plays = crate::skill::plays_for(p, l, now_unix());
        let moments = plays
            .iter()
            .filter(|s| s.keyboard == keyboard && s.verdict >= 0)
            .filter_map(|s| s.moments.as_deref());
        let abilities: serde_json::Map<String, Value> = abilities::read(moments)
            .into_iter()
            .filter(|r| r.known != Known::NotYet)
            .map(|r| (r.ability.label().to_lowercase(), json!(r.limit)))
            .collect();
        // The website shows no skill while it is still learning.
        let mut d = json!({
            "songs": e.skill.songs,
            "overall": e.skill.overall,
            "technical": e.skill.technical,
            "abilities": abilities,
        });
        if !keyboard {
            d["fitness"] = json!(e.skill.fitness);
        }
        out[if keyboard { "keyboard" } else { "pad" }] = d;
    }
    // The totals aren't kept by input: they go with the one played last.
    let main = if crate::skill::on_keyboard(l) {
        "keyboard"
    } else {
        "pad"
    };
    if let (Some(d), Some(t)) = (out.get_mut(main), p.players.get(profile)) {
        d["plays"] = json!(t.plays_total);
        d["steps"] = json!(t.steps_total);
    }
    Some(out)
}

#[cfg(test)]
mod tests;
