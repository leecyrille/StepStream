//! Best scores under the timings other than StepMania's.
//!
//! Every play is scored under all three timings ([`JudgeTiming`]), so
//! switching the timing in Settings switches the bests with it. The
//! StepMania ones are `profile.toml`'s `scores`, as they always were (older
//! versions can still read the file); the others are kept beside it in
//! `timing-scores.json`. That file can be deleted at any time: the game makes
//! it again from the play log.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{JudgeTiming, Result, ScoreEntry};

/// The file's name in the config directory.
pub const FILE: &str = "timing-scores.json";

/// What `timing-scores.json` holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimedScores {
    /// Unix seconds of the last score in here. StepMania bests newer than
    /// this were set by an older version of the game.
    pub seen: u64,
    /// The bests from before Dec 28, 2026 say whether the song was paused.
    pub pauses: bool,
    pub itg: Vec<ScoreEntry>,
    pub ddr: Vec<ScoreEntry>,
}

impl TimedScores {
    /// The bests under `t`; `None` for StepMania's, which aren't here.
    pub(crate) fn of(&self, t: JudgeTiming) -> Option<&Vec<ScoreEntry>> {
        match t {
            JudgeTiming::Itg => Some(&self.itg),
            JudgeTiming::Ddr => Some(&self.ddr),
            JudgeTiming::Stepmania => None,
        }
    }

    pub(crate) fn of_mut(&mut self, t: JudgeTiming) -> Option<&mut Vec<ScoreEntry>> {
        match t {
            JudgeTiming::Itg => Some(&mut self.itg),
            JudgeTiming::Ddr => Some(&mut self.ddr),
            JudgeTiming::Stepmania => None,
        }
    }

    /// Nothing where the file is missing or unreadable: it is made again.
    pub(crate) fn load(dir: &Path) -> TimedScores {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, dir: &Path) -> Result<()> {
        let (path, text) = self.file(dir);
        crate::atomic_write(&path, &text)
    }

    /// The file and what goes into it.
    pub(crate) fn file(&self, dir: &Path) -> (PathBuf, Vec<u8>) {
        (dir.join(FILE), serde_json::to_vec(self).unwrap_or_default())
    }
}
