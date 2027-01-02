//! Gets a song's presets ready before their beat.
//!
//! The first time a graphics driver sees a preset it compiles its shaders,
//! about 2 s for our train on an RTX 2080 Ti, and the picture stands still
//! until it is done. So a second projectM on a thread of its own, with its own
//! hidden window, draws each preset a song asks for a few times while the
//! song plays its opening. The driver keeps what it compiled for the whole
//! process. (A child process doesn't do: NVIDIA's driver writes the result to
//! disk, but a game already running doesn't look there again.) If it doesn't
//! work out, the preset just comes late.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use glow::HasContext;
use sdl3::sys::video as sv;

use super::quality::Res;
use super::worker::{gl_functions, GlTarget};
use super::{hidden_window, presets, projectm};

/// Frames drawn of each preset: some drivers finish a shader only when it is
/// used, and some presets draw differently after their first frame.
const FRAMES: u32 = 3;

/// The presets already prepared in this run of the game, and the thread
/// preparing some now.
#[derive(Default)]
pub struct Warm {
    done: Vec<String>,
    job: Option<Job>,
}

struct Job {
    thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    context: sv::SDL_GLContext,
    // Dropped after the context (fields drop after `Drop::drop`).
    _window: sdl3::video::Window,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // SAFETY: the thread released the context before exiting.
        unsafe { sv::SDL_GL_DestroyContext(self.context) };
    }
}

impl Warm {
    /// Prepares those of `names` not prepared yet. Call on the main thread,
    /// once the visualizer runs.
    pub fn prepare(&mut self, names: &[String], video: &sdl3::VideoSubsystem, dirs: &[PathBuf]) {
        if self.job.is_some() {
            return;
        }
        let new = missing(&self.done, names);
        if new.is_empty() {
            return;
        }
        // Once each, whatever comes of it.
        self.done.extend(new.iter().cloned());
        match start(new, video, dirs.to_vec()) {
            Ok(job) => self.job = Some(job),
            Err(e) => log::info!("visualizer: can't prepare the song's presets: {e}"),
        }
    }

    /// `name` has been prepared, as far as that worked out.
    pub fn is_ready(&self, name: &str) -> bool {
        self.job.is_none() && self.done.iter().any(|d| d == name)
    }

    /// Call every frame: closes the hidden window once its work is done.
    pub fn poll(&mut self) {
        let over = |j: &Job| j.thread.as_ref().is_none_or(JoinHandle::is_finished);
        if self.job.as_ref().is_some_and(over) {
            self.job = None;
        }
    }
}

/// The `names` not in `done`.
fn missing(done: &[String], names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|n| !done.contains(n))
        .cloned()
        .collect()
}

fn start(
    names: Vec<String>,
    video: &sdl3::VideoSubsystem,
    dirs: Vec<PathBuf>,
) -> Result<Job, String> {
    let t = Instant::now();
    let lib = projectm::find_library().ok_or("projectM is not installed")?;
    let size = Res::P540.size();
    let (window, context) = hidden_window(
        video,
        "StepStream visualizer (next)",
        size,
        projectm::GlKind::of(&lib),
    )?;
    let target = GlTarget {
        window: window.raw(),
        context,
        kernel_count: None,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let thread = std::thread::Builder::new()
        .name("projectM-next".into())
        .spawn(move || run(&lib, target, &names, &dirs, &stopped));
    let thread = match thread {
        Ok(t) => t,
        Err(e) => {
            // SAFETY: nothing uses the context.
            unsafe { sv::SDL_GL_DestroyContext(context) };
            return Err(format!("starting the thread: {e}"));
        }
    };
    log::debug!(
        "visualizer: a window for the song's presets took {} ms",
        t.elapsed().as_millis()
    );
    Ok(Job {
        thread: Some(thread),
        stop,
        context,
        _window: window,
    })
}

/// Body of the thread. Never panics out.
fn run(
    lib: &std::path::Path,
    target: GlTarget,
    names: &[String],
    dirs: &[PathBuf],
    stop: &AtomicBool,
) {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        draw_each(lib, &target, names, dirs, stop)
    }));
    match res {
        Ok(Ok(())) => {}
        Ok(Err(e)) => log::info!("visualizer: can't prepare the song's presets: {e}"),
        Err(_) => log::warn!("visualizer: preparing the song's presets panicked"),
    }
    // SAFETY: release the context on this thread so the main thread can
    // destroy it.
    unsafe { sv::SDL_GL_MakeCurrent(target.window, std::ptr::null_mut()) };
}

fn draw_each(
    lib: &std::path::Path,
    target: &GlTarget,
    names: &[String],
    dirs: &[PathBuf],
    stop: &AtomicBool,
) -> Result<(), String> {
    let api = projectm::Api::load(lib)?;
    // SAFETY: the main thread released the context for this thread.
    if !unsafe { sv::SDL_GL_MakeCurrent(target.window, target.context) } {
        return Err(sdl3::get_error().to_string());
    }
    // SAFETY: the context is current on this thread.
    let gl = unsafe { gl_functions() };
    let installed = presets::installed(dirs);
    let shipped = presets::shipped();
    let pm = projectm::Instance::new(&api, Res::P540.size(), 60).ok_or("projectm_create failed")?;
    let mut textures = None;
    pm.set_texture_paths(&presets::texture_dirs(dirs, None));
    for name in names {
        let Some(p) = presets::named(name, &installed, &shipped) else {
            continue;
        };
        if stop.load(Ordering::Acquire) {
            break;
        }
        let t = Instant::now();
        let folder = presets::song_folder(name);
        if folder != textures {
            pm.set_texture_paths(&presets::texture_dirs(dirs, folder.as_deref()));
            textures = folder;
        }
        pm.load_preset(&p.path, false);
        for _ in 0..FRAMES {
            pm.render();
            // SAFETY: plain GL call on the current context.
            unsafe { gl.finish() };
        }
        log::debug!(
            "visualizer: {} is ready for its beat ({} ms)",
            p.rel,
            t.elapsed().as_millis()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_preset_is_prepared_once() {
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let done = names(&["Train"]);
        assert_eq!(
            missing(&done, &names(&["Train", "Train tunnel"])),
            ["Train tunnel"]
        );
        assert!(missing(&done, &done).is_empty());
        assert!(missing(&done, &[]).is_empty());
    }
}
