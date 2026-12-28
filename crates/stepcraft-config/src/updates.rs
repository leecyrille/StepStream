//! Changed defaults that also reach settings saved before the change.
//!
//! Every value is saved, so a new default alone never reaches a game that has
//! run before. Each update here runs once per config folder: afterwards the
//! old value can be picked again and stays.

use std::collections::BTreeSet;

use crate::store::ConfigFile;
use crate::{ConfigStore, Result};

/// `updates.json`: the updates this config folder has had.
pub const FILE: &str = "updates.json";

/// Dec 28, 2026: backgrounds at 45% instead of 50%.
const BRIGHTNESS: &str = "background-brightness-45";

impl ConfigStore {
    /// Runs the updates this folder hasn't had. A new folder has nothing to
    /// update, and is marked so that later choices stay.
    pub(crate) fn run_updates(&mut self) -> Result<()> {
        let path = self.dir().join(FILE);
        let mut done: BTreeSet<String> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if !done.insert(BRIGHTNESS.to_string()) {
            return Ok(());
        }
        if self.launchers.update_old_brightness() {
            self.save(ConfigFile::Launchers)?;
        }
        let text = serde_json::to_string_pretty(&done).unwrap_or_default();
        crate::atomic_write(&path, text.as_bytes())
    }
}
