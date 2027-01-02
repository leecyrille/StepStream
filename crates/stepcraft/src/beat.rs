//! The display's beat: when the frames really go on screen (docs/SPEC.md "Smooth arrows").
//!
//! With VSync the display shows one picture per refresh, evenly. The game
//! wakes up for each one less evenly: at 60 Hz on Windows often 1 to 5 ms
//! late, now and then 10, and the next frame is then early again. Arrows drawn
//! for the moment the game woke up so move by uneven steps although every
//! picture is on time. At C750 on a 4K screen 3 ms are 11 pixels.
//!
//! [`Beat`] finds the even beat in those moments. Only drawing uses it.
//! Judgments go by the clock and the time of the press.

/// How much of a frame's distance from the beat moves the beat: a lasting
/// change is followed within half a second at 60 Hz.
const FOLLOW: f64 = 0.04;
/// The same for the length of a refresh. Displays say 60 for 59.94, Windows
/// even 59.
const FOLLOW_LENGTH: f64 = 0.0004;
/// How far that can get from what the display says.
const LENGTH_ERROR: f64 = 0.02;
/// Frames the average is taken over that tells whether the game keeps up with
/// the display at all.
const AVERAGE: f64 = 60.0;
/// The most that average may differ: two missed refreshes a second at 60 Hz.
const AVERAGE_ERROR: f64 = 0.04;
/// Frames before the average counts.
const SETTLE: u32 = 30;

/// See the [module](self).
#[derive(Debug, Default)]
pub struct Beat {
    /// The refresh rate it was started for.
    hz: f32,
    /// Seconds from one refresh to the next.
    length: f64,
    /// The last frame's place on the beat, on the clock the frames came with.
    at: f64,
    /// When that frame started.
    frame: f64,
    /// The average time between frames.
    average: f64,
    /// Frames seen, up to [`SETTLE`].
    seen: u32,
}

impl Beat {
    /// A frame started at `now` seconds, right after waiting for a display
    /// with `hz`. None: nothing waits for the display.
    pub fn frame(&mut self, now: f64, hz: Option<f32>) {
        let Some(hz) = hz.filter(|hz| *hz > 1.0) else {
            self.seen = 0;
            return;
        };
        let length = 1.0 / f64::from(hz);
        let since = now - self.frame;
        // Also after a pause, such as a window being moved.
        if self.seen == 0 || hz != self.hz || !(0.0..length * 8.0).contains(&since) {
            *self = Beat {
                hz,
                length,
                at: now,
                frame: now,
                average: length,
                seen: 1,
            };
            return;
        }
        self.frame = now;
        self.seen = (self.seen + 1).min(SETTLE);
        self.average += (since - self.average) / AVERAGE;
        if !self.even() {
            // Too slow for this display, or not really waiting for it.
            self.at = now;
            return;
        }
        // Almost always one refresh. A frame that comes a whole refresh late
        // missed one, and one right after another is for the same.
        let refreshes = match (now - self.at) / self.length {
            r if r < 0.3 => 0.0,
            r if r < 1.9 => 1.0,
            r => r.round(),
        };
        let due = self.at + refreshes * self.length;
        let late = now - due;
        self.at = due + late * FOLLOW;
        if refreshes > 0.0 {
            self.length = (self.length + late * FOLLOW_LENGTH / refreshes)
                .clamp(length * (1.0 - LENGTH_ERROR), length * (1.0 + LENGTH_ERROR));
        }
    }

    /// The frames come at the display's rate.
    fn even(&self) -> bool {
        (self.average * f64::from(self.hz) - 1.0).abs() < AVERAGE_ERROR
    }

    /// The moment to draw this frame for, on the same clock. None: there is no
    /// beat to go by, so draw for the moment it is.
    pub fn time(&self) -> Option<f64> {
        (self.seen >= SETTLE && self.even()).then_some(self.at)
    }
}

/// How evenly something moves from frame to frame, for the log.
#[derive(Debug, Default)]
pub struct Steps {
    last: Option<f64>,
    squares: f64,
    worst: f64,
    frames: u32,
}

impl Steps {
    /// It stands at `at` seconds now. `length`: of a refresh. None: it
    /// doesn't move.
    pub fn frame(&mut self, at: Option<f64>, length: f64) {
        if let (Some(at), Some(last)) = (at, self.last) {
            let step = at - last;
            let off = step - (step / length).round().max(1.0) * length;
            self.squares += off * off;
            self.worst = self.worst.max(off.abs());
            self.frames += 1;
        }
        self.last = at;
    }

    /// The usual and the biggest distance from whole refreshes in ms since
    /// the last call. None: nothing moved.
    pub fn take(&mut self) -> Option<(f64, f64)> {
        let last = self.last;
        let s = std::mem::take(self);
        self.last = last;
        let usual = (s.squares / f64::from(s.frames.max(1))).sqrt();
        (s.frames > 0).then_some((usual * 1000.0, s.worst * 1000.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded at 60 Hz on Windows 11 with an RTX 2080 Ti, Jan 2, 2027: how
    /// much longer than a refresh it took from frame to frame, in 0.01 ms.
    /// Without a visualizer, with the longest frame of 20 s (27 ms).
    #[rustfmt::skip]
    const PICTURE: [i32; 245] = [
        -9, 42, 19, -62, 49, -1, -54, 33, -54, 50, 74, -27, -57, 35, 55, -131, 17, 48, 19,
        -23, 26, -72, 119, -126, 5, 12, -6, 72, -86, 39, 20, 8, -44, 50, -93, 42, 94, -123,
        2, 188, -68, -4, -39, 6, -45, 24, -42, -20, 4, -5, 23, -34, 10, 8, 27, 53, -16, -18,
        27, 64, -110, 68, -22, -38, 31, 30, 98, 25, -170, 1, 4, 169, -200, 3, 6, -2, -5, 19,
        19, 110, -144, 90, -52, 28, 2, -39, 53, 12, -40, -18, 76, -65, -15, 77, -116, 13,
        35, 12, 42, -56, 39, 5, -29, -48, 68, -44, 51, -26, -32, 0, 20, 21, -6, -60, 12, 31,
        5, -34, 52, -74, 48, -10, -20, 53, -67, 45, -18, -34, 31, 34, 19, -24, -18, -4, -3,
        4, 38, 67, -72, -51, -18, 47, -7, 25, 0, -33, 117, -8, -46, 6, 106, -164, 44, -49,
        173, 1033, -1209, 1, -2, 36, -4, -26, -15, 38, 24, 45, -30, -46, 30, 23, -52, -11,
        -20, -12, 72, -19, 107, -86, 6, -21, 96, -14, -36, 76, -116, 16, -2, 2, 16, -35, -5,
        -7, 51, -31, -18, 5, 56, -53, 13, -19, -4, 106, -88, -19, 29, -10, 7, -7, -9, 20,
        -20, -3, -8, -21, -19, 91, -49, -30, -13, 56, 53, -65, 441, -491, -3, 79, 14, 71,
        -31, 120, -212, 56, -97, 98, -37, 88, -19, 36, -114, 21, 75, -32, 122, -167, 127,
    ];
    /// The same with a visualizer.
    #[rustfmt::skip]
    const VISUALIZER: [i32; 148] = [
        73, -54, 43, -53, 18, 74, -73, 201, -49, -159, 58, 20, 155, -157, 72, -50, -143, 85,
        -87, 87, -17, -50, 15, -37, 7, 24, 56, -4, -77, 75, -77, 30, -28, 2, 67, -69, 53,
        -5, 74, -37, 1, 6, -102, 54, 43, -62, 65, -72, -7, 13, -18, 33, -5, 7, -22, -11,
        -19, 8, 25, -22, -9, 16, -12, 10, -14, 13, 23, -32, 8, 69, -61, -7, 19, 101, -130,
        5, 34, -15, -23, -9, 96, -90, -7, 6, 0, 1, 5, -12, 4, 17, -10, -2, 36, -42, 2, 26,
        -6, -4, -23, 4, 13, -12, -3, 12, 3, 8, -24, 11, -4, -4, 6, 17, -24, 117, -97, 2, 81,
        -33, -62, -10, 20, 28, 62, -72, -10, 1, -14, 13, 116, -99, 96, 48, -118, 61, -24,
        -76, 27, -47, 262, -264, 11, 60, 43, -22, -45, 121, 69, -208,
    ];

    const REFRESH: f64 = 1.0 / 60.0;

    /// The steps from frame to frame, in ms more than a refresh, without and
    /// with the beat.
    fn steps(recorded: &[i32]) -> (Vec<f64>, Vec<f64>) {
        let mut beat = Beat::default();
        let mut now = 5.0;
        for _ in 0..SETTLE {
            now += REFRESH;
            beat.frame(now, Some(60.0));
        }
        let mut last = beat.time().unwrap();
        let (mut raw, mut smooth) = (Vec::new(), Vec::new());
        for more in recorded {
            let more = f64::from(*more) / 1e5;
            now += REFRESH + more;
            beat.frame(now, Some(60.0));
            let at = beat.time().unwrap();
            raw.push(more * 1000.0);
            smooth.push((at - last - REFRESH) * 1000.0);
            last = at;
        }
        (raw, smooth)
    }

    fn worst(v: &[f64]) -> f64 {
        v.iter().fold(0.0, |a, x| a.max(x.abs()))
    }

    #[test]
    fn recorded_frames_become_even_steps() {
        for recorded in [&PICTURE[..], &VISUALIZER[..]] {
            let (raw, smooth) = steps(recorded);
            assert!(worst(&raw) > 2.5, "{}", worst(&raw));
            assert!(worst(&smooth) < worst(&raw) / 20.0, "{}", worst(&smooth));
        }
    }

    #[test]
    fn a_missed_refresh_is_a_double_step() {
        let mut beat = Beat::default();
        for n in 0..60 {
            beat.frame(f64::from(n) * REFRESH, Some(60.0));
        }
        let before = beat.time().unwrap();
        for (n, step) in [(61, 2.0), (62, 1.0), (63, 1.0)] {
            beat.frame(f64::from(n) * REFRESH, Some(60.0));
            let want = before + f64::from(n - 59) * REFRESH;
            let at = beat.time().unwrap();
            assert!((at - want).abs() < 1e-4, "{n} ({step}): {at} for {want}");
        }
    }

    #[test]
    fn it_stays_with_the_clock() {
        // Windows calls 59.94 Hz "59".
        let mut beat = Beat::default();
        let mut now = 0.0;
        for _ in 0..3600 {
            now += 1.0 / 59.94;
            beat.frame(now, Some(59.0));
            if let Some(at) = beat.time() {
                assert!((at - now).abs() < 0.008, "{} ms off", (at - now) * 1000.0);
            }
        }
        let off = beat.time().unwrap() - now;
        assert!(off.abs() < 1e-4, "{} ms off", off * 1000.0);
    }

    #[test]
    fn without_an_even_beat_there_is_none() {
        // VSync off, a display that isn't waited for, a game that is too slow.
        let mut beat = Beat::default();
        for n in 0..100 {
            beat.frame(f64::from(n) * REFRESH, None);
            assert_eq!(beat.time(), None);
        }
        for rate in [144.0, 75.0, 45.0, 30.0] {
            let mut beat = Beat::default();
            for n in 0..600 {
                beat.frame(f64::from(n) / rate, Some(60.0));
                let at = beat.time();
                assert!(at.is_none() || n < 60, "{rate} fps, frame {n}");
            }
        }
        // And after a pause it starts over.
        let mut beat = Beat::default();
        for n in 0..100 {
            beat.frame(f64::from(n) * REFRESH, Some(60.0));
        }
        assert!(beat.time().is_some());
        beat.frame(10.0, Some(60.0));
        assert_eq!(beat.time(), None);
    }
}
