//! The projectM render thread.
//!
//! projectM draws with OpenGL; StepStream's renderer is wgpu (DX12 / Vulkan).
//! The bridge: a hidden SDL OpenGL 3.3 core window and context are created
//! on the main thread and handed to this thread, which renders projectM
//! into a texture ([`Canvas`]) at the quality plan's size, reads the pixels back
//! asynchronously (pixel buffer objects + fences, so neither thread waits
//! on the GPU) and writes each finished frame into a
//! [`stepcraft_render::FrameStream`]; the main thread only has the GPU copy
//! the newest one into a wgpu texture. Preset loads
//! (shader compiles) happen here too, so they never stall a song.
//!
//! While no screen shows it, the thread sleeps and keeps only small buffers
//! ([`REST_AFTER`]).

use std::collections::VecDeque;
use std::ffi::{c_char, c_void, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glow::HasContext;
use sdl3::sys::video as sv;
use stepcraft_audio::PcmTap;
use stepcraft_config::VisualizerPresets;
use stepcraft_render::FrameStream;

use super::drm_clock::DrmClock;
use super::pace::{GameFrames, Pace};
use super::presets::{self, Energy, Picks, Rotation};
use super::projectm::{self, Api, GlKind};
use super::quality::{self, CostModel, Measured, Plan, Res, Treatment};
use super::tint::{Sampler, Tint};
/// projectM frames per second.
const FPS: u32 = 60;

/// Other numbers to try on a slow machine, without building again:
/// `STEPCRAFT_VISUALIZER_TRY="640x360 30 32x24"` is the size, frames a second
/// and mesh (`-` leaves one as it is). For measuring; players have settings.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Trial {
    size: Option<[u32; 2]>,
    fps: Option<u32>,
    mesh: Option<[u32; 2]>,
}

impl Trial {
    fn from_env() -> Self {
        std::env::var("STEPCRAFT_VISUALIZER_TRY")
            .map(|v| Self::parse(&v))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        let pair = |t: &str, least: u32| {
            let (w, h) = t.split_once('x')?;
            let (w, h) = (w.parse().ok()?, h.parse().ok()?);
            (w >= least && h >= least).then_some([w, h])
        };
        let mut parts = text.split_whitespace();
        Trial {
            size: parts.next().and_then(|t| pair(t, 16)),
            fps: parts
                .next()
                .and_then(|t| t.parse().ok())
                .filter(|f| (1..=240).contains(f)),
            mesh: parts.next().and_then(|t| pair(t, 8)),
        }
    }
}
/// Pixel buffers in flight.
const PBOS: usize = 3;
/// Seconds of nothing but black frames after which projectM is given up.
const BLACK_LIMIT: u32 = 15;
/// Frames drawn of the song's next preset ahead of its beat: enough to fill
/// every buffer a frame passes through.
const AHEAD: u32 = PBOS as u32;
/// Frames drawn of it at most (a driver may never say how long they took).
const UNSEEN_MOST: u32 = 60;
/// Frames measured at each size while looking for the one it fits in.
const CLIMB_SAMPLES: u32 = 5;
/// Frames handed to the GPU and not finished at most. OpenGL would take any
/// number: a preset of 100 ms a frame once kept a slow GPU busy for 20 s
/// after the last one (HD 630, Dec 2026).
const IN_FLIGHT: usize = 2;
/// Asleep for this long, it gives its big buffers back: at 4K they are over
/// 200 MB, and a song with a picture or a video has no use for them. Short, so
/// that the work falls into a loading screen and not into the song.
const REST_AFTER: Duration = Duration::from_millis(300);
/// And this long after that it has the driver let go of them ([`let_go`]).
const LET_GO_AFTER: Duration = Duration::from_millis(2500);
/// The size it keeps meanwhile, so that it carries on with the same picture.
const REST_RES: Res = Res::P540;
/// How often an empty preset folder is scanned again.
const RESCAN_EMPTY: Duration = Duration::from_secs(10);

/// Worker state, for the main thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Starting = 0,
    Running = 1,
    /// Running, but no preset could be found or loaded.
    NoPresets = 2,
    Failed = 3,
    Stopped = 4,
}

impl Status {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => Status::Starting,
            1 => Status::Running,
            2 => Status::NoPresets,
            3 => Status::Failed,
            _ => Status::Stopped,
        }
    }
}

/// Settings the worker follows.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub dirs: Vec<PathBuf>,
    pub mode: VisualizerPresets,
    pub shuffle: bool,
    pub preset_seconds: u32,
    pub target: stepcraft_config::TargetFps,
    pub resolution: stepcraft_config::VisualizerResolution,
    pub heavy: stepcraft_config::HeavyPresets,
    /// The game display's refresh rate (for a "display" target).
    pub display_hz: Option<f32>,
    /// The game window's height in pixels.
    pub max_height: u32,
    /// The config folder (visualizer-costs.json).
    pub data_dir: PathBuf,
    /// Show only this preset (path below the preset folder), no rotation
    /// (the standalone visualizer's preset menu).
    pub lock: Option<String>,
    /// Show these instead, changing only when told to ([`Msg::NextOf`]).
    pub picks: Option<Arc<Picks>>,
    /// Show this one while it is set (a song's `#STEPSTREAMPRESETS`, see
    /// [`presets::named`]), then rotate on. Unknown names change nothing.
    pub cue: Option<String>,
    /// The one the song asks for next. With no presets of the player's own to
    /// show until then it is loaded right away, so nothing is left to do on
    /// its beat.
    pub next: Option<String>,
    /// Share of the frame period projectM may use (see `quality`).
    pub budget_share: f32,
}

impl Config {
    fn target_fps(&self) -> f32 {
        self.target.fps(self.display_hz)
    }

    fn budget_ms(&self) -> f32 {
        1000.0 / self.target_fps().max(1.0) * self.budget_share
    }

    /// The size of the hidden window: the largest render size the game
    /// window has the pixels for, or a bigger one picked by hand.
    pub(super) fn window_res(&self) -> Res {
        let screen = Res::largest_for(self.max_height);
        Res::pinned(self.resolution).map_or(screen, |r| r.min(screen))
    }

    /// Changes that need a new quality plan.
    fn plan_inputs(
        &self,
    ) -> (
        u32,
        stepcraft_config::VisualizerResolution,
        stepcraft_config::HeavyPresets,
        u32,
    ) {
        (
            (self.budget_ms() * 100.0).round() as u32,
            self.resolution,
            self.heavy,
            self.max_height,
        )
    }
}

/// Reference preset costs shipped with the game
/// (`assets/visualizer/preset-costs.csv`).
pub(super) fn reference_costs() -> std::collections::HashMap<String, f32> {
    crate::assets::asset_dirs()
        .into_iter()
        .map(|d| d.join("visualizer").join("preset-costs.csv"))
        .find(|p| p.is_file())
        .map(|p| quality::read_reference(&p, quality::Machine::this()))
        .unwrap_or_default()
}

/// Timer queries in flight (GPU time per projectM frame, read a few frames
/// later so the thread never waits on the GPU).
struct GpuTimer {
    queries: Vec<(glow::Query, Option<usize>)>,
    head: usize,
}

impl GpuTimer {
    fn new(gl: &glow::Context) -> Option<Self> {
        let mut queries = Vec::new();
        for _ in 0..4 {
            // SAFETY: plain GL call on the current context.
            queries.push((unsafe { gl.create_query() }.ok()?, None));
        }
        Some(GpuTimer { queries, head: 0 })
    }

    /// Times the GL work until [`GpuTimer::end`] for preset `preset`, if a
    /// query is free.
    fn begin(&mut self, gl: &glow::Context, preset: usize) -> bool {
        let (q, busy) = &mut self.queries[self.head];
        if busy.is_some() {
            return false;
        }
        // SAFETY: plain GL calls on the current context.
        unsafe { gl.begin_query(glow::TIME_ELAPSED, *q) };
        *busy = Some(preset);
        true
    }

    fn end(&mut self, gl: &glow::Context) {
        // SAFETY: as above.
        unsafe { gl.end_query(glow::TIME_ELAPSED) };
        self.head = (self.head + 1) % self.queries.len();
    }

    /// Finished measurements: (preset, ms).
    fn collect(&mut self, gl: &glow::Context, out: &mut Vec<(usize, f32)>) {
        for (q, busy) in &mut self.queries {
            let Some(preset) = *busy else { continue };
            // SAFETY: plain GL queries; the result is read only once ready.
            unsafe {
                if gl.get_query_parameter_u32(*q, glow::QUERY_RESULT_AVAILABLE) != 0 {
                    let ns = gl.get_query_parameter_u32(*q, glow::QUERY_RESULT);
                    out.push((preset, ns as f32 / 1.0e6));
                    *busy = None;
                }
            }
        }
    }

    /// Every frame timed has been read.
    fn idle(&self) -> bool {
        self.queries.iter().all(|(_, busy)| busy.is_none())
    }

    fn free(&mut self, gl: &glow::Context) {
        for (q, _) in self.queries.drain(..) {
            // SAFETY: plain GL call.
            unsafe { gl.delete_query(q) };
        }
    }
}

/// Frames the GPU hasn't finished.
#[derive(Default)]
struct InFlight(VecDeque<glow::Fence>);

impl InFlight {
    /// Everything so far is one more frame; the GPU starts on it now.
    fn push(&mut self, gl: &glow::Context) {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            if let Ok(f) = gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0) {
                self.0.push_back(f);
            }
            gl.flush();
        }
    }

    /// No room for another one yet.
    fn full(&mut self, gl: &glow::Context) -> bool {
        while let Some(f) = self.0.front() {
            // SAFETY: plain GL calls; zero timeout never blocks.
            unsafe {
                if gl.client_wait_sync(*f, 0, 0) == glow::TIMEOUT_EXPIRED {
                    break;
                }
                gl.delete_sync(*f);
            }
            self.0.pop_front();
        }
        self.0.len() >= IN_FLIGHT
    }

    fn free(&mut self, gl: &glow::Context) {
        for f in self.0.drain(..) {
            // SAFETY: plain GL call.
            unsafe { gl.delete_sync(f) };
        }
    }
}

/// The current preset's live GPU cost.
#[derive(Default)]
struct Sampling {
    preset: Option<usize>,
    res: Option<Res>,
    sum: f32,
    n: u32,
}

/// Frames measured before a preset's live cost counts.
const MIN_SAMPLES: u32 = 30;
/// A preset this far over budget while showing is replanned at once.
const OVERRUN: f32 = 1.5;
/// Seconds one preset takes to blend into the next, and into or out of the
/// one a song asks for on a beat.
const BLEND_S: f64 = 2.5;
const CUE_BLEND_S: f64 = 1.0;
/// How often live costs are saved.
const SAVE_EVERY: Duration = Duration::from_secs(30);

pub enum Msg {
    Config(Config),
    Audio(PcmTap),
    /// Switch to the next preset now (a combo milestone).
    Next,
    /// The same, to a preset picked for this much going on.
    NextOf(Energy),
}

/// Shared between the threads.
pub struct Shared {
    pub status: AtomicU8,
    /// Why it failed (for the log).
    pub error: Mutex<String>,
    /// Render frames (else sleep).
    pub active: AtomicBool,
    pub stop: AtomicBool,
    /// The OpenGL renderer string (the GPU), once known.
    pub gpu: Mutex<String>,
    /// The preset showing (path below the preset folder).
    pub current: Mutex<String>,
    /// How much brighter than others the preset showing wants to be in a
    /// song (`f32` bits, see [`presets::InSongs`]).
    light: AtomicU32,
    /// It is a scene that wants the one-player graphs out of its way.
    clear_view: AtomicBool,
    /// The colours of the frames showing.
    pub tint: Mutex<Tint>,
    /// The game's own frames, to stay out of their way.
    pub frames: GameFrames,
}

impl Shared {
    pub fn new() -> Self {
        Shared {
            status: AtomicU8::new(Status::Starting as u8),
            error: Mutex::new(String::new()),
            active: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            gpu: Mutex::new(String::new()),
            current: Mutex::new(String::new()),
            light: AtomicU32::new(1.0_f32.to_bits()),
            clear_view: AtomicBool::new(false),
            tint: Mutex::new(Tint::default()),
            frames: GameFrames::default(),
        }
    }

    pub fn status(&self) -> Status {
        Status::from_u8(self.status.load(Ordering::Acquire))
    }

    /// What the preset showing asks of a song's screen.
    pub fn in_songs(&self) -> presets::InSongs {
        presets::InSongs {
            light: f32::from_bits(self.light.load(Ordering::Relaxed)),
            clear_view: self.clear_view.load(Ordering::Relaxed),
        }
    }

    fn set_in_songs(&self, asks: presets::InSongs) {
        self.light.store(asks.light.to_bits(), Ordering::Relaxed);
        self.clear_view.store(asks.clear_view, Ordering::Relaxed);
    }

    fn set_status(&self, s: Status) {
        if s != Status::Running {
            // No preset shows, so none asks for anything.
            self.set_in_songs(presets::InSongs::USUAL);
        }
        self.status.store(s as u8, Ordering::Release);
    }

    fn fail(&self, why: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = why;
        }
        self.set_status(Status::Failed);
    }
}

/// The hidden GL window's handles, moved to the worker.
pub struct GlTarget {
    pub window: *mut sv::SDL_Window,
    pub context: sv::SDL_GLContext,
    /// Where the kernel counts the GPU time of this context's work, for
    /// drivers that can't time it themselves.
    pub kernel_count: Option<PathBuf>,
}

// SAFETY: the window and context are only used by the worker thread
// (made current there) until it has finished; the main thread destroys
// them after joining it.
unsafe impl Send for GlTarget {}

/// Collects preset load failures reported by projectM's callback.
#[derive(Default)]
struct Failures {
    failed: Mutex<Vec<String>>,
}

unsafe extern "C" fn on_preset_failed(file: *const c_char, msg: *const c_char, user: *mut c_void) {
    if user.is_null() {
        return;
    }
    // SAFETY: `user` points at the worker's `Failures`, which outlives the
    // projectM instance; projectM passes NUL-terminated strings.
    let f = unsafe { &*(user as *const Failures) };
    let text = |p: *const c_char| {
        if p.is_null() {
            String::new()
        } else {
            // SAFETY: see above.
            unsafe { std::ffi::CStr::from_ptr(p) }
                .to_string_lossy()
                .into_owned()
        }
    };
    let line = format!("{}: {}", text(file), text(msg));
    if let Ok(mut v) = f.failed.lock() {
        v.push(line);
    }
}

/// Body of the render thread. Never panics out: failures end in
/// [`Status::Failed`] and the main thread falls back to the stand-in.
pub fn run(
    lib: PathBuf,
    target: GlTarget,
    shared: Arc<Shared>,
    out: FrameStream,
    rx: Receiver<Msg>,
    config: Config,
    tap: PcmTap,
) {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_inner(&lib, &target, &shared, &out, &rx, config, tap)
    }));
    match res {
        Ok(Ok(())) => shared.set_status(Status::Stopped),
        Ok(Err(e)) => shared.fail(e),
        Err(_) => shared.fail("the visualizer thread panicked".into()),
    }
    // SAFETY: release the context on this thread so the main thread can
    // destroy it.
    unsafe {
        sv::SDL_GL_MakeCurrent(target.window, std::ptr::null_mut());
    }
}

fn sdl_error() -> String {
    sdl3::get_error().to_string()
}

/// The OpenGL functions of the context current on this thread.
///
/// # Safety
/// An OpenGL context is current on this thread, and stays so while they are
/// used.
pub(super) unsafe fn gl_functions() -> glow::Context {
    glow::Context::from_loader_function(|name| {
        let Ok(c) = CString::new(name) else {
            return std::ptr::null();
        };
        sv::SDL_GL_GetProcAddress(c.as_ptr()).map_or(std::ptr::null(), |f| f as *const c_void)
    })
}

fn run_inner(
    lib: &std::path::Path,
    target: &GlTarget,
    shared: &Shared,
    out: &FrameStream,
    rx: &Receiver<Msg>,
    mut config: Config,
    mut tap: PcmTap,
) -> Result<(), String> {
    let api = Api::load(lib)?;
    log::info!(
        "visualizer: projectM {} from {}",
        api.version(),
        lib.display()
    );

    // SAFETY: the main thread released the context for this thread.
    if !unsafe { sv::SDL_GL_MakeCurrent(target.window, target.context) } {
        return Err(format!(
            "making the OpenGL context current: {}",
            sdl_error()
        ));
    }
    // SAFETY: the context is current on this thread.
    let gl = unsafe { gl_functions() };
    // SAFETY: plain GL queries on the current context.
    let (gl_version, renderer) = unsafe {
        (
            gl.get_parameter_string(glow::VERSION),
            gl.get_parameter_string(glow::RENDERER),
        )
    };
    log::info!("visualizer: OpenGL {gl_version} on {renderer}");
    if let Ok(mut g) = shared.gpu.lock() {
        g.clone_from(&renderer);
    }
    let v = gl.version();
    let kind = GlKind::of(lib);
    let es = kind == GlKind::Es;
    if (v.major, v.minor) < kind.version() || v.is_embedded != es {
        return Err(format!("projectM needs {}; got {gl_version}", kind.name()));
    }
    let _glew = projectm::init_glew()?;

    // The largest size there is room for (render sizes above it are capped).
    // Older versions of projectM draw into the hidden window.
    let own_canvas = api.renders_to();
    let (mut pw, mut ph) = (0, 0);
    // SAFETY: valid window.
    unsafe { sdl3::sys::video::SDL_GetWindowSizeInPixels(target.window, &mut pw, &mut ph) };
    let room = if own_canvas {
        [u32::MAX; 2]
    } else {
        [pw.max(16) as u32, ph.max(16) as u32]
    };
    let trial = Trial::from_env();
    let fit = |res: Res| {
        let [w, h] = trial.size.unwrap_or(res.size());
        [w.min(room[0]), h.min(room[1])]
    };
    let mut size = fit(Res::P540);

    let fps = trial.fps.unwrap_or(FPS);
    let machine = quality::Machine::this();
    let pm = projectm::Instance::new(&api, size, fps as i32)
        .ok_or_else(|| "projectm_create failed".to_string())?;
    pm.set_mesh(trial.mesh.unwrap_or(machine.mesh()));
    if trial != Trial::default() {
        log::info!("visualizer: trying {trial:?}");
    }

    // Quality: costs measured here before, the shipped reference table and
    // this machine's factors (see `quality` for the rules).
    let costs_path = config.data_dir.join("visualizer-costs.json");
    let mut measured = Measured::load(&costs_path, &renderer);
    let mut model = CostModel {
        machine,
        reference: reference_costs(),
        ..CostModel::default()
    };
    let mut plan: Option<Plan> = None;
    let mut plan_inputs = None;
    let mut timer = if es { None } else { GpuTimer::new(&gl) };
    let mut drm = target.kernel_count.clone().map(DrmClock::new);
    if es && drm.is_none() {
        log::info!("visualizer: nothing here tells how long presets take; all are shown");
    }
    let mut in_flight = InFlight::default();
    let mut samples: Vec<(usize, f32)> = Vec::new();
    let mut sampling = Sampling::default();
    let mut last_save = Instant::now();
    let mut dirty = false;
    let mut frame_no: u64 = 0;
    let failures = Box::new(Failures::default());
    pm.set_failed_callback(
        on_preset_failed,
        &*failures as *const Failures as *mut c_void,
    );

    let mut readback = Readback::new(&gl, size, own_canvas)?;
    let mut installed: Vec<presets::Preset> = Vec::new();
    let mut list: Vec<presets::Preset> = Vec::new();
    let shipped = presets::shipped();
    // The song's preset looked up last, and where it is in `list` (behind
    // the ones that rotate, if it isn't one of them).
    let mut cue: Option<(String, Option<usize>)> = None;
    let mut cue_showing = false;
    // Songs' presets this machine is too slow for.
    let mut left_out = std::collections::HashSet::new();
    // The song whose own pictures projectM can find.
    let mut song_folder: Option<PathBuf> = None;
    // Frames read of a preset loaded before its beat.
    let mut ahead = 0;
    // Frames drawn of it by then.
    let mut unseen = 0;
    // How it is being drawn while the size it fits in isn't known: smallest
    // first, so that a GPU it is far too heavy for hardly notices.
    let mut climb: Option<Treatment> = None;
    // Each preset's energy, when `list` is a screen's picks.
    let mut energies: Vec<Energy> = Vec::new();
    let mut energy = Energy::Calm;
    // The list has to be made again, from the same files.
    let mut relist = false;
    // A preset has been loaded, so the next one can blend in.
    let mut showing = false;
    let mut rotation = Rotation::new(0, true, 1);
    let mut current: Option<usize> = None;
    let mut next_switch = Instant::now();
    let mut skip_now = false;
    let mut rescan = true;
    // When the last scan found nothing: look again now and then.
    let mut empty_since: Option<Instant> = None;
    let mut pcm = Vec::with_capacity(stepcraft_audio::PCM_RING);
    let mut pace = Pace::new(Duration::from_secs_f64(1.0 / f64::from(fps)));
    let mut was_active = false;
    // Two presets are drawn until then, one turning into the other.
    let mut blends_until = Instant::now();
    let mut asleep: Option<Instant> = None;
    let mut resting = false;
    // When to have the driver let go of what was given back.
    let mut let_go_at: Option<Instant> = None;
    // Seconds rendered without one lit pixel (a driver that won't draw
    // into a hidden window gives only black).
    let mut lit = false;
    let mut black_frames = 0u32;
    let mut sampler = Sampler::default();
    let mut sampled = Instant::now();

    while !shared.stop.load(Ordering::Acquire) {
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Config(c) => {
                    // A new list, or a new quality plan (presets skipped
                    // under the old one may be back).
                    if c.dirs != config.dirs
                        || c.mode != config.mode
                        || c.shuffle != config.shuffle
                        || c.plan_inputs() != config.plan_inputs()
                    {
                        rescan = true;
                        left_out.clear();
                    } else if c.preset_seconds != config.preset_seconds {
                        next_switch = Instant::now()
                            + Duration::from_secs(u64::from(c.preset_seconds.max(1)));
                    }
                    if c.picks != config.picks {
                        relist = true;
                        energy = Energy::Calm;
                    }
                    config = c;
                }
                Msg::Audio(t) => tap = t,
                Msg::Next => skip_now = true,
                Msg::NextOf(e) => {
                    energy = e;
                    skip_now = true;
                }
            }
        }
        let active = shared.active.load(Ordering::Acquire);
        if !active {
            was_active = false;
            pcm.clear();
            tap.read(&mut pcm); // drop what played meanwhile
            if !resting && asleep.get_or_insert_with(Instant::now).elapsed() >= REST_AFTER {
                resting = true;
                let_go_at = Some(Instant::now() + LET_GO_AFTER);
                out.rest();
                let small = fit(REST_RES);
                if size[1] > small[1] {
                    size = small;
                    pm.set_size(size);
                    readback.free(&gl);
                    readback = Readback::new(&gl, size, own_canvas)?;
                    // projectM changes its own buffers with the next frame.
                    readback.draw(&pm);
                    // SAFETY: plain GL call on the current context.
                    unsafe { gl.flush() };
                }
            }
            if let_go_at.is_some_and(|t| Instant::now() >= t) {
                let_go_at = None;
                let_go(&gl);
            }
            std::thread::park_timeout(Duration::from_millis(100));
            continue;
        }
        asleep = None;
        resting = false;
        let_go_at = None;
        let started = Instant::now();
        if !cue_showing && empty_since.is_some_and(|t| started.duration_since(t) >= RESCAN_EMPTY) {
            // Still nothing: whatever is loaded for the song stays.
            empty_since = Some(started);
            rescan |= presets::installed(&config.dirs) != installed;
        }
        if rescan {
            rescan = false;
            relist = true;
            installed = presets::installed(&config.dirs);
            pm.set_texture_paths(&presets::texture_dirs(&config.dirs, song_folder.as_deref()));
        }
        if relist {
            relist = false;
            (list, energies) = presets::line_up(
                &installed,
                &config.dirs,
                config.mode,
                config.picks.as_deref(),
            );
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(7, |d| d.as_nanos() as u64)
                ^ (u64::from(std::process::id()) << 20);
            let shuffle = match config.picks.as_deref() {
                Some(p) if !energies.is_empty() => p.shuffle,
                _ => config.shuffle,
            };
            rotation = Rotation::new(list.len(), shuffle, seed);
            current = None;
            cue = None;
            plan_inputs = None; // plan again for the new list
            log::info!(
                "visualizer: {} presets ({}) in {}",
                list.len(),
                if energies.is_empty() {
                    format!("{:?}", config.mode)
                } else {
                    "picked for this screen".into()
                },
                config
                    .dirs
                    .iter()
                    .map(|d| d.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if list.is_empty() {
                shared.set_status(Status::NoPresets);
                empty_since = Some(started);
            } else {
                empty_since = None;
            }
        }
        // The preset the song asks for now, or the one it wants next if there
        // is nothing else to show until then.
        let waiting = config.cue.is_none() && empty_since.is_some();
        let asked = if waiting { &config.next } else { &config.cue };
        let asked = asked
            .as_ref()
            .filter(|name| config.lock.is_none() && !left_out.contains(*name));
        if cue.as_ref().map(|(name, _)| name) != asked {
            cue = asked.map(|name| {
                let at = presets::named(name, &installed, &shipped).map(|p| {
                    list.iter()
                        .position(|q| q.path == p.path)
                        .unwrap_or_else(|| {
                            list.push(p);
                            plan_inputs = None; // it needs a place in the plan
                            list.len() - 1
                        })
                });
                if at.is_none() {
                    log::info!("visualizer: the song's preset {name:?} isn't installed");
                }
                (name.clone(), at)
            });
        }
        if list.is_empty() {
            // Nothing to show: don't render projectM's idle screen.
            std::thread::park_timeout(Duration::from_millis(250));
            continue;
        }

        // The quality plan: render size and heavy presets (again when the
        // settings, the list or the measured costs change).
        if plan_inputs != Some(config.plan_inputs()) {
            plan_inputs = Some(config.plan_inputs());
            model.live = measured.live();
            model.factor = measured.factor.clone();
            model.transfer = measured.transfer.clone();
            for res in Res::ALL {
                if !model.factor.contains_key(&res) {
                    if let Some(f) = quality::live_factor(&measured, &model.reference, res) {
                        model.factor.insert(res, f);
                    }
                }
            }
            let rels: Vec<&str> = list.iter().map(|p| p.rel.as_str()).collect();
            let p = quality::plan(
                &rels,
                &model,
                config.budget_ms(),
                config.resolution,
                config.heavy,
                config.max_height.min(room[1]),
            );
            log::info!(
                "visualizer: {} at {:.0} fps target: budget {:.1} ms per frame, {:.0}% of {} presets heavy; {} full, {} lite, {} skipped",
                p.res.label(),
                config.target_fps(),
                p.budget_ms,
                p.heavy_share * 100.0,
                list.len(),
                p.count(Treatment::Full),
                p.count(Treatment::Lite),
                p.count(Treatment::Skip)
            );
            for (i, t) in p.treatment.iter().enumerate() {
                if *t == Treatment::Skip {
                    rotation.mark_bad(i);
                }
            }
            if current.is_some_and(|i| p.treatment.get(i) == Some(&Treatment::Skip)) {
                next_switch = started;
            }
            plan = Some(p);
        }
        let treatment_of = |plan: &Option<Plan>, i: usize| {
            plan.as_ref()
                .and_then(|p| p.treatment.get(i).copied())
                .unwrap_or(Treatment::Full)
        };
        let plan_res = plan.as_ref().map_or(Res::P540, |p| p.res);

        // Presets: switch on time; skip ones projectM rejects.
        let failed: Vec<String> = failures
            .failed
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default();
        if !failed.is_empty() {
            for f in &failed {
                log::warn!("visualizer: preset failed: {f}");
            }
            if let Some(i) = current.take() {
                rotation.mark_bad(i);
                if let Some((_, at)) = cue.as_mut().filter(|(_, at)| *at == Some(i)) {
                    *at = None;
                }
            }
            next_switch = started;
        }
        // A locked preset (the standalone visualizer's menu) stays up, and so
        // does the song's.
        // On a small board one that would hold up the game stays out of even
        // its own song.
        if let Some((name, Some(i))) = &cue {
            if machine == quality::Machine::SmallBoard
                && config.heavy != stepcraft_config::HeavyPresets::Keep
                && treatment_of(&plan, *i) == Treatment::Skip
            {
                log::info!("visualizer: the song's preset {name:?} is too heavy here");
                left_out.insert(name.clone());
                cue = None;
            }
        }
        let cued = cue.as_ref().and_then(|(_, at)| *at);
        let held = match config.lock.as_deref() {
            Some(want) => list.iter().position(|p| p.rel == want),
            None => cued,
        };
        let shows_cue = cued.is_some() && !waiting;
        if shows_cue != cue_showing {
            pm.set_blend(CUE_BLEND_S);
        }
        let mut appears = held.is_some() && shared.status() != Status::Running;
        if let Some(i) = held.filter(|_| held != current) {
            sampling = Sampling::default();
            let t = Instant::now();
            // A song's own preset has its pictures in the song's folder.
            let folder = asked.and_then(|name| presets::song_folder(name));
            if folder != song_folder {
                song_folder = folder;
                pm.set_texture_paths(&presets::texture_dirs(&config.dirs, song_folder.as_deref()));
            }
            let blends = showing && was_active && !waiting;
            pm.load_preset(&list[i].path, blends);
            if blends {
                blends_until = Instant::now() + Duration::from_secs_f64(CUE_BLEND_S);
            }
            log::debug!(
                "visualizer: the song's preset {} (loaded in {} ms{})",
                list[i].rel,
                t.elapsed().as_millis(),
                if waiting { ", ahead of its beat" } else { "" }
            );
            current = Some(i);
            ahead = 0;
            unseen = 0;
            let known = plan.as_ref().is_some_and(|p| {
                let treatment = p.treatment.get(i).copied().unwrap_or(Treatment::Full);
                measured.knows(&list[i].rel, song_size(p.res, treatment).0)
            });
            let measure = waiting && !known && (timer.is_some() || drm.is_some());
            climb = (measure && config.heavy != stepcraft_config::HeavyPresets::Keep)
                .then_some(Treatment::Skip);
            appears = true;
        }
        if held.is_some() && waiting {
            shared.set_status(Status::NoPresets);
            showing = false;
        } else if let Some(i) = held.filter(|_| appears) {
            showing = true;
            if let Ok(mut c) = shared.current.lock() {
                c.clone_from(&list[i].rel);
            }
            shared.set_in_songs(presets::InSongs::of(&list[i].path));
            shared.set_status(Status::Running);
        }
        let holds = config.lock.is_some() || cued.is_some();
        if holds {
            next_switch = started + Duration::from_secs(3600);
        } else if cue_showing {
            next_switch = started;
        }
        let cue_over = cue_showing && !shows_cue;
        cue_showing = shows_cue;
        // Neither ever skips.
        let skip = std::mem::take(&mut skip_now) && !holds;
        if !list.is_empty() && (current.is_none() || started >= next_switch || skip) {
            let next = if energies.is_empty() {
                rotation.next_preset()
            } else {
                rotation.next_where(|i| energies.get(i) == Some(&energy))
            };
            match next {
                Some(i) => {
                    log::debug!("visualizer: preset {}", list[i].rel);
                    // What the last one cost here, for next time.
                    if let (Some(p), Some(res)) = (sampling.preset.take(), sampling.res) {
                        if sampling.n >= MIN_SAMPLES {
                            measured.record(&list[p].rel, res, sampling.sum / sampling.n as f32);
                            dirty = true;
                        }
                    }
                    sampling = Sampling::default();
                    pm.load_preset(&list[i].path, showing && was_active);
                    if showing && was_active {
                        blends_until = Instant::now() + Duration::from_secs_f64(BLEND_S);
                    }
                    current = Some(i);
                    showing = true;
                    shared.set_in_songs(presets::InSongs::USUAL);
                    if let Ok(mut c) = shared.current.lock() {
                        c.clone_from(&list[i].rel);
                    }
                    // Picks wait for the screen to ask for the next one.
                    let stays = if energies.is_empty() {
                        u64::from(config.preset_seconds.max(1))
                    } else {
                        24 * 3600
                    };
                    next_switch = started + Duration::from_secs(stays);
                    shared.set_status(Status::Running);
                }
                None => {
                    // Without presets of the player's own there may only
                    // have been the song's.
                    if !cue_over && empty_since.is_none() {
                        log::warn!("visualizer: none of the presets could be loaded");
                    }
                    shared.set_status(Status::NoPresets);
                    list.clear();
                    current = None;
                    cue = None;
                    continue;
                }
            }
        }
        if cue_over {
            pm.set_blend(BLEND_S);
        }
        was_active = true;

        if !waiting || unseen >= UNSEEN_MOST {
            climb = None;
        }
        if in_flight.full(&gl) {
            pace.wait(&shared.frames, &shared.stop);
            continue;
        }
        pcm.clear();
        tap.read(&mut pcm);
        if waiting && ahead >= AHEAD && climb.is_none() && !readback.busy() {
            // Everything is ready; the game wakes this thread every frame.
            std::thread::park_timeout(Duration::from_millis(100));
            continue;
        }
        unseen = if waiting { unseen + 1 } else { 0 };
        pm.add_pcm(&pcm);
        frame_no += 1;
        let treatment = climb
            .or_else(|| current.map(|i| treatment_of(&plan, i)))
            .unwrap_or(Treatment::Full);
        let (res, half_rate) = match treatment {
            _ if cued.is_some() => song_size(plan_res, treatment),
            Treatment::Full => (plan_res, false),
            // Smaller, and every other frame (30 fps).
            Treatment::Lite | Treatment::Skip => (plan_res.smaller(), true),
        };
        // Two presets in one frame are too much for a small board at 60.
        let blending = Instant::now() < blends_until;
        let half_rate = half_rate || blending && machine == quality::Machine::SmallBoard;
        let want_size = fit(res);
        if want_size != size {
            size = want_size;
            pm.set_size(size);
            if let Some(d) = drm.as_mut() {
                d.reset();
            }
            readback.free(&gl);
            readback = Readback::new(&gl, size, own_canvas)?;
            ahead = 0;
        }
        if half_rate && climb.is_none() && frame_no % 2 == 1 {
            pace.wait(&shared.frames, &shared.stop);
            continue;
        }
        // Enough of this size: the last times are on their way.
        let measured_all = climb.is_some() && sampling.n >= CLIMB_SAMPLES;
        let timed = match (timer.as_mut(), current) {
            (Some(t), Some(i)) if !measured_all => t.begin(&gl, i),
            _ => false,
        };
        readback.draw(&pm);
        if timed {
            if let Some(t) = timer.as_mut() {
                t.end(&gl);
            }
        }
        // Live cost of the preset on screen; one far over budget is
        // replanned at once (lite, or skipped) unless heavy presets are kept.
        samples.clear();
        if let Some(t) = timer.as_mut() {
            t.collect(&gl, &mut samples);
        }
        if let (Some(d), Some(i), false) = (drm.as_mut(), current, measured_all) {
            if blending {
                d.reset(); // the time of both
            } else {
                d.frame(i, &mut samples);
            }
        }
        if timer.is_some() || drm.is_some() {
            for &(p, ms) in &samples {
                if Some(p) == current {
                    if sampling.preset != Some(p) || sampling.res != Some(res) {
                        sampling = Sampling {
                            preset: Some(p),
                            res: Some(res),
                            ..Sampling::default()
                        };
                    }
                    sampling.sum += ms;
                    sampling.n += 1;
                }
            }
            // Before its beat: one size up while it fits, then stay at the
            // last one that did.
            let enough = sampling.res == Some(res)
                && sampling.n >= CLIMB_SAMPLES
                && timer.as_ref().is_none_or(GpuTimer::idle);
            if let (Some(at), Some(p), Some(plan), true) = (climb, current, plan.as_mut(), enough) {
                let avg = sampling.sum / sampling.n as f32;
                sampling = Sampling::default();
                measured.record(&list[p].rel, res, avg);
                dirty = true;
                ahead = 0;
                let (stays, next) = climb_from(at, avg <= plan.budget_ms * OVERRUN);
                climb = next;
                if next.is_none() {
                    plan.treatment[p] = stays;
                    log::info!(
                        "visualizer: {} takes {avg:.1} ms per frame at {} (budget {:.1}); it will \
                         show at {}",
                        list[p].rel,
                        res.label(),
                        plan.budget_ms,
                        song_size(plan.res, stays).0.label()
                    );
                }
            }
            if let (Some(p), Some(plan)) = (sampling.preset, plan.as_mut()) {
                let avg = sampling.sum / sampling.n.max(1) as f32;
                let t = plan.treatment.get(p).copied().unwrap_or(Treatment::Full);
                if sampling.n >= MIN_SAMPLES
                    && avg > plan.budget_ms * OVERRUN
                    && config.heavy != stepcraft_config::HeavyPresets::Keep
                    && t != Treatment::Skip
                {
                    let next = if t == Treatment::Full
                        && config.heavy == stepcraft_config::HeavyPresets::Auto
                    {
                        Treatment::Lite
                    } else {
                        Treatment::Skip
                    };
                    log::info!(
                        "visualizer: {} takes {avg:.1} ms per frame at {} (budget {:.1}): {}",
                        list[p].rel,
                        res.label(),
                        plan.budget_ms,
                        if next == Treatment::Lite {
                            "lightened"
                        } else {
                            "skipped"
                        }
                    );
                    measured.record(&list[p].rel, res, avg);
                    dirty = true;
                    if let Some(x) = plan.treatment.get_mut(p) {
                        *x = next;
                    }
                    sampling = Sampling::default();
                    if next == Treatment::Skip {
                        rotation.mark_bad(p);
                        next_switch = started;
                    }
                }
            }
        }
        if dirty && last_save.elapsed() >= SAVE_EVERY {
            measured.save_live(&costs_path);
            dirty = false;
            last_save = Instant::now();
        }
        if !waiting || (ahead < AHEAD && climb.is_none()) {
            readback.capture(&gl);
            ahead += 1;
        }
        in_flight.push(&gl);
        let mut shown = lit;
        let got = readback.collect(&gl, |px| {
            shown = shown || px.chunks_exact(4).step_by(97).any(|p| p[..3] != [0, 0, 0]);
            // Publish once something shows (black until then is the
            // stand-in's job).
            if shown || waiting {
                out.push(size, px);
                // After a pause, carry on as if there was none.
                let dt = sampled.elapsed().as_secs_f32().min(0.1);
                sampled = Instant::now();
                let tint = sampler.frame(size, px, dt);
                if let Ok(mut t) = shared.tint.lock() {
                    *t = tint;
                }
            }
        });
        if got && !lit && !waiting {
            lit = shown;
            black_frames += 1;
            if !lit && black_frames > BLACK_LIMIT * fps {
                if !own_canvas && !draws_hidden(&gl) {
                    return Err(format!(
                        "projectM drew only black for {BLACK_LIMIT} s (the OpenGL driver doesn't \
                         render into hidden windows)"
                    ));
                }
                // Only a dark preset, or a quiet stretch: on to the next.
                log::debug!("visualizer: {BLACK_LIMIT} s of black; the driver is fine");
                black_frames = 0;
                skip_now = true;
            }
        }

        pace.wait(&shared.frames, &shared.stop);
    }
    in_flight.free(&gl);
    readback.free(&gl);
    if let Some(t) = timer.as_mut() {
        t.free(&gl);
    }
    if dirty {
        measured.save_live(&costs_path);
    }
    drop(pm);
    drop(failures);
    Ok(())
}

/// How the preset a song asks for is drawn: size, and whether at every other
/// frame. It gives up size before it gives up smooth motion, and is never
/// skipped.
fn song_size(full: Res, treatment: Treatment) -> (Res, bool) {
    match treatment {
        Treatment::Full => (full, false),
        Treatment::Lite => (full.smaller(), false),
        Treatment::Skip => (full.smaller().smaller(), true),
    }
}

/// After measuring the song's preset drawn as `at`: how it is to be drawn as
/// far as is known, and what to measure next.
fn climb_from(at: Treatment, fits: bool) -> (Treatment, Option<Treatment>) {
    match (at, fits) {
        (Treatment::Skip, true) => (at, Some(Treatment::Lite)),
        (Treatment::Lite, true) => (at, Some(Treatment::Full)),
        (Treatment::Full, true) | (Treatment::Skip, false) => (at, None),
        (Treatment::Full, false) => (Treatment::Lite, None),
        (Treatment::Lite, false) => (Treatment::Skip, None),
    }
}

/// Whether the driver really draws into the hidden window: a colour cleared
/// into its back buffer reads back. (Some drivers drop everything drawn to a
/// window nobody sees.)
fn draws_hidden(gl: &glow::Context) -> bool {
    let mut px = [0u8; 4];
    // SAFETY: plain GL calls on the current context; `px` holds the one pixel
    // read. The next frame draws over the colour.
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        gl.disable(glow::SCISSOR_TEST);
        gl.clear_color(1.0, 0.0, 1.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.read_buffer(glow::BACK);
        gl.read_pixels(
            0,
            0,
            1,
            1,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut px)),
        );
    }
    px[0] > 128 && px[1] < 128 && px[2] > 128
}

/// Has the driver give memory freed two seconds ago back to the system.
/// Mesa keeps freed buffers in case they are wanted again, and only looks for
/// old ones when another is freed: asleep, that never came, and on built-in
/// graphics about 65 MB of the computer's memory stayed taken for a whole song.
/// So this makes a texture (big enough not to share a buffer) and frees it;
/// nothing is drawn.
fn let_go(gl: &glow::Context) {
    // SAFETY: plain GL calls on the current context.
    unsafe {
        let Ok(t) = gl.create_texture() else { return };
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            512,
            512,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.delete_texture(t);
        gl.flush();
    }
}

/// The texture projectM draws into. A window as big as the screen would do,
/// but a driver keeps three buffers for one: 100 MB at 4K.
struct Canvas {
    framebuffer: glow::Framebuffer,
    texture: glow::Texture,
}

impl Canvas {
    fn new(gl: &glow::Context, size: [u32; 2]) -> Result<Self, String> {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                size[0] as i32,
                size[1] as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            let framebuffer = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(format!("a framebuffer for projectM: {status:#x}"));
            }
            Ok(Canvas {
                framebuffer,
                texture,
            })
        }
    }
}

/// What projectM draws into, and asynchronous glReadPixels from there through
/// a ring of pixel buffer objects.
struct Readback {
    size: [u32; 2],
    /// `None`: the window's back buffer.
    canvas: Option<Canvas>,
    pbos: Vec<glow::Buffer>,
    fences: Vec<Option<glow::Fence>>,
    /// Next PBO to write.
    head: usize,
}

impl Readback {
    /// `own_canvas`: with a texture to draw into ([`Api::renders_to`]).
    fn new(gl: &glow::Context, size: [u32; 2], own_canvas: bool) -> Result<Self, String> {
        let canvas = own_canvas.then(|| Canvas::new(gl, size)).transpose()?;
        let bytes = (size[0] * size[1] * 4) as i32;
        let mut pbos = Vec::new();
        for _ in 0..PBOS {
            // SAFETY: plain GL calls on the current context.
            unsafe {
                let b = gl.create_buffer()?;
                gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(b));
                gl.buffer_data_size(glow::PIXEL_PACK_BUFFER, bytes, glow::STREAM_READ);
                pbos.push(b);
            }
        }
        // SAFETY: as above.
        unsafe { gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None) };
        Ok(Readback {
            size,
            canvas,
            pbos,
            fences: vec![None; PBOS],
            head: 0,
        })
    }

    /// A read is on its way.
    fn busy(&self) -> bool {
        self.fences.iter().any(Option::is_some)
    }

    /// Has projectM draw a frame.
    fn draw(&self, pm: &projectm::Instance<'_>) {
        match &self.canvas {
            Some(c) => pm.render_to(c.framebuffer),
            None => pm.render(),
        }
    }

    /// Queues a read of the frame drawn into the next free PBO.
    fn capture(&mut self, gl: &glow::Context) {
        let i = self.head;
        if self.fences[i].is_some() {
            return; // all in flight: skip this frame's readback
        }
        let [w, h] = self.size;
        let (from, buffer) = match &self.canvas {
            Some(c) => (Some(c.framebuffer), glow::COLOR_ATTACHMENT0),
            None => (None, glow::BACK),
        };
        // SAFETY: plain GL calls on the current context.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, from);
            // Opaque alpha whatever the preset left there.
            gl.color_mask(false, false, false, true);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.color_mask(true, true, true, true);
            gl.read_buffer(buffer);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.pbos[i]));
            gl.read_pixels(
                0,
                0,
                w as i32,
                h as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::BufferOffset(0),
            );
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            self.fences[i] = gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0).ok();
            gl.flush();
        }
        self.head = (i + 1) % PBOS;
    }

    /// Gives `to` the oldest read, once finished (RGBA8, bottom row first,
    /// opaque), straight from the driver's memory. False if none is.
    fn collect(&mut self, gl: &glow::Context, to: impl FnOnce(&[u8])) -> bool {
        // Oldest in flight: the one after head, going round.
        let mut ready = None;
        for k in 0..PBOS {
            let i = (self.head + k) % PBOS;
            if let Some(f) = self.fences[i] {
                // SAFETY: plain GL call; zero timeout never blocks.
                let r = unsafe { gl.client_wait_sync(f, 0, 0) };
                if r == glow::ALREADY_SIGNALED || r == glow::CONDITION_SATISFIED {
                    ready = Some(i);
                }
                break;
            }
        }
        let Some(i) = ready else {
            return false;
        };
        let bytes = (self.size[0] * self.size[1] * 4) as usize;
        // SAFETY: the fence says the read finished; the mapping covers the
        // whole buffer and `to` is done with it before unmapping.
        unsafe {
            if let Some(f) = self.fences[i].take() {
                gl.delete_sync(f);
            }
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.pbos[i]));
            let p =
                gl.map_buffer_range(glow::PIXEL_PACK_BUFFER, 0, bytes as i32, glow::MAP_READ_BIT);
            if p.is_null() {
                gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
                return false;
            }
            to(std::slice::from_raw_parts(p, bytes));
            gl.unmap_buffer(glow::PIXEL_PACK_BUFFER);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        }
        true
    }

    fn free(&mut self, gl: &glow::Context) {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            for f in self.fences.iter_mut().filter_map(Option::take) {
                gl.delete_sync(f);
            }
            for b in self.pbos.drain(..) {
                gl.delete_buffer(b);
            }
            if let Some(c) = self.canvas.take() {
                gl.delete_framebuffer(c.framebuffer);
                gl.delete_texture(c.texture);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_to_try_are_read() {
        let all = Trial::parse("640x360 30 32x24");
        assert_eq!(all.size, Some([640, 360]));
        assert_eq!(all.fps, Some(30));
        assert_eq!(all.mesh, Some([32, 24]));
        let mesh = Trial::parse("- - 24x16");
        assert_eq!(
            (mesh.size, mesh.fps, mesh.mesh),
            (None, None, Some([24, 16]))
        );
        assert_eq!(Trial::parse("0x0 0 x"), Trial::default());
    }

    #[test]
    fn what_a_preset_asks_for_ends_with_it() {
        let s = Shared::new();
        let asks = presets::InSongs {
            light: 2.0,
            clear_view: true,
        };
        s.set_in_songs(asks);
        s.set_status(Status::Running);
        assert_eq!(s.in_songs(), asks);
        s.set_status(Status::NoPresets);
        assert_eq!(s.in_songs(), presets::InSongs::USUAL);
    }

    #[test]
    fn a_song_preset_is_tried_from_the_smallest_size_up() {
        // What a frame costs at 540p, 720p and 1080p, and where it ends.
        for (ms, end, tried) in [
            ([1.0, 1.5, 2.0], (Res::P1080, false), 3),
            ([1.0, 1.5, 9.0], (Res::P720, false), 3),
            ([2.0, 9.0, 20.0], (Res::P540, true), 2),
            ([90.0, 160.0, 360.0], (Res::P540, true), 1),
        ] {
            let cost = |res| match res {
                Res::P540 => ms[0],
                Res::P720 => ms[1],
                _ => ms[2],
            };
            let (mut at, mut n) = (Treatment::Skip, 0);
            let stays = loop {
                n += 1;
                let (res, _) = song_size(Res::P1080, at);
                match climb_from(at, cost(res) <= 5.0) {
                    (_, Some(next)) => at = next,
                    (stays, None) => break stays,
                }
            };
            assert_eq!((song_size(Res::P1080, stays), n), (end, tried), "{ms:?}");
        }
    }
}
