//! Mac: when StepStream says a controller's buttons went down, at 60 frames a second, on the
//! clock that `packaging/macos/test/fake-pad.c` prints its presses with.
//!
//!   press_times <seconds> [own-thread]
//!
//! One line a press: nanoseconds, button.

#[cfg(target_os = "macos")]
fn main() {
    use std::time::{Duration, Instant};
    use stepcraft_input::backend::sdl::SdlBackend;
    use stepcraft_input::InputBackend;

    extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }
    const CLOCK_UPTIME_RAW: u32 = 8;

    let mut args = std::env::args().skip(1);
    let seconds = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let own_thread = args.next().is_some();
    SdlBackend::allow_background_events();
    let sdl = sdl3::init().expect("SDL");
    let _video = sdl.video().expect("video");
    let mut backend = SdlBackend::new(&sdl).expect("input");
    backend.set_own_thread(own_thread).expect("own thread");
    let mut events = sdl.event_pump().expect("events");
    // SAFETY: takes a number and gives one back.
    let uptime = unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) };
    let offset = uptime - SdlBackend::now().as_micros() * 1000;
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut raw = Vec::new();
    while Instant::now() < end {
        for e in events.poll_iter() {
            backend.handle_event(&e);
        }
        backend.poll(&mut raw);
        for e in raw.drain(..).filter(|e| e.pressed) {
            println!(
                "{} {:?}",
                e.timestamp.as_micros() * 1000 + offset,
                e.control
            );
        }
        std::thread::sleep(Duration::from_micros(16_667));
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("for the Mac only");
}
