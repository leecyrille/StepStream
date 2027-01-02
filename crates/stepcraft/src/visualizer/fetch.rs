//! Gets the visualizer's presets from GitHub when there are none: projectM
//! comes with the game, MilkDrop presets don't (their licences are unclear,
//! docs/SPEC.md "Presets"), and without any, songs never show it.
//!
//! They belong to the install (Lee, Jan 2027: "Obviously we need to have it
//! install when it installs the game"), so nobody is asked: `install.sh` runs
//! `stepcraft get-presets`, and every other copy, new or old, gets them on a
//! menu ([`due`]) where projectM would run. It happens once: presets the
//! player deletes later stay away, and Settings > Display has the download.
//! The pack is the one Batocera's installer fetches, projectM's "Cream of the
//! Crop", as it was when its presets were timed (`assets/visualizer`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use super::presets;

/// Always the same files: a fixed commit, not the newest.
const URL: &str = "https://github.com/projectM-visualizer/presets-cream-of-the-crop/archive/0180df21f5e0bd39b9060cc5de420ed2f1f9e509.zip";
/// Its folder below `<config>/Visualizer`, as the Batocera installer names it.
const FOLDER: &str = "cream-of-the-crop";
/// Fewer presets than this is a broken download (there are 9,795).
const AT_LEAST: usize = 9000;
/// No preset or picture is near this size.
const MOST_BYTES: u64 = 4 << 20;
/// Where the download waits until it is whole, below the config folder.
const PART_DIR: &str = "visualizer-download";
const ZIP: &str = "presets.zip";
/// How long moving the presets to their place is tried.
const PLACE_FOR: Duration = Duration::from_secs(20);
/// For trying it out: gets them in runs that drive themselves too.
pub const TRY_ENV: &str = "STEPCRAFT_GET_PRESETS";
/// Whether the game still gets them by itself, below the config folder. The
/// installers write it for `--no-presets`.
const FILE: &str = "visualizer-presets.json";

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
struct State {
    by_itself: bool,
}

impl Default for State {
    fn default() -> Self {
        State { by_itself: true }
    }
}

/// Whether there isn't a single preset of the player's own.
pub fn missing(config_dir: &Path) -> bool {
    !presets::any(&presets::preset_dirs(config_dir))
}

/// Whether the game should get them by itself: it never did, and nobody
/// installed it with `--no-presets`.
pub fn due(config_dir: &Path) -> bool {
    std::fs::read(config_dir.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<State>(&b).ok())
        .unwrap_or_default()
        .by_itself
}

/// They are installed: from now on they are the player's.
fn done(config_dir: &Path) {
    let bytes = serde_json::to_vec_pretty(&State { by_itself: false }).unwrap_or_default();
    if let Err(e) = stepcraft_config::atomic_write(&config_dir.join(FILE), &bytes) {
        log::warn!("{FILE}: {e}");
    }
}

/// `stepcraft get-presets`, for the installers: downloads them now, unless
/// there are some. The number installed.
pub fn now(config_dir: &Path) -> Result<Option<usize>> {
    if !missing(config_dir) {
        return Ok(None);
    }
    let part = config_dir.join(PART_DIR);
    let to = config_dir.join(presets::DIR_NAME).join(FOLDER);
    let r = get(&part, &AtomicUsize::new(0)).and_then(|n| put(&part.join(FOLDER), &to).map(|()| n));
    std::fs::remove_dir_all(&part).ok();
    let n = r?;
    done(config_dir);
    Ok(Some(n))
}

/// What the game keeps about it while it runs.
pub struct Presets {
    /// The player has none (looked at once per run, and by the setting).
    pub missing: bool,
    pub job: Option<Job>,
    /// The visualizer benchmark waits for them.
    pub then_bench: bool,
    looked: bool,
}

impl Presets {
    pub fn new(config_dir: &Path) -> Self {
        Presets {
            missing: missing(config_dir),
            job: None,
            then_bench: false,
            looked: false,
        }
    }

    /// Looks whether there are none, now that the player asks.
    pub fn look_again(&mut self, config_dir: &Path) -> bool {
        self.missing = missing(config_dir);
        self.missing
    }

    /// Whether to look if they are due now; true once per run.
    pub fn first_look(&mut self) -> bool {
        self.missing && self.job.is_none() && !std::mem::replace(&mut self.looked, true)
    }

    /// Starts the download, unless there is one. `asked`: by the player, who
    /// then wants to know why it failed.
    pub fn download(&mut self, config_dir: &Path, asked: bool) -> Result<(), String> {
        match &mut self.job {
            Some(job) => job.asked |= asked,
            None => {
                let mut job =
                    Job::spawn(config_dir).map_err(|e| format!("starting the download: {e}"))?;
                job.asked = asked;
                self.job = Some(job);
            }
        }
        Ok(())
    }

    /// Follows the download. The presets go to their place only while `idle`:
    /// the visualizer then starts again, which a song must not notice.
    /// A failure the player didn't ask for is only logged: the next start
    /// tries again.
    pub fn follow(&mut self, config_dir: &Path, idle: bool) -> Option<Result<usize, String>> {
        let job = self.job.as_mut()?;
        let asked = job.asked;
        let result = job.poll(idle)?;
        self.job = None;
        match &result {
            Ok(n) => {
                log::info!("visualizer presets: {n} installed");
                self.missing = false;
                done(config_dir);
            }
            Err(e) => {
                log::warn!("visualizer presets: {e}");
                self.then_bench = false;
                if !asked {
                    return None;
                }
            }
        }
        Some(result)
    }
}

/// A download on its way.
pub struct Job {
    done: Receiver<Result<usize>>,
    part: PathBuf,
    to: PathBuf,
    unpacked: Arc<AtomicUsize>,
    /// Unpacked, and since when it waits for its place.
    ready: Option<(usize, Option<Instant>)>,
    asked: bool,
}

impl Job {
    fn spawn(config_dir: &Path) -> std::io::Result<Self> {
        let part = config_dir.join(PART_DIR);
        let to = config_dir.join(presets::DIR_NAME).join(FOLDER);
        let unpacked = Arc::new(AtomicUsize::new(0));
        let (tx, done) = channel();
        let (dir, count) = (part.clone(), unpacked.clone());
        std::thread::Builder::new()
            .name("presets-download".into())
            .spawn(move || {
                let r = get(&dir, &count);
                if r.is_err() {
                    std::fs::remove_dir_all(&dir).ok();
                }
                let _ = tx.send(r);
            })?;
        Ok(Job {
            done,
            part,
            to,
            unpacked,
            ready: None,
            asked: false,
        })
    }

    /// The number of presets once they are installed, or what went wrong.
    fn poll(&mut self, idle: bool) -> Option<Result<usize, String>> {
        if self.ready.is_none() {
            match self.done.try_recv() {
                Ok(Ok(n)) => self.ready = Some((n, None)),
                Ok(Err(e)) => return Some(Err(format!("{e:#}"))),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    return Some(Err("the download stopped".into()));
                }
            }
        }
        let (n, since) = self.ready.as_mut().filter(|_| idle)?;
        let since = since.get_or_insert_with(Instant::now);
        let r = match put(&self.part.join(FOLDER), &self.to) {
            Ok(()) => Ok(*n),
            // A virus scanner may still have some of the files open.
            Err(_) if since.elapsed() < PLACE_FOR => return None,
            Err(e) => Err(format!("{e:#}")),
        };
        clear(&self.part);
        Some(r)
    }

    /// "Downloading the visualizer: 12 of 32 MB".
    pub fn status(&self) -> String {
        match self.unpacked.load(Ordering::Relaxed) {
            0 => format!("Downloading the visualizer: {} of 32 MB", self.mb()),
            n => format!("Unpacking the visualizer: {n}"),
        }
    }

    /// The same for the row in Settings.
    pub fn short_status(&self) -> String {
        match self.unpacked.load(Ordering::Relaxed) {
            0 => format!("{} of 32 MB", self.mb()),
            n => format!("Unpacking: {n}"),
        }
    }

    fn mb(&self) -> u64 {
        let bytes = std::fs::metadata(self.part.join(ZIP)).map_or(0, |m| m.len());
        (bytes / 1_000_000).min(32)
    }
}

/// Removes what is left of a download, out of the way of the picture.
fn clear(part: &Path) {
    let part = part.to_path_buf();
    std::thread::spawn(move || std::fs::remove_dir_all(part).ok());
}

/// Downloads and unpacks the pack below `part`.
fn get(part: &Path, count: &AtomicUsize) -> Result<usize> {
    // What a broken-off download left.
    std::fs::remove_dir_all(part).ok();
    std::fs::create_dir_all(part).with_context(|| format!("making {}", part.display()))?;
    let zip = part.join(ZIP);
    crate::update::fetch_file(URL, &zip)?;
    let n = unpack(&zip, &part.join(FOLDER), count)?;
    if n < AT_LEAST {
        bail!("only {n} presets in the download");
    }
    std::fs::remove_file(&zip).ok();
    Ok(n)
}

/// Moves the whole folder to its place in one step, so that a game closed
/// half way never leaves half a pack.
fn put(files: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if to.exists() {
        // Goes only when it's empty: the rest would be the player's.
        std::fs::remove_dir(to).with_context(|| format!("{} is in the way", to.display()))?;
    }
    std::fs::rename(files, to).with_context(|| format!("moving the presets to {}", to.display()))
}

/// Unpacks the presets with their pictures and texts, without the zip's top
/// folder. A file this system can't store is left out.
fn unpack(zip: &Path, to: &Path, count: &AtomicUsize) -> Result<usize> {
    let f = std::fs::File::open(zip).context("opening the download")?;
    let mut zip = zip::ZipArchive::new(f).context("reading the download")?;
    let mut n = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            bail!("unsafe path in the download: {}", entry.name());
        };
        let rel: PathBuf = name.components().skip(1).collect();
        if entry.is_dir() || entry.size() > MOST_BYTES || !presets::belongs_to_a_pack(&rel) {
            continue;
        }
        let out = to.join(&rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let written =
            std::fs::File::create(&out).and_then(|mut f| std::io::copy(&mut entry, &mut f));
        if let Err(e) = written {
            if e.kind() == std::io::ErrorKind::StorageFull {
                bail!("the disk is full");
            }
            log::warn!("visualizer presets: {}: {e}", out.display());
            std::fs::remove_file(&out).ok();
            continue;
        }
        if presets::is_preset(&rel) {
            n += 1;
            count.store(n, Ordering::Relaxed);
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn pack(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn a_pack_goes_to_its_place_and_nothing_else_does() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("p.zip");
        pack(
            &zip,
            &[
                ("pack-0180/LICENSE.md", b"thanks"),
                ("pack-0180/Dancer/One two.milk", b"[preset00]"),
                ("pack-0180/Dancer/sky.jpg", b"jpg"),
                ("pack-0180/run.exe", b"no"),
            ],
        );
        let files = tmp.path().join("part");
        let count = AtomicUsize::new(0);
        assert_eq!(unpack(&zip, &files, &count).unwrap(), 1);
        assert!(missing(tmp.path()));
        let to = tmp.path().join(presets::DIR_NAME).join(FOLDER);
        put(&files, &to).unwrap();
        assert!(!missing(tmp.path()));
        assert!(to.join("Dancer/One two.milk").is_file());
        assert!(to.join("Dancer/sky.jpg").is_file());
        assert!(to.join("LICENSE.md").is_file());
        assert!(!to.join("run.exe").exists());
    }

    #[test]
    fn a_path_out_of_the_folder_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("p.zip");
        pack(&zip, &[("../../evil.milk", b"x")]);
        let r = unpack(&zip, &tmp.path().join("part"), &AtomicUsize::new(0));
        assert!(r.unwrap_err().to_string().contains("unsafe"));
    }

    #[test]
    fn the_game_gets_them_once() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(due(tmp.path()));
        done(tmp.path());
        assert!(!due(tmp.path()));
        // What the installers write for --no-presets.
        std::fs::write(tmp.path().join(FILE), "{\"by_itself\": false}\n").unwrap();
        assert!(!due(tmp.path()));
    }

    #[test]
    fn a_folder_with_something_in_it_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (files, to) = (tmp.path().join("new"), tmp.path().join("there"));
        std::fs::create_dir_all(&files).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("mine.txt"), "x").unwrap();
        assert!(put(&files, &to).is_err());
        assert!(to.join("mine.txt").is_file());
    }
}
