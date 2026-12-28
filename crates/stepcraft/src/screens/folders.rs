//! The folder picker behind Settings > Songs > "+ Add folder...": places on
//! the left (this computer's folders and drives, computers on the network),
//! the folders of the one that is open in the middle, and what songs the
//! marked folder holds on the right. A path can be typed or pasted too.
//!
//! Everything works with a pad alone: Up/Down move, Start or Right opens,
//! Left goes one folder up, Back goes to the places and then out. Typing has
//! keys on the screen for that reason; a real keyboard types straight into the
//! field. Folders are read on worker threads, so a slow disk or a network
//! that doesn't answer never holds up the picture.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use stepcraft_config::bindings::Action;
use stepcraft_config::netpath::{self, Address};
use stepcraft_render::{Align, Color, Frame, Rect};

use crate::app::{Ctx, Input, Request, TextKey};
use crate::hints::Press;
use crate::library::{has_simfile, sorted_subdirs};
use crate::net::{self, Fail, Gone, SignIn, Task};
use crate::theme::{self, pal, Fonts, H, W};
use crate::ui::{self, hit, Dir};

const TOP: f32 = 140.0;
const PANEL_H: f32 = H - 110.0 - TOP;
const PLACES: Rect = Rect {
    x: 64.0,
    y: TOP,
    w: 420.0,
    h: PANEL_H,
};
const LIST: Rect = Rect {
    x: 508.0,
    y: TOP,
    w: 880.0,
    h: PANEL_H,
};
const SIDE: Rect = Rect {
    x: 1412.0,
    y: TOP,
    w: W - 64.0 - 1412.0,
    h: PANEL_H,
};
const ROW_H: f32 = 56.0;
const ROW_GAP: f32 = 6.0;
const HEADER_H: f32 = 40.0;
/// The path bar over the folders.
const BAR_H: f32 = 60.0;
/// A folder that takes longer than this doesn't answer.
const PATIENCE: f64 = 45.0;
/// The marked folder is looked into once the cursor rests on it.
const REST: f64 = 0.25;
/// Longest a look for songs takes; then it says "at least".
const LOOK: Duration = Duration::from_secs(5);
/// Computers come and go: ask around again this often.
const FIND_EVERY: f64 = 12.0;
const REPEAT_DELAY: f64 = 0.38;
const REPEAT_EVERY: f64 = 0.07;

/// What the player did with the picker.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Still open.
    Open,
    Cancelled,
    /// Use this folder; as the settings keep it.
    Picked(String),
}

/// Something that can be opened.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Spot {
    Folder(PathBuf),
    /// A computer on the network, or a folder on it.
    Network(Address),
}

impl Spot {
    /// A folder on this machine, or the network folder a path stands for.
    fn of(dir: PathBuf) -> Self {
        match Address::of(&dir) {
            Some(a) => Spot::Network(a),
            None => Spot::Folder(dir),
        }
    }

    /// What somebody typed or pasted. `~` is the home folder.
    fn parse(text: &str, config: &Path) -> Option<Self> {
        let t = text.trim();
        let t = t.strip_prefix("file://").unwrap_or(t);
        // Windows' "Copy as path" puts quotes around it.
        let t = t.trim_matches(['"', '\'']).trim();
        if t.is_empty() {
            return None;
        }
        if let Some(rest) = t.strip_prefix('~') {
            let rest = rest.trim_start_matches(['/', '\\']);
            return home().map(|h| Spot::Folder(if rest.is_empty() { h } else { h.join(rest) }));
        }
        let dir = netpath::resolve(config, t);
        Some(match Address::parse(t) {
            // `//mnt/songs` can be a folder of this machine.
            Some(a) if a.share.is_empty() || dir == a.local() => Spot::Network(a),
            _ => Spot::of(dir),
        })
    }

    /// As shown, and as the settings keep it.
    fn text(&self) -> String {
        match self {
            Spot::Folder(d) => d.display().to_string(),
            Spot::Network(a) => a.text(),
        }
    }

    /// The last part of it.
    fn name(&self) -> String {
        match self {
            Spot::Folder(d) => d
                .file_name()
                .map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into()),
            Spot::Network(a) => a
                .rest
                .last()
                .or(Some(&a.share).filter(|s| !s.is_empty()))
                .unwrap_or(&a.server)
                .clone(),
        }
    }

    fn up(&self) -> Option<Spot> {
        match self {
            Spot::Folder(d) => d.parent().map(|p| Spot::Folder(p.into())),
            Spot::Network(a) => a.parent().map(Spot::Network),
        }
    }

    /// Where it is on this machine; `None` for a whole computer.
    fn dir(&self) -> Option<PathBuf> {
        match self {
            Spot::Folder(d) => Some(d.clone()),
            Spot::Network(a) => (!a.share.is_empty()).then(|| a.local()),
        }
    }

    fn is_network(&self) -> bool {
        matches!(self, Spot::Network(_))
    }
}

fn home() -> Option<PathBuf> {
    ["USERPROFILE", "HOME"]
        .iter()
        .find_map(std::env::var_os)
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
}

/// A row on the left.
#[derive(Debug, Clone, PartialEq)]
enum Place {
    Header(&'static str),
    /// Type or paste a path.
    Type,
    Spot {
        label: String,
        icon: Icon,
        spot: Spot,
    },
    /// Name a computer that didn't show up.
    Computer,
    /// Computers are being looked for, or none answered.
    Note(&'static str),
}

impl Place {
    fn selectable(&self) -> bool {
        !matches!(self, Place::Header(_) | Place::Note(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Icon {
    Folder,
    Drive,
    Computer,
    Type,
}

/// This machine's own places. Asks the disks, so it runs on a thread.
fn own_places() -> Vec<Place> {
    let mut out = Vec::new();
    let mut add = |label: &str, dir: PathBuf| {
        if dir.is_dir() {
            out.push(Place::Spot {
                label: label.into(),
                icon: Icon::Folder,
                spot: Spot::Folder(dir),
            });
        }
    };
    add("Batocera's games", "/userdata/roms".into());
    if let Some(h) = home().filter(|h| !h.starts_with("/userdata")) {
        add("Home", h.clone());
        for name in ["Desktop", "Downloads", "Music", "Dropbox", "OneDrive"] {
            add(name, h.join(name));
        }
    }
    let mut drives = net::drives();
    if cfg!(unix) {
        drives.push(net::Drive {
            label: "Whole system (/)".into(),
            dir: "/".into(),
            network: false,
        });
    }
    // The network ones come last: `places` puts its own header before them.
    drives.sort_by_key(|d| d.network);
    out.extend(drives.into_iter().map(|d| Place::Spot {
        label: d.label,
        icon: if d.network {
            Icon::Computer
        } else {
            Icon::Drive
        },
        spot: Spot::Folder(d.dir),
    }));
    out
}

/// The left column: own places, then the network.
fn places(own: &[Place], known: &[String], found: &[String], looking: bool) -> Vec<Place> {
    let network = |p: &&Place| {
        matches!(
            p,
            Place::Spot {
                icon: Icon::Computer,
                ..
            }
        )
    };
    let mut out = vec![Place::Type, Place::Header("THIS COMPUTER")];
    out.extend(own.iter().filter(|p| !network(p)).cloned());
    out.push(Place::Header("NETWORK"));
    out.extend(own.iter().filter(network).cloned());
    let mut names: Vec<&String> = Vec::new();
    for n in known.iter().chain(found) {
        if !names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
            names.push(n);
        }
    }
    names.sort_by_key(|n| n.to_lowercase());
    out.extend(names.iter().map(|n| Place::Spot {
        label: (*n).clone(),
        icon: Icon::Computer,
        spot: Spot::Network(Address {
            server: (*n).clone(),
            share: String::new(),
            rest: Vec::new(),
        }),
    }));
    if names.is_empty() {
        out.push(Place::Note(if looking {
            "Looking for computers\u{2026}"
        } else {
            "No computers answered"
        }));
    }
    out.push(Place::Computer);
    out
}

/// What is in the open place.
enum Listing {
    Nothing,
    Reading(Task<Result<Vec<Spot>, Fail>>, f64),
    Ready(Vec<Spot>),
    Failed(Fail),
}

/// The folders in a place, connecting to it first when it's on the network.
fn read(config: &Path, spot: &Spot) -> Result<Vec<Spot>, Fail> {
    if let (Spot::Network(a), None) = (spot, spot.dir()) {
        let shares = net::shares(config, &a.server)?;
        return Ok(shares
            .into_iter()
            .map(|s| Spot::Network(a.join(&s.name)))
            .collect());
    }
    let dir = spot.dir().ok_or(Fail::NoFolder)?;
    net::open(config, &dir)?;
    let mut subs = sorted_subdirs(&dir);
    subs.retain(|d| {
        let n = d.file_name().map(|n| n.to_string_lossy().to_lowercase());
        !n.is_some_and(|n| n.starts_with('$') || n == "system volume information")
    });
    subs.sort_by_cached_key(|d| d.to_string_lossy().to_lowercase());
    Ok(subs
        .into_iter()
        .map(|d| match spot {
            Spot::Network(a) => {
                let n = d.file_name().unwrap_or_default().to_string_lossy();
                Spot::Network(a.join(&n))
            }
            Spot::Folder(_) => Spot::Folder(d),
        })
        .collect())
}

/// The songs a folder would bring.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Songs {
    songs: usize,
    /// Pack names, the first few of `packs`.
    names: Vec<String>,
    packs: usize,
    /// There may be more: the look took too long.
    more: bool,
    /// The folder is one song itself.
    is_song: bool,
}

/// Names of packs kept for the right column.
const NAMES: usize = 9;

/// Counts songs where the scan would find them ([`crate::library::song_dirs`]):
/// in a pack, a folder of packs or groups of packs, or in its `Songs` folder.
fn count_songs(dir: &Path, stop: &AtomicBool) -> Songs {
    let mut out = Songs {
        is_song: has_simfile(dir),
        ..Songs::default()
    };
    if out.is_song {
        return out;
    }
    let end = Instant::now() + LOOK;
    let songs = dir.join("Songs");
    let top = if songs.is_dir() {
        songs
    } else {
        dir.to_path_buf()
    };
    // Breadth first: a big first pack doesn't hide that there are others.
    let mut level = vec![top];
    for depth in 1..=3 {
        let mut next = Vec::new();
        for d in level {
            let mut here = 0;
            for sub in sorted_subdirs(&d) {
                if stop.load(Ordering::Relaxed) || Instant::now() > end {
                    out.more = true;
                    break;
                }
                if has_simfile(&sub) {
                    here += 1;
                } else if depth < 3 {
                    next.push(sub);
                }
            }
            if here > 0 {
                out.songs += here;
                out.packs += 1;
                if out.names.len() < NAMES {
                    let n = d.file_name().map(|n| n.to_string_lossy().into_owned());
                    out.names.extend(n);
                }
            }
            if out.more {
                return out;
            }
        }
        level = next;
    }
    out
}

/// A look into the marked folder. Dropping it ends the look.
struct Looking {
    spot: Spot,
    task: Task<Songs>,
    stop: Arc<AtomicBool>,
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What is being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    Path,
    Computer,
    /// The name for a computer or share.
    Name(Address),
    /// The password, with the name.
    Password(Address, String),
}

struct Typing {
    ask: Ask,
    text: String,
    /// The key marked for a pad: row, column.
    key: [usize; 2],
    shift: bool,
    symbols: bool,
    /// What was wrong with the last try.
    error: Option<String>,
}

/// A row in the middle.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    Use,
    Up(Spot),
    Open(Spot),
    SignIn,
    Again,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Places,
    List,
}

type Signed = Result<(), Fail>;

pub struct FolderPicker {
    config: PathBuf,
    /// Song folders already in the settings.
    listed: Vec<Spot>,
    column: Column,
    own: Vec<Place>,
    own_task: Option<Task<Vec<Place>>>,
    known: Vec<String>,
    found: Vec<String>,
    finding: Option<Task<Vec<net::find::Computer>>>,
    found_at: Option<f64>,
    place: usize,
    place_scroll: usize,
    at: Option<Spot>,
    listing: Listing,
    row: usize,
    scroll: usize,
    /// The folder to mark once the listing is there (the one just left).
    mark: Option<Spot>,
    songs: HashMap<Spot, Songs>,
    looking: Option<Looking>,
    marked: Option<(Spot, f64)>,
    typing: Option<Typing>,
    /// Signing in: where, and as whom.
    signing: Option<(Address, String, Task<Signed>)>,
    repeat: Option<(Action, f64)>,
}

impl FolderPicker {
    pub fn new(ctx: &Ctx) -> Self {
        let roots = ctx.store.song_roots();
        let listed: Vec<Spot> = roots.into_iter().map(Spot::of).collect();
        let known = listed
            .iter()
            .filter_map(|s| match s {
                Spot::Network(a) => Some(a.server.clone()),
                Spot::Folder(_) => None,
            })
            .collect();
        FolderPicker {
            config: ctx.store.dir().to_path_buf(),
            listed,
            column: Column::Places,
            own: Vec::new(),
            own_task: Some(net::task("places", own_places)),
            known,
            found: Vec::new(),
            finding: None,
            found_at: None,
            place: 0,
            place_scroll: 0,
            at: None,
            listing: Listing::Nothing,
            row: 0,
            scroll: 0,
            mark: None,
            songs: HashMap::new(),
            looking: None,
            marked: None,
            typing: None,
            signing: None,
            repeat: None,
        }
    }

    fn places(&self) -> Vec<Place> {
        places(&self.own, &self.known, &self.found, self.found_at.is_none())
    }

    /// The left column changes under the cursor; it stays on its row.
    fn keep_place(&mut self, change: impl FnOnce(&mut Self)) {
        let was = self.places().get(self.place).cloned();
        change(self);
        let now = self.places();
        if let Some(i) = was.and_then(|w| now.iter().position(|p| *p == w)) {
            self.place = i;
        }
        if !now.get(self.place).is_some_and(Place::selectable) {
            self.place = 0;
        }
    }

    fn rows(&self) -> Vec<Row> {
        let Some(at) = &self.at else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let up = at.up().map(Row::Up);
        match &self.listing {
            Listing::Ready(list) => {
                if at.dir().is_some() {
                    out.push(Row::Use);
                }
                out.extend(up);
                out.extend(list.iter().cloned().map(Row::Open));
                if matches!(at, Spot::Network(a) if a.share.is_empty()) {
                    out.push(Row::SignIn);
                }
            }
            Listing::Failed(f) => {
                if at.is_network() && !matches!(f, Fail::NoComputer | Fail::NoFolder) {
                    out.push(Row::SignIn);
                }
                out.push(Row::Again);
                out.extend(up);
            }
            _ => out.extend(up),
        }
        out
    }

    fn go(&mut self, now: f64, spot: Spot) {
        let (config, s) = (self.config.clone(), spot.clone());
        self.listing = Listing::Reading(net::task("folders", move || read(&config, &s)), now);
        self.at = Some(spot);
        self.column = Column::List;
        self.row = 0;
        self.scroll = 0;
    }

    fn go_up(&mut self, now: f64) {
        let here = self.at.clone();
        match here.as_ref().and_then(Spot::up) {
            Some(up) => {
                self.go(now, up);
                self.mark = here;
            }
            None => self.column = Column::Places,
        }
    }

    fn ask(&mut self, ctx: &mut Ctx, ask: Ask, error: Option<String>) {
        let text = match (&ask, &self.at) {
            (Ask::Path, Some(at)) => at.text(),
            _ => String::new(),
        };
        self.typing = Some(Typing {
            ask,
            text,
            key: [1, 0],
            shift: false,
            symbols: false,
            error,
        });
        self.repeat = None;
        ctx.set_text_input(true);
    }

    fn stop_typing(&mut self, ctx: &mut Ctx) -> Option<Typing> {
        ctx.set_text_input(false);
        self.repeat = None;
        self.typing.take()
    }

    /// The typed text is finished.
    fn typed(&mut self, ctx: &mut Ctx) {
        let Some(t) = self.typing.as_ref() else {
            return;
        };
        let text = t.text.trim().to_string();
        if text.is_empty() && !matches!(t.ask, Ask::Password(..)) {
            return;
        }
        let Some(t) = self.stop_typing(ctx) else {
            return;
        };
        match t.ask {
            Ask::Path => {
                if let Some(s) = Spot::parse(&text, &self.config) {
                    self.go(ctx.now, s);
                }
            }
            Ask::Computer => {
                let named = Address::parse(&text)
                    .or_else(|| Address::parse(&format!("//{}", text.trim_start_matches('/'))));
                match named {
                    Some(a) => {
                        self.keep_place(|s| s.known.push(a.server.clone()));
                        self.go(ctx.now, Spot::Network(a));
                    }
                    None => {
                        let e = "That isn't a computer's name or address".to_string();
                        self.ask(ctx, Ask::Computer, Some(e));
                    }
                }
            }
            Ask::Name(at) => self.ask(ctx, Ask::Password(at, text), None),
            // A password may start or end with a space.
            Ask::Password(at, name) => {
                let who = SignIn {
                    name: name.clone(),
                    password: t.text,
                };
                let (config, a) = (self.config.clone(), at.clone());
                let task = net::task("sign-in", move || net::sign_in(&config, &a, Some(&who)));
                self.signing = Some((at, name, task));
            }
        }
    }

    fn sign_in(&mut self, ctx: &mut Ctx, error: Option<String>) {
        if let Some(Spot::Network(a)) = self.at.clone() {
            self.ask(ctx, Ask::Name(a), error);
        }
    }

    fn activate(&mut self, ctx: &mut Ctx, row: Row) -> Outcome {
        match row {
            Row::Use => {
                if let Some(at) = &self.at {
                    return Outcome::Picked(at.text());
                }
            }
            Row::Up(_) => self.go_up(ctx.now),
            Row::Open(s) => self.go(ctx.now, s),
            Row::SignIn => self.sign_in(ctx, None),
            Row::Again => {
                if let Some(at) = self.at.clone() {
                    self.go(ctx.now, at);
                }
            }
        }
        Outcome::Open
    }

    fn activate_place(&mut self, ctx: &mut Ctx, i: usize) {
        match self.places().get(i) {
            Some(Place::Type) => self.ask(ctx, Ask::Path, None),
            Some(Place::Computer) => self.ask(ctx, Ask::Computer, None),
            Some(Place::Spot { spot, .. }) => self.go(ctx.now, spot.clone()),
            _ => {}
        }
    }

    // ---- what the threads bring -----------------------------------------------------

    fn collect(&mut self, ctx: &mut Ctx) {
        if let Some(Ok(Some(own))) = self.own_task.as_ref().map(Task::poll) {
            self.own_task = None;
            self.keep_place(|s| s.own = own);
        }
        match self.finding.as_ref().map(Task::poll) {
            Some(Ok(None)) => {}
            Some(done) => {
                self.finding = None;
                self.found_at = Some(ctx.now);
                let mut names = done.ok().flatten().unwrap_or_default();
                // One that misses a round stays.
                names.retain(|c| !self.found.contains(&c.name));
                if !names.is_empty() {
                    self.keep_place(|s| s.found.extend(names.into_iter().map(|c| c.name)));
                }
            }
            None if self.found_at.is_none_or(|t| ctx.now - t > FIND_EVERY) => {
                self.finding = Some(net::task("net-find", net::find::computers));
            }
            None => {}
        }
        if let Listing::Reading(task, since) = &self.listing {
            let got = match task.poll() {
                Ok(Some(r)) => Some(r),
                Ok(None) if ctx.now - since > PATIENCE => Some(Err(Fail::Slow)),
                Ok(None) => None,
                Err(Gone) => Some(Err(Fail::Slow)),
            };
            match got {
                Some(Ok(list)) => {
                    self.listing = Listing::Ready(list);
                    let mark = self.mark.take();
                    let rows = self.rows();
                    self.row = mark
                        .and_then(|m| rows.iter().position(|r| *r == Row::Open(m.clone())))
                        .unwrap_or(0);
                }
                Some(Err(f)) => {
                    let wants = f == Fail::SignIn;
                    self.mark = None;
                    self.listing = Listing::Failed(f);
                    self.row = 0;
                    if wants && self.typing.is_none() && self.column == Column::List {
                        self.sign_in(ctx, None);
                    }
                }
                None => {}
            }
        }
        if let Some((at, name, task)) = &self.signing {
            let (at, name) = (at.clone(), name.clone());
            match task.poll() {
                Ok(None) => {}
                Ok(Some(Ok(()))) => {
                    self.signing = None;
                    self.go(ctx.now, Spot::Network(at));
                }
                Ok(Some(Err(Fail::SignIn))) => {
                    self.signing = None;
                    let e = "That name and password didn't work".to_string();
                    self.ask(ctx, Ask::Name(at), Some(e));
                    if let Some(t) = &mut self.typing {
                        t.text = name;
                    }
                }
                Ok(Some(Err(f))) => {
                    self.signing = None;
                    self.listing = Listing::Failed(f);
                }
                Err(Gone) => self.signing = None,
            }
        }
        self.look(ctx.now);
    }

    /// The folder the right column is about.
    fn subject(&self) -> Option<Spot> {
        if self.column == Column::Places {
            return self.at.clone().filter(|s| s.dir().is_some());
        }
        match self.rows().get(self.row) {
            Some(Row::Use) => self.at.clone(),
            Some(Row::Open(s)) => s.dir().map(|_| s.clone()),
            _ => None,
        }
    }

    /// Looks for songs in the marked folder once the cursor rests.
    fn look(&mut self, now: f64) {
        let subject = self.subject();
        if self.marked.as_ref().map(|m| &m.0) != subject.as_ref() {
            self.marked = subject.clone().map(|s| (s, now));
        }
        if let Some(l) = &self.looking {
            match l.task.poll() {
                Ok(Some(songs)) => {
                    self.songs.insert(l.spot.clone(), songs);
                    self.looking = None;
                }
                Err(Gone) => self.looking = None,
                Ok(None) if subject.as_ref() != Some(&l.spot) => self.looking = None,
                Ok(None) => return,
            }
        }
        let Some((spot, since)) = &self.marked else {
            return;
        };
        // A share that isn't open yet would have to be connected for this.
        let closed =
            matches!(spot, Spot::Network(a) if a.rest.is_empty()) && self.at.as_ref() != Some(spot);
        if now - since < REST || self.songs.contains_key(spot) || closed {
            return;
        }
        if self.at.as_ref() == Some(spot) && !matches!(self.listing, Listing::Ready(_)) {
            return;
        }
        let Some(dir) = spot.dir() else { return };
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        self.looking = Some(Looking {
            spot: spot.clone(),
            task: net::task("song-count", move || count_songs(&dir, &s)),
            stop,
        });
    }

    // ---- input ------------------------------------------------------------------------

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Outcome {
        self.collect(ctx);
        if self.typing.is_some() {
            self.update_typing(ctx, inputs);
            return Outcome::Open;
        }
        ctx.takes_paste = true;
        if let Some(t) = ctx.pasted.take() {
            if let Some(s) = Spot::parse(&t, &self.config) {
                self.go(ctx.now, s);
            }
        }
        let o = self.mouse(ctx);
        if o != Outcome::Open {
            return o;
        }
        let mut acts: Vec<Action> = Vec::new();
        for i in inputs {
            if i.pressed {
                acts.push(i.action);
                self.repeat = matches!(i.action, Action::Up | Action::Down)
                    .then_some((i.action, ctx.now + REPEAT_DELAY));
            } else if self.repeat.is_some_and(|r| r.0 == i.action) {
                self.repeat = None;
            }
        }
        if let Some((a, at)) = self.repeat.filter(|r| ctx.now >= r.1) {
            acts.push(a);
            self.repeat = Some((a, at + REPEAT_EVERY));
        }
        for a in acts {
            let o = self.act(ctx, a);
            if o != Outcome::Open {
                return o;
            }
            if self.typing.is_some() {
                break;
            }
        }
        self.keep_visible();
        Outcome::Open
    }

    fn act(&mut self, ctx: &mut Ctx, a: Action) -> Outcome {
        match (a, self.column) {
            (Action::Up, _) => self.step(-1),
            (Action::Down, _) => self.step(1),
            (Action::Start | Action::Right, Column::Places) => {
                // Right goes back to an open folder; Start opens the marked place.
                if a == Action::Right && self.at.is_some() {
                    self.column = Column::List;
                } else {
                    self.activate_place(ctx, self.place);
                }
            }
            (Action::Start | Action::Right, Column::List) => {
                if let Some(r) = self.rows().get(self.row).cloned() {
                    // Right only ever goes deeper.
                    if a == Action::Start || matches!(r, Row::Open(_)) {
                        return self.activate(ctx, r);
                    }
                }
            }
            (Action::Left, Column::List) => self.go_up(ctx.now),
            (Action::Back, Column::List) => self.column = Column::Places,
            (Action::Back, Column::Places) => return Outcome::Cancelled,
            _ => {}
        }
        Outcome::Open
    }

    fn step(&mut self, d: i32) {
        match self.column {
            Column::Places => {
                let list = self.places();
                let mut i = self.place as i32 + d;
                while let Some(p) = usize::try_from(i).ok().and_then(|i| list.get(i)) {
                    if p.selectable() {
                        self.place = i as usize;
                        break;
                    }
                    i += d;
                }
            }
            Column::List => {
                let n = self.rows().len().max(1) as i32;
                self.row = (self.row as i32 + d).clamp(0, n - 1) as usize;
            }
        }
    }

    fn update_typing(&mut self, ctx: &mut Ctx, inputs: &[Input]) {
        for k in std::mem::take(&mut ctx.text) {
            match k {
                TextKey::Enter | TextKey::Tab => {
                    self.typed(ctx);
                    return;
                }
                TextKey::Escape => {
                    self.stop_typing(ctx);
                    return;
                }
                TextKey::Char(s) => self.put(&s),
                TextKey::Backspace => self.rub_out(),
                _ => {}
            }
        }
        if ctx.pointer.take_right_click() {
            self.stop_typing(ctx);
            return;
        }
        if let Some((c, held)) = ctx.pointer.take_press() {
            let Some(t) = &self.typing else { return };
            let on = keys(t)
                .into_iter()
                .find(|(_, _, r)| r.contains(c))
                .map(|(at, k, _)| (at, k));
            if let Some((at, k)) = on {
                if !held || matches!(k, Key::Char(_) | Key::Delete) {
                    if let Some(t) = &mut self.typing {
                        t.key = at;
                    }
                    self.press(ctx, k);
                }
                return;
            }
            if !held && !CARD.contains(c) {
                self.stop_typing(ctx);
            }
            return;
        }
        let mut acts = Vec::new();
        for i in inputs {
            if i.pressed {
                acts.push(i.action);
                self.repeat = Some((i.action, ctx.now + REPEAT_DELAY));
            } else if self.repeat.is_some_and(|r| r.0 == i.action) {
                self.repeat = None;
            }
        }
        if let Some((a, at)) = self.repeat.filter(|r| ctx.now >= r.1) {
            if !matches!(a, Action::Back) {
                acts.push(a);
            }
            self.repeat = Some((a, at + REPEAT_EVERY * 1.5));
        }
        for a in acts {
            let Some(t) = &mut self.typing else { return };
            match a {
                Action::Up | Action::Down | Action::Left | Action::Right => {
                    t.key = move_key(t.symbols, t.key, a);
                }
                Action::Start => {
                    let k = keys(t).into_iter().find(|k| k.0 == t.key).map(|k| k.1);
                    if let Some(k) = k {
                        self.press(ctx, k);
                    }
                }
                Action::Back => {
                    self.stop_typing(ctx);
                    return;
                }
                _ => {}
            }
        }
    }

    fn put(&mut self, s: &str) {
        if let Some(t) = &mut self.typing {
            t.text.extend(s.chars().filter(|c| !c.is_control()));
            t.error = None;
        }
    }

    fn rub_out(&mut self) {
        if let Some(t) = &mut self.typing {
            t.text.pop();
        }
    }

    fn press(&mut self, ctx: &mut Ctx, k: Key) {
        match k {
            Key::Char(c) => {
                self.put(&c.to_string());
                if let Some(t) = &mut self.typing {
                    t.shift = false;
                }
            }
            Key::Space => self.put(" "),
            Key::Delete => self.rub_out(),
            Key::Paste => ctx.requests.push(Request::Paste),
            Key::Clear => {
                if let Some(t) = &mut self.typing {
                    t.text.clear();
                }
            }
            Key::Shift => {
                if let Some(t) = &mut self.typing {
                    t.shift = !t.shift;
                }
            }
            Key::Symbols => {
                if let Some(t) = &mut self.typing {
                    t.symbols = !t.symbols;
                }
            }
            Key::Done => self.typed(ctx),
        }
    }

    // ---- mouse ------------------------------------------------------------------------

    fn mouse(&mut self, ctx: &mut Ctx) -> Outcome {
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            let over_places = hit(ctx.pointer.pos, PLACES);
            let (at, n, per) = if over_places {
                let n = self.places().len();
                (&mut self.place_scroll, n, self::per_page(PLACES_ROWS))
            } else {
                let n = self.rows().len();
                (&mut self.scroll, n, self::per_page(LIST_ROWS))
            };
            *at = (*at as i32 + scroll).clamp(0, n.saturating_sub(per) as i32) as usize;
        }
        if ctx.pointer.take_right_click() {
            return self.act(ctx, Action::Back);
        }
        let Some((c, false)) = ctx.pointer.take_press() else {
            return Outcome::Open;
        };
        if back_hint().contains(c) {
            return Outcome::Cancelled;
        }
        if BAR.contains(c) {
            self.ask(ctx, Ask::Path, None);
            return Outcome::Open;
        }
        for i in 0..self.places().len() {
            if row_rect(PLACES_ROWS, i, self.place_scroll).is_some_and(|r| r.contains(c)) {
                if self.places()[i].selectable() {
                    self.column = Column::Places;
                    self.place = i;
                    self.activate_place(ctx, i);
                }
                return Outcome::Open;
            }
        }
        for (i, row) in self.rows().into_iter().enumerate() {
            if row_rect(LIST_ROWS, i, self.scroll).is_some_and(|r| r.contains(c)) {
                self.column = Column::List;
                self.row = i;
                return self.activate(ctx, row);
            }
        }
        Outcome::Open
    }

    fn keep_visible(&mut self) {
        let keep = |at: usize, scroll: &mut usize, n: usize, per: usize| {
            if at < *scroll {
                *scroll = at;
            } else if at >= *scroll + per {
                *scroll = at + 1 - per;
            }
            *scroll = (*scroll).min(n.saturating_sub(per));
        };
        let (places, rows) = (self.places().len(), self.rows().len());
        self.row = self.row.min(rows.saturating_sub(1));
        if self.repeat.is_some() || self.marked.is_some() {
            keep(self.row, &mut self.scroll, rows, per_page(LIST_ROWS));
        }
        if self.column == Column::Places {
            let per = per_page(PLACES_ROWS);
            // The first row brings its header along.
            let at = if self.place <= 2 { 0 } else { self.place };
            keep(at, &mut self.place_scroll, places, per);
        }
    }
}

// ---- the keys on the screen -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Char(char),
    Shift,
    Symbols,
    Space,
    Clear,
    Paste,
    Delete,
    Done,
}

const LETTERS: [&str; 5] = [
    "1234567890",
    "qwertyuiop",
    "asdfghjkl-",
    "zxcvbnm._@",
    "\\/:~&'()+,",
];
const SYMBOLS: [&str; 5] = [
    "!\"#$%&'()*",
    "+,-./:;<=>",
    "?@[\\]^_`{|",
    "}~\u{a3}\u{20ac}\u{a7}\u{b0}\u{e4}\u{f6}\u{fc}\u{df}",
    "\u{e9}\u{e8}\u{ea}\u{e0}\u{e7}\u{f1}\u{f8}\u{e5}\u{e6}\u{f3}",
];
/// The bottom row and how many letter keys wide each is.
const BOTTOM: [(Key, usize); 7] = [
    (Key::Shift, 1),
    (Key::Symbols, 1),
    (Key::Space, 2),
    (Key::Clear, 1),
    (Key::Paste, 1),
    (Key::Delete, 2),
    (Key::Done, 2),
];
const COLS: usize = 10;

const CARD: Rect = Rect {
    x: (W - 1120.0) * 0.5,
    y: 170.0,
    w: 1120.0,
    h: 740.0,
};
const KEY_W: f32 = 98.0;
const KEY_H: f32 = 64.0;
const KEY_GAP: f32 = 8.0;

/// Every key: its place in the grid, what it does, where it is.
fn keys(t: &Typing) -> Vec<([usize; 2], Key, Rect)> {
    let grid_w = COLS as f32 * (KEY_W + KEY_GAP) - KEY_GAP;
    let (x0, y0) = (CARD.x + (CARD.w - grid_w) * 0.5, CARD.y + 268.0);
    let rect = |row: usize, col: usize, span: usize| {
        Rect::new(
            x0 + col as f32 * (KEY_W + KEY_GAP),
            y0 + row as f32 * (KEY_H + KEY_GAP),
            span as f32 * (KEY_W + KEY_GAP) - KEY_GAP,
            KEY_H,
        )
    };
    let page = if t.symbols { SYMBOLS } else { LETTERS };
    let mut out = Vec::new();
    for (r, line) in page.iter().enumerate() {
        for (c, ch) in line.chars().enumerate() {
            let ch = if t.shift {
                ch.to_uppercase().next().unwrap_or(ch)
            } else {
                ch
            };
            out.push(([r, c], Key::Char(ch), rect(r, c, 1)));
        }
    }
    let mut col = 0;
    for (k, span) in BOTTOM {
        out.push(([page.len(), col], k, rect(page.len(), col, span)));
        col += span;
    }
    out
}

/// The key next to `at`; at an edge it comes in on the other side.
fn move_key(symbols: bool, at: [usize; 2], a: Action) -> [usize; 2] {
    let rows = if symbols {
        SYMBOLS.len()
    } else {
        LETTERS.len()
    } + 1;
    let [mut r, mut c] = at;
    // Columns the bottom row's keys start in.
    let starts: Vec<usize> = BOTTOM
        .iter()
        .scan(0, |x, (_, w)| {
            let s = *x;
            *x += w;
            Some(s)
        })
        .collect();
    match a {
        Action::Up => r = (r + rows - 1) % rows,
        Action::Down => r = (r + 1) % rows,
        Action::Left | Action::Right => {
            let d = if a == Action::Left { -1 } else { 1 };
            if r + 1 == rows {
                let i = starts.iter().rposition(|s| *s <= c).unwrap_or(0) as i32;
                c = starts[(i + d).rem_euclid(starts.len() as i32) as usize];
            } else {
                c = (c as i32 + d).rem_euclid(COLS as i32) as usize;
            }
        }
        _ => {}
    }
    if r + 1 == rows {
        c = starts.iter().copied().rfind(|s| *s <= c).unwrap_or(0);
    }
    [r, c]
}

// ---- layout ---------------------------------------------------------------------------

const PLACES_ROWS: Rect = Rect {
    x: PLACES.x + 16.0,
    y: PLACES.y + 16.0,
    w: PLACES.w - 32.0,
    h: PLACES.h - 32.0,
};
const BAR: Rect = Rect {
    x: LIST.x + 16.0,
    y: LIST.y + 16.0,
    w: LIST.w - 32.0,
    h: BAR_H,
};
const LIST_ROWS: Rect = Rect {
    x: LIST.x + 16.0,
    y: LIST.y + 16.0 + BAR_H + 16.0,
    w: LIST.w - 32.0,
    h: LIST.h - 48.0 - BAR_H,
};

fn per_page(area: Rect) -> usize {
    ((area.h + ROW_GAP) / (ROW_H + ROW_GAP)).floor() as usize
}

fn row_rect(area: Rect, i: usize, scroll: usize) -> Option<Rect> {
    let k = i.checked_sub(scroll)?;
    (k < per_page(area)).then(|| {
        let y = area.y + k as f32 * (ROW_H + ROW_GAP);
        Rect::new(area.x, y, area.w, ROW_H)
    })
}

/// The CANCEL hint in the footer.
fn back_hint() -> Rect {
    Rect::new(W - 64.0 - 180.0, H - 74.0, 180.0, 40.0)
}

// ---- drawing --------------------------------------------------------------------------

fn icon(frame: &mut Frame<'_>, i: Icon, c: [f32; 2], color: Color) {
    let bg = pal().tile;
    let [x, y] = c;
    match i {
        Icon::Folder => {
            frame.round_rect(Rect::new(x - 13.0, y - 11.0, 12.0, 8.0), 2.5, color);
            frame.round_rect(Rect::new(x - 13.0, y - 7.0, 26.0, 18.0), 3.0, color);
        }
        Icon::Drive => {
            frame.round_rect(Rect::new(x - 13.0, y - 8.0, 26.0, 16.0), 4.0, color);
            frame.round_rect(Rect::new(x + 4.0, y - 2.0, 4.0, 4.0), 2.0, bg);
        }
        Icon::Computer => {
            frame.round_rect(Rect::new(x - 13.0, y - 11.0, 26.0, 17.0), 3.0, color);
            frame.round_rect(Rect::new(x - 10.0, y - 8.0, 20.0, 11.0), 1.5, bg);
            frame.round_rect(Rect::new(x - 7.0, y + 8.0, 14.0, 3.0), 1.5, color);
        }
        Icon::Type => {
            frame.round_border(Rect::new(x - 14.0, y - 9.0, 28.0, 18.0), 4.0, 2.0, color);
            frame.rect(Rect::new(x - 8.0, y - 5.0, 2.0, 10.0), color);
        }
    }
}

/// Shortens a path from the front, where it says least.
fn fit_end(frame: &Frame<'_>, f: &Fonts, s: &str, px: f32, max_w: f32) -> String {
    if frame.measure_text(f.semi, s, px)[0] <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let t: String = "...".chars().chain(chars[mid..].iter().copied()).collect();
        if frame.measure_text(f.semi, &t, px)[0] <= max_w {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    "...".chars().chain(chars[lo..].iter().copied()).collect()
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl FolderPicker {
    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        theme::backdrop(frame);
        let text = pal().text;
        ui::label(
            frame,
            f.bold,
            "Add a song folder",
            64.0,
            77.0,
            48.0,
            text,
            Align::Left,
        );
        let x = 84.0 + frame.measure_text(f.bold, "Add a song folder", 48.0)[0];
        let sub = "On this computer, a USB stick or another computer on your network";
        ui::label(frame, f.semi, sub, x, 84.0, 20.0, text, Align::Left);
        for p in [PLACES, LIST, SIDE] {
            frame.round_rect(p, 16.0, pal().row.with_alpha(0.8));
            ui::gradient_border(frame, p, 16.0, 1.5, &ui::ring_quiet());
        }
        self.draw_places(ctx, frame);
        self.draw_list(ctx, frame);
        self.draw_side(ctx, frame);
        self.draw_footer(ctx, frame);
        if let Some(t) = &self.typing {
            self.draw_typing(ctx, frame, t);
        }
    }

    fn draw_row(frame: &mut Frame<'_>, r: Rect, focused: bool, quiet: bool, hot: bool) {
        let fill = if hot { pal().tile_active } else { pal().tile };
        frame.round_rect(r, 10.0, fill);
        if focused {
            ui::gradient_border(frame, r, 10.0, 3.0, &ui::ring_hot());
        } else if quiet {
            frame.round_border(r, 10.0, 1.5, pal().outline);
        }
    }

    fn scroll_bar(frame: &mut Frame<'_>, area: Rect, n: usize, scroll: usize) {
        let per = per_page(area);
        if n <= per {
            return;
        }
        let track = Rect::new(area.x + area.w + 5.0, area.y, 6.0, area.h);
        frame.round_rect(track, 3.0, pal().outline.with_alpha(0.25));
        let h = track.h * per as f32 / n as f32;
        let y = track.y + (track.h - h) * scroll as f32 / (n - per) as f32;
        frame.round_rect(Rect::new(track.x, y, 6.0, h), 3.0, pal().outline);
    }

    fn draw_places(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let list = self.places();
        for (i, p) in list.iter().enumerate() {
            let Some(r) = row_rect(PLACES_ROWS, i, self.place_scroll) else {
                continue;
            };
            let cy = r.y + r.h * 0.5;
            let (label, ic) = match p {
                Place::Header(t) => {
                    let y = r.y + r.h - HEADER_H * 0.5 + 4.0;
                    ui::spaced(
                        frame,
                        f.bold,
                        t,
                        r.x + 4.0,
                        y,
                        15.0,
                        3.0,
                        pal().text,
                        Align::Left,
                    );
                    continue;
                }
                Place::Note(t) => {
                    ui::label(
                        frame,
                        f.medium,
                        t,
                        r.x + 16.0,
                        cy,
                        18.0,
                        pal().text,
                        Align::Left,
                    );
                    continue;
                }
                Place::Type => ("Type or paste a path", Icon::Type),
                Place::Computer => ("Another computer\u{2026}", Icon::Type),
                Place::Spot { label, icon, .. } => (label.as_str(), *icon),
            };
            let focused = self.column == Column::Places && i == self.place;
            let open = matches!((p, &self.at), (Place::Spot { spot, .. }, Some(at)) if spot == at);
            let hot = self.typing.is_none() && hit(ctx.pointer.pos, r);
            Self::draw_row(frame, r, focused, open, hot);
            icon(frame, ic, [r.x + 32.0, cy], pal().accent);
            let t = theme::fit_text(frame, f.semi, label, 20.0, r.w - 76.0);
            ui::label(
                frame,
                f.semi,
                &t,
                r.x + 60.0,
                cy,
                20.0,
                pal().text,
                Align::Left,
            );
        }
        Self::scroll_bar(frame, PLACES_ROWS, list.len(), self.place_scroll);
    }

    fn draw_list(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let hot_bar = self.typing.is_none() && hit(ctx.pointer.pos, BAR);
        frame.round_rect(BAR, 10.0, if hot_bar { pal().tile } else { pal().row });
        frame.round_border(BAR, 10.0, 1.5, pal().outline);
        let cy = BAR.y + BAR.h * 0.5;
        let hint = "Type or paste";
        let hint_w = frame.measure_text(f.bold, hint, 16.0)[0];
        ui::label(
            frame,
            f.bold,
            hint,
            BAR.x + BAR.w - 18.0,
            cy,
            16.0,
            pal().accent,
            Align::Right,
        );
        let shown = match &self.at {
            Some(at) => fit_end(frame, f, &at.text(), 21.0, BAR.w - hint_w - 64.0),
            None => "No folder open yet".into(),
        };
        ui::label(
            frame,
            f.semi,
            &shown,
            BAR.x + 18.0,
            cy,
            21.0,
            pal().text,
            Align::Left,
        );

        let rows = self.rows();
        for (i, row) in rows.iter().enumerate() {
            let Some(r) = row_rect(LIST_ROWS, i, self.scroll) else {
                continue;
            };
            let focused = self.column == Column::List && i == self.row;
            let hot = self.typing.is_none() && hit(ctx.pointer.pos, r);
            let cy = r.y + r.h * 0.5;
            if *row == Row::Use {
                let c = if hot || focused {
                    pal().accent
                } else {
                    pal().accent.with_alpha(0.75)
                };
                frame.round_rect(r, 10.0, c);
                if focused {
                    frame.round_border(ui::inset(r, -4.0), 14.0, 3.0, pal().text);
                }
                let t = format!(
                    "Use this folder: {}",
                    self.at.as_ref().map(Spot::name).unwrap_or_default()
                );
                let t = theme::fit_text(frame, f.bold, &t, 21.0, r.w - 40.0);
                let on = ui::text_on(pal().accent, 0.6);
                ui::label(
                    frame,
                    f.bold,
                    &t,
                    r.x + r.w * 0.5,
                    cy,
                    21.0,
                    on,
                    Align::Center,
                );
                continue;
            }
            Self::draw_row(frame, r, focused, false, hot);
            let label = match row {
                Row::Up(s) => {
                    ui::chevron(frame, [r.x + 32.0, cy], 18.0, Dir::Up, pal().text, 3.0);
                    match s {
                        Spot::Network(a) if a.share.is_empty() => {
                            format!("Up to all folders on {}", a.server)
                        }
                        s => format!("Up to {}", s.name()),
                    }
                }
                Row::Open(s) => {
                    icon(frame, Icon::Folder, [r.x + 32.0, cy], pal().accent);
                    let c = [r.x + r.w - 24.0, cy];
                    ui::chevron(frame, c, 16.0, Dir::Right, pal().text, 2.5);
                    s.name()
                }
                Row::SignIn => {
                    icon(frame, Icon::Type, [r.x + 32.0, cy], pal().accent);
                    "Sign in with a name and password".into()
                }
                Row::Again => {
                    ui::chevron(frame, [r.x + 32.0, cy], 18.0, Dir::Right, pal().text, 3.0);
                    "Try again".into()
                }
                Row::Use => String::new(),
            };
            let listed = matches!(row, Row::Open(s) if self.listed.contains(s));
            let mut room = r.w - 110.0;
            if listed {
                let t = "In your list";
                let w = frame.measure_text(f.semi, t, 16.0)[0];
                let x = r.x + r.w - 48.0;
                ui::label(
                    frame,
                    f.semi,
                    t,
                    x,
                    cy,
                    16.0,
                    pal().judgment_great,
                    Align::Right,
                );
                room -= w + 16.0;
            }
            let t = theme::fit_text(frame, f.semi, &label, 20.0, room);
            ui::label(
                frame,
                f.semi,
                &t,
                r.x + 60.0,
                cy,
                20.0,
                pal().text,
                Align::Left,
            );
        }
        Self::scroll_bar(frame, LIST_ROWS, rows.len(), self.scroll);
        self.draw_state(ctx, frame, rows.len());
    }

    /// What there is to say when there are no folders to show.
    fn draw_state(&self, ctx: &Ctx, frame: &mut Frame<'_>, rows: usize) {
        let f = &ctx.fonts;
        let at = self.at.as_ref().map(Spot::text).unwrap_or_default();
        let computer = match &self.at {
            Some(Spot::Network(a)) => Some(a.server.clone()),
            _ => None,
        };
        let msg = match (&self.signing, &self.listing) {
            (Some((a, name, _)), _) => format!("Signing in on {} as {name}\u{2026}", a.server),
            (_, Listing::Nothing) => {
                "Pick a place on the left, or type or paste a path. Ctrl+V works too.".into()
            }
            (_, Listing::Reading(_, since)) => {
                let long = ctx.now - since;
                if long < 0.4 {
                    return;
                }
                match computer {
                    Some(c) if long > 8.0 => {
                        format!("Still waiting for {c}. Its disks may be starting up.")
                    }
                    Some(c) => format!("Asking {c}\u{2026}"),
                    None => "Reading the folder\u{2026}".into(),
                }
            }
            (_, Listing::Failed(e)) => {
                let who = match e {
                    Fail::NoComputer | Fail::Slow => computer.unwrap_or(at),
                    _ => at,
                };
                e.say(&who)
            }
            (_, Listing::Ready(l)) if l.is_empty() => {
                if self.at.as_ref().is_some_and(|a| a.dir().is_none()) {
                    "It shares no folders with guests. Signing in may show more.".into()
                } else {
                    "No folders in here".into()
                }
            }
            _ => return,
        };
        let y = LIST_ROWS.y + rows as f32 * (ROW_H + ROW_GAP) + 60.0;
        let c = LIST_ROWS.x + LIST_ROWS.w * 0.5;
        for (i, l) in ui::wrap(frame, f.semi, &msg, 22.0, LIST_ROWS.w - 80.0)
            .iter()
            .enumerate()
        {
            let y = y + i as f32 * 32.0;
            ui::label(frame, f.semi, l, c, y, 22.0, pal().text, Align::Center);
        }
    }

    /// The songs in the marked folder.
    fn draw_side(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let x = SIDE.x + 24.0;
        let w = SIDE.w - 48.0;
        ui::spaced(
            frame,
            f.bold,
            "SONGS IN HERE",
            x,
            SIDE.y + 36.0,
            15.0,
            3.0,
            pal().text,
            Align::Left,
        );
        let Some(s) = self.subject() else {
            if matches!(self.listing, Listing::Failed(_)) {
                return;
            }
            let t = "Mark a folder to see what songs it holds.";
            for (i, l) in ui::wrap(frame, f.medium, t, 19.0, w).iter().enumerate() {
                let y = SIDE.y + 84.0 + i as f32 * 28.0;
                ui::label(frame, f.medium, l, x, y, 19.0, pal().text, Align::Left);
            }
            return;
        };
        let name = theme::fit_text(frame, f.bold, &s.name(), 24.0, w);
        ui::label(
            frame,
            f.bold,
            &name,
            x,
            SIDE.y + 80.0,
            24.0,
            pal().text,
            Align::Left,
        );
        let mut y = SIDE.y + 132.0;
        let Some(n) = self.songs.get(&s) else {
            let t = match (&s, &self.at) {
                (Spot::Network(a), at) if a.rest.is_empty() && at.as_ref() != Some(&s) => {
                    "Open it to look inside"
                }
                _ => "Looking\u{2026}",
            };
            ui::label(frame, f.medium, t, x, y, 19.0, pal().text, Align::Left);
            return;
        };
        let say = |frame: &mut Frame<'_>, y: &mut f32, t: &str| {
            for l in ui::wrap(frame, f.medium, t, 19.0, w) {
                ui::label(frame, f.medium, &l, x, *y, 19.0, pal().text, Align::Left);
                *y += 28.0;
            }
        };
        if n.is_song {
            say(
                frame,
                &mut y,
                "This is one song. Pick the folder its pack is in.",
            );
            return;
        }
        if n.songs == 0 {
            let t = if n.more {
                "No songs so far, but this is a big folder. Songs are in folders of their own, inside a pack folder."
            } else {
                "No songs found here. Songs are in folders of their own, inside a pack folder."
            };
            say(frame, &mut y, t);
            return;
        }
        let total = format!("{}{}", n.songs, if n.more { "+" } else { "" });
        ui::label(
            frame,
            f.heavy,
            &total,
            x,
            y + 6.0,
            52.0,
            pal().accent,
            Align::Left,
        );
        let tw = frame.measure_text(f.heavy, &total, 52.0)[0];
        let what = if n.songs == 1 { "song" } else { "songs" };
        ui::label(
            frame,
            f.bold,
            what,
            x + tw + 12.0,
            y + 14.0,
            24.0,
            pal().text,
            Align::Left,
        );
        y += 62.0;
        let packs = format!(
            "in {}{}",
            count(n.packs, "pack"),
            if n.more { " so far" } else { "" }
        );
        say(frame, &mut y, &packs);
        y += 14.0;
        for p in &n.names {
            let t = theme::fit_text(frame, f.semi, p, 18.0, w - 24.0);
            icon(frame, Icon::Folder, [x + 12.0, y], pal().outline);
            ui::label(
                frame,
                f.semi,
                &t,
                x + 38.0,
                y,
                18.0,
                pal().text,
                Align::Left,
            );
            y += 34.0;
        }
        if n.packs > n.names.len() {
            let t = format!("and {} more", n.packs - n.names.len());
            ui::label(
                frame,
                f.medium,
                &t,
                x + 38.0,
                y,
                18.0,
                pal().text,
                Align::Left,
            );
        }
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = H - 53.0;
        let mut x = 64.0;
        let style = ui::HintStyle::small(pal().text);
        let mut cap = |frame: &mut Frame<'_>, c: ui::Cap<'_>, filled: bool, t: &str| {
            let end = ui::key_hint(ctx, frame, &style, x, cy, (c, filled, t));
            if matches!(c, ui::Cap::Text("LEFT")) {
                let r = Rect::new(x, cy - 20.0, end - x, 40.0);
                ctx.hints.add(r, Press::Tap(Action::Left));
            }
            x = end + 36.0;
        };
        let list = self.column == Column::List;
        cap(frame, ui::Cap::UpDown, false, "Move");
        cap(frame, ui::Cap::Text("START"), true, "Open");
        if list {
            cap(frame, ui::Cap::Text("LEFT"), false, "Up one folder");
            cap(frame, ui::Cap::Text("BACK"), false, "Places");
        } else {
            cap(frame, ui::Cap::Text("BACK"), false, "Cancel");
        }
        let r = back_hint();
        let hot = self.typing.is_none() && hit(ctx.pointer.pos, r);
        ui::text_button(frame, f, r, "Cancel", 18.0, false, false, hot);
    }

    fn draw_typing(&self, ctx: &Ctx, frame: &mut Frame<'_>, t: &Typing) {
        // The hints under the card are out of reach.
        ctx.hints.clear();
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, H), Color::BLACK.with_alpha(0.72));
        frame.round_rect(CARD, 20.0, pal().card);
        ui::gradient_border(frame, CARD, 20.0, 2.0, &ui::ring_hot());
        let x = CARD.x + 36.0;
        let w = CARD.w - 72.0;
        let (title, hint) = match &t.ask {
            Ask::Path => (
                "Type or paste a path".to_string(),
                if cfg!(windows) {
                    "Like D:\\Songs or \\\\computer\\folder. Enter opens it."
                } else {
                    "Like /mnt/songs or smb://computer/folder. Enter opens it."
                }
                .to_string(),
            ),
            Ask::Computer => (
                "Which computer?".into(),
                "Its name or IP address, like NAS or 192.168.1.20".into(),
            ),
            Ask::Name(a) => (
                format!("Sign in on {}", a.server),
                "The name you use on that computer".into(),
            ),
            Ask::Password(a, name) => (
                format!("Password for {name}"),
                if cfg!(windows) {
                    format!("On {}. Windows keeps it for you.", a.server)
                } else {
                    format!("On {}. Kept on this machine for the next start.", a.server)
                },
            ),
        };
        let title = theme::fit_text(frame, f.bold, &title, 32.0, w);
        let y = CARD.y + 48.0;
        ui::label(frame, f.bold, &title, x, y, 32.0, pal().text, Align::Left);
        let (line, color) = match &t.error {
            Some(e) => (e.clone(), pal().judgment_miss),
            None => (hint, pal().text),
        };
        let line = theme::fit_text(frame, f.medium, &line, 20.0, w);
        ui::label(
            frame,
            f.medium,
            &line,
            x,
            y + 44.0,
            20.0,
            color,
            Align::Left,
        );
        // The field.
        let r = Rect::new(x, CARD.y + 128.0, w, 72.0);
        frame.round_rect(r, 12.0, pal().row);
        frame.round_border(r, 12.0, 2.0, pal().accent);
        let shown = match t.ask {
            Ask::Password(..) => "\u{2022}".repeat(t.text.chars().count()),
            _ => t.text.clone(),
        };
        let shown = fit_end(frame, f, &shown, 26.0, w - 56.0);
        let cy = r.y + r.h * 0.5;
        let tx = r.x + 22.0;
        ui::label(frame, f.semi, &shown, tx, cy, 26.0, pal().text, Align::Left);
        if (ctx.now * 1.6).fract() < 0.6 {
            let cw = frame.measure_text(f.semi, &shown, 26.0)[0];
            frame.rect(Rect::new(tx + cw + 3.0, cy - 16.0, 2.5, 32.0), pal().accent);
        }
        let tip =
            "Type on a keyboard (Ctrl+V pastes), or pick keys with the pad or mouse. BACK cancels.";
        ui::label(
            frame,
            f.medium,
            tip,
            x,
            CARD.y + 232.0,
            17.0,
            pal().text,
            Align::Left,
        );
        for (at, k, r) in keys(t) {
            let focused = at == t.key;
            let on = (k == Key::Shift && t.shift) || (k == Key::Symbols && t.symbols);
            let fill = match k {
                Key::Done => pal().accent,
                _ if on || hit(ctx.pointer.pos, r) => pal().tile_active,
                _ => pal().tile,
            };
            frame.round_rect(r, 10.0, fill);
            if focused {
                frame.round_border(ui::inset(r, -3.0), 12.0, 3.0, pal().text);
            } else if on {
                frame.round_border(r, 10.0, 2.0, pal().accent);
            }
            let ch;
            let (label, px) = match k {
                Key::Char(c) => {
                    ch = c.to_string();
                    (ch.as_str(), 26.0)
                }
                Key::Shift => ("Shift", 18.0),
                Key::Symbols if t.symbols => ("abc", 18.0),
                Key::Symbols => ("#+=", 18.0),
                Key::Space => ("Space", 18.0),
                Key::Clear => ("Clear", 18.0),
                Key::Paste => ("Paste", 18.0),
                Key::Delete => ("Delete", 18.0),
                Key::Done => (
                    match t.ask {
                        Ask::Password(..) => "Sign in",
                        Ask::Name(_) => "Next",
                        _ => "Open",
                    },
                    20.0,
                ),
            };
            let color = if k == Key::Done {
                ui::text_on(pal().accent, 0.6)
            } else {
                pal().text
            };
            let c = [r.x + r.w * 0.5, r.y + r.h * 0.5];
            ui::label(frame, f.bold, label, c[0], c[1], px, color, Align::Center);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(t: &str) -> Option<Spot> {
        Spot::parse(t, Path::new(if cfg!(windows) { "C:\\cfg" } else { "/cfg" }))
    }

    #[test]
    fn pasted_paths() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_path_buf();
        let want = Some(Spot::Folder(d.clone()));
        assert_eq!(spot(&d.display().to_string()), want);
        assert_eq!(spot(&format!("  \"{}\" ", d.display())), want);
        for t in [
            r"\\nas\songs\ITG",
            "smb://nas/songs/ITG",
            "\"\\\\nas\\songs\\ITG\"",
        ] {
            match spot(t) {
                Some(Spot::Network(a)) => assert_eq!(a.unc(), r"\\nas\songs\ITG"),
                s => panic!("{t}: {s:?}"),
            }
        }
        // A whole computer.
        let nas = spot(r"\\nas").unwrap();
        assert_eq!(
            (nas.dir(), nas.up(), nas.name()),
            (None, None, "nas".into())
        );
        assert_eq!(spot("  "), None);
        assert_eq!(spot("\"\""), None);
    }

    #[test]
    fn reads_folders_and_says_why_not() {
        let dir = tempfile::tempdir().unwrap();
        for d in [
            "b",
            "A",
            ".hidden",
            "$RECYCLE.BIN",
            "System Volume Information",
        ] {
            std::fs::create_dir(dir.path().join(d)).unwrap();
        }
        std::fs::write(dir.path().join("file"), "").unwrap();
        let here = Spot::Folder(dir.path().into());
        let names: Vec<String> = read(dir.path(), &here)
            .unwrap()
            .iter()
            .map(Spot::name)
            .collect();
        assert_eq!(names, ["A", "b"]);
        let gone = Spot::Folder(dir.path().join("gone"));
        assert_eq!(read(dir.path(), &gone), Err(Fail::NoFolder));
    }

    #[test]
    fn counts_what_the_scan_finds() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        crate::testsong::write_test_songs(&root).unwrap();
        let go = AtomicBool::new(false);
        let want = crate::library::song_dirs(&root).len();
        let packs = sorted_subdirs(&root).len();
        let n = count_songs(&root, &go);
        assert_eq!((n.songs, n.packs, n.more), (want, packs, false));
        // As a game folder, and with the packs in a group.
        for (as_dir, inside) in [("game", "Songs"), ("groups", "Group")] {
            let outer = dir.path().join(as_dir);
            std::fs::create_dir(&outer).unwrap();
            std::fs::rename(&root, outer.join(inside)).unwrap();
            assert_eq!(count_songs(&outer, &go).songs, want, "{as_dir}");
            std::fs::rename(outer.join(inside), &root).unwrap();
        }
        // A pack by itself, one song, and nothing.
        let pack = &sorted_subdirs(&root)[0];
        assert_eq!(count_songs(pack, &go).packs, 1);
        assert!(count_songs(&sorted_subdirs(pack)[0], &go).is_song);
        let none = dir.path().join("none");
        std::fs::create_dir(&none).unwrap();
        assert_eq!(count_songs(&none, &go), Songs::default());
    }

    #[test]
    fn network_places() {
        let own = vec![
            Place::Spot {
                label: "Home".into(),
                icon: Icon::Folder,
                spot: Spot::Folder("/home".into()),
            },
            Place::Spot {
                label: "Z".into(),
                icon: Icon::Computer,
                spot: Spot::Folder("/z".into()),
            },
        ];
        let labels = |known: &[String], found: &[String]| -> Vec<String> {
            places(&own, known, found, false)
                .iter()
                .map(|p| match p {
                    Place::Spot { label, .. } => label.clone(),
                    Place::Header(t) | Place::Note(t) => (*t).into(),
                    Place::Type => "type".into(),
                    Place::Computer => "other".into(),
                })
                .collect()
        };
        assert_eq!(
            labels(&["nas".into()], &["NAS".into(), "Den".into()]),
            [
                "type",
                "THIS COMPUTER",
                "Home",
                "NETWORK",
                "Z",
                "Den",
                "nas",
                "other"
            ]
        );
        assert!(labels(&[], &[]).contains(&"No computers answered".to_string()));
    }

    #[test]
    fn every_key_can_be_reached_with_four_arrows() {
        for symbols in [false, true] {
            let t = Typing {
                ask: Ask::Path,
                text: String::new(),
                key: [0, 0],
                shift: false,
                symbols,
                error: None,
            };
            let all: Vec<[usize; 2]> = keys(&t).iter().map(|k| k.0).collect();
            let mut seen = vec![[0, 0]];
            let mut i = 0;
            while i < seen.len() {
                for a in [Action::Up, Action::Down, Action::Left, Action::Right] {
                    let k = move_key(symbols, seen[i], a);
                    assert!(all.contains(&k), "{k:?} is no key");
                    if !seen.contains(&k) {
                        seen.push(k);
                    }
                }
                i += 1;
            }
            assert_eq!(seen.len(), all.len());
            for (_, _, r) in keys(&t) {
                assert!(r.x >= CARD.x && r.x + r.w <= CARD.x + CARD.w);
                assert!(r.y + r.h <= CARD.y + CARD.h);
            }
        }
        // Every character a password can have.
        let all: String = LETTERS.concat() + &SYMBOLS.concat();
        for c in ('!'..='~').filter(|c| !c.is_ascii_uppercase()) {
            assert!(all.contains(c), "{c}");
        }
    }
}
