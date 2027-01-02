//! The permission to read how each mouse moves on Linux, for a trackball or
//! spinner that turns the song wheel (docs/SPEC.md "Mouse").
//!
//! Desktops let programs open game controllers but not mice. A udev rule
//! ([`RULE`]) opens the mice to whoever sits at the computer. The .deb brings
//! it; for every other install Settings > Controllers & mice has a button
//! that puts it there with [`Ask`], after the system asked for the password.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};

const RULE: &str = include_str!("../../../packaging/linux/70-stepstream-mice.rules");
/// Where the button puts the rule, and where the .deb does.
const PLACES: [&str; 2] = [
    "/etc/udev/rules.d/70-stepstream-mice.rules",
    "/usr/lib/udev/rules.d/70-stepstream-mice.rules",
];
/// Run as root with the rule and its place. The trigger makes the rule count
/// for the mice that are already plugged in.
const INSTALL: &str = r#"umask 022
mkdir -p "${2%/*}" && printf '%s' "$1" > "$2" &&
udevadm control --reload &&
udevadm trigger --action=change --subsystem-match=input --property-match=ID_INPUT_MOUSE=1"#;

/// What Settings can offer while a mouse can't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// The button: the game can ask for the permission itself.
    Ask,
    /// The steps in docs/LINUX.md: a Flatpak can't change the system, and
    /// some systems have nothing that asks for the password.
    Steps,
    /// The rule is there, so this mouse stays closed (it is also a keyboard).
    Nothing,
}

pub fn offer() -> Offer {
    if PLACES.iter().any(|p| Path::new(p).is_file()) {
        Offer::Nothing
    } else if !crate::package::is_flatpak() && has_pkexec() {
        Offer::Ask
    } else {
        Offer::Steps
    }
}

fn has_pkexec() -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("pkexec").is_file()))
}

/// The system's password question, while it is open.
pub struct Ask(Receiver<Result<(), String>>);

impl Ask {
    pub fn start() -> Ask {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(install());
        });
        Ask(rx)
    }

    /// The outcome, once there is one.
    pub fn poll(&self) -> Option<Result<(), String>> {
        match self.0.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("it stopped".into())),
        }
    }
}

fn install() -> Result<(), String> {
    let out = Command::new("pkexec")
        .args(["/bin/sh", "-c", INSTALL, "sh", RULE, PLACES[0]])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("pkexec: {e}"))?;
    let said = String::from_utf8_lossy(&out.stderr);
    log::info!("mouse permission: {} {}", out.status, said.trim());
    match out.status.code() {
        Some(0) => Ok(()),
        // pkexec: the question was closed or the password was wrong.
        Some(126) => Err("no permission given".into()),
        _ => Err(said.lines().last().unwrap_or("it didn't work").to_string()),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The script with a stand-in for udevadm, as the user running the test.
    #[test]
    fn the_script_writes_the_rule_and_reloads() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let udevadm = tmp.path().join("udevadm");
        std::fs::write(&udevadm, "#!/bin/sh\necho \"$1\" >> \"$0.log\"\n").unwrap();
        std::fs::set_permissions(&udevadm, PermissionsExt::from_mode(0o755)).unwrap();
        let place = tmp.path().join("rules.d/70-test.rules");
        let path = format!("{}:/usr/bin:/bin", tmp.path().display());
        let ok = Command::new("/bin/sh")
            .args(["-c", INSTALL, "sh", RULE])
            .arg(&place)
            .env("PATH", path)
            .status()
            .unwrap();
        assert!(ok.success());
        assert_eq!(std::fs::read_to_string(&place).unwrap(), RULE);
        let log = std::fs::read_to_string(tmp.path().join("udevadm.log")).unwrap();
        assert_eq!(log, "control\ntrigger\n");
    }

    #[test]
    fn the_rule_leaves_keyboards_closed() {
        let rule = RULE.lines().find(|l| !l.starts_with('#')).unwrap();
        assert!(rule.contains(r#"ENV{ID_INPUT_MOUSE}=="1""#));
        assert!(rule.contains(r#"ENV{ID_INPUT_KEYBOARD}!="1""#));
    }
}
