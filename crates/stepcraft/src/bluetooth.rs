//! Bluetooth controllers on our own card for the Raspberry Pi, which has no
//! desktop to pair them with (docs/PI-IMAGE.md "Controllers").
//!
//! The work is done by the card's program [`HELPER`]; this reads what it
//! says for Settings > Controllers & mice. Everywhere else the system has its
//! own Bluetooth settings, the program isn't there, and nothing is shown.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};

const HELPER: &str = "/usr/lib/stepstream/bluetooth";
/// How long a search takes, in seconds.
pub const SEARCH: u32 = 60;

/// The program, where there is one. `STEPSTREAM_BLUETOOTH` names another
/// one, for tests.
pub fn helper() -> Option<PathBuf> {
    let file = std::env::var_os("STEPSTREAM_BLUETOOTH")
        .map_or_else(|| PathBuf::from(HELPER), PathBuf::from);
    (cfg!(target_os = "linux") && file.is_file()).then_some(file)
}

/// A controller this computer knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    pub address: String,
    pub connected: bool,
    pub name: String,
}

/// What the search says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    Looking,
    Found(String),
    Paired(String),
    Failed(String),
    /// This computer has no Bluetooth, or it is switched off.
    None,
    /// The search is over.
    End,
}

impl News {
    fn read(line: &str) -> Option<News> {
        let (word, name) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let name = match name.trim() {
            "" => "the controller".to_string(),
            n => n.to_string(),
        };
        Some(match word {
            "looking" => News::Looking,
            "found" => News::Found(name),
            "paired" => News::Paired(name),
            "failed" => News::Failed(name),
            "none" => News::None,
            _ => return None,
        })
    }
}

fn read_list(text: &str) -> Vec<Paired> {
    text.lines()
        .filter_map(|l| {
            let mut words = l.splitn(3, ' ');
            let (address, state) = (words.next()?, words.next()?);
            let name = words.next().unwrap_or("").trim();
            matches!(state, "connected" | "away").then(|| Paired {
                address: address.into(),
                connected: state == "connected",
                name: if name.is_empty() { address } else { name }.into(),
            })
        })
        .collect()
}

/// A search that is running. Dropping it stops it.
struct Search {
    child: Child,
    news: Receiver<News>,
    since: f64,
}

impl Drop for Search {
    fn drop(&mut self) {
        // Not `kill`: the program has to stop searching first.
        let _ = Command::new("kill")
            .arg(self.child.id().to_string())
            .status();
        let _ = self.child.wait();
    }
}

/// Settings' view of it.
pub struct Bluetooth {
    helper: PathBuf,
    pub paired: Vec<Paired>,
    list: Option<Receiver<Vec<Paired>>>,
    listed: f64,
    search: Option<Search>,
}

impl Bluetooth {
    pub fn new() -> Option<Self> {
        Some(Self {
            helper: helper()?,
            paired: Vec::new(),
            list: None,
            listed: f64::MIN,
            search: None,
        })
    }

    /// Seconds left of the search, while there is one.
    pub fn left(&self, now: f64) -> Option<u32> {
        let s = self.search.as_ref()?;
        Some((f64::from(SEARCH) - (now - s.since)).max(0.0).ceil() as u32)
    }

    pub fn search(&mut self, now: f64) -> Result<(), String> {
        let mut child = Command::new(&self.helper)
            .args(["pair", &SEARCH.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let (tx, news) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    log::info!("bluetooth: {line}");
                    if let Some(n) = News::read(&line) {
                        let _ = tx.send(n);
                    }
                }
                let _ = tx.send(News::End);
            });
        }
        self.search = Some(Search {
            child,
            news,
            since: now,
        });
        Ok(())
    }

    pub fn stop(&mut self) {
        self.search = None;
    }

    /// Keeps the list up to date and says what the search found.
    pub fn poll(&mut self, now: f64) -> Option<News> {
        match self.list.as_ref().map(Receiver::try_recv) {
            Some(Ok(l)) => {
                self.paired = l;
                self.list = None;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.list = None,
            Some(Err(mpsc::TryRecvError::Empty)) => {}
            None if now - self.listed > 3.0 => {
                self.listed = now;
                self.run(&["list"]);
            }
            None => {}
        }
        let news = self.search.as_ref()?.news.try_recv().ok()?;
        match news {
            News::End | News::None => self.search = None,
            News::Paired(_) => self.listed = f64::MIN,
            _ => {}
        }
        Some(news)
    }

    pub fn forget(&mut self, address: &str) {
        self.paired.retain(|p| p.address != address);
        self.listed = f64::MAX; // until the new list is there
        self.run(&["forget", address]);
    }

    /// Runs the program, then asks it for the list.
    fn run(&mut self, args: &[&str]) {
        let (tx, rx) = mpsc::channel();
        let helper = self.helper.clone();
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        std::thread::spawn(move || {
            let ask = |args: &[String]| said(&helper, args);
            let mut out = ask(&args);
            if args[0] != "list" {
                out = ask(&["list".to_string()]);
            }
            let _ = tx.send(read_list(&out));
        });
        self.list = Some(rx);
        if self.listed == f64::MAX {
            self.listed = 0.0;
        }
    }
}

fn said(helper: &Path, args: &[String]) -> String {
    Command::new(helper)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_program_says() {
        assert_eq!(News::read("looking"), Some(News::Looking));
        assert_eq!(
            News::read("paired Xbox Wireless Controller\n"),
            Some(News::Paired("Xbox Wireless Controller".into()))
        );
        assert_eq!(
            News::read("found "),
            Some(News::Found("the controller".into()))
        );
        assert_eq!(News::read("something new"), None);
        let list = read_list(
            "AA:BB:CC:00:11:22 connected Pro Controller\nAA:BB:CC:00:11:23 away \nnonsense\n",
        );
        assert_eq!(list.len(), 2);
        assert!(list[0].connected && list[0].name == "Pro Controller");
        assert!(!list[1].connected && list[1].name == "AA:BB:CC:00:11:23");
    }

    /// The whole way, with a stand-in for the program.
    #[cfg(target_os = "linux")]
    #[test]
    fn searches_and_lists() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("bluetooth");
        std::fs::write(
            &file,
            "#!/bin/sh\ncase $1 in pair) echo looking; echo found Pad; echo paired Pad;; list) echo AA:BB connected Pad;; esac\n",
        )
        .unwrap();
        std::fs::set_permissions(&file, PermissionsExt::from_mode(0o755)).unwrap();
        let mut b = Bluetooth {
            helper: file,
            paired: Vec::new(),
            list: None,
            listed: f64::MIN,
            search: None,
        };
        b.search(0.0).unwrap();
        assert_eq!(b.left(10.5), Some(50));
        let mut news = Vec::new();
        for _ in 0..500 {
            news.extend(b.poll(1.0));
            if !b.paired.is_empty() && b.left(1.0).is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let pad = || "Pad".to_string();
        assert_eq!(
            news,
            [
                News::Looking,
                News::Found(pad()),
                News::Paired(pad()),
                News::End
            ]
        );
        assert!(b.paired[0].connected);
    }
}
