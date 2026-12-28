//! StepStream as a system package: the .deb and the Flatpak
//! (docs/SPEC.md "The .deb and the Flatpak").
//!
//! The package's folder belongs to the system, so the game can't replace its
//! own files there. The packages put a file named [`MARKER`] beside the
//! program; `crate::update` then keeps newer versions in the player's config
//! folder and the installed program hands over to them.

use std::path::{Path, PathBuf};

/// The file beside the program that says the system installed it.
pub const MARKER: &str = "installed-by-system";
/// Set for an updated copy: the package's folder, which has the songs.
pub const DIR_ENV: &str = "STEPCRAFT_PACKAGE_DIR";

/// The running game's folder, when it is the one a system package installed.
pub fn dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    marked(exe.parent()?)
}

fn marked(dir: &Path) -> Option<PathBuf> {
    dir.join(MARKER).is_file().then(|| dir.to_path_buf())
}

/// The package that started this updated copy.
pub fn handed_over_from() -> Option<PathBuf> {
    marked(Path::new(&std::env::var_os(DIR_ENV)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_marked_folder_is_a_package() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(marked(tmp.path()), None);
        std::fs::write(tmp.path().join(MARKER), "deb\n").unwrap();
        assert_eq!(marked(tmp.path()).as_deref(), Some(tmp.path()));
    }
}
