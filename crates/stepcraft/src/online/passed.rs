//! "Somebody passed you": the server says when a player loses a place in a
//! top 3 (docs/ONLINE.md). The wheel shows it once, never during a song, and
//! its Start menu goes to the song.

use serde_json::{json, Value};

use super::{number, percent_apart, Key, Online};
use crate::song_link::Link;

/// How long the card stays, seconds.
pub(super) const SHOWN: f64 = 12.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Passed {
    profile: String,
    by: String,
    title: String,
    /// "Hard 9".
    level: String,
    steps: String,
    /// The place they had.
    place: u32,
    /// Percent times 10,000.
    ahead: u32,
    at: u64,
    shown: bool,
}

/// What the wheel shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub title: String,
    pub detail: String,
    pub until: f64,
    /// It says that songs that aren't ranked are sent.
    pub(super) tells: bool,
}

/// The shown name of a level from the server: the fifth is stored as
/// "Challenge" and shown as Expert (Lee, Dec 28); one in the Edit slot can
/// have its own.
fn level_word(v: &Value) -> Option<String> {
    let own = v["level_name"].as_str().filter(|n| !n.is_empty());
    let slot = v["difficulty"].as_str()?;
    Some(match (slot, own) {
        ("Challenge", _) => "Expert".into(),
        ("Edit", Some(own)) => own.into(),
        _ => slot.into(),
    })
}

impl Passed {
    fn read(profile: &str, v: &Value) -> Option<Passed> {
        let s = |k: &str| v[k].as_str().map(str::to_string);
        Some(Passed {
            profile: profile.into(),
            by: s("by")?,
            title: s("title")?,
            level: format!("{} {}", level_word(v)?, number(&v["meter"])),
            steps: s("steps")?,
            place: number(&v["place"]),
            ahead: number(&v["theirs"]).saturating_sub(number(&v["mine"])),
            at: v["at"].as_u64()?,
            shown: false,
        })
    }

    /// Its row in the Start menu.
    pub fn label(&self) -> String {
        format!("Go to {}, {}", self.title, self.level)
    }
}

impl Online {
    pub(super) fn take_passed(&mut self, profile: &str, v: &Value) {
        let new = v.as_array().into_iter().flatten();
        for p in new.filter_map(|v| Passed::read(profile, v)) {
            let same = |o: &Passed| o.profile == p.profile && o.steps == p.steps;
            if self.passed.iter().any(|o| same(o) && o.at >= p.at) {
                continue;
            }
            self.passed.retain(|o| !same(o));
            self.passed.push(p);
        }
        // The newest first.
        self.passed.sort_by_key(|p| std::cmp::Reverse(p.at));
    }

    /// Call from the wheel with the names of who plays: makes the card when
    /// there is news, and tells the server that it was seen.
    pub fn show_passed(&mut self, who: &[&str], now: f64) {
        let news: Vec<&mut Passed> = self
            .passed
            .iter_mut()
            .filter(|p| !p.shown && who.contains(&p.profile.as_str()))
            .collect();
        let Some(first) = news.first() else {
            return;
        };
        // Two people's news come one after the other.
        let profile = first.profile.clone();
        let news: Vec<&mut Passed> = news.into_iter().filter(|p| p.profile == profile).collect();
        let you = who.len() == 1;
        let p = &news[0];
        let (title, detail) = if let [p] = &news[..] {
            let whom = if you { "you" } else { profile.as_str() };
            let had = if you { "You were" } else { "It was" };
            (
                format!("{} passed {whom} on {}", p.by, p.title),
                format!(
                    "{}. {had} number {}, and {} is ahead by {}. Hold Start to go to the song.",
                    p.level,
                    p.place,
                    p.by,
                    percent_apart(p.ahead)
                ),
            )
        } else {
            let whom = if you {
                "You were".to_string()
            } else {
                format!("{profile} was")
            };
            (
                format!("{whom} passed on {} leaderboards", news.len()),
                format!(
                    "The newest: {} on {}, {}. Hold Start to go to the song.",
                    p.by, p.title, p.level
                ),
            )
        };
        let told = p.at;
        for p in news {
            p.shown = true;
        }
        self.passed_card = Some(Card {
            title,
            detail,
            until: now + SHOWN,
            tells: false,
        });
        let body = json!({ "told": told });
        self.call(Key::Nothing, "/api/passed", Some(&profile), body);
    }

    /// The newest one that these players saw and didn't go to yet.
    pub fn passed_song(&self, who: &[&str]) -> Option<&Passed> {
        let mut all = self.passed.iter();
        all.find(|p| p.shown && who.contains(&p.profile.as_str()))
    }

    /// Goes to that song, as from a link on the website.
    pub fn go_to_passed(&mut self, who: &[&str]) {
        let Some(p) = self.passed_song(who).cloned() else {
            return;
        };
        self.passed.retain(|o| *o != p);
        self.passed_card = None;
        self.go_to = Some(Link {
            player: self.account(&p.profile).map(|a| a.name.clone()),
            steps: p.steps,
            title: Some(p.title),
        });
    }

    pub fn set_notices(&mut self, profile: &str, on: bool) {
        if let Some(a) = self.accounts.profiles.get_mut(profile) {
            a.notices = on;
            self.save();
            self.call(
                Key::Nothing,
                "/api/passed",
                Some(profile),
                json!({ "on": on }),
            );
        }
        if !on {
            self.passed.retain(|p| p.profile != profile);
        }
    }
}
