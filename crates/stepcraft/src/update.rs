//! Automatic updates from the GitHub releases (docs/SPEC.md "Updates").
//!
//! - A background thread asks GitHub for the latest release at start and
//!   every [`CHECK_EVERY_SECS`] while the game runs (`settings.update.mode`).
//! - With `auto`, the release's zip for this platform
//!   ([`asset_name`], e.g. `STEPcraft-windows-x64.zip`) is downloaded, checked
//!   against the release's `SHA256SUMS.txt` and unpacked into
//!   `<config>/updates/<version>`. Nothing in the install changes yet, and
//!   a version that doesn't start on this computer is thrown away.
//! - At the next start ([`apply_staged`], before the window opens) the staged
//!   files replace the install's: each file in the way is renamed to
//!   `<name>.old` first (Windows lets a running exe be renamed), the new one
//!   copied in, and the game started again with the same arguments. The
//!   `.old` files are deleted at the start after that. Any failure puts the
//!   old files back.
//! - A game the system installed (a .deb or Flatpak: [`crate::package`]) can't
//!   write to its own folder. There the staged files become the player's own
//!   copy in `<config>/updates/game`, and the installed game hands over to it
//!   for as long as it is the newer one ([`own_copy`]).
//! - Settings > Updates shows the state, checks now, and restarts into a
//!   staged update ([`request_restart`]).
//!
//! Downloads use the system's `curl` (built into Windows 10 1803+ and 11 and
//! macOS), or `wget` where there is no curl (a fresh Ubuntu desktop has only
//! wget), so no TLS stack is linked into the game.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use stepcraft_config::{version_label, UpdateMode, Version};

/// The GitHub repository releases come from.
pub const REPO: &str = "leecyrille/StepStream";
/// The release asset listing every other asset's SHA-256 (`sha256sum` format).
pub const SUMS_ASSET: &str = "SHA256SUMS.txt";
/// Seconds between checks while the game runs (and the least time between
/// two checks across restarts).
pub const CHECK_EVERY_SECS: u64 = 12 * 3600;
/// Set to anything to turn updates off for this run (tests, captures).
pub const NO_UPDATE_ENV: &str = "STEPCRAFT_NO_UPDATE";
/// Files an update only replaces when the install still has them: the
/// projectM DLLs can be deleted to use the built-in visualizer.
const OPTIONAL_FILES: [&str; 2] = ["projectM-4.dll", "glew32.dll"];
/// The folder every release zip keeps its files in.
const ZIP_TOP: &str = "STEPcraft";

static RESTART: AtomicBool = AtomicBool::new(false);

/// Ask for the game to quit and start again on the staged update
/// (Settings > Updates "Restart to install").
pub fn request_restart() {
    RESTART.store(true, Ordering::SeqCst);
}

/// [`request_restart`] was called this run.
pub fn restart_requested() -> bool {
    RESTART.load(Ordering::SeqCst)
}

/// This platform's release asset, e.g. `STEPcraft-windows-x64.zip`,
/// `STEPcraft-linux-x64.zip`, `STEPcraft-linux-arm64.zip` (Raspberry Pi
/// 4/5 with a 64-bit OS). None where no release is built.
pub fn asset_name() -> Option<String> {
    asset_for(std::env::consts::OS, std::env::consts::ARCH)
}

fn asset_for(os: &str, arch: &str) -> Option<String> {
    let os = match os {
        "windows" | "linux" | "macos" => os,
        _ => return None,
    };
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    Some(format!("STEPcraft-{os}-{arch}.zip"))
}

/// The parts of a GitHub release the updater uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: Version,
    /// This platform's zip.
    pub asset_url: String,
    /// `SHA256SUMS.txt`.
    pub sums_url: String,
}

/// Reads `GET /repos/{REPO}/releases/latest`. None when the release's tag
/// isn't a version, is a draft or pre-release, or has no zip for `asset` or no
/// checksums (such a release can't be installed safely).
pub fn parse_release(json: &str, asset: &str) -> Result<Option<Release>> {
    let v: serde_json::Value = serde_json::from_str(json).context("release JSON")?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let Some(version) = v["tag_name"].as_str().and_then(Version::parse) else {
        return Ok(None);
    };
    let url = |name: &str| {
        v["assets"].as_array().and_then(|assets| {
            assets
                .iter()
                .find(|a| a["name"].as_str() == Some(name))
                .and_then(|a| a["browser_download_url"].as_str())
                .map(str::to_string)
        })
    };
    Ok(match (url(asset), url(SUMS_ASSET)) {
        (Some(asset_url), Some(sums_url)) => Some(Release {
            version,
            asset_url,
            sums_url,
        }),
        _ => None,
    })
}

/// The lower-case hex SHA-256 of `name` in a `sha256sum`-style list.
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim_start().trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn sha256_hex(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let mut hex = String::with_capacity(64);
    for b in hasher.finalize() {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

// ---- on-disk state -------------------------------------------------------------------

/// `<config>/updates/state.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Unix seconds of the last successful check.
    last_check: u64,
    /// The newest release seen.
    latest: Option<String>,
    /// A downloaded, verified release waiting in `updates/<version>`.
    staged: Option<String>,
    /// Set by an install: the version it replaced (the next run says
    /// "Updated to ..." once).
    updated_from: Option<String>,
    /// `.old` files left by the last install, deleted at the next start.
    cleanup: Vec<PathBuf>,
    /// The version of the player's own copy in [`copy_dir`], when the game
    /// came as a system package.
    copy: Option<String>,
    /// A release that didn't start on this computer: not downloaded again.
    refused: Option<String>,
}

fn updates_dir(config: &Path) -> PathBuf {
    config.join("updates")
}

fn load_state(config: &Path) -> State {
    fs::read(updates_dir(config).join("state.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_state(config: &Path, state: &State) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(state)?;
    stepcraft_config::atomic_write(&updates_dir(config).join("state.json"), &bytes)?;
    Ok(())
}

fn staged_dir(config: &Path, version: Version) -> PathBuf {
    updates_dir(config).join(version.to_string())
}

/// The player's own, newer copy of a game that the system installed.
fn copy_dir(config: &Path) -> PathBuf {
    updates_dir(config).join("game")
}

/// Drops a downloaded update that hasn't been installed (updates turned off).
pub fn discard_staged(config: &Path) {
    let mut state = load_state(config);
    if let Some(v) = state.staged.take().and_then(|v| Version::parse(&v)) {
        let _ = fs::remove_dir_all(staged_dir(config, v));
        let _ = save_state(config, &state);
    }
}

/// The version the last install replaced, once (for an "Updated to" line).
pub fn take_updated_from(config: &Path) -> Option<String> {
    let mut state = load_state(config);
    let from = state.updated_from.take()?;
    let _ = save_state(config, &state);
    Some(from)
}

// ---- where the game is installed -----------------------------------------------------

/// The folder the running game was started from, if an update may replace
/// files there: not a development build (`target/` of a Cargo workspace)
/// and writable. Err: why not, for Settings.
pub fn install_dir() -> std::result::Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("can't find the game: {e}"))?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    let dir = exe
        .parent()
        .ok_or_else(|| "can't find the game's folder".to_string())?
        .to_path_buf();
    if is_dev_build(&dir) {
        return Err("development build: update with git and cargo".into());
    }
    let probe = dir.join(".stepcraft-update-probe");
    match fs::write(&probe, b"") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            Ok(dir)
        }
        Err(_) => Err(format!(
            "can't write to {}: update by hand or run the game from a folder you own",
            dir.display()
        )),
    }
}

/// `dir` is inside a Cargo `target` folder (a `target` with `Cargo.toml`
/// beside it).
pub(crate) fn is_dev_build(dir: &Path) -> bool {
    dir.ancestors().any(|d| {
        d.file_name().is_some_and(|n| n == "target")
            && d.parent().is_some_and(|p| p.join("Cargo.toml").is_file())
    })
}

/// Why this game can't take updates, if it can't.
fn cannot_update() -> Option<String> {
    if crate::package::dir().is_some() {
        return None; // updates go into the player's own copy
    }
    install_dir().err()
}

// ---- installing ----------------------------------------------------------------------

/// Installs a staged update into the install folder and starts the new
/// game with the same arguments in this one's place (Unix: `exec`;
/// Windows: runs it and waits). Ok(true): the new game has run and this one
/// should exit. Also deletes the `.old` files of the last install.
pub fn apply_staged(config: &Path) -> Result<bool> {
    let mut state = load_state(config);
    if !state.cleanup.is_empty() {
        state
            .cleanup
            .retain(|p| p.exists() && fs::remove_file(p).is_err());
        save_state(config, &state)?;
    }
    if std::env::var_os(NO_UPDATE_ENV).is_some() {
        return Ok(false);
    }
    if let Some(package) = crate::package::dir() {
        if let Some(copy) = own_copy(config, &mut state, Version::current())? {
            hand_over(&copy, &package);
        }
        return Ok(false);
    }
    let Some(version) = state.staged.as_deref().and_then(Version::parse) else {
        return Ok(false);
    };
    let staged = staged_dir(config, version);
    if version <= Version::current() || !staged.is_dir() {
        let _ = fs::remove_dir_all(&staged);
        state.staged = None;
        save_state(config, &state)?;
        return Ok(false);
    }
    let dir = match install_dir() {
        Ok(d) => d,
        Err(why) => {
            log::info!("update {version} downloaded but not installed: {why}");
            return Ok(false);
        }
    };
    log::info!(
        "installing StepStream {version} over {} in {}",
        version_label(),
        dir.display()
    );
    // Before the install: on Linux the running exe's path follows it when
    // it is renamed to `.old`.
    let exe = std::env::current_exe().context("finding the game")?;
    let olds = install_files(&staged, &dir).with_context(|| format!("installing {version}"))?;
    state.staged = None;
    state.updated_from = Some(version_label().to_string());
    state.cleanup = olds;
    if fs::canonicalize(copy_dir(config)).is_ok_and(|d| d == dir) {
        // The player's own copy updated itself (Settings > "Restart to install").
        state.copy = Some(version.to_string());
    }
    save_state(config, &state)?;
    let _ = fs::remove_dir_all(&staged);

    // Run the new game in this process's place, so whatever started us (a
    // front end, EmulationStation, a shortcut) keeps waiting for the game.
    let mut cmd = Command::new(&exe);
    cmd.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = cmd.exec();
        Err(err).with_context(|| format!("starting {}", exe.display()))
    }
    #[cfg(not(unix))]
    {
        let status = cmd
            .status()
            .with_context(|| format!("starting {}", exe.display()))?;
        log::info!("updated game exited: {status}");
        Ok(true)
    }
}

/// For a game the system installed as version `installed`: turns a staged
/// update into the player's own copy, and gives that copy's folder when it is
/// newer than the installed game. An older copy (the package itself was
/// updated) is deleted.
fn own_copy(config: &Path, state: &mut State, installed: Version) -> Result<Option<PathBuf>> {
    let dir = copy_dir(config);
    let version = |s: &Option<String>| s.as_deref().and_then(Version::parse);
    let mut have = version(&state.copy).filter(|_| dir.join(GAME).is_file());
    if let Some(v) = version(&state.staged) {
        let staged = staged_dir(config, v);
        if v > have.unwrap_or(installed).max(installed) && staged.join(GAME).is_file() {
            if dir.exists() {
                fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))?;
            }
            fs::rename(&staged, &dir).with_context(|| format!("moving {}", staged.display()))?;
            let before = have.unwrap_or(installed);
            state.updated_from = Some(before.max(installed).to_string());
            have = Some(v);
        } else {
            let _ = fs::remove_dir_all(&staged);
        }
    }
    let newer = have.filter(|v| *v > installed);
    if newer.is_none() && dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
    let copy = newer.map(|v| v.to_string());
    if state.staged.is_some() || state.copy != copy {
        state.staged = None;
        state.copy = copy;
        save_state(config, state)?;
    }
    Ok(newer.map(|_| dir))
}

/// Runs the player's own copy in this process's place, with the same
/// arguments. Only returns if it can't start; the installed game then runs.
fn hand_over(copy: &Path, package: &Path) {
    let exe = copy.join(GAME);
    log::info!("handing over to the newer copy in {}", copy.display());
    let mut cmd = Command::new(&exe);
    cmd.args(std::env::args_os().skip(1))
        .env(crate::package::DIR_ENV, package);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = cmd.exec();
        log::warn!("can't start {}: {err}", exe.display());
    }
    // Packages are Linux only.
    #[cfg(not(unix))]
    let _ = cmd;
}

/// Copies every file under `src` into `dst` (same relative paths). A file
/// already there is renamed to `<name>.old` first; the `.old` paths are
/// returned. On any error everything is put back as it was.
fn install_files(src: &Path, dst: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    list_files(src, Path::new(""), &mut files)?;
    let mut olds: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut added: Vec<PathBuf> = Vec::new();
    match copy_in(src, dst, &files, &mut olds, &mut added) {
        Ok(()) => Ok(olds.into_iter().map(|(_, old)| old).collect()),
        Err(e) => {
            for path in &added {
                let _ = fs::remove_file(path);
            }
            for (to, old) in olds.iter().rev() {
                let _ = fs::remove_file(to);
                let _ = fs::rename(old, to);
            }
            Err(e)
        }
    }
}

/// [`install_files`]' copying: records each file moved aside (`olds`:
/// target, `.old` copy) and each file new to the install (`added`).
fn copy_in(
    src: &Path,
    dst: &Path,
    files: &[PathBuf],
    olds: &mut Vec<(PathBuf, PathBuf)>,
    added: &mut Vec<PathBuf>,
) -> Result<()> {
    for rel in files {
        let to = dst.join(rel);
        let optional = rel.parent() == Some(Path::new(""))
            && rel.to_str().is_some_and(|n| OPTIONAL_FILES.contains(&n));
        if optional && !to.exists() {
            continue;
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        if to.exists() {
            let mut name = to.file_name().unwrap_or_default().to_os_string();
            name.push(".old");
            let old = to.with_file_name(name);
            if old.exists() {
                fs::remove_file(&old).with_context(|| format!("removing {}", old.display()))?;
            }
            fs::rename(&to, &old).with_context(|| format!("moving {}", to.display()))?;
            olds.push((to.clone(), old));
        } else {
            added.push(to.clone());
        }
        fs::copy(src.join(rel), &to).with_context(|| format!("writing {}", to.display()))?;
    }
    Ok(())
}

fn list_files(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let dir = root.join(rel);
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = rel.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            list_files(root, &path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// Unpacks a release zip into `dst`, dropping the top `STEPcraft/` folder.
/// Unix permissions (the executables) are kept.
pub fn extract_zip(zip_path: &Path, dst: &Path) -> Result<usize> {
    let f = fs::File::open(zip_path).with_context(|| format!("opening {}", zip_path.display()))?;
    let mut zip = zip::ZipArchive::new(f).context("reading the update zip")?;
    let mut count = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            bail!("unsafe path in the update zip: {}", entry.name());
        };
        let rel = name
            .strip_prefix(ZIP_TOP)
            .unwrap_or(name.as_path())
            .to_path_buf();
        if rel.as_os_str().is_empty() || entry.is_dir() {
            continue;
        }
        let out = dst.join(&rel);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file =
            fs::File::create(&out).with_context(|| format!("writing {}", out.display()))?;
        std::io::copy(&mut entry, &mut file)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o777))?;
        }
        count += 1;
    }
    if count == 0 {
        bail!("the update zip is empty");
    }
    Ok(count)
}

// ---- checking and downloading --------------------------------------------------------

/// What the updater is doing, for Settings and the corner line.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Not checked yet this run.
    Idle,
    /// `update.mode = "off"`.
    Off,
    /// No release is built for this system.
    Unsupported,
    Checking,
    /// The time of the check (unix seconds).
    UpToDate(u64),
    /// A newer release is out; not downloaded (mode `notify`, or this
    /// install can't update itself: the reason).
    Available(Version, Option<String>),
    Downloading(Version),
    /// Downloaded and checked: installs at the next start.
    Ready(Version),
    Failed(String),
}

/// The background checker. Cheap to poll every frame.
pub struct Updater {
    shared: Arc<Shared>,
}

struct Shared {
    status: Mutex<Status>,
    mode: Mutex<UpdateMode>,
    /// A check (or, with `true`, a download) asked for from Settings.
    now: Mutex<Option<bool>>,
}

impl Updater {
    /// Starts the checker thread for the config in `config`.
    pub fn start(config: PathBuf, mode: UpdateMode) -> Updater {
        let shared = Arc::new(Shared {
            status: Mutex::new(Status::Idle),
            mode: Mutex::new(mode),
            now: Mutex::new(None),
        });
        if std::env::var_os(NO_UPDATE_ENV).is_some() {
            *shared.status.lock().unwrap() = Status::Off;
            return Updater { shared };
        }
        let worker = Arc::clone(&shared);
        let spawned = std::thread::Builder::new()
            .name("updates".into())
            .spawn(move || run_worker(&config, &worker));
        if let Err(e) = spawned {
            *shared.status.lock().unwrap() = Status::Failed(format!("can't start: {e}"));
        }
        Updater { shared }
    }

    /// An updater that never checks (scripted runs).
    pub fn disabled() -> Updater {
        Updater {
            shared: Arc::new(Shared {
                status: Mutex::new(Status::Off),
                mode: Mutex::new(UpdateMode::Off),
                now: Mutex::new(None),
            }),
        }
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap().clone()
    }

    /// Follows `settings.update.mode` (call when settings change).
    pub fn set_mode(&self, mode: UpdateMode) {
        *self.shared.mode.lock().unwrap() = mode;
        if mode == UpdateMode::Off {
            *self.shared.status.lock().unwrap() = Status::Off;
        }
    }

    /// Check now (Settings > Updates).
    pub fn check_now(&self) {
        let mut now = self.shared.now.lock().unwrap();
        if now.is_none() {
            *now = Some(false);
        }
    }

    /// Check and download now, whatever the mode (Settings > Updates in
    /// `notify` mode).
    pub fn download_now(&self) {
        *self.shared.now.lock().unwrap() = Some(true);
    }
}

fn run_worker(config: &Path, shared: &Shared) {
    // Let the game get its window up first.
    std::thread::sleep(Duration::from_secs(5));
    let mut first = true;
    loop {
        let asked = shared.now.lock().unwrap().take();
        let mode = *shared.mode.lock().unwrap();
        // Just turned back on (Settings, MCP or a hand edit): check now.
        let was_off = *shared.status.lock().unwrap() == Status::Off;
        let due = first || was_off || asked.is_some() || {
            let last = load_state(config).last_check;
            stepcraft_config::now_unix().saturating_sub(last) >= CHECK_EVERY_SECS
        };
        if mode == UpdateMode::Off && asked.is_none() {
            *shared.status.lock().unwrap() = Status::Off;
        } else if due {
            let force = asked.is_some();
            let download = asked == Some(true) || mode == UpdateMode::Auto;
            let status = match check(config, force, download, &shared.status) {
                Ok(s) => s,
                Err(e) => {
                    log::warn!("update check: {e:#}");
                    Status::Failed(format!("{e:#}"))
                }
            };
            log::info!("updates: {status:?}");
            *shared.status.lock().unwrap() = status;
            first = false;
        }
        // Sleep in short steps so "Check now", and turning updates on, work
        // right away.
        for _ in 0..60 {
            let turned_on = mode == UpdateMode::Off && *shared.mode.lock().unwrap() != mode;
            if turned_on || shared.now.lock().unwrap().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

/// One check: asks GitHub (unless `force` is false and the last check was
/// recent), then downloads and stages a newer release if `download`.
fn check(config: &Path, force: bool, download: bool, status: &Mutex<Status>) -> Result<Status> {
    let Some(asset) = asset_name() else {
        return Ok(Status::Unsupported);
    };
    let current = Version::current();
    let mut state = load_state(config);
    let staged = state
        .staged
        .as_deref()
        .and_then(Version::parse)
        .filter(|v| *v > current && staged_dir(config, *v).is_dir());
    let now = stepcraft_config::now_unix();
    let blocked = cannot_update();
    let resume = download && blocked.is_none() && unfinished(&state, current, staged);
    let recent = now.saturating_sub(state.last_check) < CHECK_EVERY_SECS;
    let release = if recent && !force && !resume {
        // Checked a little while ago (an earlier run): go by what it saw.
        None
    } else {
        *status.lock().unwrap() = Status::Checking;
        let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
        let body = fetch_text(&url).context("asking GitHub for the latest release")?;
        let release = parse_release(&body, &asset)?;
        state.last_check = now;
        state.latest = release.as_ref().map(|r| r.version.to_string());
        save_state(config, &state)?;
        release
    };
    let latest = release
        .as_ref()
        .map(|r| r.version)
        .or_else(|| state.latest.as_deref().and_then(Version::parse));
    let Some(latest) = latest.filter(|v| *v > current) else {
        return Ok(Status::UpToDate(state.last_check));
    };
    if staged == Some(latest) {
        return Ok(Status::Ready(latest));
    }
    let blocked = blocked.or_else(|| {
        let refused = state.refused.as_deref().and_then(Version::parse);
        (refused == Some(latest)).then(|| "it doesn't start on this computer".to_string())
    });
    let Some(release) = release.filter(|_| download && blocked.is_none()) else {
        // `notify`, or an install that can't update itself.
        return Ok(Status::Available(latest, blocked));
    };
    *status.lock().unwrap() = Status::Downloading(latest);
    let starts = stage(config, &release, &asset)?;
    let mut state = load_state(config);
    if !starts {
        state.refused = Some(latest.to_string());
        save_state(config, &state)?;
        let why = "it doesn't start on this computer".to_string();
        return Ok(Status::Available(latest, Some(why)));
    }
    if let Some(old) = state.staged.as_deref().and_then(Version::parse) {
        if old != latest {
            let _ = fs::remove_dir_all(staged_dir(config, old));
        }
    }
    state.staged = Some(latest.to_string());
    save_state(config, &state)?;
    log::info!("StepStream {latest} downloaded; it installs at the next start");
    Ok(Status::Ready(latest))
}

/// An earlier check saw a new version that isn't here yet: the game was closed
/// during the download, or updates were turned on after it.
fn unfinished(state: &State, current: Version, staged: Option<Version>) -> bool {
    let version = |s: &Option<String>| s.as_deref().and_then(Version::parse);
    let latest = version(&state.latest).filter(|v| *v > current);
    latest.is_some() && latest != staged && latest != version(&state.refused)
}

/// Downloads `release`'s zip and checksums, verifies the zip and unpacks it
/// into `updates/<version>`. False, and nothing is left there, when that
/// version doesn't start here.
fn stage(config: &Path, release: &Release, asset: &str) -> Result<bool> {
    let dl = updates_dir(config).join("download");
    let _ = fs::remove_dir_all(&dl);
    fs::create_dir_all(&dl).with_context(|| format!("creating {}", dl.display()))?;
    let sums = fetch_text(&release.sums_url).context("downloading the checksums")?;
    let want = sum_for(&sums, asset).ok_or_else(|| anyhow!("{SUMS_ASSET} has no {asset}"))?;
    let zip_path = dl.join(asset);
    fetch_file(&release.asset_url, &zip_path).with_context(|| format!("downloading {asset}"))?;
    let got = sha256_hex(&zip_path)?;
    if got != want {
        let _ = fs::remove_dir_all(&dl);
        bail!("{asset} is damaged (SHA-256 {got}, expected {want})");
    }
    let dst = staged_dir(config, release.version);
    let tmp = updates_dir(config).join(format!("{}.partial", release.version));
    let _ = fs::remove_dir_all(&tmp);
    extract_zip(&zip_path, &tmp)?;
    let _ = fs::remove_dir_all(&dl);
    if let Err(e) = try_out(&tmp.join(GAME)) {
        log::warn!("StepStream {} isn't installed: {e:#}", release.version);
        let _ = fs::remove_dir_all(&tmp);
        return Ok(false);
    }
    let _ = fs::remove_dir_all(&dst);
    fs::rename(&tmp, &dst).with_context(|| format!("moving {}", tmp.display()))?;
    Ok(true)
}

/// The game's program in this system's release.
const GAME: &str = if cfg!(windows) {
    "stepcraft.exe"
} else {
    "stepcraft"
};
/// Seconds a new version gets to say its version: a slow disk, or a virus
/// scanner that looks at it first.
const TRY_SECS: u64 = 60;

/// Has a new version say its version. One that can't (it needs a newer
/// system, or something keeps it from running) would leave the player without
/// a game once it is installed.
fn try_out(exe: &Path) -> Result<()> {
    let mut cmd = Command::new(exe);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("starting {}", exe.display()))?;
    for _ in 0..TRY_SECS * 10 {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            bail!("it ended with {status}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    bail!("it said nothing for {TRY_SECS} s")
}

/// The programs that can download, in the order they are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Downloader {
    Curl,
    Wget,
}

impl Downloader {
    fn name(self) -> &'static str {
        match self {
            Downloader::Curl => "curl",
            Downloader::Wget => "wget",
        }
    }

    /// The command that writes `url` to `out`, or to stdout.
    fn command(self, url: &str, out: Option<&Path>) -> Command {
        const AGENT: &str = concat!("STEPcraft/", env!("CARGO_PKG_VERSION"));
        const ACCEPT: &str = "Accept: application/vnd.github+json";
        let mut cmd = Command::new(self.name());
        match self {
            Downloader::Curl => {
                cmd.args(["--fail", "--silent", "--show-error", "--location"])
                    .args(["--proto", "=https"])
                    .args(["--connect-timeout", "20", "--max-time", "900"])
                    .args(["--user-agent", AGENT, "--header", ACCEPT]);
                if let Some(path) = out {
                    cmd.arg("--output").arg(path);
                }
            }
            Downloader::Wget => {
                // Short options: BusyBox's wget knows these too.
                cmd.args(["-q", "-T", "20", "-U", AGENT, "--header", ACCEPT, "-O"]);
                match out {
                    Some(path) => cmd.arg(path),
                    None => cmd.arg("-"),
                };
            }
        }
        cmd.arg(url).stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window flashing up from the GUI game.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd
    }
}

/// Downloads `url` (HTTPS only) to `out`, or returns it.
fn fetch(url: &str, out: Option<&Path>) -> Result<Vec<u8>> {
    if !url.starts_with("https://") {
        bail!("{url} isn't an https address");
    }
    for tool in [Downloader::Curl, Downloader::Wget] {
        let done = match tool.command(url, out).output() {
            Ok(done) => done,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => bail!("running {}: {e}", tool.name()),
        };
        if done.status.success() {
            return Ok(done.stdout);
        }
        let err = String::from_utf8_lossy(&done.stderr);
        let err = err.trim().trim_start_matches("curl: ");
        if err.is_empty() {
            // `wget -q` says nothing; its exit code tells what went wrong.
            bail!("{} failed ({})", tool.name(), done.status);
        }
        bail!("{err}");
    }
    bail!("neither curl nor wget is installed")
}

fn fetch_text(url: &str) -> Result<String> {
    Ok(String::from_utf8_lossy(&fetch(url, None)?).into_owned())
}

/// Downloads a file, over https only.
pub fn fetch_file(url: &str, path: &Path) -> Result<()> {
    fetch(url, Some(path)).map(|_| ())
}

/// The card that asks a new install (`ConfigStore::update_question`).
pub fn question() -> crate::offer::Words {
    crate::offer::Words {
        title: "Update StepStream automatically?".into(),
        body: "New versions download by themselves and install the next time you start the game. \
               Your scores, controls and settings stay as they are. Settings > Updates changes this."
            .into(),
        buttons: ["Update automatically", "Only tell me"],
    }
}

/// What to say in the corner, once, about a new version.
pub fn news(status: &Status) -> Option<String> {
    match status {
        Status::Ready(v) => Some(format!(
            "StepStream {v} downloaded: it installs at the next start"
        )),
        Status::Available(v, _) => Some(format!("StepStream {v} is out: see Settings > Updates")),
        _ => None,
    }
}

/// Settings > Updates: the button's label for `status`.
pub fn button_label(status: &Status) -> String {
    match status {
        Status::Idle | Status::UpToDate(_) | Status::Failed(_) | Status::Off => "Check now".into(),
        Status::Unsupported => "No releases for this system".into(),
        Status::Checking => "Checking...".into(),
        Status::Available(v, None) => format!("Download {v}"),
        Status::Available(v, Some(_)) => format!("{v} is out: get it from GitHub"),
        Status::Downloading(v) => format!("Downloading {v}..."),
        Status::Ready(v) => format!("Restart to install {v}"),
    }
}

/// Settings > Updates: one line on where things stand.
pub fn status_line(status: &Status) -> String {
    match status {
        Status::Idle => "Not checked yet".into(),
        Status::Off => "Updates are off".into(),
        Status::Unsupported => "No release is built for this system".into(),
        Status::Checking => "Checking GitHub...".into(),
        Status::UpToDate(_) => "Up to date".into(),
        Status::Available(v, None) => format!("StepStream {v} is out"),
        Status::Available(v, Some(why)) => format!("StepStream {v} is out ({why})"),
        Status::Downloading(v) => format!("Downloading StepStream {v}"),
        Status::Ready(v) => format!("StepStream {v} installs at the next start"),
        Status::Failed(e) => format!("Couldn't check: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_names() {
        assert_eq!(
            asset_for("windows", "x86_64").as_deref(),
            Some("STEPcraft-windows-x64.zip")
        );
        assert_eq!(
            asset_for("linux", "aarch64").as_deref(),
            Some("STEPcraft-linux-arm64.zip")
        );
        assert_eq!(asset_for("android", "aarch64"), None);
        assert_eq!(asset_for("linux", "riscv64"), None);
    }

    #[test]
    fn downloads_are_https_only() {
        let err = fetch("http://example.com/x", None).unwrap_err();
        assert!(err.to_string().contains("https"), "{err}");
    }

    #[test]
    fn wget_writes_to_a_file_or_stdout() {
        let args = |out: Option<&Path>| -> Vec<String> {
            Downloader::Wget
                .command("https://example.com/x", out)
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        assert!(args(None).ends_with(&["-O".into(), "-".into(), "https://example.com/x".into()]));
        assert!(args(Some(Path::new("y.zip"))).ends_with(&[
            "-O".into(),
            "y.zip".into(),
            "https://example.com/x".into()
        ]));
    }

    fn release_json(tag: &str, assets: &[&str], prerelease: bool) -> String {
        let assets: Vec<serde_json::Value> = assets
            .iter()
            .map(|n| {
                serde_json::json!({
                    "name": n,
                    "browser_download_url": format!("https://github.com/{REPO}/releases/download/{tag}/{n}"),
                })
            })
            .collect();
        serde_json::json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": prerelease,
            "assets": assets,
        })
        .to_string()
    }

    #[test]
    fn release_needs_the_platform_zip_and_checksums() {
        let asset = "STEPcraft-linux-x64.zip";
        let ok = release_json("v0.3.1", &[asset, SUMS_ASSET], false);
        let r = parse_release(&ok, asset).unwrap().unwrap();
        assert_eq!(r.version, Version(0, 3, 1));
        assert!(r.asset_url.ends_with("/v0.3.1/STEPcraft-linux-x64.zip"));
        assert!(r.sums_url.ends_with("/SHA256SUMS.txt"));
        let dated = release_json("20270105.0907", &[asset, SUMS_ASSET], false);
        let r = parse_release(&dated, asset).unwrap().unwrap();
        assert_eq!(r.version, Version(20270105, 907, 0));
        let no_sums = release_json("v0.3.1", &[asset], false);
        assert_eq!(parse_release(&no_sums, asset).unwrap(), None);
        let other = release_json("v0.3.1", &["STEPcraft-windows-x64.zip", SUMS_ASSET], false);
        assert_eq!(parse_release(&other, asset).unwrap(), None);
        let pre = release_json("v0.3.1", &[asset, SUMS_ASSET], true);
        assert_eq!(parse_release(&pre, asset).unwrap(), None);
        assert!(parse_release("not json", asset).is_err());
    }

    #[test]
    fn checksum_lines() {
        let h = "a".repeat(64);
        let sums = format!(
            "{h}  STEPcraft-linux-x64.zip\n{}  *STEPcraft-windows-x64.zip\n",
            "B".repeat(64)
        );
        assert_eq!(sum_for(&sums, "STEPcraft-linux-x64.zip"), Some(h));
        assert_eq!(
            sum_for(&sums, "STEPcraft-windows-x64.zip"),
            Some("b".repeat(64))
        );
        assert_eq!(sum_for(&sums, "STEPcraft-macos-arm64.zip"), None);
        assert_eq!(sum_for("short  x.zip", "x.zip"), None);
    }

    #[test]
    fn dev_builds_are_spotted() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(repo.join("target/release")).unwrap();
        fs::write(repo.join("Cargo.toml"), "").unwrap();
        assert!(is_dev_build(&repo.join("target/release")));
        let install = tmp.path().join("STEPcraft");
        fs::create_dir_all(&install).unwrap();
        assert!(!is_dev_build(&install));
    }

    fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
        use std::io::Write;
        let f = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        for (name, data) in files {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn extract_drops_the_top_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("u.zip");
        write_zip(
            &zip,
            &[
                ("STEPcraft/stepcraft", b"new exe"),
                ("STEPcraft/fonts/a.otf", b"font"),
            ],
        );
        let out = tmp.path().join("out");
        assert_eq!(extract_zip(&zip, &out).unwrap(), 2);
        assert_eq!(fs::read(out.join("stepcraft")).unwrap(), b"new exe");
        assert_eq!(fs::read(out.join("fonts/a.otf")).unwrap(), b"font");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(out.join("stepcraft"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
        }
    }

    #[test]
    fn install_replaces_files_and_keeps_old_copies() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("staged");
        let dst = tmp.path().join("install");
        fs::create_dir_all(src.join("fonts")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("stepcraft.exe"), b"new").unwrap();
        fs::write(src.join("fonts/a.otf"), b"font").unwrap();
        fs::write(src.join("projectM-4.dll"), b"dll").unwrap();
        fs::write(dst.join("stepcraft.exe"), b"old").unwrap();
        fs::write(dst.join("mine.txt"), b"user file").unwrap();

        let olds = install_files(&src, &dst).unwrap();
        assert_eq!(fs::read(dst.join("stepcraft.exe")).unwrap(), b"new");
        assert_eq!(fs::read(dst.join("stepcraft.exe.old")).unwrap(), b"old");
        assert_eq!(fs::read(dst.join("fonts/a.otf")).unwrap(), b"font");
        assert_eq!(fs::read(dst.join("mine.txt")).unwrap(), b"user file");
        // Deleted projectM DLLs stay deleted.
        assert!(!dst.join("projectM-4.dll").exists());
        assert_eq!(olds, vec![dst.join("stepcraft.exe.old")]);
    }

    #[test]
    fn staged_update_waits_in_state() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path();
        let v = Version(99, 0, 0);
        fs::create_dir_all(staged_dir(config, v)).unwrap();
        save_state(
            config,
            &State {
                staged: Some(v.to_string()),
                updated_from: Some("0.1.0".into()),
                ..State::default()
            },
        )
        .unwrap();
        assert_eq!(take_updated_from(config).as_deref(), Some("0.1.0"));
        assert_eq!(take_updated_from(config), None);
        discard_staged(config);
        assert!(!staged_dir(config, v).exists());
        assert_eq!(load_state(config).staged, None);
    }

    #[test]
    fn a_package_updates_into_the_players_own_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path();
        let installed = Version(20270105, 907, 0);
        let newer = Version(20270201, 1200, 0);
        let newest = Version(20270301, 1200, 0);
        let stage = |v: Version| {
            let dir = staged_dir(config, v);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(GAME), v.to_string()).unwrap();
            let mut state = load_state(config);
            state.staged = Some(v.to_string());
            save_state(config, &state).unwrap();
        };
        let start = |installed: Version| {
            let mut state = load_state(config);
            own_copy(config, &mut state, installed).unwrap()
        };

        // Nothing downloaded: the installed game runs.
        assert_eq!(start(installed), None);

        // A download becomes the copy, and stays in use at later starts.
        stage(newer);
        let copy = copy_dir(config);
        assert_eq!(start(installed), Some(copy.clone()));
        assert_eq!(
            fs::read_to_string(copy.join(GAME)).unwrap(),
            newer.to_string()
        );
        assert_eq!(load_state(config).staged, None);
        assert_eq!(take_updated_from(config), Some(installed.to_string()));
        assert_eq!(start(installed), Some(copy.clone()));
        assert_eq!(take_updated_from(config), None);

        // The next download replaces it.
        stage(newest);
        assert_eq!(start(installed), Some(copy.clone()));
        assert_eq!(
            fs::read_to_string(copy.join(GAME)).unwrap(),
            newest.to_string()
        );
        assert_eq!(take_updated_from(config), Some(newer.to_string()));

        // A stale download never replaces something newer.
        stage(newer);
        assert_eq!(start(installed), Some(copy.clone()));
        assert_eq!(
            fs::read_to_string(copy.join(GAME)).unwrap(),
            newest.to_string()
        );
        assert!(!staged_dir(config, newer).exists());

        // The package itself was updated: the copy goes.
        assert_eq!(start(newest), None);
        assert!(!copy.exists());
        assert_eq!(load_state(config).copy, None);

        // A copy without its program (deleted by hand) isn't used.
        stage(newer);
        assert!(start(installed).is_some());
        fs::remove_file(copy.join(GAME)).unwrap();
        assert_eq!(start(installed), None);
    }

    #[test]
    fn a_broken_off_download_is_taken_up_again() {
        let (old, new) = (Version(20270105, 907, 0), Version(20270201, 1200, 0));
        let mut state = State::default();
        assert!(!unfinished(&state, old, None));
        state.latest = Some(new.to_string());
        assert!(unfinished(&state, old, None));
        assert!(!unfinished(&state, old, Some(new)));
        assert!(!unfinished(&state, new, None));
        state.refused = Some(new.to_string());
        assert!(!unfinished(&state, old, None));
    }

    #[cfg(unix)]
    #[test]
    fn a_version_that_doesnt_start_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let program = |name: &str, text: &str| {
            let p = tmp.path().join(name);
            fs::write(&p, text).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let good = "#!/bin/sh\n[ \"$1\" = --version ]\n";
        assert!(try_out(&program("good", good)).is_ok());
        assert!(try_out(&program("bad", "#!/bin/sh\nexit 1\n")).is_err());
        assert!(try_out(&program("other", "\x7fELF of another computer")).is_err());
        assert!(try_out(&tmp.path().join("missing")).is_err());
    }

    #[test]
    fn labels() {
        let v = Version(0, 2, 0);
        assert_eq!(button_label(&Status::Ready(v)), "Restart to install 0.2.0");
        assert_eq!(
            status_line(&Status::Ready(v)),
            "StepStream 0.2.0 installs at the next start"
        );
        let dated = Version::parse("20270105.0907").unwrap();
        assert_eq!(
            button_label(&Status::Ready(dated)),
            "Restart to install 20270105_0907"
        );
    }
}
