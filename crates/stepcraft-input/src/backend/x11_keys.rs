//! When a key went down on X11 (Linux).
//!
//! The X server says when each key was pressed, to the millisecond. SDL drops
//! that time and gives the key the one at which the frame read it, up to a
//! frame later (on Wayland and without a desktop it keeps the real one). SDL
//! shows every X event to a hook just before it handles it, so the hook notes
//! the server's time and [`take`] finds it again for SDL's own event.
//!
//! The server counts milliseconds of `CLOCK_MONOTONIC`, this computer's own
//! clock. A server on another computer counts from some other moment, and
//! programs can send keys with any time in them: a time that isn't within the
//! last second is not believed, and SDL's stands.

use std::ffi::{c_int, c_uint, c_ulong, c_void};
use std::sync::Mutex;

use sdl3::sys::system::{SDL_SetX11EventHook, XEvent};
use sdl3::sys::timer::SDL_GetTicksNS;

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;
/// Oldest time that is believed, ms.
const OLDEST: u32 = 1000;
/// Keys remembered until SDL's events for them are read.
const KEPT: usize = 128;

/// Xlib's `XKeyEvent`.
#[repr(C)]
struct XKeyEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    root: c_ulong,
    subwindow: c_ulong,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    keycode: c_uint,
    same_screen: c_int,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    keycode: u16,
    pressed: bool,
    /// When the hook saw it and when the key moved, SDL ticks in ns.
    seen: u64,
    moved: u64,
}

static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

/// Notes the time of every key from now on. On the main thread.
pub fn install() {
    // SAFETY: the callback lives as long as the program and needs no data.
    unsafe { SDL_SetX11EventHook(Some(hook), std::ptr::null_mut()) };
}

unsafe extern "C" fn hook(_: *mut c_void, event: *mut XEvent) -> bool {
    // SAFETY: SDL passes a valid XEvent, a union whose first member is its
    // type; key events are laid out as XKeyEvent.
    let (kind, key) = unsafe { (*event.cast::<c_int>(), event.cast::<XKeyEvent>()) };
    if kind == KEY_PRESS || kind == KEY_RELEASE {
        // SAFETY: as above, and the type says it is a key event.
        let (time, keycode) = unsafe { ((*key).time, (*key).keycode) };
        // SAFETY: takes nothing and may be called at any time.
        let seen = unsafe { SDL_GetTicksNS() };
        if let Some(ago) = ago(monotonic_ns(), time as u32) {
            note(Seen {
                keycode: keycode as u16,
                pressed: kind == KEY_PRESS,
                seen,
                moved: seen.saturating_sub(ago),
            });
        }
    }
    true
}

fn monotonic_ns() -> u64 {
    // `Instant` is CLOCK_MONOTONIC but doesn't say from when.
    #[repr(C)]
    struct Timespec {
        sec: std::ffi::c_long,
        nsec: std::ffi::c_long,
    }
    extern "C" {
        fn clock_gettime(clock: c_int, out: *mut Timespec) -> c_int;
    }
    const CLOCK_MONOTONIC: c_int = 1;
    let mut t = Timespec { sec: 0, nsec: 0 };
    // SAFETY: `t` is a valid timespec to write to.
    unsafe { clock_gettime(CLOCK_MONOTONIC, &mut t) };
    t.sec as u64 * 1_000_000_000 + t.nsec as u64
}

/// How long before `now` (ns) the server's time `at` (ms, wraps after 49
/// days) was, in ns, if that can be.
fn ago(now: u64, at: u32) -> Option<u64> {
    let ms = ((now / 1_000_000) as u32).wrapping_sub(at);
    // The server cuts its time down to whole milliseconds: the middle of
    // that one is the best guess, but never the future.
    let into = now % 1_000_000;
    (ms <= OLDEST).then(|| (u64::from(ms) * 1_000_000 + into).saturating_sub(500_000))
}

fn note(key: Seen) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() >= KEPT {
        seen.remove(0);
    }
    seen.push(key);
}

/// The time (SDL ticks, ns) the X server gave a key SDL stamped with
/// `stamped`. SDL handles each event right after the hook, so it is the last
/// one of that key seen until then.
pub fn take(keycode: u16, pressed: bool, stamped: u64) -> Option<u64> {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    find(&mut seen, keycode, pressed, stamped)
}

fn find(seen: &mut Vec<Seen>, keycode: u16, pressed: bool, stamped: u64) -> Option<u64> {
    let at = seen
        .iter()
        .rposition(|s| s.keycode == keycode && s.pressed == pressed && s.seen <= stamped)?;
    let moved = seen[at].moved;
    // Older ones were repeats SDL didn't pass on. Those of other keys too:
    // events come in the order the hook saw them.
    seen.drain(..=at);
    Some(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn server_times_of_the_last_second_are_believed() {
        let now = 5_000 * MS + 300_000;
        assert_eq!(ago(now, 4_990), Some(10 * MS - 200_000));
        // Within the same millisecond: not in the future.
        assert_eq!(ago(now, 5_000), Some(0));
        assert_eq!(ago(now, 4_000), Some(1000 * MS - 200_000));
        // Too old, from the future, and none at all (a made-up event).
        assert_eq!(ago(now, 3_999), None);
        assert_eq!(ago(now, 5_001), None);
        assert_eq!(ago(now, 0), None);
    }

    #[test]
    fn server_times_wrap_after_49_days() {
        let now = ((1u64 << 32) + 3) * MS;
        assert_eq!(ago(now, u32::MAX - 1), Some(5 * MS - 500_000));
    }

    #[test]
    fn each_press_finds_its_own_time() {
        let key = |keycode, pressed, seen, moved| Seen {
            keycode,
            pressed,
            seen,
            moved,
        };
        // Two taps of 38 in one frame, a repeat SDL swallows (its release),
        // and another key between them.
        let mut seen = vec![
            key(38, true, 100, 10),
            key(38, false, 102, 20),
            key(40, true, 104, 25),
            key(38, true, 106, 30),
        ];
        assert_eq!(find(&mut seen, 38, true, 101), Some(10));
        assert_eq!(find(&mut seen, 40, true, 105), Some(25));
        assert_eq!(find(&mut seen, 38, true, 107), Some(30));
        assert!(seen.is_empty());
        assert_eq!(find(&mut seen, 38, true, 200), None);
    }
}
