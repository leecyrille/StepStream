//! Tells the system that `stepstream://` links open this game, at every start
//! of a game somebody plays: the copy started last gets the links, also after
//! it was moved.
//!
//! * Windows: `HKEY_CURRENT_USER\Software\Classes\stepstream` (no
//!   administrator needed).
//! * Linux with a desktop: a hidden `.desktop` file, made the default with
//!   `xdg-mime`. Batocera has no desktop and no browser, so nothing there.
//!   The .deb and the Flatpak bring such a file themselves; the Flatpak has
//!   only that one.
//!
//! It also remembers how the game was started ([`Launch`]), because a click
//! on a link can't say whether this is the locked or the unlocked game.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cli::PlayArgs;
use crate::pads::Pads;

/// How the game was last started, for a start by a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Launch {
    pub unlocked: bool,
    /// 1 or 2; 0 = all.
    pub pads: u8,
}

impl Launch {
    fn file(config: &Path) -> PathBuf {
        config.join("song-link").join("launch.json")
    }

    fn of(args: &PlayArgs) -> Launch {
        Launch {
            unlocked: args.unlocked,
            pads: match args.pads {
                Pads::One => 1,
                Pads::Two => 2,
                Pads::All => 0,
            },
        }
    }

    pub fn load(config: &Path) -> Launch {
        std::fs::read(Self::file(config))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Starts like last time.
    pub fn apply(self, args: &mut PlayArgs) {
        args.unlocked = self.unlocked;
        args.pads = match self.pads {
            1 => Pads::One,
            2 => Pads::Two,
            _ => Pads::All,
        };
    }
}

/// Call when a game starts that somebody plays (not a scripted one).
pub fn started(args: &PlayArgs, config: &Path) {
    // A cabinet has no browser and no profiles.
    if args.kiosk {
        return;
    }
    let file = Launch::file(config);
    let launch = Launch::of(args);
    if !file.is_file() || Launch::load(config) != launch {
        let text = serde_json::to_vec(&launch).unwrap_or_default();
        if let Err(e) = stepcraft_config::atomic_write(&file, &text) {
            log::warn!("song links: {e}");
        }
    }
    // A link opens the game with its usual config folder, so a game with
    // another one (a test, a second setup) doesn't take the links.
    let usual = args.config_dir.is_none() && std::env::var_os("STEPCRAFT_HOME").is_none();
    let exe = match std::env::current_exe() {
        Ok(e) if usual && !crate::update::is_dev_build(&e) => e,
        _ => return,
    };
    if crate::package::is_flatpak() {
        return;
    }
    // Not an updated copy of a system package: it has no songs of its own and
    // goes away with the next package. The package starts it.
    let exe = crate::package::program().unwrap_or(exe);
    if let Err(e) = register(&exe, config) {
        log::warn!("song links: {e}");
    }
}

/// `"C:\...\stepcraft.exe" --open "%1"`: the link comes last, see
/// [`super::check_args`].
#[cfg(any(windows, test))]
fn windows_command(exe: &Path) -> String {
    format!("\"{}\" --open \"%1\"", exe.display())
}

#[cfg(windows)]
fn register(exe: &Path, _config: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let set = |key: &str, name: &str, value: &str| -> std::io::Result<()> {
        let key = wide(&format!("Software\\Classes\\{}{key}", super::SCHEME));
        let (name, value) = (wide(name), wide(value));
        // SAFETY: the strings end in a zero and outlive the call; the length
        // is the value's in bytes, with its zero.
        let e = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        if e == 0 {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(e as i32))
        }
    };
    set("", "", "URL:StepStream song")?;
    set("", "URL Protocol", "")?;
    set("\\DefaultIcon", "", &format!("\"{}\",0", exe.display()))?;
    // Browsers ask "Open StepStream?" with this name; without it, "stepcraft.exe".
    set("\\shell\\open", "FriendlyAppName", "StepStream")?;
    set("\\shell\\open\\command", "", &windows_command(exe))
}

/// The `.desktop` file that takes the links; no menu shows it.
#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn desktop_file(exe: &Path, icon: Option<&Path>) -> String {
    let mut s = crate::shortcuts::desktop_entry(
        "StepStream",
        "Opens a leaderboard song in StepStream",
        exe,
        &["--open".into()],
        icon,
    );
    s = s.replacen("\nTerminal=", " %u\nTerminal=", 1);
    s.push_str(&format!(
        "NoDisplay=true\nMimeType=x-scheme-handler/{};\n",
        super::SCHEME
    ));
    s
}

#[cfg(all(unix, not(target_os = "macos")))]
fn register(exe: &Path, config: &Path) -> std::io::Result<()> {
    const NAME: &str = "stepstream-link.desktop";
    if std::env::var_os("XDG_CURRENT_DESKTOP").is_none() {
        return Ok(());
    }
    let Some(data) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))
    else {
        return Ok(());
    };
    let file = data.join("applications").join(NAME);
    let icon = Some(config.join("stepcraft.png"))
        .filter(|i| i.is_file())
        .or_else(|| crate::shortcuts::write_icon(config, false));
    let text = desktop_file(exe, icon.as_deref());
    if std::fs::read_to_string(&file).is_ok_and(|t| t == text) {
        return Ok(());
    }
    stepcraft_config::atomic_write(&file, text.as_bytes()).map_err(std::io::Error::other)?;
    // Slow on some desktops; nobody waits for it.
    std::thread::spawn(|| {
        let scheme = format!("x-scheme-handler/{}", super::SCHEME);
        match std::process::Command::new("xdg-mime")
            .args(["default", NAME, &scheme])
            .status()
        {
            Ok(s) if s.success() => log::info!("stepstream:// links open this game"),
            Ok(s) => log::warn!("song links: xdg-mime: {s}"),
            Err(e) => log::warn!("song links: xdg-mime: {e}"),
        }
    });
    Ok(())
}

#[cfg(target_os = "macos")]
fn register(_exe: &Path, _config: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_is_one_argument_and_comes_last() {
        assert_eq!(
            windows_command(Path::new(r"C:\My Games\stepcraft.exe")),
            r#""C:\My Games\stepcraft.exe" --open "%1""#
        );
        let d = desktop_file(Path::new("/opt/My Games/stepcraft"), None);
        assert!(
            d.contains("\nExec=\"/opt/My Games/stepcraft\" \"--open\" %u\n"),
            "{d}"
        );
        assert!(d.contains("\nMimeType=x-scheme-handler/stepstream;\n"));
        assert!(d.contains("\nNoDisplay=true\n"));
    }

    #[test]
    fn a_link_starts_the_game_like_last_time() {
        let dir = tempfile::tempdir().unwrap();
        let mut args = PlayArgs {
            unlocked: true,
            pads: Pads::One,
            config_dir: Some(dir.path().into()),
            ..PlayArgs::default()
        };
        started(&args, dir.path());
        let mut next = PlayArgs::default();
        Launch::load(dir.path()).apply(&mut next);
        assert!(next.unlocked);
        assert_eq!(next.pads, Pads::One);
        // A kiosk changes nothing.
        args.kiosk = true;
        args.unlocked = false;
        started(&args, dir.path());
        assert!(Launch::load(dir.path()).unlocked);
    }
}
