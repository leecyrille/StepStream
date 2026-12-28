//! Addresses of network folders (`\\nas\songs\Packs`, `smb://nas/songs/Packs`)
//! and where this machine opens them. Docs: docs/SPEC.md "Network folders".
//!
//! Windows opens `\\computer\share` itself. Linux needs the share mounted, so
//! an address stands for the folder it is (or will be) mounted on:
//!
//! 1. where it is mounted already (`/etc/fstab`, a file manager as root);
//! 2. for root (Batocera): [`MOUNTS`]`/<computer>/<share>`, which the game
//!    mounts itself;
//! 3. for everyone else: where GNOME's `gio mount` puts it.
//!
//! Nothing here touches the network or the folders, so the game may call it
//! from anywhere.

use std::path::{Component, Path, PathBuf};

/// Where the game mounts shares when it runs as root (Batocera).
pub const MOUNTS: &str = "/run/stepstream/net";

/// A folder on another computer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address {
    /// Its name or IP address.
    pub server: String,
    /// The shared folder; empty for the computer itself.
    pub share: String,
    /// Folders below the share.
    pub rest: Vec<String>,
}

impl Address {
    /// `\\server\share\folder`, `//server/share/folder` or
    /// `smb://user@server/share/folder`. `None` for anything else.
    pub fn parse(text: &str) -> Option<Address> {
        let t = text.trim();
        let url = t
            .get(..4)
            .filter(|p| p.eq_ignore_ascii_case("smb:"))
            .map(|_| &t[4..]);
        let body = url.unwrap_or(t).replace('\\', "/");
        let body = body.strip_prefix("//")?;
        // `\\?\C:\Songs` and `\\.\...` are Windows' own long and device paths.
        let body = match body.split('/').next()? {
            "?" => {
                let unc = body.get(..6)?;
                unc.eq_ignore_ascii_case("?/UNC/").then(|| &body[6..])?
            }
            "." | ".." | "" => return None,
            _ => body,
        };
        let mut parts = body.split('/').filter(|p| !p.is_empty()).map(|p| {
            if url.is_some() {
                percent_decode(p)
            } else {
                p.to_string()
            }
        });
        let host = parts.next()?;
        // A sign-in name doesn't belong in a folder's address.
        let server = match url {
            Some(_) => host.rsplit('@').next().unwrap_or_default().to_string(),
            None => host,
        };
        let share = parts.next().unwrap_or_default();
        let rest: Vec<String> = parts.filter(|p| p != ".").collect();
        let odd = |s: &String| s == ".." || s.contains(['/', '\0', '\n']);
        if server.is_empty() || odd(&server) || odd(&share) || rest.iter().any(odd) {
            return None;
        }
        Some(Address {
            server,
            share,
            rest,
        })
    }

    /// The same address for `folder` inside this one (a share, on a computer).
    pub fn join(&self, folder: &str) -> Address {
        let mut a = self.clone();
        if a.share.is_empty() {
            a.share = folder.to_string();
        } else {
            a.rest.push(folder.to_string());
        }
        a
    }

    /// One up: the folder above, the share, then the computer.
    pub fn parent(&self) -> Option<Address> {
        let mut a = self.clone();
        if a.rest.pop().is_none() {
            if a.share.is_empty() {
                return None;
            }
            a.share.clear();
        }
        Some(a)
    }

    /// The share itself.
    pub fn root(&self) -> Address {
        Address {
            rest: Vec::new(),
            ..self.clone()
        }
    }

    /// `\\server\share\folder`.
    pub fn unc(&self) -> String {
        self.joined("\\\\", "\\")
    }

    /// `smb://server/share/folder`.
    pub fn url(&self) -> String {
        self.joined("smb://", "/").replace('%', "%25")
    }

    fn joined(&self, start: &str, sep: &str) -> String {
        let mut s = format!("{start}{}", self.server);
        for p in std::iter::once(&self.share)
            .filter(|s| !s.is_empty())
            .chain(&self.rest)
        {
            s.push_str(sep);
            s.push_str(p);
        }
        s
    }

    /// As people write it on this system, and as the settings keep it.
    pub fn text(&self) -> String {
        if cfg!(windows) {
            self.unc()
        } else {
            self.url()
        }
    }

    /// The folder this machine opens for it.
    pub fn local(&self) -> PathBuf {
        if cfg!(windows) {
            return PathBuf::from(self.unc());
        }
        let share = mounted(&self.server, &self.share).unwrap_or_else(|| self.own_mount());
        self.rest.iter().fold(share, |p, f| p.join(f))
    }

    /// Where the share goes when the game has it mounted (Linux).
    pub fn own_mount(&self) -> PathBuf {
        let (server, share) = (self.server.to_lowercase(), self.share.to_lowercase());
        if is_root() {
            Path::new(MOUNTS).join(server).join(share)
        } else {
            gvfs_dir().join(format!("smb-share:server={server},share={share}"))
        }
    }

    /// The address of a folder [`Address::local`] gave, `None` for a folder
    /// of this computer (or a share mounted by somebody else).
    pub fn of(path: &Path) -> Option<Address> {
        if cfg!(windows) {
            return Self::parse(path.to_str()?).filter(|a| !a.share.is_empty());
        }
        let text = |c: Component<'_>| c.as_os_str().to_str().map(str::to_string);
        if let Ok(below) = path.strip_prefix(MOUNTS) {
            let mut parts = below.components().map(text);
            return Some(Address {
                server: parts.next()??,
                share: parts.next()??,
                rest: parts.collect::<Option<_>>()?,
            });
        }
        let mut parts = path.strip_prefix(gvfs_dir()).ok()?.components().map(text);
        let mount = parts.next()??;
        let mut keys = mount
            .strip_prefix("smb-share:")?
            .split(',')
            .filter_map(|kv| kv.split_once('='));
        let (mut server, mut share) = (None, None);
        for (k, v) in &mut keys {
            match k {
                "server" => server = Some(v.to_string()),
                "share" => share = Some(v.to_string()),
                _ => {}
            }
        }
        Some(Address {
            server: server?,
            share: share?,
            rest: parts.collect::<Option<_>>()?,
        })
    }
}

/// The folder a song folder setting means: a network address, else a path
/// (relative ones are in `dir`, the config directory).
pub fn resolve(dir: &Path, root: &str) -> PathBuf {
    // On Linux `//mnt/songs` is an ordinary folder too: it wins if it's there.
    if !cfg!(windows) && root.starts_with("//") {
        let first = root.trim_start_matches('/').split('/').next();
        if first.is_some_and(|f| Path::new("/").join(f).is_dir()) {
            return PathBuf::from(root);
        }
    }
    match Address::parse(root) {
        Some(a) => a.local(),
        None => dir.join(root),
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Runs as root (Batocera does): it may mount shares itself.
pub fn is_root() -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
    }
    #[cfg(not(target_os = "linux"))]
    false
}

/// Where GNOME shows the shares it has mounted.
fn gvfs_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(|| PathBuf::from("/run/user/1000"), PathBuf::from)
        .join("gvfs")
}

/// Something mounted on this machine (Linux; empty elsewhere).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    /// What is mounted: `//nas/songs`, `nas:/volume1/songs`, `/dev/sda1`.
    pub source: String,
    pub dir: PathBuf,
    pub kind: String,
}

impl Mount {
    /// A folder on another computer.
    pub fn is_network(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "cifs" | "smb3" | "nfs" | "nfs4" | "ncpfs" | "afs" | "9p" | "davfs"
        ) || ["fuse.sshfs", "fuse.rclone", "fuse.gvfsd-fuse", "fuse.davfs"]
            .contains(&self.kind.as_str())
    }
}

/// What is mounted now.
pub fn mounts() -> Vec<Mount> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    std::fs::read_to_string("/proc/self/mounts")
        .map(|t| parse_mounts(&t))
        .unwrap_or_default()
}

fn parse_mounts(text: &str) -> Vec<Mount> {
    // Spaces, tabs and backslashes are written as octal.
    let plain = |s: &str| {
        s.replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\134", "\\")
    };
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            Some(Mount {
                source: plain(f.next()?),
                dir: plain(f.next()?).into(),
                kind: f.next()?.to_string(),
            })
        })
        .collect()
}

/// Where a share is mounted already.
fn mounted(server: &str, share: &str) -> Option<PathBuf> {
    mounted_in(&mounts(), server, share)
}

fn mounted_in(list: &[Mount], server: &str, share: &str) -> Option<PathBuf> {
    list.iter()
        .filter(|m| matches!(m.kind.as_str(), "cifs" | "smb3"))
        .find(|m| {
            // Only the whole share: a folder below it would shift the rest.
            Address::parse(&m.source).is_some_and(|a| {
                a.rest.is_empty()
                    && a.server.eq_ignore_ascii_case(server)
                    && a.share.eq_ignore_ascii_case(share)
            })
        })
        .map(|m| m.dir.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(t: &str) -> Option<(String, String, String)> {
        Address::parse(t).map(|a| (a.server, a.share, a.rest.join("/")))
    }

    fn some(a: &str, b: &str, c: &str) -> Option<(String, String, String)> {
        Some((a.into(), b.into(), c.into()))
    }

    #[test]
    fn addresses_in_every_spelling() {
        let want = some("nas", "My Songs", "ITG/Pack 1");
        assert_eq!(parts(r"\\nas\My Songs\ITG\Pack 1"), want);
        assert_eq!(parts(r"  \\nas\My Songs\ITG\Pack 1\ "), want);
        assert_eq!(parts("//nas/My Songs/ITG/Pack 1"), want);
        assert_eq!(parts("smb://nas/My%20Songs/ITG/Pack 1/"), want);
        assert_eq!(parts("SMB://lee@nas/My Songs/ITG/Pack 1"), want);
        assert_eq!(parts(r"\\?\UNC\nas\My Songs\ITG\Pack 1"), want);
        assert_eq!(parts(r"\\nas"), some("nas", "", ""));
        assert_eq!(parts("smb://192.168.1.20/"), some("192.168.1.20", "", ""));
        // A plain path keeps its percent signs.
        assert_eq!(parts(r"\\nas\100%25"), some("nas", "100%25", ""));
        for no in [
            r"C:\Songs",
            "/mnt/songs",
            "Songs",
            r"\\?\C:\Songs",
            r"\\.\pipe\x",
            r"\\nas\songs\..\..\etc",
            "//",
            "smb:nas",
            "",
        ] {
            assert_eq!(parts(no), None, "{no}");
        }
    }

    #[test]
    fn spelling_survives_a_round_trip() {
        for t in [r"\\nas\songs", r"\\nas\100% hits\a b", r"\\nas"] {
            let a = Address::parse(t).unwrap();
            assert_eq!(a.unc(), t);
            assert_eq!(Address::parse(&a.url()), Some(a.clone()));
        }
    }

    #[test]
    fn walking_up_and_down() {
        let nas = Address::parse(r"\\nas").unwrap();
        let packs = nas.join("songs").join("Packs");
        assert_eq!(packs.unc(), r"\\nas\songs\Packs");
        assert_eq!(packs.root().unc(), r"\\nas\songs");
        assert_eq!(packs.parent().unwrap().parent(), Some(nas.clone()));
        assert_eq!(nas.parent(), None);
    }

    #[test]
    fn a_folder_knows_its_address() {
        let a = Address::parse("smb://nas/songs/Packs/ITG").unwrap();
        assert_eq!(Address::of(&a.local()), Some(a));
        let here = if cfg!(windows) { r"C:\Songs" } else { "/tmp" };
        assert_eq!(Address::of(Path::new(here)), None);
    }

    #[test]
    fn mount_table() {
        let list = parse_mounts(
            "/dev/sda1 / ext4 rw 0 0\n\
             //NAS/My\\040Songs /mnt/my\\040songs cifs rw,addr=10.0.0.2 0 0\n\
             //nas/media/music /mnt/music cifs rw 0 0\n\
             nas:/vol/songs /mnt/nfs nfs4 rw 0 0\n",
        );
        assert_eq!(list.len(), 4);
        assert_eq!(
            mounted_in(&list, "nas", "my songs"),
            Some(PathBuf::from("/mnt/my songs"))
        );
        // Only a folder of that share is mounted, not the share.
        assert_eq!(mounted_in(&list, "nas", "media"), None);
        let net: Vec<bool> = list.iter().map(Mount::is_network).collect();
        assert_eq!(net, [false, true, true, true]);
    }

    #[test]
    fn settings_paths() {
        let dir = Path::new(if cfg!(windows) { r"C:\cfg" } else { "/cfg" });
        assert_eq!(resolve(dir, "Songs"), dir.join("Songs"));
        let a = resolve(dir, r"\\nas\songs\ITG");
        assert_eq!(
            Address::of(&a).map(|a| a.unc()).as_deref(),
            Some(r"\\nas\songs\ITG")
        );
        #[cfg(unix)]
        assert_eq!(resolve(dir, "//tmp/songs"), PathBuf::from("//tmp/songs"));
    }
}
