//! What an update of the game changes in saved settings, and whether the
//! player wants updates at all.
//!
//! Every value is saved, so a new default alone never reaches a game that has
//! run before, and neither do the controls of a new action. Each change here
//! runs once per config folder: what the player picks or removes afterwards
//! stays that way.

use std::collections::BTreeSet;

use crate::bindings::Action;
use crate::settings::Vsync;
use crate::store::ConfigFile;
use crate::{ConfigError, ConfigStore, Result, UpdateMode};

/// `updates.json`: the updates this config folder has had.
pub const FILE: &str = "updates.json";

/// Dec 28, 2026: backgrounds at 45% instead of 50%.
const BRIGHTNESS: &str = "background-brightness-45";

/// Dec 29, 2026: VSync got an Auto, the new default. An On in an older file
/// is nearly always the default nobody touched, and Auto is the same as On
/// unless the display has a variable refresh rate. Off stays Off.
const VSYNC: &str = "vsync-auto";

/// Actions that came later, and get their default controls once.
const CONTROLS: [(&str, Action); 3] = [
    ("controls-toggle-filter", Action::ToggleFilter),
    ("controls-search", Action::Search),
    ("controls-favorite", Action::Favorite),
];
/// The difficulty range's controls, which took the triggers over.
const RANGE: &str = "controls-range";

/// There while the question about automatic updates is still open: made with a
/// new config folder, so only new installs are asked.
const QUESTION: &str = "updates/ask";

impl ConfigStore {
    /// Runs the updates this folder hasn't had. A new folder has nothing to
    /// update, and is marked so that later choices stay.
    pub(crate) fn run_updates(&mut self) -> Result<()> {
        let path = self.dir().join(FILE);
        let mut done: BTreeSet<String> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let before = done.len();
        if done.insert(BRIGHTNESS.to_string()) && self.launchers.update_old_brightness() {
            self.save(ConfigFile::Launchers)?;
        }
        if done.insert(VSYNC.to_string()) && self.settings.video.vsync == Vsync::On {
            self.settings.video.vsync = Vsync::Auto;
            self.save(ConfigFile::Settings)?;
        }
        let mut controls = false;
        for (name, action) in CONTROLS {
            controls |= done.insert(name.to_string()) && self.bindings.add_missing_defaults(action);
        }
        controls |= done.insert(RANGE.to_string()) && self.bindings.migrate_range_actions();
        if controls {
            self.save(ConfigFile::Bindings)?;
        }
        if done.len() == before {
            return Ok(());
        }
        let text = serde_json::to_string_pretty(&done).unwrap_or_default();
        crate::atomic_write(&path, text.as_bytes())
    }

    /// The question about automatic updates is still to be asked.
    pub fn update_question(&self) -> bool {
        self.dir().join(QUESTION).exists()
    }

    pub(crate) fn ask_about_updates(&self) -> Result<()> {
        crate::atomic_write(&self.dir().join(QUESTION), b"")
    }

    /// The answer: updates by themselves, or only a word when there is one.
    pub fn answer_update_question(&mut self, automatic: bool) -> Result<()> {
        let mode = match automatic {
            true => UpdateMode::Auto,
            false => UpdateMode::Notify,
        };
        self.set("settings.update.mode", mode.as_str().into())?;
        let path = self.dir().join(QUESTION);
        std::fs::remove_file(&path).map_err(|e| ConfigError::io(&path, e))
    }
}

/// Default controls for actions that a table from an older game doesn't know.
pub(crate) fn complete(bindings: &mut crate::BindingTable) {
    for (_, action) in CONTROLS {
        bindings.add_missing_defaults(action);
    }
    bindings.migrate_range_actions();
}
