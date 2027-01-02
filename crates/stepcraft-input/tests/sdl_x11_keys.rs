//! How exact the time of a key press is on X11: keys sent through the
//! server's test extension at known times, while frames go by at 60 a second.
//! It types into whatever display it runs on, so give it one of its own:
//! `xvfb-run cargo test -p stepcraft-input --features sdl --test sdl_x11_keys
//! -- --ignored --nocapture`.
#![cfg(all(feature = "sdl", target_os = "linux"))]

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr};
use std::time::Duration;

use stepcraft_config::bindings::DeviceKey;
use stepcraft_input::backend::sdl::SdlBackend;
use stepcraft_input::{InputBackend, Stamp};

const PRESSES: u64 = 120;
const FRAME: Duration = Duration::from_micros(16_667);

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// The functions of a library the test only needs when it runs.
fn symbol(lib: &CStr, name: &CStr) -> *mut c_void {
    // SAFETY: both strings are NUL-terminated; RTLD_NOW is 2.
    let f = unsafe { dlsym(dlopen(lib.as_ptr(), 2), name.as_ptr()) };
    assert!(!f.is_null(), "{name:?} in {lib:?}");
    f
}

/// Presses and releases the A key at uneven times; when, in µs of SDL's clock.
fn type_keys() -> Vec<u64> {
    const A: c_ulong = 0x61;
    let (x11, xtst) = (c"libX11.so.6", c"libXtst.so.6");
    // SAFETY: the signatures are those in Xlib.h and XTest.h; the display is
    // this thread's own.
    unsafe {
        let open: extern "C" fn(*const c_char) -> *mut c_void =
            std::mem::transmute(symbol(x11, c"XOpenDisplay"));
        let keycode: extern "C" fn(*mut c_void, c_ulong) -> u8 =
            std::mem::transmute(symbol(x11, c"XKeysymToKeycode"));
        let flush: extern "C" fn(*mut c_void) -> c_int =
            std::mem::transmute(symbol(x11, c"XFlush"));
        let fake: extern "C" fn(*mut c_void, c_uint, c_int, c_ulong) -> c_int =
            std::mem::transmute(symbol(xtst, c"XTestFakeKeyEvent"));
        let display = open(std::ptr::null());
        assert!(!display.is_null(), "no display");
        let key = c_uint::from(keycode(display, A));
        let mut at = Vec::new();
        for n in 0..PRESSES {
            std::thread::sleep(Duration::from_micros(17_000 + n * 7_919 % 16_667));
            at.push(SdlBackend::now().as_micros());
            fake(display, key, 1, 0);
            flush(display);
            // Every other tap is over within a frame.
            std::thread::sleep(Duration::from_millis(if n % 2 == 0 { 3 } else { 20 }));
            fake(display, key, 0, 0);
            flush(display);
        }
        at
    }
}

#[test]
#[ignore = "types into the display"]
fn x11_keys_have_the_time_they_were_pressed() {
    sdl3::hint::set("SDL_VIDEO_DRIVER", "x11");
    let sdl = sdl3::init().expect("sdl init");
    let video = sdl.video().expect("video");
    let _window = video.window("keys", 200, 100).build().expect("window");
    let mut backend = SdlBackend::new(&sdl).expect("backend");
    let mut events = sdl.event_pump().expect("event pump");
    let mut out = Vec::new();
    let mut by_sdl = Vec::new();
    let mut frame = |out: &mut Vec<_>| {
        std::thread::sleep(FRAME);
        for e in events.poll_iter() {
            if let sdl3::event::Event::KeyDown { timestamp, .. } = e {
                by_sdl.push(timestamp / 1000);
            }
            backend.handle_event(&e);
        }
        backend.poll(out);
    };
    for _ in 0..30 {
        frame(&mut out);
    }
    let typist = std::thread::spawn(type_keys);
    while !typist.is_finished() {
        frame(&mut out);
    }
    frame(&mut out);
    let pressed = typist.join().expect("typist");
    let stamped: Vec<u64> = out
        .iter()
        .filter(|e| e.pressed)
        .map(|e| e.timestamp.as_micros())
        .collect();
    assert_eq!(stamped.len(), pressed.len(), "every press arrives once");
    let show = |name: &str, stamped: &[u64]| {
        let mut late: Vec<f64> = pressed
            .iter()
            .zip(stamped)
            .map(|(p, s)| (*s as f64 - *p as f64) / 1000.0)
            .collect();
        late.sort_by(f64::total_cmp);
        println!(
            "{name}: mean {:.2} ms, from {:.2} to {:.2}, 95% under {:.2}",
            late.iter().sum::<f64>() / late.len() as f64,
            late[0],
            late[late.len() - 1],
            late[late.len() * 95 / 100],
        );
        late
    };
    show("the frame's time", &by_sdl);
    let late = show("the server's time", &stamped);
    assert_eq!(backend.stamp(&DeviceKey::Keyboard), Stamp::System);
    assert!(late[0] > -1.5 && late[late.len() * 95 / 100] < 2.0);
}
