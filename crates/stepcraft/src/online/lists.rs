//! What the leaderboards screen shows besides one ranking: the lists of songs
//! (the same as on the website, a row per level played) and the player's
//! friends.

use serde_json::{json, Value};
use stepcraft_chart::Difficulty;
use stepcraft_config::Scoring;

use super::{number, Key, Online, BOARD_KEEPS};

/// Which songs are listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    /// The levels somebody played last.
    #[default]
    Latest,
    /// Every level the player has a score on.
    Mine,
    /// The 300 songs played most, a row each.
    Most,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Latest, Sort::Mine, Sort::Most];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Latest => "Latest scores",
            Sort::Mine => "My Scores",
            Sort::Most => "Most played",
        }
    }

    /// As the server calls it.
    fn name(self) -> &'static str {
        match self {
            Sort::Latest => "new",
            Sort::Mine => "mine",
            Sort::Most => "most",
        }
    }
}

/// Which songs of a list. Only for who is on the leaderboards.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Only {
    #[default]
    All,
    /// Songs this player has.
    Mine,
    /// A little better, and the player is a place higher.
    Reach,
}

impl Only {
    pub fn label(self) -> &'static str {
        match self {
            Only::All => "All songs",
            Only::Mine => "Songs in My Collection",
            Only::Reach => "Next place within reach",
        }
    }
}

/// The last page the server gives.
pub const LAST_PAGE: u32 = 99;

/// Which page of which list, asked as `profile`'s account.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListQuery {
    pub sort: Sort,
    pub only: Only,
    pub keyboard: bool,
    pub scoring: Scoring,
    pub search: String,
    /// From 1.
    pub page: u32,
    pub profile: String,
}

/// One level of a song.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Level {
    pub steps: String,
    /// "Expert+", without the number.
    pub name: String,
    pub meter: u32,
    pub difficulty: Difficulty,
    /// `dance-single` or `dance-double`.
    pub style: String,
    /// "20270101" when the level is there with other steps too, else empty.
    pub version: String,
}

/// A row of a list of songs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub level: Level,
    pub players: u32,
    /// The player's own best there, and its place.
    pub mine: Option<u32>,
    pub rank: Option<u32>,
    /// Whose score it is about: name and score.
    pub by: Option<(String, u32)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub songs: Vec<Song>,
    /// There is another page.
    pub more: bool,
}

pub(super) fn level(v: &Value) -> Level {
    let s = |k: &str| v[k].as_str().unwrap_or_default();
    let name = s("name");
    Level {
        steps: s("steps").into(),
        name: name.rsplit_once(' ').map_or(name, |(n, _)| n).into(),
        meter: number(&v["meter"]),
        difficulty: Difficulty::parse(s("difficulty")).unwrap_or_default(),
        style: s("style").into(),
        version: s("version").into(),
    }
}

pub(super) fn page(v: &Value) -> Page {
    let some = |v: &Value| v.as_u64().map(|n| n as u32);
    let song = |v: &Value| Song {
        title: v["title"].as_str().unwrap_or_default().into(),
        artist: v["artist"].as_str().unwrap_or_default().into(),
        level: level(v),
        players: number(&v["players"]),
        mine: some(&v["mine"]),
        rank: some(&v["rank"]),
        by: v["by"]["name"]
            .as_str()
            .map(|n| (n.into(), number(&v["by"]["score"]))),
    };
    Page {
        songs: v["songs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(song)
            .collect(),
        more: v["more"] == true,
    }
}

impl Online {
    /// Asks for a page of songs unless it is known; see
    /// [`shown_list`](Self::shown_list).
    pub fn list(&mut self, q: &ListQuery, now: f64) {
        let old = self.lists.get(q);
        if !self.on() || old.is_some_and(|(at, _)| now - at < BOARD_KEEPS) {
            return;
        }
        let shown = old.and_then(|(_, p)| p.clone());
        self.lists.insert(q.clone(), (now, shown));
        let body = json!({
            "input": if q.keyboard { "keyboard" } else { "pad" },
            "scoring": q.scoring.key(),
            "sort": q.sort.name(),
            "show": if q.only == Only::Mine { "have" } else { "all" },
            "fit": if q.only == Only::Reach { "reach" } else { "" },
            "q": q.search,
            "page": q.page,
        });
        self.call(Key::List(q.clone()), "/api/songs", Some(&q.profile), body);
    }

    pub fn shown_list(&self, q: &ListQuery) -> Option<&Result<Page, String>> {
        self.lists.get(q)?.1.as_ref()
    }

    /// Adds a friend, or takes them off the list. The rankings are asked for
    /// again once the server has it; the old ones show until then.
    pub fn set_friend(&mut self, profile: &str, name: &str, on: bool) {
        self.note = None;
        let body = json!({ (if on { "add" } else { "remove" }): name });
        let key = Key::Friend(name.into(), on);
        self.call(key, "/api/friends", Some(profile), body);
    }

    pub(super) fn friend_set(&mut self, name: &str, on: bool, failed: Option<String>) {
        self.note = Some(match failed {
            Some(why) => why,
            None if on => format!("{name} is your friend now."),
            None => format!("{name} isn't on your friends list any more."),
        });
        for (at, _) in self.boards.values_mut() {
            *at = f64::MIN;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_of_songs_is_read() {
        let p = page(&json!({ "more": true, "songs": [
            { "title": "Useful Engine", "artist": "PactoTech", "steps": "s1:ab", "name": "Expert+ 10",
              "difficulty": "Edit", "meter": 10, "style": "dance-single", "players": 3,
              "mine": 721_000, "rank": 2, "version": "20270101", "by": { "name": "Zoe", "score": 912_300 } },
            { "title": "Other", "name": "Hard 9", "difficulty": "Hard", "meter": 9, "mine": null, "rank": null, "by": null },
        ] }));
        assert!(p.more);
        let s = &p.songs[0];
        assert_eq!((s.level.name.as_str(), s.level.meter), ("Expert+", 10));
        assert_eq!(s.level.difficulty, Difficulty::Edit);
        assert_eq!(s.level.version, "20270101");
        assert_eq!((s.mine, s.rank), (Some(721_000), Some(2)));
        assert_eq!(s.by, Some(("Zoe".into(), 912_300)));
        assert_eq!((p.songs[1].mine, &p.songs[1].by), (None, &None));
        assert_eq!(p.songs[1].level.version, "");
    }
}
