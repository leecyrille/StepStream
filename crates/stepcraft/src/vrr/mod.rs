//! Displays that follow the game's frames instead of a fixed beat (G-SYNC,
//! FreeSync, HDMI's variable refresh rate), for VSync "Auto" (docs/SPEC.md
//! "VSync").
//!
//! On such a display VSync stays on, but the game holds itself a little under
//! the highest rate. Every frame is then shown the moment it is done. At the
//! full rate frames queue up for the next refresh, as on any other display.
//!
//! That is only right while the display really does it. On a fixed 144 Hz,
//! 138 frames a second would mean six repeated ones. So what counts is what
//! the graphics driver says is happening now, not what the display could do,
//! and without a clear answer everything stays as with VSync on.

use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use stepcraft_config::Vsync as Setting;
use stepcraft_render::Vsync;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Driver;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Driver;

/// Nobody to ask on other systems.
#[cfg(not(any(windows, target_os = "linux")))]
#[derive(Debug)]
pub struct Driver;

#[cfg(not(any(windows, target_os = "linux")))]
impl Driver {
    pub fn open() -> Self {
        Driver
    }

    pub fn ask(&mut self, _: Option<f32>) -> Answer {
        Answer::unknown("this system doesn't say")
    }
}

/// For trying it out: `1` or `0` is taken for the driver's answer.
pub const PRETEND_ENV: &str = "STEPCRAFT_VRR";

/// What the graphics driver said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The display follows the game's frames now. None: it can't be told.
    pub on: Option<bool>,
    /// The same in words, for the log.
    pub what: String,
}

impl Answer {
    fn new(on: Option<bool>, why: impl std::fmt::Display) -> Self {
        let state = match on {
            Some(true) => "in use",
            Some(false) => "not in use",
            None => "unknown",
        };
        Answer {
            on,
            what: format!("variable refresh: {state} ({why})"),
        }
    }

    fn unknown(why: impl std::fmt::Display) -> Self {
        Answer::new(None, why)
    }
}

/// The frame rate to stay under on a display that goes up to `hz`.
///
/// Blur Busters measured that 3 fps under is the least that keeps frames from
/// queueing up. At high rates that is a very thin margin (0.05 ms a frame at
/// 240 Hz), so from 104 Hz on it is a fixed 0.28 ms a frame, which gives what
/// NVIDIA's Reflex picks: 116 at 120 Hz, 138 at 144, 224 at 240.
pub fn cap(hz: f32) -> f32 {
    hz - (hz * hz / 3600.0).max(3.0)
}

/// Lower rates than this aren't held back: no display with a variable rate
/// tops out there, so the rate is probably wrong.
const LEAST_HZ: f32 = 40.0;

/// What the setting means on this display.
pub fn vsync(setting: Setting, follows: bool, hz: Option<f32>) -> Vsync {
    match setting {
        Setting::Off => Vsync::Off,
        Setting::Auto if follows && hz.is_some_and(|hz| hz >= LEAST_HZ) => Vsync::Variable,
        Setting::On | Setting::Auto => Vsync::On,
    }
}

/// Holds the game under a frame rate.
#[derive(Debug, Default)]
pub struct Limiter {
    last: Option<Instant>,
}

impl Limiter {
    /// The end of the wait is spent awake, because a sleep can end this much
    /// too late.
    const AWAKE: Duration = Duration::from_micros(if cfg!(windows) { 1000 } else { 200 });

    /// Waits until a frame's time has passed since the last call. A late
    /// frame isn't made up for: two close together would queue up.
    pub fn wait(&mut self, fps: Option<f32>) {
        let Some(fps) = fps else {
            self.last = None;
            return;
        };
        if let Some(last) = self.last {
            let due = last + Duration::from_secs_f32(1.0 / fps.max(1.0));
            let left = due.saturating_duration_since(Instant::now());
            if left > Self::AWAKE {
                std::thread::sleep(left - Self::AWAKE);
            }
            while Instant::now() < due {
                std::hint::spin_loop();
            }
        }
        self.last = Some(Instant::now());
    }
}

/// When the driver may be asked.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub time: f64,
    /// VSync is on Auto.
    pub auto: bool,
    /// The game is in front and no song is on screen. The question takes
    /// NVIDIA's driver 5 to 9 ms (Dec 2026), and a new answer makes the
    /// window's pictures anew.
    pub free: bool,
    pub hz: Option<f32>,
}

/// Seconds the display gets to settle after the game comes to the front or a
/// song ends.
const SETTLE_S: f64 = 2.0;
/// Seconds between questions after that: the player may switch it on or off,
/// or move the game to another display.
const AGAIN_S: f64 = 10.0;
/// After this many changes of the answer in one run something is wrong, and
/// it stays VSync as usual.
const MOST_CHANGES: u32 = 8;

/// Asks the graphics driver from a thread of its own, and keeps the answer.
#[derive(Debug, Default)]
pub struct Watch {
    thread: Option<(Sender<Option<f32>>, Receiver<Answer>)>,
    on: bool,
    said: String,
    changes: u32,
    free: bool,
    waiting: bool,
    next: f64,
}

impl Watch {
    /// The display follows the game's frames, as far as anybody knows.
    pub fn on(&self) -> bool {
        self.on
    }

    /// Call every frame.
    pub fn frame(&mut self, now: Now) {
        let free = now.free && now.auto && self.changes <= MOST_CHANGES;
        if free && !self.free {
            self.next = now.time + SETTLE_S;
        }
        self.free = free;
        if !free {
            return;
        }
        if self.waiting {
            let answer = match self.thread.as_ref().map(|(_, a)| a.try_recv()) {
                Some(Ok(a)) => a,
                Some(Err(TryRecvError::Empty)) => return,
                // The thread died. Never ask again.
                Some(Err(TryRecvError::Disconnected)) | None => {
                    self.changes = u32::MAX;
                    Answer::unknown("the question failed")
                }
            };
            self.waiting = false;
            self.take(answer);
        } else if now.time >= self.next {
            self.next = now.time + AGAIN_S;
            let (ask, _) = self.thread.get_or_insert_with(start);
            // Sent or not: the answer tells.
            let _ = ask.send(now.hz);
            self.waiting = true;
        }
    }

    fn take(&mut self, answer: Answer) {
        if answer.what != self.said {
            log::info!("{}", answer.what);
            self.said = answer.what;
        }
        let on = answer.on == Some(true);
        if on == self.on {
            return;
        }
        self.on = on;
        self.changes = self.changes.saturating_add(1);
        if self.changes > MOST_CHANGES {
            log::warn!("variable refresh keeps changing: VSync stays as usual");
            self.on = false;
        }
    }
}

fn start() -> (Sender<Option<f32>>, Receiver<Answer>) {
    let (ask, asked) = channel::<Option<f32>>();
    let (answer, answers) = channel();
    let run = move || {
        let pretend = std::env::var(PRETEND_ENV).ok();
        let mut driver = Driver::open();
        while let Ok(hz) = asked.recv() {
            let said = match &pretend {
                Some(p) => Answer::new(Some(p == "1"), PRETEND_ENV),
                None => driver.ask(hz),
            };
            if answer.send(said).is_err() {
                break;
            }
        }
    };
    // Without a thread the receiver finds nobody there, which is an answer.
    if let Err(e) = std::thread::Builder::new().name("vrr".into()).spawn(run) {
        log::warn!("variable refresh: {e}");
    }
    (ask, answers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_is_three_under_and_more_at_high_rates() {
        for (hz, want) in [
            (60.0, 57.0),
            (100.0, 97.0),
            (120.0, 116.0),
            (144.0, 138.2),
            (240.0, 224.0),
        ] {
            assert!((cap(hz) - want).abs() < 0.1, "{hz}: {}", cap(hz));
        }
    }

    #[test]
    fn only_auto_follows_the_display() {
        let hz = Some(144.0);
        assert_eq!(vsync(Setting::Auto, true, hz), Vsync::Variable);
        assert_eq!(vsync(Setting::Auto, false, hz), Vsync::On);
        assert_eq!(vsync(Setting::Auto, true, None), Vsync::On);
        assert_eq!(vsync(Setting::On, true, hz), Vsync::On);
        assert_eq!(vsync(Setting::Off, true, hz), Vsync::Off);
    }

    #[test]
    fn the_limiter_never_goes_over() {
        let mut l = Limiter::default();
        l.wait(Some(200.0));
        let start = Instant::now();
        for i in 0..20 {
            if i == 5 {
                // A slow frame isn't caught up on.
                std::thread::sleep(Duration::from_millis(12));
            }
            l.wait(Some(200.0));
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        assert!(ms >= 106.9, "{ms}");
        // No limit: no wait, and none left over from before.
        l.wait(None);
        assert!(l.last.is_none());
    }

    fn watch() -> (Watch, Receiver<Option<f32>>, Sender<Answer>) {
        let (ask, asked) = channel();
        let (answer, answers) = channel();
        let w = Watch {
            thread: Some((ask, answers)),
            ..Watch::default()
        };
        (w, asked, answer)
    }

    fn now(time: f64, free: bool) -> Now {
        Now {
            time,
            auto: true,
            free,
            hz: Some(144.0),
        }
    }

    #[test]
    fn asks_in_the_menus_and_keeps_the_answer_in_songs() {
        let (mut w, asked, answer) = watch();
        w.frame(now(10.0, true));
        assert!(asked.try_recv().is_err(), "the display settles first");
        w.frame(now(12.1, true));
        assert_eq!(asked.try_recv(), Ok(Some(144.0)));
        w.frame(now(12.2, true));
        assert!(asked.try_recv().is_err(), "one question at a time");
        // The answer comes when a song has started: it waits.
        answer.send(Answer::new(Some(true), "test")).unwrap();
        w.frame(now(13.0, false));
        assert!(!w.on());
        w.frame(now(200.0, true));
        assert!(w.on());
        w.frame(now(201.0, false));
        assert!(w.on(), "stays in the next song");
        assert!(asked.try_recv().is_err());
        // It went away, or nobody can tell any more.
        w.frame(now(300.0, true));
        w.frame(now(303.0, true));
        assert!(asked.try_recv().is_ok());
        answer.send(Answer::unknown("test")).unwrap();
        w.frame(now(303.1, true));
        assert!(!w.on());
    }

    #[test]
    fn nobody_is_asked_unless_vsync_is_auto() {
        let mut w = Watch::default();
        for t in 0..60 {
            w.frame(Now {
                auto: false,
                ..now(f64::from(t), true)
            });
        }
        assert!(w.thread.is_none());
    }

    #[test]
    fn gives_up_on_answers_that_never_settle_or_never_come() {
        let (mut w, asked, answer) = watch();
        let mut asks = 0;
        for i in 0..100 {
            let t = f64::from(i) * 20.0;
            w.frame(now(t, true));
            w.frame(now(t + 10.0, true));
            if asked.try_recv().is_ok() {
                asks += 1;
                let on = answer.send(Answer::new(Some(asks % 2 == 1), "test"));
                on.unwrap();
            }
        }
        assert!(!w.on());
        assert_eq!(asks, MOST_CHANGES + 1);
        let (mut w, asked, _) = watch();
        drop(asked);
        for i in 0..10 {
            w.frame(now(f64::from(i) * 20.0, true));
        }
        assert!(!w.on() && !w.waiting);
    }

    /// Must work anywhere, whatever the computer has.
    #[test]
    fn the_real_driver_answers_something() {
        let a = Driver::open().ask(Some(60.0));
        assert!(a.what.starts_with("variable refresh: "), "{a:?}");
    }
}
