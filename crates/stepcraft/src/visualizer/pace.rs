//! When projectM draws: right after one of the game's frames.
//!
//! Both use the same GPU, and it can't leave off a preset in the middle of a
//! pass. A preset frame that started just before the game's own held that up
//! by a millisecond or more (measured at 144 Hz, Dec 2026: 4 frames in 100,
//! and none with the built-in visualizer). Started behind the game's frame,
//! it has the time until the next one to itself.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Without a frame for this long the game isn't drawing.
const QUIET: Duration = Duration::from_millis(100);

/// The last frame the game sent to the GPU.
#[derive(Clone, Copy, Debug)]
struct Sent {
    n: u64,
    at: Instant,
    /// Since the one before.
    gap: Duration,
}

/// The game's frames, as the visualizer's thread sees them.
#[derive(Default)]
pub struct GameFrames(Mutex<Option<Sent>>);

impl GameFrames {
    /// A frame is on its way to the GPU.
    pub fn sent(&self) {
        let at = Instant::now();
        if let Ok(mut last) = self.0.lock() {
            *last = Some(match *last {
                Some(l) => Sent {
                    n: l.n + 1,
                    at,
                    gap: (at - l.at).min(QUIET),
                },
                None => Sent {
                    n: 1,
                    at,
                    gap: QUIET,
                },
            });
        }
    }

    fn last(&self) -> Option<Sent> {
        self.0.lock().ok().and_then(|l| *l)
    }
}

/// Keeps projectM at its own frame rate, in step with the game's frames.
pub struct Pace {
    every: Duration,
    /// When the next frame should start.
    due: Instant,
    /// The game's frame the last one started behind.
    behind: u64,
}

impl Pace {
    pub fn new(every: Duration) -> Self {
        Pace {
            every,
            due: Instant::now(),
            behind: 0,
        }
    }

    /// Waits for the moment to draw the next frame. The game unparks the
    /// thread with each of its frames.
    pub fn wait(&mut self, frames: &GameFrames, stop: &AtomicBool) {
        while !stop.load(Ordering::Acquire) {
            match self.left(Instant::now(), frames.last()) {
                Some(left) => std::thread::park_timeout(left),
                None => break,
            }
        }
    }

    /// How long to wait at most before asking again; None: draw now.
    fn left(&mut self, now: Instant, last: Option<Sent>) -> Option<Duration> {
        let game = last.filter(|s| now.saturating_duration_since(s.at) < QUIET);
        let latest = match game {
            None => self.due,
            Some(s) => {
                // The one of the game's frames closest to the time it is due,
                // unless most of the time until the next is gone already.
                let half = s.gap / 2;
                let fresh = s.n != self.behind && now.saturating_duration_since(s.at) <= half;
                if fresh && s.at + half >= self.due {
                    self.behind = s.n;
                    self.start(now);
                    return None;
                }
                self.due + s.gap
            }
        };
        if now >= latest {
            self.start(now);
            return None;
        }
        Some((latest - now).max(Duration::from_micros(100)))
    }

    fn start(&mut self, now: Instant) {
        // Late frames aren't made up for.
        self.due = (self.due + self.every).max(now + self.every / 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(f64) -> Duration = |ms| Duration::from_secs_f64(ms / 1000.0);

    /// Starts in the first second with a game at `hz` whose frames take the
    /// visualizer `busy` ms: (how many, the longest wait behind a game frame).
    fn run(hz: f64, busy: f64) -> (usize, f64) {
        let t0 = Instant::now();
        let mut pace = Pace::new(MS(1000.0 / 60.0));
        pace.due = t0;
        let (mut t, mut starts, mut worst) = (0.0f64, 0, 0.0f64);
        while t < 1000.0 {
            let n = (t * hz / 1000.0 + 1e-6).floor();
            let sent = Sent {
                n: n as u64 + 1,
                at: t0 + MS(n * 1000.0 / hz),
                gap: MS(1000.0 / hz),
            };
            if pace.left(t0 + MS(t), Some(sent)).is_none() {
                starts += 1;
                worst = worst.max(t - n * 1000.0 / hz);
                t += busy;
            }
            t += 0.05;
        }
        (starts, worst)
    }

    #[test]
    fn frames_start_right_behind_the_games() {
        for hz in [60.0, 120.0, 144.0, 165.0, 240.0, 276.0] {
            let (starts, worst) = run(hz, 3.0);
            assert!((59..=61).contains(&starts), "{hz} Hz: {starts}");
            assert!(worst < 0.5, "{hz} Hz: {worst} ms after the game's");
        }
        // No more often than the game shows them.
        let (starts, _) = run(50.0, 3.0);
        assert!((49..=51).contains(&starts), "{starts}");
    }

    #[test]
    fn slow_presets_keep_going() {
        let (starts, _) = run(60.0, 18.0);
        assert!(starts >= 50, "{starts}");
        let (starts, _) = run(144.0, 14.0);
        assert!(starts >= 48, "{starts}");
    }

    #[test]
    fn without_the_game_it_keeps_its_own_time() {
        let t0 = Instant::now();
        let mut pace = Pace::new(MS(16.0));
        pace.due = t0;
        assert_eq!(pace.left(t0, None), None);
        assert_eq!(pace.left(t0 + MS(6.0), None), Some(MS(10.0)));
        assert_eq!(pace.left(t0 + MS(16.0), None), None);
        // The game stopped drawing.
        let old = Sent {
            n: 9,
            at: t0,
            gap: MS(7.0),
        };
        assert_eq!(pace.left(t0 + MS(200.0), Some(old)), None);
    }
}
