//! Names too long for their place: drawn a little smaller, and if that isn't
//! enough, cut off in a soft edge and scrolled to their end and back (Lee,
//! Jan 1: "scale a little bit, and then start scrolling so you can actually
//! read them").

use stepcraft_render::{Align, Color, FontId, Frame, Slot};

use crate::ui;

/// How much smaller a name gets before it scrolls.
const SMALLEST: f32 = 0.8;
/// It stands this long at its start, so the eye finds it, and at its end.
const AT_START: f32 = 1.2;
const AT_END: f32 = 1.5;
/// Canvas pixels a second to the end, and back to the start.
const SPEED: f32 = 90.0;
const SPEED_BACK: f32 = 300.0;
/// Seconds to get up to speed, and to stop.
const RAMP: f32 = 0.35;
/// How wide the soft edge is over letters that go on.
const EDGE: f32 = 28.0;
/// Seconds a name takes to slide back once it is no longer selected.
const LEAVE: f64 = 0.2;

/// How far along its scrolling a name is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scroll {
    /// Seconds since it was selected.
    time: f32,
    /// How much of the way it has gone counts: 1, less while it slides back.
    part: f32,
}

impl Scroll {
    /// It stands at its start.
    pub const STILL: Self = Self {
        time: 0.0,
        part: 0.0,
    };

    /// Selected at `since`.
    pub fn selected(since: f64, now: f64) -> Self {
        Self {
            time: (now - since) as f32,
            part: 1.0,
        }
    }

    /// Selected from `since` to `until`.
    pub fn left(since: f64, until: f64, now: f64) -> Self {
        let k = 1.0 - ((now - until) / LEAVE).clamp(0.0, 1.0) as f32;
        Self {
            time: (until - since) as f32,
            part: k * k * (3.0 - 2.0 * k),
        }
    }

    /// How far a name that is `over` pixels too long has moved.
    fn offset(self, over: f32) -> f32 {
        let (go, back) = (slide_time(over, SPEED), slide_time(over, SPEED_BACK));
        let t = self.time.max(0.0) % (AT_START + go + AT_END + back);
        let out = slide(t - AT_START, over, SPEED);
        self.part * (out - slide(t - AT_START - go - AT_END, over, SPEED_BACK))
    }
}

/// The top speed on a way of `d` pixels: a short one never gets to `speed`.
fn top_speed(d: f32, speed: f32) -> f32 {
    speed.min(d / RAMP)
}

/// Seconds for `d` pixels.
fn slide_time(d: f32, speed: f32) -> f32 {
    d / top_speed(d, speed) + RAMP
}

/// How far it has come after `t` seconds: speeds up, moves evenly, slows down.
fn slide(t: f32, d: f32, speed: f32) -> f32 {
    let (v, end) = (top_speed(d, speed), slide_time(d, speed));
    let t = t.clamp(0.0, end);
    if t < RAMP {
        v * t * t / (2.0 * RAMP)
    } else if t < end - RAMP {
        v * (t - RAMP * 0.5)
    } else {
        d - v * (end - t) * (end - t) / (2.0 * RAMP)
    }
}

/// Draws `s` from `x` in at most `max_w` pixels, its capitals centred on
/// `cy`. Returns the width it takes.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    frame: &mut Frame<'_>,
    font: FontId,
    s: &str,
    x: f32,
    cy: f32,
    px: f32,
    max_w: f32,
    scroll: Scroll,
    color: Color,
) -> f32 {
    let full = frame.measure_text(font, s, px)[0];
    if full <= max_w {
        ui::label(frame, font, s, x, cy, px, color, Align::Left);
        return full;
    }
    let px = px * (max_w / full).max(SMALLEST);
    let w = frame.measure_text(font, s, px)[0];
    let over = w - max_w;
    if over < 1.0 {
        ui::label(frame, font, s, x, cy, px, color, Align::Left);
        return w;
    }
    let gone = scroll.offset(over).clamp(0.0, over);
    frame.set_slot(Some(Slot {
        x0: x,
        x1: x + max_w,
        fade: [gone.min(EDGE), (over - gone).min(EDGE)],
    }));
    ui::label(frame, font, s, x - gone, cy, px, color, Align::Left);
    frame.set_slot(None);
    max_w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_shows_its_start_then_its_end_then_comes_back() {
        for over in [3.0, 80.0, 900.0] {
            let at = |t: f32| Scroll { time: t, part: 1.0 }.offset(over);
            assert_eq!(at(0.0), 0.0);
            assert_eq!(at(AT_START), 0.0);
            let there = AT_START + slide_time(over, SPEED);
            assert!((at(there + 0.01) - over).abs() < 0.01);
            assert!((at(there + AT_END - 0.01) - over).abs() < 0.01);
            let round = there + AT_END + slide_time(over, SPEED_BACK);
            assert!(at(round - 0.001) < 0.01);
            // Never a jump, and never too fast to read on the way there.
            let mut last = 0.0;
            for i in 0..(round * 2.0 * 100.0) as usize {
                let x = at(i as f32 / 100.0);
                assert!((-0.01..=over + 0.01).contains(&x));
                assert!(x - last < SPEED / 100.0 + 0.01);
                assert!(last - x < SPEED_BACK / 100.0 + 0.01);
                last = x;
            }
        }
    }

    #[test]
    fn a_name_left_half_way_slides_back() {
        let on = Scroll::selected(10.0, 12.5).offset(200.0);
        assert!(on > 50.0);
        assert!((Scroll::left(10.0, 12.5, 12.5).offset(200.0) - on).abs() < 0.01);
        let half = Scroll::left(10.0, 12.5, 12.6).offset(200.0);
        assert!(half > 0.0 && half < on);
        assert_eq!(Scroll::left(10.0, 12.5, 13.0).offset(200.0), 0.0);
        assert_eq!(Scroll::STILL.offset(200.0), 0.0);
    }
}
