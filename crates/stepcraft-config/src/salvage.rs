//! Reading a config file that this version doesn't understand in full.
//!
//! The game updates itself, so a file can come from an older version, or from
//! a newer one that didn't start. One setting that has gone, or a value that
//! isn't offered any more, must not cost the player the rest of the file or
//! keep the game from starting: only that value is left out.

use serde::de::DeserializeOwned;
use serde_path_to_error::Segment;
use toml::Value;

/// Reads `text`, leaving out what doesn't fit `T`. Returns what was left out,
/// for the log. Err: it isn't TOML, or nothing of it fits.
pub(crate) fn read<T: DeserializeOwned>(text: &str) -> Result<(T, Vec<String>), String> {
    let mut doc: Value = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut left_out = Vec::new();
    loop {
        // Each round leaves out one more value, so this ends.
        let e = match serde_path_to_error::deserialize::<_, T>(doc.clone()) {
            Ok(v) => return Ok((v, left_out)),
            Err(e) => e,
        };
        let why = e.inner().message().to_string();
        let path: Vec<&Segment> = e.path().iter().collect();
        if !remove(&mut doc, &path) {
            return Err(why);
        }
        left_out.push(format!("{}: {why}", e.path()));
    }
}

/// Removes what is at `path`, or the nearest thing around it that is there.
fn remove(doc: &mut Value, path: &[&Segment]) -> bool {
    let Some((first, rest)) = path.split_first() else {
        return false;
    };
    let inner = match (first, &mut *doc) {
        (Segment::Map { key }, Value::Table(t)) => t.get_mut(key),
        (Segment::Seq { index }, Value::Array(a)) => a.get_mut(*index),
        _ => None,
    };
    let Some(inner) = inner else {
        return false;
    };
    if remove(inner, rest) {
        return true;
    }
    match (first, doc) {
        (Segment::Map { key }, Value::Table(t)) => t.remove(key).is_some(),
        (Segment::Seq { index }, Value::Array(a)) => {
            a.remove(*index);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BindingTable, Settings};

    #[test]
    fn only_what_doesnt_fit_is_left_out() {
        let text = r#"
            gone = 1
            [video]
            fullscreen = false
            old_switch = true
            target_fps = "240"
            [machine.windows.video]
            resolution = "2560x1440"
            quality = "ultra"
            [machine.windows.audio]
            global_offset_ms = -12.5
        "#;
        assert!(toml::from_str::<Settings>(text).is_err());
        let (s, left_out) = read::<Settings>(text).unwrap();
        assert!(!s.video.fullscreen);
        let here = s.machine("windows");
        assert_eq!(here.video.resolution.to_string(), "2560x1440");
        assert_eq!(here.audio.global_offset_ms, -12.5);
        assert_eq!(left_out.len(), 4, "{left_out:?}");
        for path in ["gone", "video.old_switch", "machine.windows.video.quality"] {
            assert!(left_out.iter().any(|l| l.starts_with(path)), "{left_out:?}");
        }
    }

    #[test]
    fn a_control_that_isnt_known_doesnt_cost_the_others() {
        let one = |action: &str, control: &str| {
            format!(
                "[[bindings]]\nplayer = 1\nlayer = \"game\"\naction = \"{action}\"\n\
                 [bindings.binding.device]\nkind = \"keyboard\"\n\
                 [bindings.binding.control]\ntype = \"{control}\"\nid = \"K\"\n"
            )
        };
        let text =
            one("left", "key") + &one("fly", "key") + &one("up", "lever") + &one("down", "key");
        let (t, left_out) = read::<BindingTable>(&text).unwrap();
        let actions: Vec<_> = t.bindings.iter().map(|b| b.action).collect();
        use crate::bindings::Action;
        assert_eq!(actions, [Action::Left, Action::Down], "{left_out:?}");
    }

    #[test]
    fn a_broken_file_is_an_error() {
        assert!(read::<Settings>("[video\nfullscreen = ").is_err());
    }
}
