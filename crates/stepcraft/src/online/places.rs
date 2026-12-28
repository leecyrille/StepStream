//! Where a player stands online on the songs of the wheel (Lee, Dec 28:
//! "within the game, we should show your online ranking by default"). Asked
//! in the background for many songs at once and remembered, so the wheel never
//! waits. Nothing for who isn't on the leaderboards, or offline.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::{number, Key, Online};

/// How long an answer counts, seconds.
const KEEPS: f64 = 600.0;
/// Between two requests, seconds: holding the wheel's arrow down.
const APART: f64 = 1.0;
/// The most charts the server takes at once.
const MOST: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub rank: u32,
    pub total: u32,
}

/// A profile, its keyboard side, and the first 16 digits of a steps hash.
pub(super) type Spot = (String, bool, String);

#[derive(Default)]
pub(super) struct Places {
    /// Since when, and the place; `None`: no score there, or not known yet.
    known: HashMap<Spot, (f64, Option<Place>)>,
    asked: f64,
}

/// "1st", "22nd", "113th".
pub fn ordinal(n: u32) -> String {
    let end = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{end}")
}

fn short(steps: &str) -> Option<&str> {
    steps.strip_prefix("s1:")?.get(..16)
}

impl Online {
    /// The profile's places are wanted on the wheel.
    pub fn shows_places(&self, profile: &str) -> bool {
        self.on()
            && self
                .account(profile)
                .is_some_and(|a| a.ranks() && !a.hide_places)
    }

    pub fn set_places(&mut self, profile: &str, on: bool) {
        if let Some(a) = self.accounts.profiles.get_mut(profile) {
            a.hide_places = !on;
            self.save();
        }
    }

    /// Asks where `profile` stands on these charts (`steps`: their hashes,
    /// what is on screen first), as far as that isn't known. `seen`: how many
    /// of them are on screen; the others only come along with one of those.
    pub fn ask_places<'a>(
        &mut self,
        profile: &str,
        keyboard: bool,
        steps: impl Iterator<Item = &'a str>,
        seen: usize,
        now: f64,
    ) {
        if now < self.places.asked + APART || !self.shows_places(profile) {
            return;
        }
        let old = |s: &str| {
            let spot = (profile.to_string(), keyboard, s.to_string());
            let at = self.places.known.get(&spot).map(|(at, _)| *at);
            at.is_none_or(|at| now - at >= KEEPS).then_some(spot)
        };
        let mut ask: Vec<Spot> = Vec::new();
        for (i, s) in steps.enumerate() {
            if (i >= seen && ask.is_empty()) || ask.len() == MOST {
                break;
            }
            if let Some(spot) = short(s).and_then(old) {
                if !ask.contains(&spot) {
                    ask.push(spot);
                }
            }
        }
        if ask.is_empty() {
            return;
        }
        self.places.asked = now;
        let charts: Vec<String> = ask.iter().map(|(_, _, s)| s.clone()).collect();
        for spot in ask {
            // The old one shows until the answer is here.
            self.places.known.entry(spot).or_insert((now, None)).0 = now;
        }
        let input = if keyboard { "keyboard" } else { "pad" };
        let body = json!({ "input": input, "charts": charts });
        let key = Key::Places(profile.into(), keyboard, charts);
        self.call(key, "/api/places", Some(profile), body);
    }

    /// `v`: the answer, `None` when the server wasn't reached.
    pub(super) fn take_places(
        &mut self,
        profile: String,
        keyboard: bool,
        charts: Vec<String>,
        v: Option<&Value>,
    ) {
        for c in charts {
            let place = v.map(|v| &v["places"][&c]).filter(|p| p.is_array());
            let place = place.map(|p| Place {
                rank: number(&p[0]),
                total: number(&p[1]),
            });
            if let Some(known) = self.places.known.get_mut(&(profile.clone(), keyboard, c)) {
                if v.is_some() {
                    known.1 = place;
                }
            }
        }
    }

    pub fn place(&self, profile: &str, keyboard: bool, steps: &str) -> Option<Place> {
        if !self.shows_places(profile) {
            return None;
        }
        let spot = (profile.to_string(), keyboard, short(steps)?.to_string());
        self.places.known.get(&spot)?.1
    }

    /// After a play or a change of account: everything is asked again.
    pub(super) fn forget_places(&mut self) {
        for known in self.places.known.values_mut() {
            known.0 = f64::MIN;
        }
        self.places.asked = f64::MIN;
    }
}
