//! Gets a song's presets ready before their beat.
//!
//! The first time a graphics driver sees a preset it compiles its shaders,
//! about 2 s for our train on an RTX 2080 Ti, and the picture stands still
//! until it is done. Drivers keep the result on disk, so a child process
//! (`stepcraft visualizer-bench --warm <name>`) draws each preset a song asks
//! for once while the song plays its opening. A child and not a second
//! projectM here: the two would share the library's globals, and a crash
//! there can't take the game down. If it doesn't work out, the preset just
//! comes late, as before.

use std::path::Path;
use std::process::{Child, Command, Stdio};

/// The presets already prepared in this run of the game, and the child
/// preparing some now.
#[derive(Default)]
pub struct Warm {
    done: Vec<String>,
    child: Option<Child>,
}

impl Warm {
    /// Prepares those of `names` not prepared yet, once the last ones are.
    pub fn prepare(&mut self, names: &[String], config_dir: &Path) {
        if names.iter().all(|n| self.done.contains(n)) || self.busy() {
            return;
        }
        let new: Vec<String> = names
            .iter()
            .filter(|n| !self.done.contains(n))
            .cloned()
            .collect();
        match command(&new, config_dir).and_then(|mut c| c.spawn()) {
            Ok(c) => {
                log::debug!("visualizer: preparing {}", new.join(", "));
                self.child = Some(c);
            }
            Err(e) => log::info!("visualizer: can't prepare the song's presets: {e}"),
        }
        // Once each, whatever comes of it.
        self.done.extend(new);
    }

    fn busy(&mut self) -> bool {
        let Some(c) = &mut self.child else {
            return false;
        };
        if matches!(c.try_wait(), Ok(None)) {
            return true;
        }
        self.child = None;
        false
    }
}

impl Drop for Warm {
    fn drop(&mut self) {
        if self.busy() {
            if let Some(c) = &mut self.child {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

fn command(names: &[String], config_dir: &Path) -> std::io::Result<Command> {
    let mut c = Command::new(std::env::current_exe()?);
    c.arg("--config-dir")
        .arg(config_dir)
        .arg("visualizer-bench")
        // One argument each: a name may start with a dash.
        .args(names.iter().map(|n| format!("--warm={n}")))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // The song comes first.
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_to_the_child_one_argument_each() {
        let c = command(&["Train".into(), "-my own=1".into()], Path::new("cfg")).unwrap();
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy()).collect();
        assert_eq!(
            args,
            [
                "--config-dir",
                "cfg",
                "visualizer-bench",
                "--warm=Train",
                "--warm=-my own=1"
            ]
        );
    }

    #[test]
    fn nothing_starts_for_presets_already_prepared() {
        let mut w = Warm {
            done: vec!["Train".into()],
            child: None,
        };
        w.prepare(&["Train".into()], Path::new("cfg"));
        w.prepare(&[], Path::new("cfg"));
        assert!(w.child.is_none());
    }
}
