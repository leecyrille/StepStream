//! StepStream's own bomb (a chart's mines) and its explosion, drawn from
//! geometry once at startup. No other game's art is used or copied.
//!
//! It is made to cost nothing extra while playing: a bomb is one textured
//! quad like an arrow, turned by its quad, and its glow is a choice between
//! [`LEVELS`] ready pictures. They sit in the same texture as the arrows
//! where there is room, so bombs and arrows are drawn together. A blast is
//! two quads per lane, however many bombs go off.
//!
//! Never an arrow: it is the only round note and the only one that spins, a
//! dark disc with a red rim, three white blades and a glowing red core.

use tiny_skia::{IntSize, Pixmap};

use crate::shapes::Image;
use crate::Color;

/// Pictures of the bomb, from its dimmest glow to its brightest.
pub const LEVELS: usize = 6;
/// Turns per beat.
const TURNS: f32 = 0.5;
/// How long a blast lasts, seconds.
pub const BLAST_SECONDS: f32 = 0.45;
/// Where a blast starts again when a bomb goes off in the middle of one:
/// past its white start, so a run of bombs burns on instead of flickering.
const BLAST_AGAIN: f32 = 0.09;

/// Which of the [`LEVELS`] shows at `beat`: brightest on the beat.
pub fn level(beat: f32) -> usize {
    let k = 1.0 - beat.rem_euclid(1.0);
    ((k * k * LEVELS as f32) as usize).min(LEVELS - 1)
}

/// Clockwise turn at `beat`, radians.
pub fn turn(beat: f32) -> f32 {
    (beat * TURNS).rem_euclid(1.0) * std::f32::consts::TAU
}

/// The age of a lane's blast once another bomb goes off in it.
pub fn blast_again(running: Option<f32>) -> f32 {
    match running {
        Some(age) if age < BLAST_SECONDS => age.min(BLAST_AGAIN),
        _ => 0.0,
    }
}

/// `dt` seconds pass for a lane's blast.
pub fn age(blast: &mut Option<f32>, dt: f32) {
    *blast = blast.map(|a| a + dt).filter(|a| *a < BLAST_SECONDS);
}

/// How the two pictures of a blast are drawn at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlastLook {
    /// Side of the fire in notes, and its strength 0..1.
    pub fire: [f32; 2],
    /// Its clockwise turn, radians.
    pub turn: f32,
    /// Side of the ring in notes, and its strength 0..1.
    pub ring: [f32; 2],
    /// Multiplies both: they cool from white hot to red.
    pub tint: Color,
}

/// A blast `age` seconds in (`None` = over).
pub fn blast_look(age: f32) -> Option<BlastLook> {
    if !(0.0..BLAST_SECONDS).contains(&age) {
        return None;
    }
    let k = age / BLAST_SECONDS;
    let out = 1.0 - (1.0 - k).powi(3);
    Some(BlastLook {
        fire: [1.3 + 0.7 * out, (1.0 - k * k).powf(1.5)],
        turn: 0.35 * out,
        ring: [0.8 + 1.5 * out, (1.0 - k).powf(1.2)],
        tint: Color::WHITE.lerp(Color::rgb(1.0, 0.35, 0.25), k),
    })
}

/// Smooth step from 0 at `a` to 1 at `b` (`a` may be the larger).
fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A premultiplied pixel being painted, light to light.
#[derive(Clone, Copy, Default)]
struct Px([f32; 4]);

impl Px {
    /// `c` over it, covering `a`.
    fn over(&mut self, c: Color, a: f32) {
        let a = a.clamp(0.0, 1.0);
        for (p, v) in self.0.iter_mut().zip([c.r, c.g, c.b, 1.0]) {
            *p = *p * (1.0 - a) + v * a;
        }
    }

    /// `c` added to it.
    fn light(&mut self, c: Color, a: f32) {
        for (p, v) in self.0.iter_mut().zip([c.r, c.g, c.b]) {
            *p += v * a.max(0.0);
        }
    }
}

/// Paints a square of `side` pixels: `f(x, y, one pixel)`, with x and y from
/// -1 to 1.
fn paint(side: u32, f: impl Fn(f32, f32, f32) -> Px) -> Image {
    let mut img = Image::new(side, side);
    let px = 2.0 / side as f32;
    for (i, out) in img.data.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i as u32 % side, i as u32 / side);
        let p = f((x as f32 + 0.5) * px - 1.0, (y as f32 + 0.5) * px - 1.0, px).0;
        // Premultiplied: no colour may be above its alpha.
        let a = p[3].max(p[0]).max(p[1]).max(p[2]).clamp(0.0, 1.0);
        for (o, v) in out.iter_mut().zip([p[0], p[1], p[2], a]) {
            *o = (v.clamp(0.0, a) * 255.0).round() as u8;
        }
    }
    img
}

/// The bomb at glow `level`, one note wide, `side` pixels.
pub fn bomb(side: u32, level: usize) -> Image {
    const INK: Color = Color::hex(0x0D0D14);
    const RED: Color = Color::hex(0xFF1F38);
    const HOT: Color = Color::hex(0xFFD9A0);
    let glow = level as f32 / (LEVELS - 1) as f32;
    paint(side, |x, y, px| {
        let r = x.hypot(y);
        // Coverage of a disc of radius `at`.
        let disc = |at: f32| ((at - r) / px + 0.5).clamp(0.0, 1.0);
        let mut p = Px::default();
        // The glow round it, gone before the picture's edge.
        let halo = ramp(0.98, 0.80, r);
        p.over(RED, halo * halo * (0.25 + 0.55 * glow));
        p.over(RED, disc(0.87));
        p.over(INK, disc(0.80));
        // Three blades: a round head each, tapering and reddening behind it.
        let third = std::f32::consts::TAU / 3.0;
        let behind = (-y.atan2(x)).rem_euclid(third);
        let t = behind / (third * 0.80);
        let (mid, half) = (0.615, 0.115);
        let blade = if t <= 1.0 {
            half * (1.0 - t).powf(0.6) - (r - mid).abs()
        } else {
            f32::NEG_INFINITY
        };
        // The head's cap reaches forward, over the next blade's thin end.
        let ahead = (third - behind) * mid;
        let cap = half - ahead.hypot(r - mid);
        let cover = |d: f32| (d / px + 0.5).clamp(0.0, 1.0);
        p.over(Color::WHITE.lerp(RED, ramp(0.25, 1.0, t)), cover(blade));
        p.over(Color::WHITE, cover(cap));
        // The core, and its light on the disc.
        p.light(RED, (0.10 + 0.45 * glow) * ramp(0.62, 0.34, r) * disc(0.80));
        let core = RED
            .scale_rgb(0.72 + 0.28 * glow)
            .lerp(HOT, ramp(0.34, 0.0, r) * (0.35 + 0.65 * glow));
        p.over(core, disc(0.36));
        p.over(Color::WHITE, ramp(0.20, 0.06, r) * (0.25 + 0.75 * glow));
        p
    })
}

/// A blast's fire: uneven rays round a fireball, white in the middle to red
/// at the tips.
pub fn fire(side: u32) -> Image {
    // Length of each ray, in no order the eye finds.
    const RAYS: [f32; 14] = [
        0.97, 0.66, 0.84, 0.62, 0.93, 0.70, 0.80, 0.98, 0.64, 0.87, 0.68, 0.95, 0.65, 0.82,
    ];
    let n = RAYS.len() as f32;
    paint(side, |x, y, _| {
        let r = x.hypot(y);
        let at = (y.atan2(x) / std::f32::consts::TAU).rem_euclid(1.0) * n;
        // How far this direction burns: the nearest ray's, narrow at its tip.
        let ray = RAYS[at as usize % RAYS.len()];
        let off = ((at.fract() - 0.5) * 2.0).abs();
        let reach = 0.50 + (ray - 0.50) * (1.0 - off).powf(1.5);
        let k = (1.0 - r / reach).max(0.0);
        let mut p = Px::default();
        p.light(Color::rgb(1.0, 0.12, 0.08), ramp(0.0, 0.25, k));
        p.light(Color::rgb(0.0, 0.58, 0.04), ramp(0.10, 0.45, k));
        p.light(Color::rgb(0.0, 0.30, 0.78), ramp(0.30, 0.80, k));
        p
    })
}

/// A blast's ring: a sharp line with its light trailing inside.
pub fn ring(side: u32) -> Image {
    paint(side, |x, y, px| {
        let r = x.hypot(y);
        let line = ((0.03 - (r - 0.94).abs()) / px + 0.5).clamp(0.0, 1.0);
        let trail = if r < 0.94 { ramp(0.50, 0.96, r) } else { 0.0 };
        let mut p = Px::default();
        p.light(Color::hex(0xFF2A1E), 0.5 * trail * trail);
        p.light(Color::hex(0xFF6A3C), line);
        p
    })
}

/// For the atlas of built-in shapes.
pub(crate) fn pixmap(img: Image) -> Pixmap {
    let size = IntSize::from_wh(img.width, img.height).expect("a picture has a size");
    Pixmap::from_vec(img.data, size).expect("four bytes per pixel")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Straight-ish reading of a pixel `r` from the middle, straight up.
    fn at(img: &Image, r: f32) -> [u8; 4] {
        let c = img.width as f32 / 2.0;
        img.pixel(c as u32, (c - r * c).max(0.0) as u32)
    }

    #[test]
    fn a_bomb_is_a_round_solid_disc_that_glows_on_the_beat() {
        let (dim, bright) = (bomb(128, 0), bomb(128, LEVELS - 1));
        for img in [&dim, &bright] {
            // Nothing at the edges, or it would show as a box when turned.
            for i in 0..128 {
                for (x, y) in [(i, 0), (i, 127), (0, i), (127, i)] {
                    assert!(img.pixel(x, y)[3] < 8, "{x} {y}");
                }
            }
            // Solid, so what is behind it never shows through.
            assert_eq!(at(img, 0.0)[3], 255);
            assert_eq!(at(img, 0.7)[3], 255);
            // The rim is red.
            let rim = at(img, 0.84);
            assert!(rim[0] > 200 && rim[1] < 90, "{rim:?}");
        }
        let sum = |img: &Image| img.data.iter().map(|&v| u64::from(v)).sum::<u64>();
        assert!(sum(&bright) > sum(&dim));
        assert_eq!(level(4.0), LEVELS - 1);
        assert_eq!(level(4.99), 0);
        assert!((0..100).all(|i| level(i as f32 * 0.037 - 1.0) < LEVELS));
    }

    #[test]
    fn a_run_of_bombs_is_one_blast_that_never_flashes_white_again() {
        let mut blast = None;
        let mut whites = 0;
        for i in 0..200 {
            if i % 6 == 0 {
                blast = Some(blast_again(blast));
                whites += u32::from(blast == Some(0.0));
            }
            assert!(blast_look(blast.unwrap()).is_some(), "still burning");
            age(&mut blast, 1.0 / 60.0);
        }
        assert_eq!(whites, 1);
        // Left alone it ends.
        for _ in 0..30 {
            age(&mut blast, 1.0 / 60.0);
        }
        assert_eq!(blast, None);
        assert_eq!(blast_look(BLAST_SECONDS), None);
        assert_eq!(blast_again(None), 0.0);
    }

    #[test]
    fn a_blast_grows_to_its_picture_and_fades() {
        let look = |k: f32| blast_look(k * BLAST_SECONDS).unwrap();
        let (a, b) = (look(0.0), look(0.98));
        assert!(b.fire[0] > a.fire[0] && b.ring[0] > a.ring[0]);
        assert!(a.fire[1] == 1.0 && b.fire[1] < 0.05 && b.ring[1] < 0.05);
        for img in [fire(64), ring(64)] {
            assert!((0..64).all(|i| img.pixel(i, 0)[3] < 90));
        }
    }
}
