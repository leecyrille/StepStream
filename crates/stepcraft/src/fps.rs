//! The frame rate meter and the low frame rate warning shown in a corner
//! during songs (Settings > Display "Low frame rate warning").
//!
//! It counts frames over one-second windows. The warning comes on after two
//! seconds in a row below the target (a single slow second, such as a song
//! loading, doesn't count) and goes off after three good seconds.

use std::time::Duration;

use stepcraft_render::{Align, Frame, Rect};

use crate::theme::{pal, Fonts};
use crate::ui;

/// Frames this far under the target still count as on target (vsync
/// timing jitter).
const SLACK: f32 = 0.95;

#[derive(Debug, Default)]
pub struct FpsMeter {
    window_start: f64,
    frames: u32,
    /// Frames per second over the last full window.
    pub fps: f32,
    low_seconds: u32,
    good_seconds: u32,
    pub warning: bool,
}

impl FpsMeter {
    /// Call once per frame with the frame's start time (seconds) and the
    /// target frame rate.
    pub fn frame(&mut self, now: f64, target: f32) {
        if self.frames == 0 && self.window_start == 0.0 {
            self.window_start = now;
        }
        self.frames += 1;
        let span = now - self.window_start;
        if span < 1.0 {
            return;
        }
        self.fps = (f64::from(self.frames) / span) as f32;
        self.frames = 0;
        self.window_start = now;
        if self.fps < target * SLACK {
            self.low_seconds += 1;
            self.good_seconds = 0;
            if self.low_seconds >= 2 {
                self.warning = true;
            }
        } else {
            self.good_seconds += 1;
            self.low_seconds = 0;
            if self.good_seconds >= 3 {
                self.warning = false;
            }
        }
    }

    /// Forget the history (a new song starts).
    pub fn reset(&mut self) {
        *self = FpsMeter::default();
    }
}

/// The small warning tag, top-left under the song's progress bar.
pub fn draw_warning(meter: &FpsMeter, target: f32, fonts: &Fonts, frame: &mut Frame<'_>) {
    if !meter.warning {
        return;
    }
    let text = format!("{:.0} FPS \u{b7} target {:.0}", meter.fps, target);
    let px = 16.0;
    let w = frame.measure_text(fonts.bold, &text, px)[0] + 48.0;
    let r = Rect::new(16.0, 30.0, w, 32.0);
    let warn = pal().judgment_miss;
    ui::card(
        frame,
        r,
        16.0,
        pal().card.with_alpha(0.9),
        warn.with_alpha(0.9),
        1.5,
    );
    // A warning triangle made of a small diamond dot.
    frame.round_rect(Rect::new(r.x + 13.0, r.y + 11.0, 10.0, 10.0), 2.0, warn);
    ui::label(
        frame,
        fonts.bold,
        &text,
        r.x + 32.0,
        r.y + r.h * 0.5,
        px,
        pal().text,
        Align::Left,
    );
}

/// Where the time of a frame (or of many) went, for the log.
#[derive(Debug, Default)]
pub struct Parts(pub [Duration; 8]);

impl Parts {
    const NAMES: [&str; 8] = [
        "update",
        "change of screen",
        "other",
        "draw",
        "simplify",
        "upload",
        "wait",
        "submit",
    ];

    pub fn add(&mut self, other: &Parts) {
        for (a, b) in self.0.iter_mut().zip(other.0) {
            *a += b;
        }
    }

    /// Every part in seconds times `scale`.
    pub fn show(&self, scale: f64) -> String {
        let part = |(n, d): (&str, &Duration)| format!("{n} {:.0}", d.as_secs_f64() * scale);
        let parts: Vec<_> = Self::NAMES.into_iter().zip(&self.0).map(part).collect();
        parts.join(", ")
    }
}

/// `--frame-log`: when every frame started, for benchmarks that need frame
/// times (1% lows) without a tool that reads them from outside.
#[derive(Debug)]
pub struct FrameLog {
    file: std::fs::File,
    first: Option<f64>,
    written: f64,
    lines: String,
}

impl FrameLog {
    /// `None` (and a warning in the log) if the file can't be made.
    pub fn create(path: &std::path::Path) -> Option<FrameLog> {
        match std::fs::File::create(path) {
            Ok(file) => Some(FrameLog {
                file,
                first: None,
                written: 0.0,
                lines: String::new(),
            }),
            Err(e) => {
                log::warn!("frame log {}: {e}", path.display());
                None
            }
        }
    }

    /// Call once per frame with the frame's start time (seconds).
    pub fn frame(&mut self, now: f64) {
        use std::fmt::Write as _;
        use std::io::Write as _;
        let t = now - *self.first.get_or_insert(now);
        let _ = writeln!(self.lines, "{:.3}", t * 1000.0);
        if t - self.written >= 1.0 {
            self.written = t;
            let _ = self.file.write_all(self.lines.as_bytes());
            self.lines.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_after_two_slow_seconds_and_clears_after_three_good() {
        let mut m = FpsMeter::default();
        let mut t = 0.0;
        let mut run = |m: &mut FpsMeter, fps: f64, secs: f64| {
            let end = t + secs;
            while t < end {
                m.frame(t, 60.0);
                t += 1.0 / fps;
            }
        };
        run(&mut m, 60.0, 3.0);
        assert!(!m.warning);
        run(&mut m, 45.0, 1.5);
        assert!(!m.warning, "one slow second is not enough");
        run(&mut m, 45.0, 1.5);
        assert!(m.warning);
        assert!((m.fps - 45.0).abs() < 2.0, "{}", m.fps);
        run(&mut m, 60.0, 2.5);
        assert!(m.warning);
        run(&mut m, 60.0, 2.0);
        assert!(!m.warning);
    }

    #[test]
    fn frame_log_writes_times_since_the_first_frame() {
        let path = std::env::temp_dir().join(format!("stepcraft-frames-{}", std::process::id()));
        let mut log = FrameLog::create(&path).unwrap();
        for now in [10.0, 10.5, 11.25] {
            log.frame(now);
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(text, "0.000\n500.000\n1250.000\n");
    }
}
