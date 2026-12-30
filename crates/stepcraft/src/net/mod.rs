//! Song folders on other computers: finding the computers, their shared
//! folders, signing in and opening them. Docs: docs/SPEC.md "Network folders".
//!
//! Everything here may wait for the network (a computer that is off can take
//! half a minute to say nothing), so it runs on worker threads: the song scan,
//! [`Watch`] and the folder picker. The game's own thread only calls
//! [`is_network`] and [`answers`], which never waits longer than it is told.
//!
//! - Windows opens `\\computer\share` itself and keeps the sign-in (`windows.rs`).
//! - Linux has to mount the share first: as root (Batocera) with `mount.cifs`,
//!   else with GNOME's `gio` (`linux.rs`).

use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use stepcraft_config::netpath::Address;

pub mod find;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "other.rs"]
mod system;

pub use system::{drives, is_network};

/// The port Windows file sharing (SMB) answers on.
const SMB_PORT: u16 = 445;
/// A computer that is on answers within this.
const KNOCK: Duration = Duration::from_secs(3);

/// Why a folder can't be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// No computer of that name, or it is off or asleep.
    NoComputer,
    /// It wants a name and password (or other ones).
    SignIn,
    /// The computer is there; it shares no folder of that name.
    NoShare,
    /// The share is there; the folder in it is gone.
    NoFolder,
    /// This machine lacks what it takes; says what.
    Missing(&'static str),
    /// It didn't answer in time.
    Slow,
    Other(String),
}

impl Fail {
    /// For the player; `at` names the computer or folder.
    pub fn say(&self, at: &str) -> String {
        match self {
            Fail::NoComputer => format!("{at} isn't answering. Is it on, and on this network?"),
            Fail::SignIn => format!("{at} wants a name and password"),
            Fail::NoShare => format!("{at} isn't shared (or the name is spelled differently)"),
            Fail::NoFolder => format!("There is no folder {at}"),
            Fail::Missing(what) => (*what).to_string(),
            Fail::Slow => format!("{at} took too long to answer"),
            Fail::Other(e) => format!("{at}: {e}"),
        }
    }

    /// One or two words for the folder's card in Settings.
    pub fn status(&self, network: bool) -> &'static str {
        match self {
            Fail::SignIn => "Sign in",
            Fail::NoComputer | Fail::Slow if network => "Offline",
            Fail::Missing(_) | Fail::Other(_) => "Can't open",
            _ => "Not found",
        }
    }

    /// Trying again by itself may work. Never with a wrong password: enough
    /// tries lock the account.
    pub fn passes(&self) -> bool {
        !matches!(self, Fail::SignIn | Fail::Missing(_))
    }
}

/// Who to sign in as. `None` in its place means as a guest.
#[derive(Clone, PartialEq, Eq)]
pub struct SignIn {
    pub name: String,
    pub password: String,
}

// Never print a password.
impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SignIn({:?})", self.name)
    }
}

/// A disk, stick or network drive this machine has open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    /// "Songs (E:)".
    pub label: String,
    pub dir: PathBuf,
    pub network: bool,
}

/// A shared folder on a computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub name: String,
    pub comment: String,
}

/// Runs `work` on a thread and hands over its answer, or `None` after
/// `within` (the thread is left to finish by itself: a call into a dead
/// network folder can't be stopped).
pub fn within<T: Send + 'static>(
    within: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    task("net", work).0.recv_timeout(within).ok()
}

/// The thread ended without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gone;

/// An answer a worker thread owes.
pub struct Task<T>(Receiver<T>);

impl<T> Task<T> {
    /// The same, done.
    #[cfg(test)]
    pub fn finish(self) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        if let Ok(t) = self.0.recv() {
            let _ = tx.send(t);
        }
        Task(rx)
    }

    /// `Ok(None)`: not yet.
    pub fn poll(&self) -> Result<Option<T>, Gone> {
        match self.0.try_recv() {
            Ok(t) => Ok(Some(t)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Gone),
        }
    }
}

/// Starts `work` on a thread of its own.
pub fn task<T: Send + 'static>(name: &str, work: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(work());
        });
    if let Err(e) = spawned {
        log::warn!("{name} thread: {e}");
    }
    Task(rx)
}

/// The game's own thread is about to read `file`: true right away for a file
/// on this machine; for one on the network, once it has been read (so it comes
/// out of memory next). False if it is gone or doesn't answer within
/// [`KNOCK`], which is the longest the picture can stand still.
pub fn answers(file: &Path) -> bool {
    if !is_network(file) {
        return file.is_file();
    }
    let f = file.to_path_buf();
    within(KNOCK, move || std::fs::read(f).is_ok()).unwrap_or(false)
}

/// The address of a computer: its IP, DNS, `<name>.local`, or the name it
/// calls out on the network.
pub(crate) fn lookup(server: &str) -> Option<IpAddr> {
    if let Ok(ip) = server.trim_matches(['[', ']']).parse() {
        return Some(ip);
    }
    let dns = |name: &str| -> Option<IpAddr> {
        let all: Vec<SocketAddr> = (name, SMB_PORT).to_socket_addrs().ok()?.collect();
        all.iter()
            .find(|a| a.is_ipv4())
            .or(all.first())
            .map(SocketAddr::ip)
    };
    dns(server).or_else(|| find::address_of(server))
}

/// Finds the computer and makes sure it is on.
fn knock(server: &str) -> Result<IpAddr, Fail> {
    let ip = lookup(server).ok_or(Fail::NoComputer)?;
    match TcpStream::connect_timeout(&SocketAddr::new(ip, SMB_PORT), KNOCK) {
        Ok(_) => Ok(ip),
        Err(e) => {
            log::debug!("{server}: {e}");
            Err(Fail::NoComputer)
        }
    }
}

/// Is the computer behind a network folder still on? Asks the computer only,
/// so its disks may sleep. Folders of this machine always are.
fn awake(dir: &Path) -> bool {
    match Address::of(dir) {
        // `\\server@SSL\...` is a web folder: nothing to ask.
        Some(a) if !a.server.contains('@') => knock(&a.server).is_ok(),
        _ => true,
    }
}

/// Gets a song folder ready to read: a network one is connected (with the
/// saved sign-in, else as a guest), then the folder must be there. `config`
/// holds the sign-ins on Linux.
pub fn open(config: &Path, dir: &Path) -> Result<(), Fail> {
    let network = Address::of(dir);
    if let Some(a) = &network {
        if !a.server.contains('@') {
            let ip = knock(&a.server)?;
            system::connect(config, a, ip)?;
        }
    }
    match std::fs::read_dir(dir) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && network.is_some() => {
            Err(Fail::SignIn)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Fail::NoFolder),
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => Err(Fail::NoFolder),
        Err(e) => {
            log::info!("{}: {e}", dir.display());
            if is_network(dir) {
                Err(Fail::Slow)
            } else {
                Err(Fail::Other(e.to_string()))
            }
        }
    }
}

/// The folders a computer shares, without hidden ones.
pub fn shares(config: &Path, server: &str) -> Result<Vec<Share>, Fail> {
    let ip = knock(server)?;
    let mut list = system::shares(config, server, ip)?;
    list.retain(|s| !s.name.ends_with('$') && !s.name.is_empty());
    list.sort_by_key(|s| s.name.to_lowercase());
    list.dedup();
    Ok(list)
}

/// Signs in on `at`'s computer and keeps that for the next start. `None`
/// forgets a sign-in, so it's a guest again. Only a sign-in that works is
/// kept.
pub fn sign_in(config: &Path, at: &Address, who: Option<&SignIn>) -> Result<(), Fail> {
    if let Some(w) = who {
        // Line breaks would add lines to the file mount.cifs reads.
        if w.name.trim().is_empty() || w.name.contains('\n') || w.password.contains('\n') {
            return Err(Fail::SignIn);
        }
    }
    let ip = knock(&at.server)?;
    system::sign_in(config, at, ip, who)
}

/// Looks after song folders while the game is in its menus: one that wasn't
/// there may be back (a server woke up, a stick was plugged in), one that was
/// may be gone.
#[derive(Default)]
pub struct Watch {
    asked: f64,
    /// Roots seen gone last time (once can be a hiccup).
    gone: Vec<PathBuf>,
    task: Option<Task<Vec<(PathBuf, bool)>>>,
}

/// Seconds between two looks.
const WATCH_EVERY: f64 = 20.0;

impl Watch {
    /// Look again as soon as possible.
    pub fn hurry(&mut self) {
        self.asked = f64::NEG_INFINITY;
    }

    /// `roots` as last scanned, with what was wrong. True: scan again.
    pub fn due(&mut self, now: f64, config: &Path, roots: &[(PathBuf, Option<Fail>)]) -> bool {
        if let Some(t) = &self.task {
            let seen = match t.poll() {
                Ok(None) => return false,
                Ok(Some(seen)) => seen,
                Err(Gone) => Vec::new(),
            };
            self.task = None;
            self.asked = now;
            let was = |p: &Path| roots.iter().find(|(r, _)| r == p).map(|(_, f)| f.is_some());
            let back = seen.iter().any(|(p, ok)| *ok && was(p) == Some(true));
            let gone: Vec<PathBuf> = seen
                .into_iter()
                .filter(|(p, ok)| !ok && was(p) == Some(false))
                .map(|(p, _)| p)
                .collect();
            let lost = gone.iter().any(|p| self.gone.contains(p));
            self.gone = if lost { Vec::new() } else { gone };
            return back || lost;
        }
        if now - self.asked < WATCH_EVERY {
            return false;
        }
        self.asked = now;
        let ask: Vec<(PathBuf, bool)> = roots
            .iter()
            .filter_map(|(p, fail)| match fail {
                Some(f) => f.passes().then(|| (p.clone(), true)),
                None => Address::of(p).map(|_| (p.clone(), false)),
            })
            .collect();
        if ask.is_empty() {
            return false;
        }
        let config = config.to_path_buf();
        self.task = Some(task("net-watch", move || {
            ask.into_iter()
                .map(|(p, missing)| {
                    let ok = if missing {
                        open(&config, &p).is_ok()
                    } else {
                        awake(&p)
                    };
                    (p, ok)
                })
                .collect()
        }));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_answer_is_no_answer() {
        assert_eq!(within(Duration::from_secs(5), || 7), Some(7));
        let slow = || std::thread::sleep(Duration::from_secs(2));
        assert_eq!(within(Duration::from_millis(30), slow), None);
    }

    #[test]
    fn folders_of_this_machine() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(open(dir.path(), dir.path()), Ok(()));
        let gone = dir.path().join("gone");
        assert_eq!(open(dir.path(), &gone), Err(Fail::NoFolder));
        let file = dir.path().join("song.sm");
        assert!(!answers(&file));
        std::fs::write(&file, "x").unwrap();
        assert!(answers(&file));
        assert_eq!(open(dir.path(), &file), Err(Fail::NoFolder));
    }

    #[test]
    fn passwords_stay_out_of_logs() {
        let s = SignIn {
            name: "lee".into(),
            password: "secret".into(),
        };
        assert_eq!(format!("{s:?}"), "SignIn(\"lee\")");
    }

    fn poll(w: &mut Watch, now: f64, dir: &Path, roots: &[(PathBuf, Option<Fail>)]) -> bool {
        for _ in 0..500 {
            if w.due(now, dir, roots) {
                return true;
            }
            if w.task.is_none() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no answer");
    }

    #[test]
    fn a_folder_that_comes_back_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let stick = dir.path().join("stick");
        let roots = vec![(stick.clone(), Some(Fail::NoFolder))];
        let mut w = Watch::default();
        assert!(!w.due(WATCH_EVERY - 1.0, dir.path(), &roots), "too soon");
        assert!(!poll(&mut w, WATCH_EVERY, dir.path(), &roots));
        std::fs::create_dir(&stick).unwrap();
        assert!(poll(&mut w, WATCH_EVERY * 2.0, dir.path(), &roots));
        // Never by itself with a password that didn't work.
        let locked = vec![(stick, Some(Fail::SignIn))];
        let mut w = Watch::default();
        assert!(!w.due(WATCH_EVERY, dir.path(), &locked));
        assert!(w.task.is_none());
    }
}
