//! Text that was laid out before. Most of a screen's text is the same as in
//! the frame before, and neon text is drawn four times over: finding every
//! letter, its place and its picture again took half of a frame's processor
//! time (Dec 2026).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::text::{Align, Glyph, Soft};

/// Everything but the characters that a text's layout depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Key {
    pub font: u16,
    /// In canvas pixels, and as rasterized for the screen.
    pub px: [f32; 2],
    pub align: Align,
    pub soft: Option<Soft>,
    pub spacing: Option<f32>,
}

/// A letter with its place relative to the text's anchor: the pen on the
/// baseline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Letter {
    pub glyph: Glyph,
    pub pen: [f32; 2],
}

struct Entry<T> {
    key: Key,
    text: Box<str>,
    used: u32,
    value: T,
}

/// Remembers a `T` for each text and [`Key`].
pub(crate) struct Runs<T> {
    map: HashMap<u64, Entry<T>, BuildHasherDefault<Hashed>>,
    frame: u32,
}

impl<T> Runs<T> {
    /// Texts to keep before forgetting those that weren't drawn lately.
    const MANY: usize = 1000;
    /// How many frames "lately" is.
    const LATELY: u32 = 120;

    pub fn new() -> Self {
        Self {
            map: HashMap::default(),
            frame: 0,
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn next_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if self.map.len() > Self::MANY {
            let now = self.frame;
            self.map
                .retain(|_, e| now.wrapping_sub(e.used) <= Self::LATELY);
        }
    }

    /// What `make` returned for this text the last time, or what it returns now.
    pub fn get(&mut self, key: Key, text: &str, make: impl FnOnce() -> T) -> &T {
        let frame = self.frame;
        let new = |value| Entry {
            key,
            text: text.into(),
            used: frame,
            value,
        };
        use std::collections::hash_map::Entry::{Occupied, Vacant};
        match self.map.entry(hash(&key, text)) {
            Occupied(e) => {
                let e = e.into_mut();
                if e.key != key || *e.text != *text {
                    *e = new(make());
                }
                e.used = frame;
                &e.value
            }
            Vacant(e) => &e.insert(new(make())).value,
        }
    }
}

/// Quick and good enough: [`Runs::get`] compares the text as well.
fn hash(key: &Key, text: &str) -> u64 {
    let mix = |h: u64, v: u64| (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    let [a, b] = key.px.map(|v| u64::from(v.to_bits()));
    let soft = key
        .soft
        .map_or(0, |s| 1 << 16 | u64::from(s.grow) << 8 | u64::from(s.blur));
    let mut h = mix(a << 32 | b, u64::from(key.font) << 32 | soft);
    h = mix(h, (text.len() as u64) << 8 | key.align as u64);
    h = mix(
        h,
        key.spacing.map_or(0, |s| 1 << 32 | u64::from(s.to_bits())),
    );
    for c in text.as_bytes().chunks(8) {
        let mut v = [0; 8];
        v[..c.len()].copy_from_slice(c);
        h = mix(h, u64::from_le_bytes(v));
    }
    h ^ h >> 32
}

/// For keys that are hashes already.
#[derive(Default)]
struct Hashed(u64);

impl Hasher for Hashed {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0 << 8 | u64::from(b);
        }
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_made_once_until_it_changes_or_is_forgotten() {
        let key = Key {
            font: 1,
            px: [20.0, 40.0],
            align: Align::Left,
            soft: None,
            spacing: None,
        };
        let mut runs = Runs::new();
        assert_eq!(*runs.get(key, "SCORE", || 1), 1);
        assert_eq!(*runs.get(key, "SCORE", || 2), 1);
        // Anything else about it makes it another text.
        assert_eq!(*runs.get(key, "SCORES", || 3), 3);
        let center = Key {
            align: Align::Center,
            ..key
        };
        assert_eq!(*runs.get(center, "SCORE", || 4), 4);
        let halo = Key {
            soft: Some(Soft { grow: 0, blur: 0 }),
            ..key
        };
        assert_eq!(*runs.get(halo, "SCORE", || 5), 5);
        // A clock that counts doesn't fill the memory; what stays on screen
        // is kept.
        for i in 0..5000 {
            runs.next_frame();
            runs.get(key, &i.to_string(), || 6);
            assert_eq!(*runs.get(key, "SCORE", || 7), 1);
        }
        assert!(runs.map.len() <= Runs::<i32>::MANY + 1);
        runs.clear();
        assert_eq!(*runs.get(key, "SCORE", || 8), 8);
    }
}
