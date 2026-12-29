//! Song background videos (docs/SPEC.md "Backgrounds and visualizer").
//!
//! A song's video is the first `#BGCHANGES` entry naming a video file in its
//! folder, else a `#BACKGROUND` that is a video, else the first video file in
//! the folder (StepMania keeps `song.avi` / `bg.mp4` beside the simfile).
//!
//! FFmpeg decodes it as a separate process (never linked; found like the
//! pack optimizer finds it, see [`stepcraft_pack_optimizer::ffmpeg`]) into
//! raw YUV 4:2:0 frames at [`FRAME_SIZE`] and [`FPS`], already cropped to
//! cover a 16:9 screen and looping for ever. A worker thread reads the frames,
//! copies them into memory the GPU can read and hands them over through a
//! small bounded queue, so the drawing thread never touches the pixels. The
//! GPU turns them into colours through a table that the thread made first,
//! which holds the background tone map too (the same curve as background
//! images). Each frame the gameplay screen asks
//! for the frame that belongs to the song clock: older frames are dropped,
//! a frame from the future is held back, so the video never drifts from the
//! music. Leaving the screen kills and reaps the process.
//!
//! Missing FFmpeg or a video that won't decode falls back to the song
//! background setting's other choice (image or visualizer), logged once.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result};
use stepcraft_chart::{Song, TimingData};
use stepcraft_render::{FrameStream, Renderer, TextureId, Upload, VideoColors, VideoScreen};

use crate::background::{linear_to_srgb, srgb_to_linear, ToneMap};

/// Video file extensions StepMania songs use.
pub const VIDEO_EXTS: [&str; 12] = [
    "mp4", "m4v", "avi", "mpg", "mpeg", "mkv", "webm", "mov", "wmv", "flv", "ogv", "f4v",
];

/// Decoded frame size: the High tier's 16:9 background (the 1920x1080
/// canvas scales it up; videos in song packs are rarely sharper).
pub const FRAME_SIZE: [u32; 2] = [1280, 720];

/// Decoded frames per second.
pub const FPS: f64 = 30.0;

/// Frames decoded ahead of the song clock.
const QUEUE: usize = 3;

/// Frames in existence at most: the queue's, one waiting to get into it, one
/// held back, one on its way to the screen and two the GPU isn't done with.
const UPLOADS: usize = QUEUE + 5;

/// A video starting within this many seconds of the music's start (or of
/// the first frame on screen, when that is later) shows its first frame
/// through the lead-in instead of the fallback for a moment, then a pop.
const HOLD_FIRST: f64 = 1.0;

/// How long a capture waits for a frame before going on without it.
const CAPTURE_WAIT: Duration = Duration::from_secs(5);

/// True if `p` has a video extension.
pub fn is_video(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// A song's background video and where it sits on the song clock.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoSource {
    pub path: PathBuf,
    /// Song time (seconds) of the video's first frame.
    pub start: f64,
    /// Playback rate (`#BGCHANGES`' rate; 1 = normal).
    pub rate: f64,
}

/// The song's background video, if it has one (see the module docs).
/// `timing` places `#BGCHANGES` beats (the song's own timing).
pub fn find_video(dir: &Path, song: &Song, timing: &TimingData) -> Option<VideoSource> {
    let in_dir = |name: &str| -> Option<PathBuf> {
        let name = name.trim();
        if name.is_empty() || name.contains("..") {
            return None;
        }
        let p = dir.join(name);
        p.is_file()
            .then_some(p)
            .or_else(|| crate::library::find_ci(dir, name))
            .filter(|p| is_video(p))
    };
    if let Some((c, path)) = song
        .bg_changes
        .iter()
        .find_map(|c| in_dir(&c.file).map(|p| (c, p)))
    {
        return Some(VideoSource {
            path,
            start: timing.time_at_beat(c.beat),
            rate: c.rate,
        });
    }
    let source = |path| VideoSource {
        path,
        start: 0.0,
        rate: 1.0,
    };
    if let Some(p) = song.background.as_deref().and_then(in_dir) {
        return Some(source(p));
    }
    let mut videos: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_video(p))
        .collect();
    videos.sort();
    videos.into_iter().next().map(source)
}

/// Maps the song clock to decoded frame numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoClock {
    /// Song time of decoded frame 0.
    pub begin: f64,
    /// Song time from which the video is shown (earlier: the fallback).
    pub visible_from: f64,
    pub fps: f64,
}

impl VideoClock {
    /// The clock for `source` when the screen starts at song time
    /// `play_from`, and where FFmpeg must seek to (seconds into the file).
    pub fn plan(source: &VideoSource, play_from: f64, fps: f64) -> (VideoClock, f64) {
        let begin = source.start.max(play_from);
        let seek = ((begin - source.start) * source.rate).max(0.0);
        let visible_from = if source.start <= play_from.max(0.0) + HOLD_FIRST {
            f64::NEG_INFINITY
        } else {
            begin
        };
        (
            VideoClock {
                begin,
                visible_from,
                fps,
            },
            seek,
        )
    }

    /// The frame to show at song time `t` (`None` = not yet).
    pub fn frame_at(&self, t: f64) -> Option<u64> {
        if t < self.visible_from {
            return None;
        }
        // A hair of slack so exact frame times don't round down.
        Some(((t - self.begin).max(0.0) * self.fps + 1e-6).floor() as u64)
    }

    /// Song time from which frame `i` is shown.
    fn due(&self, i: u64) -> f64 {
        self.begin + i as f64 / self.fps
    }
}

/// How fast the song clock moves from one of the game's frames to the next.
#[derive(Debug, Default)]
struct Pace {
    last: Option<f64>,
    step: f64,
}

impl Pace {
    /// Call it in each frame.
    fn tick(&mut self, t: f64) {
        let step = self.last.replace(t).map_or(0.0, |last| t - last);
        // Not a pause, a jump or a stall.
        if step > 0.0 && step < 0.1 {
            self.step = if self.step > 0.0 {
                self.step + (step - self.step) * 0.1
            } else {
                step
            };
        }
    }

    /// Frames of the game until something `ahead` seconds from now, this one
    /// included (at least 1).
    fn frames(&self, ahead: f64) -> u32 {
        if self.step <= 0.0 {
            return 1;
        }
        // The clock isn't exact: what is due a hair after a frame counts as
        // due in it.
        (ahead / self.step - 0.1).ceil().clamp(1.0, 1000.0) as u32
    }
}

/// FFmpeg's arguments to decode `source` from `seek` seconds as looping raw
/// YUV 4:2:0 frames (BT.601, limited range) of `size`, at `fps`, cropped to
/// cover the frame.
pub fn decode_args(
    source: &VideoSource,
    seek: f64,
    size: [u32; 2],
    fps: f64,
    thrift: Thrift,
) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"]
        .map(String::from)
        .to_vec();
    // Each thread holds pictures of its own.
    a.extend(["-filter_threads".into(), "1".into()]);
    a.extend(["-threads".into(), thrift.threads.to_string()]);
    if seek > 0.0 {
        a.extend(["-ss".into(), format!("{seek:.3}")]);
    }
    a.extend(["-stream_loop".into(), "-1".into(), "-i".into()]);
    a.push(source.path.to_string_lossy().into_owned());
    let [w, h] = size;
    let mut vf = Vec::new();
    if (source.rate - 1.0).abs() > 1e-6 {
        vf.push(format!("setpts=PTS/{}", source.rate));
    }
    vf.push(format!("fps={fps}"));
    vf.push(format!(
        "scale={w}:{h}:force_original_aspect_ratio=increase:flags=bilinear\
         :out_color_matrix=bt601:out_range=tv"
    ));
    vf.push(format!("crop={w}:{h}"));
    a.extend(
        [
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &vf.join(","),
            "-pix_fmt",
            "yuv420p",
        ]
        .map(String::from),
    );
    if thrift.short_queue {
        a.extend(["-thread_queue_size".into(), "1".into()]);
    }
    a.extend(["-f", "rawvideo", "pipe:1"].map(String::from));
    a
}

/// What keeps FFmpeg small: by itself it takes about 100 MB for a 720p video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thrift {
    /// Threads that decode.
    threads: usize,
    /// Hold one finished picture for the game to fetch, not eight (1.4 MB
    /// each). FFmpeg before 5.1 stops at this option.
    short_queue: bool,
}

impl Thrift {
    fn here() -> Self {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        Thrift {
            threads: Self::threads(cores, crate::memory::little()),
            short_queue: SHORT_QUEUE.load(Ordering::Relaxed),
        }
    }

    /// FFmpeg by itself starts one for each core, and one more. Two decode a
    /// 720p video on a Raspberry Pi 4 with ease.
    fn threads(cores: usize, little_memory: bool) -> usize {
        cores.clamp(1, if little_memory { 2 } else { 6 })
    }
}

/// Whether the FFmpeg here is known to have a short queue for its output.
static SHORT_QUEUE: AtomicBool = AtomicBool::new(false);

/// Whether `ffmpeg -version`'s text is of version 5.1 or later. Builds
/// without a version number (from the newest code) don't count.
fn has_short_queue(text: &str) -> bool {
    let Some(v) = text.strip_prefix("ffmpeg version ") else {
        return false;
    };
    let mut n = v
        .trim_start_matches('n')
        .split(|c: char| !c.is_ascii_digit())
        .map(|n| n.parse::<u32>().ok());
    let major = n.next().flatten();
    let minor = n.next().flatten().unwrap_or(0);
    major.is_some_and(|major| major < 1000 && (major, minor) >= (5, 1))
}

/// [`ToneMap`] through look-up tables, for whole video frames: the same
/// curve as background images to within a step of 8-bit rounding.
pub struct FastToneMap {
    identity: bool,
    /// sRGB byte -> crushed linear value.
    decode: [f32; 256],
    saturation: f32,
    exposure: f32,
    /// sqrt(linear) in 4096 steps -> sRGB byte (fine steps in the shadows).
    encode: Vec<u8>,
}

impl FastToneMap {
    const STEPS: usize = 4096;

    pub fn new(tm: ToneMap) -> Self {
        let mut decode = [0.0f32; 256];
        for (i, d) in decode.iter_mut().enumerate() {
            let c = srgb_to_linear(i as f32 / 255.0);
            *d = ((c - tm.black).max(0.0) / (1.0 - tm.black)).powf(tm.gamma);
        }
        let encode = (0..Self::STEPS)
            .map(|i| {
                let s = i as f32 / (Self::STEPS - 1) as f32;
                (linear_to_srgb(s * s) * 255.0 + 0.5) as u8
            })
            .collect();
        FastToneMap {
            identity: tm.exposure >= 1.0 && tm.black == 0.0,
            decode,
            saturation: tm.saturation,
            exposure: tm.exposure,
            encode,
        }
    }

    /// For a preset's background brightness (0-1).
    pub fn for_brightness(b: f32) -> Self {
        Self::new(ToneMap::for_brightness(b))
    }

    /// Maps 8-bit sRGB RGBA pixels in place (alpha untouched).
    pub fn apply(&self, data: &mut [u8]) {
        if self.identity {
            return;
        }
        let top = (Self::STEPS - 1) as f32;
        for px in data.chunks_exact_mut(4) {
            let c = [
                self.decode[px[0] as usize],
                self.decode[px[1] as usize],
                self.decode[px[2] as usize],
            ];
            let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            for k in 0..3 {
                let v = ((l + (c[k] - l) * self.saturation).max(0.0) * self.exposure).min(1.0);
                px[k] = self.encode[(v.sqrt() * top + 0.5) as usize];
            }
        }
    }
}

/// Logged once per run: FFmpeg missing.
static NO_FFMPEG_LOGGED: AtomicBool = AtomicBool::new(false);

/// FFmpeg, looked up once per run.
fn ffmpeg_path() -> Option<PathBuf> {
    static FOUND: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let found = stepcraft_pack_optimizer::ffmpeg::find_ffmpeg(None).ok()?;
            ask_version(found.clone());
            Some(found)
        })
        .clone()
}

/// Asks FFmpeg for its version, on a thread: that takes a moment.
fn ask_version(ffmpeg: PathBuf) {
    let ask = move || {
        let out = stepcraft_pack_optimizer::ffmpeg::command(&ffmpeg)
            .arg("-version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        if let Ok(out) = out {
            let text = String::from_utf8_lossy(&out.stdout);
            SHORT_QUEUE.store(has_short_queue(&text), Ordering::Relaxed);
            log::info!("{}", text.lines().next().unwrap_or("FFmpeg says nothing"));
        }
    };
    let name = "stepcraft-ffmpeg-version".into();
    let _ = std::thread::Builder::new().name(name).spawn(ask);
}

/// Whether songs' videos can play at all here.
pub fn can_play() -> bool {
    ffmpeg_path().is_some()
}

enum Msg {
    Frame(u64, Upload),
    /// The stream ended (FFmpeg exited or the pipe broke) with its error text.
    End(String),
}

/// A playing background video (see the module docs).
pub struct VideoPlayer {
    child: Option<Child>,
    rx: Option<Receiver<Msg>>,
    thread: Option<JoinHandle<()>>,
    wanted: Arc<AtomicU64>,
    over: Arc<AtomicBool>,
    /// Where the frames go; known from the first [`update`](Self::update).
    uploads: Arc<OnceLock<FrameStream>>,
    clock: VideoClock,
    /// A decoded frame for later than now.
    pending: Option<(u64, Upload)>,
    shown: Option<u64>,
    pace: Pace,
    /// What the frames are to be shown in: there before the first one.
    colors: Arc<Mutex<Option<VideoColors>>>,
    screen: Option<VideoScreen>,
    visible: bool,
    failed: bool,
    /// Block for the wanted frame (offline captures).
    wait: bool,
    name: String,
}

impl VideoPlayer {
    /// Starts decoding `source` for a screen starting at song time
    /// `play_from`, darkened for `brightness`. `wait` makes [`update`]
    /// block until the frame for the clock arrives (offline captures, whose
    /// clock doesn't follow real time). Fails without FFmpeg (logged once
    /// per run) or when FFmpeg can't start.
    ///
    /// [`update`]: Self::update
    pub fn start(
        source: &VideoSource,
        play_from: f64,
        brightness: f32,
        wait: bool,
    ) -> Result<Self> {
        let Some(ffmpeg) = ffmpeg_path() else {
            if !NO_FFMPEG_LOGGED.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "video backgrounds: FFmpeg not found (put ffmpeg next to StepStream, on \
                     PATH, or set STEPCRAFT_FFMPEG); showing the fallback background"
                );
            }
            anyhow::bail!("FFmpeg not found");
        };
        let (clock, seek) = VideoClock::plan(source, play_from, FPS);
        let args = decode_args(source, seek, FRAME_SIZE, FPS, Thrift::here());
        let mut child = stepcraft_pack_optimizer::ffmpeg::command(&ffmpeg)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {}", ffmpeg.display()))?;
        crate::memory::first_to_go(&child);
        let mut stdout = child.stdout.take().context("ffmpeg stdout")?;
        let mut stderr = child.stderr.take().context("ffmpeg stderr")?;
        // Keep the tail of FFmpeg's messages without ever letting the pipe
        // fill up (a full pipe would stall the decoder).
        let errors = Arc::new(Mutex::new(String::new()));
        {
            let errors = Arc::clone(&errors);
            std::thread::Builder::new()
                .name("stepcraft-video-log".into())
                .spawn(move || {
                    let mut buf = [0u8; 1024];
                    while let Ok(n) = stderr.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        let mut e = errors.lock().unwrap();
                        e.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if e.len() > 2000 {
                            let cut = e.len() - 1000;
                            let cut = (cut..e.len()).find(|&i| e.is_char_boundary(i)).unwrap_or(0);
                            e.drain(..cut);
                        }
                    }
                })
                .context("video log thread")?;
        }
        let (tx, rx): (SyncSender<Msg>, Receiver<Msg>) = mpsc::sync_channel(QUEUE);
        let wanted = Arc::new(AtomicU64::new(0));
        let over = Arc::new(AtomicBool::new(false));
        let uploads = Arc::new(OnceLock::<FrameStream>::new());
        let frame_bytes = (FRAME_SIZE[0] * FRAME_SIZE[1] * 3 / 2) as usize;
        let colors = Arc::new(Mutex::new(None));
        let thread = {
            let (wanted, over) = (Arc::clone(&wanted), Arc::clone(&over));
            let (uploads, colors) = (Arc::clone(&uploads), Arc::clone(&colors));
            std::thread::Builder::new()
                .name("stepcraft-video".into())
                .spawn(move || {
                    let tone = FastToneMap::for_brightness(brightness);
                    *colors.lock().unwrap() = Some(VideoColors::new(|px| tone.apply(px)));
                    // All the memory now, while the song is still opening.
                    let uploads = loop {
                        if over.load(Ordering::Acquire) {
                            return;
                        }
                        match uploads.get() {
                            Some(u) => break u,
                            None => std::thread::sleep(Duration::from_millis(1)),
                        }
                    };
                    uploads.reserve_video(FRAME_SIZE);
                    let mut index = 0u64;
                    let mut skipped = false;
                    let mut buf = vec![0u8; frame_bytes];
                    loop {
                        if stdout.read_exact(&mut buf).is_err() {
                            // Give the log thread a moment to collect the error.
                            std::thread::sleep(Duration::from_millis(50));
                            let e = errors.lock().unwrap().trim().to_string();
                            let _ = tx.send(Msg::End(e));
                            return;
                        }
                        let i = index;
                        index += 1;
                        // Behind the clock: drop every other frame so a slow
                        // machine catches up instead of lagging.
                        if !wait && i + 1 < wanted.load(Ordering::Relaxed) && !skipped {
                            skipped = true;
                            continue;
                        }
                        skipped = false;
                        let frame = loop {
                            if over.load(Ordering::Acquire) {
                                return;
                            }
                            match uploads.upload_video(FRAME_SIZE, &buf) {
                                Some(f) => break f,
                                None => std::thread::sleep(Duration::from_millis(1)),
                            }
                        };
                        if tx.send(Msg::Frame(i, frame)).is_err() {
                            return; // the player is gone
                        }
                    }
                })
                .context("video thread")?
        };
        let name = source
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        log::info!("video background {name} from {:.2} s", clock.begin);
        Ok(VideoPlayer {
            child: Some(child),
            rx: Some(rx),
            thread: Some(thread),
            wanted,
            over,
            uploads,
            clock,
            pending: None,
            shown: None,
            pace: Pace::default(),
            colors,
            screen: None,
            visible: false,
            failed: false,
            wait,
            name,
        })
    }

    /// Brings the texture up to song time `t`: drops late frames, holds
    /// early ones, uploads the newest one due. The first call makes all the
    /// video needs, so it should come before the song moves.
    pub fn update(&mut self, t: f64, renderer: &mut Renderer) {
        if self.screen.is_none() {
            self.screen = Some(renderer.create_video(FRAME_SIZE));
            self.uploads.get_or_init(|| renderer.upload_stream(UPLOADS));
        }
        self.color(renderer);
        let Some(want) = self.clock.frame_at(t) else {
            self.visible = false;
            return;
        };
        self.wanted.store(want, Ordering::Relaxed);
        let mut latest: Option<(u64, Upload)> = None;
        loop {
            let next = match self.pending.take() {
                Some(f) => Some(f),
                None => self.receive(want, latest.as_ref().map(|l| l.0)),
            };
            let Some((i, frame)) = next else { break };
            if i > want {
                self.pending = Some((i, frame));
                break;
            }
            latest = Some((i, frame));
        }
        if let Some((i, frame)) = latest {
            // They may have come since the start of this call.
            self.color(renderer);
            if let Some(screen) = &mut self.screen {
                renderer.show_video(&frame, screen);
                self.shown = Some(i);
            }
        }
        // A little for the next one in each frame of the game.
        self.pace.tick(t);
        if let (Some((i, frame)), Some(screen)) = (&self.pending, &mut self.screen) {
            let left = self.pace.frames(self.clock.due(*i) - t);
            renderer.prepare_video(frame, screen, left);
        }
        self.visible = self.shown.is_some();
    }

    /// Hands over the colours once they are there.
    fn color(&self, renderer: &Renderer) {
        if let (Some(c), Some(s)) = (self.colors.lock().unwrap().take(), &self.screen) {
            renderer.color_video(s, &c);
        }
    }

    /// The next decoded frame, if one is ready (or, when capturing, once
    /// it is, while the newest frame so far is older than `want`).
    fn receive(&mut self, want: u64, newest: Option<u64>) -> Option<(u64, Upload)> {
        let rx = self.rx.as_ref()?;
        let have = newest.or(self.shown).is_some_and(|n| n >= want);
        let msg = if self.wait && !have {
            match rx.recv_timeout(CAPTURE_WAIT) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => {
                    self.end(String::new());
                    return None;
                }
            }
        } else {
            match rx.try_recv() {
                Ok(m) => m,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    self.end(String::new());
                    return None;
                }
            }
        };
        match msg {
            Msg::Frame(i, frame) => Some((i, frame)),
            Msg::End(e) => {
                self.end(e);
                None
            }
        }
    }

    fn end(&mut self, error: String) {
        self.rx = None;
        if self.shown.is_none() {
            self.failed = true;
            let why = if error.is_empty() {
                "FFmpeg produced no frames".to_string()
            } else {
                error
            };
            log::warn!(
                "video background {}: can't decode ({why}); showing the fallback",
                self.name
            );
        } else {
            // Looping input never ends by itself: the last frame stays.
            log::warn!("video background {} stopped early: {error}", self.name);
        }
    }

    /// The video can't be shown at all (use the fallback for good).
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// The frame to draw now, if the video is on screen.
    pub fn texture(&self) -> Option<TextureId> {
        let s = self.screen.as_ref().filter(|_| self.visible)?;
        Some(s.texture())
    }

    /// Stops FFmpeg and frees the texture.
    pub fn stop(mut self, renderer: &mut Renderer) {
        if let Some(s) = self.screen.take() {
            renderer.free_video(s);
        }
        self.shutdown();
    }

    fn shutdown(&mut self) {
        // Unblock the reader first (a full queue), then end the process so
        // its pipe closes.
        self.over.store(true, Ordering::Release);
        self.rx = None;
        self.pending = None;
        let (mut child, thread) = (self.child.take(), self.thread.take());
        if child.is_none() && thread.is_none() {
            return;
        }
        if let Some(c) = &mut child {
            let _ = c.kill();
        }
        // Not waited for here: FFmpeg takes 80 ms to go on a small PC, 350 on
        // a Raspberry Pi, and the picture would stand still.
        let reaped = std::thread::Builder::new()
            .name("video-end".into())
            .spawn(move || {
                if let Some(mut c) = child {
                    let _ = c.wait();
                }
                if let Some(t) = thread {
                    let _ = t.join();
                }
            });
        if let Err(e) = reaped {
            log::warn!("video background {}: not waited for: {e}", self.name);
        }
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(start: f64, rate: f64) -> VideoSource {
        VideoSource {
            path: PathBuf::from("bg.mp4"),
            start,
            rate,
        }
    }

    const FULL: Thrift = Thrift {
        threads: 5,
        short_queue: false,
    };

    #[test]
    fn video_extensions() {
        assert!(is_video(Path::new("a/Song.AVI")));
        assert!(is_video(Path::new("x.mp4")));
        assert!(!is_video(Path::new("bg.png")));
        assert!(!is_video(Path::new("noext")));
    }

    #[test]
    fn clock_maps_song_time_to_frames() {
        // Video at song time 0, screen starting at the -2 s lead-in: frame 0
        // is held through the lead-in, then 30 frames a second.
        let (c, seek) = VideoClock::plan(&src(0.0, 1.0), -2.0, 30.0);
        assert_eq!(seek, 0.0);
        assert_eq!(c.frame_at(-2.0), Some(0));
        assert_eq!(c.frame_at(0.0), Some(0));
        assert_eq!(c.frame_at(1.0 / 30.0), Some(1));
        assert_eq!(c.frame_at(0.999), Some(29));
        assert_eq!(c.frame_at(10.0), Some(300));
        // A #BGCHANGES video at 20 s: the fallback until then.
        let (c, seek) = VideoClock::plan(&src(20.0, 1.0), -2.0, 30.0);
        assert_eq!(seek, 0.0);
        assert_eq!(c.frame_at(19.9), None);
        assert_eq!(c.frame_at(20.0), Some(0));
        assert_eq!(c.frame_at(21.0), Some(30));
        // Starting mid-video (a capture from 40 s): seek into the file.
        let (c, seek) = VideoClock::plan(&src(1.5, 1.0), 40.0, 30.0);
        assert!((seek - 38.5).abs() < 1e-9);
        assert_eq!(c.frame_at(40.0), Some(0));
        assert_eq!(c.frame_at(41.0), Some(30));
        // Half rate: the file advances half as fast as the song.
        let (_, seek) = VideoClock::plan(&src(0.0, 0.5), 10.0, 30.0);
        assert!((seek - 5.0).abs() < 1e-9);
    }

    #[test]
    fn work_for_a_frame_is_done_when_it_is_due() {
        let clock = VideoClock {
            begin: 2.0,
            visible_from: f64::NEG_INFINITY,
            fps: 30.0,
        };
        for hz in [40.0, 60.0, 75.0, 90.0, 144.0, 300.0] {
            let mut pace = Pace::default();
            for n in 0..2000 {
                // A clock that is up to 0.3 ms off.
                let at = |n: i32| 2.0 + f64::from(n) / hz + f64::from(n * 7 % 5 - 2) * 0.000_15;
                let t = at(n);
                pace.tick(t);
                let next = clock.frame_at(t).unwrap() + 1;
                let really = (1..)
                    .find(|k| at(n + k) >= clock.due(next) - 0.001)
                    .unwrap() as u32;
                let left = pace.frames(clock.due(next) - t);
                if n > 1 {
                    assert!(left.abs_diff(really) <= 1, "{hz} Hz, {n}: {left} {really}");
                }
                if n > 50 && hz == 60.0 {
                    assert!(left <= 2, "{n}: {left}");
                }
            }
        }
        assert_eq!(Pace::default().frames(1.0), 1);
    }

    #[test]
    fn decode_arguments() {
        let a = decode_args(&src(0.0, 1.0), 0.0, [1280, 720], 30.0, FULL);
        let s = a.join(" ");
        assert!(!s.contains("-ss"), "{s}");
        assert!(s.contains("-stream_loop -1 -i bg.mp4"), "{s}");
        assert!(s.contains(
            "fps=30,scale=1280:720:force_original_aspect_ratio=increase:flags=bilinear\
             :out_color_matrix=bt601:out_range=tv,crop=1280:720"
        ));
        assert!(s.ends_with("-pix_fmt yuv420p -f rawvideo pipe:1"), "{s}");
        let a = decode_args(&src(0.0, 2.0), 12.5, [640, 360], 30.0, FULL);
        let s = a.join(" ");
        assert!(s.contains("-ss 12.500 -stream_loop -1"), "{s}");
        assert!(s.contains("-vf setpts=PTS/2,fps=30,scale=640:360"), "{s}");
        assert!(!s.contains("queue"), "{s}");
        let short = Thrift {
            short_queue: true,
            ..FULL
        };
        let a = decode_args(&src(0.0, 1.0), 0.0, [1280, 720], 30.0, short);
        let s = a.join(" ");
        assert!(s.contains("-threads 5 -stream_loop"), "{s}");
        assert!(
            s.ends_with("-thread_queue_size 1 -f rawvideo pipe:1"),
            "{s}"
        );
    }

    #[test]
    fn threads_and_queue_fit_the_computer() {
        assert_eq!(Thrift::threads(4, false), 4);
        assert_eq!(Thrift::threads(16, false), 6);
        assert_eq!(Thrift::threads(4, true), 2);
        assert_eq!(Thrift::threads(1, true), 1);
        for (v, short) in [
            ("ffmpeg version 7.1.1 Copyright", true),
            ("ffmpeg version n5.1-2-g12", true),
            ("ffmpeg version 6.1.1-3ubuntu5", true),
            ("ffmpeg version 4.4.2-0ubuntu0.22.04.1", false),
            ("ffmpeg version 5.0.1", false),
            ("ffmpeg version N-109542-g2ffd3a5", false),
            ("ffmpeg version 2023-01-01-git", false),
            ("", false),
        ] {
            assert_eq!(has_short_queue(v), short, "{v}");
        }
    }

    #[test]
    fn fast_tone_map_matches_the_image_curve() {
        for b in [0.0, 0.2, 0.5, 0.8, 1.0] {
            let mut px: Vec<u8> = (0..=255u8)
                .flat_map(|v| [v, v / 2, 255 - v, 255, v, v, v, 200, 30, v, 90, 255])
                .collect();
            let mut slow = px.clone();
            ToneMap::for_brightness(b).apply_rgba8(&mut slow);
            FastToneMap::for_brightness(b).apply(&mut px);
            for (i, (a, s)) in px.iter().zip(&slow).enumerate() {
                assert!(
                    (i32::from(*a) - i32::from(*s)).abs() <= 2,
                    "brightness {b} byte {i}: {a} vs {s}"
                );
            }
        }
    }

    #[test]
    fn finds_the_song_video() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::write(d.join("bg.png"), b"x").unwrap();
        std::fs::write(d.join("Intro.AVI"), b"x").unwrap();
        std::fs::write(d.join("zz.mp4"), b"x").unwrap();
        let mut song = stepcraft_chart::parse_sm("#TITLE:t;\n#BPMS:0=120;\n#OFFSET:0;\n").unwrap();
        let timing = song.timing.clone();
        // A folder video only.
        let v = find_video(d, &song, &timing).unwrap();
        assert_eq!(v.path.file_name().unwrap(), "Intro.AVI");
        assert_eq!((v.start, v.rate), (0.0, 1.0));
        // #BACKGROUND naming a video (any case) wins over the folder scan.
        song.background = Some("ZZ.mp4".into());
        assert_eq!(
            find_video(d, &song, &timing)
                .unwrap()
                .path
                .file_name()
                .unwrap(),
            "zz.mp4"
        );
        // An image background isn't a video.
        song.background = Some("bg.png".into());
        assert_eq!(
            find_video(d, &song, &timing)
                .unwrap()
                .path
                .file_name()
                .unwrap(),
            "Intro.AVI"
        );
        // #BGCHANGES: the first entry that is a video file, at its beat.
        song.bg_changes =
            stepcraft_chart::parse_bg_changes("0=missing.mp4=1,8=-nosongbg-=1,16=zz.mp4=1.5");
        let v = find_video(d, &song, &timing).unwrap();
        assert_eq!(v.path.file_name().unwrap(), "zz.mp4");
        assert!((v.start - 8.0).abs() < 1e-9, "beat 16 at 120 BPM");
        assert_eq!(v.rate, 1.5);
        // No video at all.
        let empty = tempfile::tempdir().unwrap();
        song.bg_changes.clear();
        assert_eq!(find_video(empty.path(), &song, &timing), None);
    }

    /// Decodes a real clip with FFmpeg (skipped without FFmpeg or a GPU
    /// adapter): frames follow the clock, a broken file fails cleanly.
    #[test]
    fn plays_and_fails_with_ffmpeg() {
        let Some(ffmpeg) = ffmpeg_path() else {
            eprintln!("skipping: no ffmpeg");
            return;
        };
        let mut r = match Renderer::new_headless(stepcraft_render::RenderConfig {
            canvas: [64, 36],
            ..Default::default()
        }) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipping: {e}");
                return;
            }
        };
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        let ok = stepcraft_pack_optimizer::ffmpeg::command(&ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=c=red:s=160x90:d=1:r=30")
            .args(["-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status()
            .unwrap()
            .success();
        assert!(ok, "making the test clip");
        let source = VideoSource {
            path: clip,
            start: 0.0,
            rate: 1.0,
        };
        let mut v = VideoPlayer::start(&source, -2.0, 1.0, true).unwrap();
        assert_eq!(v.texture(), None);
        v.update(-1.0, &mut r);
        assert!(v.texture().is_some(), "first frame held in the lead-in");
        // Looping past the clip's 1 s end.
        v.update(2.5, &mut r);
        assert_eq!(v.shown, Some(75), "2.5 s at 30 fps");
        assert!(!v.failed());
        v.stop(&mut r);

        let bad = dir.path().join("bad.mp4");
        std::fs::write(&bad, b"not a video").unwrap();
        let source = VideoSource {
            path: bad,
            start: 0.0,
            rate: 1.0,
        };
        let mut v = VideoPlayer::start(&source, 0.0, 0.5, true).unwrap();
        v.update(0.0, &mut r);
        assert!(v.failed());
        assert_eq!(v.texture(), None);
        v.stop(&mut r);
    }
}
