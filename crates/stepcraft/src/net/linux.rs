//! Network folders on Linux, where a share has to be mounted before a program
//! can read it.
//!
//! As root (Batocera) the game mounts it itself with `mount.cifs`; the
//! sign-in is in `<config>/network/<computer>.cred`, readable by root alone,
//! because `mount.cifs` needs it at every start. For everyone else GNOME's
//! `gio` mounts it, with the same file.

use std::io::{Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use stepcraft_config::netpath::{self, Address, MOUNTS};

use super::{Drive, Fail, Share, SignIn};

/// Longest one of the helper programs may take.
const HELPER: Duration = Duration::from_secs(25);

const NO_GIO: Fail = Fail::Missing(
    "This system can't connect network folders for a game. Mount it first, then pick it under This computer",
);
const NO_CIFS: Fail = Fail::Missing(
    "This system has no mount.cifs (the cifs-utils package), which network folders need",
);
const NO_LIST: Fail = Fail::Missing(
    "This system can't list shared folders. Type the address instead: smb://computer/folder",
);

/// A folder on another computer, by where it's mounted.
pub fn is_network(path: &Path) -> bool {
    if path.starts_with(MOUNTS) || Address::of(path).is_some() {
        return true;
    }
    netpath::mounts()
        .iter()
        .filter(|m| path.starts_with(&m.dir))
        .max_by_key(|m| m.dir.components().count())
        .is_some_and(netpath::Mount::is_network)
}

/// Sticks, disks and network folders that are mounted where people look for
/// them; the system's own mounts are left out.
pub fn drives() -> Vec<Drive> {
    let mut out: Vec<Drive> = netpath::mounts()
        .into_iter()
        .filter(|m| {
            let real = m.source.starts_with("/dev/") && !m.source.starts_with("/dev/loop");
            let shown = ["/media", "/run/media", "/mnt", "/userdata"]
                .iter()
                .any(|p| m.dir.starts_with(p));
            // The one GNOME folder holds every share; `find` lists those.
            (m.is_network() && !m.dir.ends_with("gvfs") && !m.dir.starts_with(MOUNTS))
                || (real && shown)
        })
        .map(|m| {
            let name = m
                .dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| m.dir.display().to_string());
            Drive {
                label: name,
                network: m.is_network(),
                dir: m.dir,
            }
        })
        .collect();
    out.dedup_by(|a, b| a.dir == b.dir);
    out
}

/// What a helper program did.
struct Ran {
    ok: bool,
    out: String,
    err: String,
}

/// Runs a helper with `input` on its standard input. `None`: it isn't
/// installed. One that takes longer than [`HELPER`] is stopped.
fn run(cmd: &mut Command, input: &str) -> Option<Result<Ran, Fail>> {
    let spawned = cmd
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return Some(Err(Fail::Other(e.to_string()))),
    };
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(input.as_bytes());
    }
    fn reader(from: Option<impl Read + Send + 'static>) -> super::Task<String> {
        super::task("net-helper", move || {
            let mut b = Vec::new();
            if let Some(mut f) = from {
                let _ = f.read_to_end(&mut b);
            }
            String::from_utf8_lossy(&b).into_owned()
        })
    }
    let (out, err) = (reader(child.stdout.take()), reader(child.stderr.take()));
    let end = Instant::now() + HELPER;
    let ok = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Some(Err(Fail::Slow));
            }
        }
    };
    let text =
        |t: super::Task<String>| t.0.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Some(Ok(Ran {
        ok,
        out: text(out),
        err: text(err),
    }))
}

/// Where the sign-in for a computer is kept.
fn cred_file(config: &Path, server: &str) -> PathBuf {
    let name: String = server
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '.' | '-' | '_' => c,
            _ => '_',
        })
        .collect();
    config.join("network").join(format!("{name}.cred"))
}

/// The file `mount.cifs` and `smbclient` read. `DOMAIN\name` is taken apart.
fn cred_text(who: &SignIn) -> String {
    let (domain, name) = match who.name.trim().split_once('\\') {
        Some((d, n)) => (Some(d), n),
        None => (None, who.name.trim()),
    };
    let mut t = format!("username={name}\npassword={}\n", who.password);
    if let Some(d) = domain {
        t.push_str(&format!("domain={d}\n"));
    }
    t
}

/// The other way round, for `gio`, which asks: user, domain, password.
fn cred_answers(text: &str) -> String {
    let get = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
            .unwrap_or_default()
    };
    format!(
        "{}\n{}\n{}\n",
        get("username"),
        get("domain"),
        get("password")
    )
}

/// Writes a file only its owner can read.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(text.as_bytes())?;
    drop(f);
    std::fs::rename(tmp, path)
}

fn is_mounted(dir: &Path) -> bool {
    netpath::mounts().iter().any(|m| m.dir == dir)
}

pub fn connect(config: &Path, at: &Address, ip: IpAddr) -> Result<(), Fail> {
    let dir = at.own_mount();
    if !at.local().starts_with(&dir) {
        return Ok(()); // mounted by somebody else
    }
    let file = cred_file(config, &at.server);
    let cred = file.is_file().then_some(file.as_path());
    if netpath::is_root() {
        if is_mounted(&dir) {
            return Ok(());
        }
        mount_cifs(at, ip, cred)
    } else {
        // GNOME's folder answers at once whether the share is in it.
        if dir.is_dir() {
            return Ok(());
        }
        mount_gio(&at.root().url(), cred)?;
        // The folder shows up a moment after `gio` is done.
        for _ in 0..20 {
            if std::fs::read_dir(&dir).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }
}

/// `mount.cifs //server/share <our folder>`.
fn mount_cifs(at: &Address, ip: IpAddr, cred: Option<&Path>) -> Result<(), Fail> {
    let dir = at.own_mount();
    std::fs::create_dir_all(&dir).map_err(|e| Fail::Other(e.to_string()))?;
    let source = format!("//{}/{}", at.server, at.share);
    let who = match cred {
        Some(f) => format!("credentials={}", f.display()),
        None => "guest".to_string(),
    };
    // A computer that goes away is noticed after about 20 s, not two minutes.
    let base = format!("{who},ip={ip},soft,echo_interval=10");
    // Some kernels come without the UTF-8 table: names in other alphabets
    // are then garbled, but the rest works.
    let mut last = Fail::NoComputer;
    for opts in [format!("{base},iocharset=utf8"), base] {
        let mut c = Command::new("mount.cifs");
        c.arg(&source).arg(&dir).arg("-o").arg(opts);
        let ran = run(&mut c, "").ok_or(NO_CIFS)??;
        if ran.ok {
            log::info!("{source} is on {}", dir.display());
            return Ok(());
        }
        log::info!("mount {source}: {}", ran.err.trim());
        let (fail, again) = mount_error(&ran.err);
        last = fail;
        if !again {
            break;
        }
    }
    let _ = std::fs::remove_dir(&dir);
    Err(last)
}

/// What `mount.cifs` said, and whether other options may help.
fn mount_error(err: &str) -> (Fail, bool) {
    let code = err
        .split_once("mount error(")
        .and_then(|(_, r)| r.split(')').next())
        .and_then(|n| n.parse::<i32>().ok());
    match code {
        Some(13 | 1 | 126..=129) => (Fail::SignIn, false),
        Some(2 | 6) => (Fail::NoShare, false),
        Some(110..=113 | 101 | 115) => (Fail::NoComputer, false),
        // EINVAL and ELIBACC: an option or the UTF-8 table is missing.
        Some(22 | 79) => (Fail::Other("the connection was refused".into()), true),
        Some(19) => (NO_CIFS, false),
        Some(95) => (
            Fail::Other("it only speaks a file sharing version this system has dropped".into()),
            false,
        ),
        _ => (
            Fail::Other(err.lines().next().unwrap_or("no reason given").into()),
            false,
        ),
    }
}

/// `gio mount`, for a share or a whole computer.
fn mount_gio(url: &str, cred: Option<&Path>) -> Result<(), Fail> {
    let mut c = Command::new("gio");
    c.arg("mount");
    let input = match cred {
        Some(f) => cred_answers(&std::fs::read_to_string(f).unwrap_or_default()),
        None => {
            c.arg("--anonymous");
            String::new()
        }
    };
    let ran = run(c.arg(url), &input).ok_or(NO_GIO)??;
    if ran.ok || ran.err.contains("already mounted") {
        return Ok(());
    }
    log::info!("gio mount {url}: {}", ran.err.trim());
    // A wrong password: it asks again, finds no more answers and gives up
    // without a word.
    if ran.err.trim().is_empty() && ran.out.contains("Authentication Required") {
        return Err(Fail::SignIn);
    }
    Err(gio_error(&ran.err))
}

fn gio_error(err: &str) -> Fail {
    let e = err.to_lowercase();
    if e.contains("password") || e.contains("permission denied") || e.contains("anonymous") {
        Fail::SignIn
    } else if e.contains("no such file") || e.contains("invalid argument") {
        Fail::NoShare
    } else if e.contains("timed out") || e.contains("no route") || e.contains("host is down") {
        Fail::NoComputer
    } else if e.contains("not supported") || e.contains("volume doesn") {
        NO_GIO
    } else {
        Fail::Other(err.lines().next().unwrap_or("no reason given").into())
    }
}

pub fn shares(config: &Path, server: &str, ip: IpAddr) -> Result<Vec<Share>, Fail> {
    let file = cred_file(config, server);
    let cred = file.is_file().then_some(file.as_path());
    list_shares(server, ip, cred)
}

fn list_shares(server: &str, ip: IpAddr, cred: Option<&Path>) -> Result<Vec<Share>, Fail> {
    let mut c = Command::new("smbclient");
    c.args(["-g", "-L"]).arg(format!("//{server}"));
    c.arg("-I").arg(ip.to_string());
    match cred {
        Some(f) => c.arg("-A").arg(f),
        None => c.arg("-N"),
    };
    if let Some(ran) = run(&mut c, "") {
        let ran = ran?;
        let list = parse_shares(&ran.out);
        if ran.ok || !list.is_empty() {
            return Ok(list);
        }
        let said = format!("{}{}", ran.out, ran.err);
        log::info!("smbclient {server}: {}", said.trim());
        return Err(
            if said.contains("LOGON") || said.contains("ACCESS_DENIED") {
                Fail::SignIn
            } else {
                Fail::Other("it doesn't list its shared folders".into())
            },
        );
    }
    if netpath::is_root() {
        return Err(NO_LIST);
    }
    let url = format!("smb://{server}/");
    mount_gio(&url, cred)?;
    let ran = run(Command::new("gio").arg("list").arg(&url), "").ok_or(NO_LIST)??;
    if !ran.ok {
        return Err(gio_error(&ran.err));
    }
    Ok(ran
        .out
        .lines()
        .map(|l| Share {
            name: l.trim().into(),
            comment: String::new(),
        })
        .collect())
}

/// `Disk|songs|The songs` lines.
fn parse_shares(out: &str) -> Vec<Share> {
    out.lines()
        .filter_map(|l| l.strip_prefix("Disk|"))
        .map(|l| {
            let (name, comment) = l.split_once('|').unwrap_or((l, ""));
            Share {
                name: name.into(),
                comment: comment.into(),
            }
        })
        .collect()
}

pub fn sign_in(config: &Path, at: &Address, ip: IpAddr, who: Option<&SignIn>) -> Result<(), Fail> {
    let file = cred_file(config, &at.server);
    // The old sign-in comes back if the new one is wrong.
    let old = std::fs::read_to_string(&file).ok();
    let put = |text: Option<&str>| match text {
        Some(t) => write_private(&file, t),
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    };
    put(who.map(cred_text).as_deref()).map_err(|e| Fail::Other(e.to_string()))?;
    let tried = if at.share.is_empty() {
        shares(config, &at.server, ip).map(|_| ())
    } else {
        // A share that is connected keeps its old name until it's let go.
        let dir = at.own_mount();
        if netpath::is_root() && is_mounted(&dir) {
            let _ = run(Command::new("umount").arg("-l").arg(&dir), "");
        } else if !netpath::is_root() && dir.is_dir() {
            let _ = run(
                Command::new("gio")
                    .args(["mount", "-u"])
                    .arg(at.root().url()),
                "",
            );
        }
        connect(config, at, ip)
    };
    if tried.is_err() {
        if let Err(e) = put(old.as_deref()) {
            log::warn!("{}: {e}", file.display());
        }
    }
    tried
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_mount_says() {
        let said = |n: i32| mount_error(&format!("mount error({n}): something\nRefer to...")).0;
        assert_eq!(said(13), Fail::SignIn);
        assert_eq!(said(2), Fail::NoShare);
        assert_eq!(said(112), Fail::NoComputer);
        assert!(mount_error("mount error(79): Can not access a needed shared library").1);
        assert_eq!(mount_error("odd").0, Fail::Other("odd".into()));
    }

    #[test]
    fn what_smbclient_lists() {
        let out = "Disk|Songs|Dance songs\nIPC|IPC$|IPC Service\nDisk|print$|Drivers\n\
                   Printer|HP|\nDisk|Big Disk|\n";
        let names: Vec<String> = parse_shares(out).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Songs", "print$", "Big Disk"]);
    }

    #[test]
    fn sign_ins_are_private_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = cred_file(dir.path(), "My NAS/..");
        assert_eq!(file, dir.path().join("network/my_nas_...cred"));
        let who = SignIn {
            name: "HOME\\lee".into(),
            password: "p=a ss".into(),
        };
        write_private(&file, &cred_text(&who)).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(file.parent().unwrap()), 0o700);
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, "username=lee\npassword=p=a ss\ndomain=HOME\n");
        assert_eq!(cred_answers(&text), "lee\nHOME\np=a ss\n");
    }

    #[test]
    fn helpers() {
        let ran = run(
            Command::new("sh").args(["-c", "cat; echo no >&2; exit 3"]),
            "hi",
        );
        let ran = ran.unwrap().unwrap();
        assert!(!ran.ok);
        assert_eq!((ran.out.as_str(), ran.err.trim()), ("hi", "no"));
        assert!(run(&mut Command::new("no-such-program-here"), "").is_none());
    }
}
