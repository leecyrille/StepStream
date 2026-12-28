//! Passing a link to the game that is already running, through two files in
//! `<config>/song-link/`:
//!
//! * `running.lock` is locked by the running game. The system lets go of it
//!   when the game ends, however it ends.
//! * `request` is the link a second start leaves there. The game looks for it
//!   and deletes it.
//!
//! Files and no local port, so nothing on the network, and no web page, can
//! reach this.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::Link;

const DIR: &str = "song-link";
/// How often the game looks for a link, seconds.
const LOOK_EVERY: f64 = 0.2;
/// How long a second start waits for the game to take its link: it may be
/// busy loading a song.
const WAIT: Duration = Duration::from_secs(10);
const WAIT_STEP: Duration = Duration::from_millis(50);

fn request_file(config: &Path) -> PathBuf {
    config.join(DIR).join("request")
}

/// Takes the lock. `None`: another game has it.
fn lock(config: &Path) -> std::io::Result<Option<File>> {
    let dir = config.join(DIR);
    fs::create_dir_all(&dir)?;
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("running.lock"))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// The running game's end.
pub struct Inbox {
    /// Held for as long as the game runs. `None`: a second game, whose links
    /// go to the first.
    lock: Option<File>,
    request: PathBuf,
    next_look: f64,
}

impl Inbox {
    pub fn open(config: &Path) -> Inbox {
        let lock = lock(config).unwrap_or_else(|e| {
            log::warn!("song links: {e}");
            None
        });
        let request = request_file(config);
        if lock.is_some() {
            // Meant for a game that is gone.
            let _ = fs::remove_file(&request);
        }
        Inbox {
            lock,
            request,
            next_look: 0.0,
        }
    }

    /// The link somebody clicked since the last look, if any.
    pub fn take(&mut self, now: f64) -> Option<Link> {
        if self.lock.is_none() || now < self.next_look {
            return None;
        }
        self.next_look = now + LOOK_EVERY;
        let text = fs::read_to_string(&self.request).ok()?;
        if let Err(e) = fs::remove_file(&self.request) {
            // It would come back at every look.
            log::warn!("song links: {e}");
            self.lock = None;
        }
        Link::parse(text.trim())
    }
}

/// Gives `link` to the running game. `false`: there is none, so this start
/// becomes the game.
pub fn hand_over(config: &Path, link: &Link) -> bool {
    hand_over_within(config, link, WAIT)
}

fn hand_over_within(config: &Path, link: &Link, wait: Duration) -> bool {
    let running = || matches!(lock(config), Ok(None));
    if !running() {
        return false;
    }
    allow_to_front();
    let request = request_file(config);
    if let Err(e) = stepcraft_config::atomic_write(&request, link.url().as_bytes()) {
        eprintln!("can't pass the link on: {e}");
        return true;
    }
    let mut waited = Duration::ZERO;
    while request.exists() {
        if !running() {
            // It closed just now.
            let _ = fs::remove_file(&request);
            return false;
        }
        if waited >= wait {
            // Not answering. Nothing should happen much later either.
            let _ = fs::remove_file(&request);
            break;
        }
        std::thread::sleep(WAIT_STEP);
        waited += WAIT_STEP;
    }
    true
}

/// Windows only lets the program in front put another one there: the click
/// made that this one, and this passes it on.
fn allow_to_front() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
        // SAFETY: a plain Win32 call with a constant argument.
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(c: char) -> Link {
        Link::parse(&format!("stepstream://song/{}", c.to_string().repeat(64))).unwrap()
    }

    #[test]
    fn a_link_reaches_the_running_game_once() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().to_path_buf();
        // Nobody is running.
        assert!(!hand_over(&config, &link('a')));
        // A link left behind is not opened by the next game.
        fs::write(request_file(&config), link('b').url()).unwrap();
        let mut inbox = Inbox::open(&config);
        assert_eq!(inbox.take(0.0), None);

        let sender = std::thread::spawn({
            let config = config.clone();
            move || hand_over(&config, &link('c'))
        });
        let mut got = None;
        for i in 1..200 {
            got = inbox.take(f64::from(i));
            if got.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got, Some(link('c')));
        assert!(sender.join().unwrap());
        assert_eq!(inbox.take(1000.0), None);

        // A second game leaves links to the first one.
        let mut second = Inbox::open(&config);
        fs::write(request_file(&config), link('d').url()).unwrap();
        assert_eq!(second.take(1.0), None);
        assert_eq!(inbox.take(2000.0), Some(link('d')));

        drop(inbox);
        assert!(!hand_over(&config, &link('e')));
    }

    #[test]
    fn a_game_that_hangs_gets_no_late_link() {
        let dir = tempfile::tempdir().unwrap();
        let _inbox = Inbox::open(dir.path());
        let quick = Duration::from_millis(100);
        assert!(hand_over_within(dir.path(), &link('a'), quick));
        assert!(!request_file(dir.path()).exists());
    }
}
