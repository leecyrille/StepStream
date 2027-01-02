//! Reads the controllers SDL has open on a thread of its own, so presses are
//! stamped when they happen and not when the next frame asks for them.
//!
//! SDL reads XInput, DirectInput and its HIDAPI controllers only inside
//! `SDL_UpdateJoysticks`, which the event pump calls once a frame, and stamps
//! what changed with the time of that call. This thread makes the same call
//! in between: on Windows the moment a controller sends something
//! ([`super::arrival`]), and everywhere at least 1000 times a second. SDL
//! allows that from any thread (it holds its joystick lock meanwhile); the
//! events wait in SDL's queue and reach
//! [`SdlBackend::handle_event`](super::sdl::SdlBackend::handle_event) with
//! the next frame as before, with a better time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Longest time between two reads.
const INTERVAL: Duration = Duration::from_millis(1);
/// The read after the one a packet asked for. Windows hands the same packet
/// to DirectInput on another thread, which can be a moment behind.
#[cfg(windows)]
const SECOND_LOOK: Duration = Duration::from_micros(250);

#[derive(Default)]
struct Shared {
    /// Controllers are open; otherwise the thread sleeps.
    active: AtomicBool,
    /// Controllers wake the thread.
    arrivals: AtomicBool,
    stop: AtomicBool,
}

/// The reading thread; dropping it ends the thread.
pub struct Poller {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Poller {
    /// `arrivals`: let controllers wake the thread (Windows; not while
    /// [`super::rawhid`] runs).
    pub fn start(arrivals: bool) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let state = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("controllers".into())
            .spawn(move || run(&state, arrivals))
            .map_err(|e| e.to_string())?;
        Ok(Poller {
            shared,
            thread: Some(thread),
        })
    }

    /// Reads only while there is something to read.
    pub fn set_active(&self, active: bool) {
        if self.shared.active.swap(active, Ordering::Relaxed) != active {
            if let Some(t) = &self.thread {
                t.thread().unpark();
            }
        }
    }

    /// Controllers wake the thread, so their presses don't wait for the next
    /// read.
    pub fn arrivals(&self) -> bool {
        self.shared.arrivals.load(Ordering::Relaxed)
    }
}

/// How the thread sleeps between two reads.
struct Sleeper {
    #[cfg(windows)]
    arrivals: Option<super::arrival::Arrivals>,
    #[cfg(windows)]
    woken: bool,
}

impl Sleeper {
    fn new(arrivals: bool) -> Self {
        #[cfg(not(windows))]
        let _ = arrivals;
        Sleeper {
            #[cfg(windows)]
            arrivals: arrivals
                .then(super::arrival::Arrivals::new)
                .and_then(|a| match a {
                    Ok(a) => Some(a),
                    Err(e) => {
                        log::warn!("controllers are read every millisecond: {e}");
                        None
                    }
                }),
            #[cfg(windows)]
            woken: false,
        }
    }

    /// Controllers came or went. True if they will wake the thread.
    fn listen(&mut self, on: bool) -> bool {
        #[cfg(windows)]
        if let Some(a) = &mut self.arrivals {
            let listening = a.listen(on);
            if on && !listening {
                log::warn!("controllers are read every millisecond: no Raw Input");
                self.arrivals = None;
            }
            return listening;
        }
        let _ = on;
        false
    }

    fn sleep(&mut self) {
        #[cfg(windows)]
        if let Some(a) = &mut self.arrivals {
            self.woken = a.wait(if self.woken { SECOND_LOOK } else { INTERVAL });
            return;
        }
        thread::sleep(INTERVAL);
    }
}

fn run(shared: &Shared, arrivals: bool) {
    // A read takes a few microseconds, so the thread may go before all
    // others: a busy PC must not hold a press back.
    // SAFETY: changes only the calling thread's priority; a refusal is
    // harmless (the thread then runs at normal priority).
    unsafe {
        sdl3::sys::thread::SDL_SetCurrentThreadPriority(
            sdl3::sys::thread::SDL_THREAD_PRIORITY_TIME_CRITICAL,
        )
    };
    let mut sleeper = Sleeper::new(arrivals);
    while !shared.stop.load(Ordering::Relaxed) {
        let active = shared.active.load(Ordering::Relaxed);
        let listening = sleeper.listen(active);
        shared.arrivals.store(listening, Ordering::Relaxed);
        if active {
            // SAFETY: may be called from any thread, and does nothing when
            // the joystick subsystem isn't running.
            unsafe { sdl3::sys::joystick::SDL_UpdateJoysticks() };
            sleeper.sleep();
        } else {
            thread::park();
        }
    }
}

impl Drop for Poller {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}
