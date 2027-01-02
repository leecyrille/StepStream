//! Songs that are here more than once with other steps: a player's older copy
//! of a song that got new steps since, or the same song in two packs. The
//! song wheel says which one a row is, where both are in the list (Lee, Jan 1:
//! "If multiple step files show up for the same song, we can maybe add an
//! identifier like version added YYYYMMDD").

use std::collections::HashMap;

use crate::library::SongMeta;
use crate::localtime;

/// What tells a song from the others of its name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Version {
    /// The same for all songs of one name; 0 for a song that is here once.
    pub set: usize,
    /// "version 20270101", the day of its step file, when that helps.
    pub day: String,
    /// What else it takes when several are of the same day: the subtitle, the
    /// pack or the folder.
    pub more: String,
}

impl Version {
    /// For after the artist.
    pub fn label(&self) -> String {
        let parts = [self.day.as_str(), self.more.as_str()];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(" \u{b7} ")
    }
}

/// Sets [`SongMeta::version`]. `dates`: each step file's date (Unix time; 0:
/// not known). `offset`: seconds from UTC to local time.
pub fn tell_apart(songs: &mut [SongMeta], dates: &[u64], offset: i64) {
    let mut sets: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, m) in songs.iter_mut().enumerate() {
        m.version = Version::default();
        // Never on the wheel.
        if m.summary.charts.is_empty() {
            continue;
        }
        let norm = |t: &str| t.trim().to_lowercase();
        let name = (norm(&m.summary.title), norm(&m.summary.artist));
        sets.entry(name).or_default().push(i);
    }
    for set in sets.into_values().filter(|s| s.len() > 1) {
        let day = |i: usize| match dates.get(i) {
            Some(&t) if t > 0 => format!("version {}", localtime::compact_day(t, offset)),
            _ => String::new(),
        };
        let folder = |m: &SongMeta| m.summary.id.rsplit('/').next().map(str::to_string);
        let about = |i: usize| {
            let m = &songs[i];
            [
                day(i),
                m.subtitle.trim().to_string(),
                m.summary.pack.clone(),
                folder(m).unwrap_or_default(),
            ]
        };
        let all: Vec<[String; 4]> = set.iter().map(|&i| about(i)).collect();
        let kept = needed(&all);
        for (&i, a) in set.iter().zip(&all) {
            let more = (1..4).filter(|&k| kept[k] && !a[k].is_empty());
            let more: Vec<&str> = more.map(|k| a[k].as_str()).collect();
            songs[i].version = Version {
                set: set[0] + 1,
                day: if kept[0] { a[0].clone() } else { String::new() },
                more: more.join(" \u{b7} "),
            };
        }
    }
}

/// Which parts it takes to tell all of them apart: from the first on, each
/// that helps, until no two are alike.
fn needed(all: &[[String; 4]]) -> [bool; 4] {
    let mut kept = [false; 4];
    let kinds = |kept: &[bool; 4]| {
        let of = |a: &[String; 4]| -> Vec<String> {
            (0..4).filter(|&k| kept[k]).map(|k| a[k].clone()).collect()
        };
        let set: std::collections::HashSet<_> = all.iter().map(of).collect();
        set.len()
    };
    let mut apart = 1;
    for k in 0..4 {
        kept[k] = true;
        let now = kinds(&kept);
        kept[k] = now > apart;
        apart = apart.max(now);
        if apart == all.len() {
            break;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(day: &str, sub: &str, pack: &str, folder: &str) -> [String; 4] {
        [day, sub, pack, folder].map(str::to_string)
    }

    #[test]
    fn only_what_tells_them_apart() {
        // New steps for a song: the day says it all.
        let all = [a("1", "", "P", "Song"), a("2", "", "P", "Song")];
        assert_eq!(needed(&all), [true, false, false, false]);
        // Copied here on the same day.
        let all = [a("1", "", "P", "S"), a("1", "Mix", "Q", "S Mix")];
        assert_eq!(needed(&all), [false, true, false, false]);
        let all = [
            a("1", "", "P", "S"),
            a("1", "", "Q", "S"),
            a("1", "Mix", "Q", "T"),
        ];
        assert_eq!(needed(&all), [false, true, true, false]);
        let all = [a("1", "", "P", "S"), a("1", "", "P", "S Mix")];
        assert_eq!(needed(&all), [false, false, false, true]);
        // Nothing helps: nothing is said.
        let all = [a("1", "", "P", "S"), a("1", "", "P", "S")];
        assert_eq!(needed(&all), [false; 4]);
    }

    #[test]
    fn a_label_reads_well() {
        let v = Version {
            set: 1,
            day: "version 20270101".into(),
            more: "In Silico".into(),
        };
        assert_eq!(v.label(), "version 20270101 \u{b7} In Silico");
        assert_eq!(Version::default().label(), "");
    }
}
