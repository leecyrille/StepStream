//! Little memory: giving back what is no longer used, and suggesting the
//! visualizer instead of song videos (docs/SPEC.md "Little memory").
//!
//! Measured on a Raspberry Pi 4 at 1080p (Dec 2026, release 20261228_0549),
//! memory the game adds: a picture behind the song 381 MB, the visualizer
//! 370 MB, a video 548 MB, because FFmpeg decodes it beside the game.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use stepcraft_config::{ConfigStore, Quality, SongBackground};

use crate::offer::Words;

/// Makes big blocks go back to the system as soon as they are freed. Call it
/// first of all, before there are other threads.
///
/// Linux's allocator (glibc) starts that way, but the first freed picture
/// teaches it to keep blocks of that size, up to 32 MB, for each thread that
/// had one: after loading a song, some 110 MB that nothing used (Dec 2026).
/// Windows gives big blocks back by itself.
pub fn keep_little() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const MB: libc::c_int = 1 << 20;
        // SAFETY: plain calls that set two numbers.
        let set = unsafe {
            libc::mallopt(libc::M_MMAP_THRESHOLD, MB)
                & libc::mallopt(libc::M_TRIM_THRESHOLD, 4 * MB)
        };
        if set == 0 {
            log::debug!("the memory allocator keeps its own settings");
        }
    }
}

/// Computers with less than this get by with less, MB: fewer threads for
/// videos, fewer pictures kept. Windows needs more for itself.
const LITTLE_MB: u64 = if cfg!(windows) { 2560 } else { 1536 };

/// Computers with less than this are asked, MB. A Raspberry Pi 4 with 1 GB
/// (it says 906) plays videos well and has 100 MB left; when it hasn't, the
/// video goes by itself ([`Watch`]). Windows can't say what is left and
/// hasn't been measured, so there one with 2 GB is asked.
const ASK_MB: u64 = if cfg!(windows) { 2560 } else { 800 };

/// Where the answer is kept, in the config folder.
const FILE: &str = "memory.json";

/// For trying it out: pretends this many MB, and asks in runs that drive
/// themselves too.
pub const PRETEND_ENV: &str = "STEPCRAFT_MEMORY_MB";

/// The memory size the question was answered for.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Answered {
    gb: Option<u64>,
}

fn file(config_dir: &Path) -> PathBuf {
    config_dir.join(FILE)
}

/// Whole GB as sold: the system keeps a part, so a 1 GB computer says 906 MB.
fn sold_gb(mb: u64) -> u64 {
    mb.div_ceil(1024)
}

/// The memory to suggest the visualizer for, in GB as sold, if this computer
/// has little, its songs could play videos and nobody has answered yet.
pub fn due(store: &ConfigStore, total_mb: Option<u64>, can_play_videos: bool) -> Option<u64> {
    let mb = total_mb.filter(|mb| *mb > 0 && *mb < ASK_MB)?;
    let videos = store.settings().video.song_background != SongBackground::VisualizerOnly
        && store.machine().video.quality == Quality::High
        && can_play_videos;
    if !videos {
        return None;
    }
    let gb = sold_gb(mb);
    let answered: Answered = std::fs::read(file(store.dir()))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    (answered.gb != Some(gb)).then_some(gb)
}

/// Remembers the answer, and on a yes sets Song background to the visualizer.
pub fn answer(store: &mut ConfigStore, gb: u64, yes: bool) {
    let bytes = serde_json::to_vec_pretty(&Answered { gb: Some(gb) }).unwrap_or_default();
    if let Err(e) = stepcraft_config::atomic_write(&file(store.dir()), &bytes) {
        log::warn!("{FILE}: {e}");
    }
    if yes {
        let v = serde_json::json!("visualizer_only");
        if let Err(e) = store.set("settings.video.song_background", v) {
            log::warn!("song background: {e}");
        }
    }
}

/// What the card says.
pub fn words(gb: u64) -> Words {
    Words {
        title: "Use the visualizer instead of videos?".into(),
        body: format!(
            "This computer has {gb} GB of memory. Videos behind songs need more of it than the \
             visualizer, and the game may slow down or close. You can switch back in \
             Settings > Display."
        ),
        buttons: ["Use the visualizer", "Keep videos"],
    }
}

/// Free memory in MB below which the game leaves things out, before Linux
/// throws out programs' own code to make room, which makes everything
/// stutter. A Raspberry Pi 4 ran at full speed with 37.
const LOW_MB: u64 = 30;

/// Free memory in MB a video needs to start: on a Raspberry Pi 4 with 1 GB
/// it took 31 at most of what [`free_mb`] counts, with [`LOW_MB`] left. The
/// rest came from the part kept for the display, where programs may go but
/// the graphics driver can't take any.
const VIDEO_MB: u64 = 65;

/// Seconds between two looks at the free memory.
const LOOK_EVERY: f64 = 0.25;

/// Watches the free memory, so that a song's video goes before Linux ends a
/// program. Only where the system says how much is free (Linux).
#[derive(Debug, Default)]
pub struct Watch {
    next: f64,
    /// Low twice in a row: once may be a program that just starts.
    low: u8,
    tight: bool,
}

impl Watch {
    /// Call once a frame with the time in seconds.
    pub fn frame(&mut self, now: f64, in_song: bool) {
        if !in_song {
            self.tight = false;
        }
        if now < self.next {
            return;
        }
        self.next = now + LOOK_EVERY;
        if let Some(mb) = free_mb() {
            self.look(mb, in_song);
        }
    }

    fn look(&mut self, free: u64, in_song: bool) {
        self.low = if free < LOW_MB { self.low + 1 } else { 0 }.min(2);
        if self.low == 2 && in_song && !self.tight {
            self.tight = true;
            log::warn!("{free} MB of memory left: no video for the rest of this song");
        }
    }

    /// Whether the song may go on with its video.
    pub fn videos(&self) -> bool {
        !self.tight
    }

    /// Whether there is room for a video to start. If not: how many MB are
    /// free.
    pub fn room_for_video() -> Result<(), u64> {
        free_mb().filter(|mb| *mb < VIDEO_MB).map_or(Ok(()), Err)
    }
}

fn is_little(total_mb: Option<u64>) -> bool {
    total_mb.is_some_and(|mb| mb < LITTLE_MB)
}

/// Whether this computer has little memory.
pub fn little() -> bool {
    is_little(total_mb())
}

/// With little memory, reads the game's own program file on a thread, so
/// that all of it is in memory for a moment.
///
/// Linux drops parts of programs that weren't used for a while when memory
/// is short. The results' parts were gone after a song with a video on a
/// Raspberry Pi 4 with 1 GB, and the picture stood still for a quarter of a
/// second while they came back from the SD card (Dec 2026).
pub fn read_program() {
    if !cfg!(target_os = "linux") || !little() {
        return;
    }
    let read = || {
        let start = std::time::Instant::now();
        let file = std::env::current_exe().and_then(std::fs::File::open);
        match file.and_then(|mut f| std::io::copy(&mut f, &mut std::io::sink())) {
            Ok(n) => log::debug!(
                "read the program's {} MB in {:.0} ms",
                n >> 20,
                start.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => log::debug!("reading the program: {e}"),
        }
    };
    let _ = std::thread::Builder::new()
        .name("read-program".into())
        .spawn(read);
}

/// Bytes of pictures the song wheel keeps for when they are shown again.
pub fn picture_room(total_mb: Option<u64>) -> usize {
    (if is_little(total_mb) { 40 } else { 160 }) << 20
}

/// If Linux runs out of memory all the same, it ends this program (one the
/// game can do without) before any other.
pub fn first_to_go(child: &std::process::Child) {
    #[cfg(target_os = "linux")]
    {
        let file = format!("/proc/{}/oom_score_adj", child.id());
        if let Err(e) = std::fs::write(file, "1000") {
            log::debug!("oom_score_adj: {e}");
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = child;
}

#[cfg(windows)]
fn free_mb() -> Option<u64> {
    // Windows makes room by itself, in a file on the disk.
    None
}

#[cfg(not(windows))]
fn free_mb() -> Option<u64> {
    parse_free(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// What programs and the graphics driver can still get. Memory kept for the
/// display (CMA, half of a 1 GB Raspberry Pi) counts as free there, but a
/// graphics driver can't have it.
#[cfg_attr(windows, allow(dead_code))]
fn parse_free(text: &str) -> Option<u64> {
    let kb = |name: &str| -> Option<u64> {
        let rest = text.lines().find_map(|l| l.strip_prefix(name))?;
        rest.split_whitespace().next()?.parse().ok()
    };
    let free = kb("MemAvailable:")?;
    Some(free.saturating_sub(kb("CmaFree:").unwrap_or(0)) / 1024)
}

/// This computer's memory in MB.
pub fn total_mb() -> Option<u64> {
    if let Some(v) = std::env::var_os(PRETEND_ENV) {
        return v.to_str()?.trim().parse().ok();
    }
    system_mb()
}

#[cfg(windows)]
fn system_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain numbers, for which zero is a value.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `m` is a valid MEMORYSTATUSEX with its length set.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.ullTotalPhys >> 20)
}

#[cfg(not(windows))]
fn system_mb() -> Option<u64> {
    parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg_attr(windows, allow(dead_code))]
fn parse_meminfo(text: &str) -> Option<u64> {
    let rest = text.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
    Some(kb / 1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store(dir: &Path) -> ConfigStore {
        let mut s = ConfigStore::open(dir).unwrap();
        s.set("settings.video.quality", json!("high")).unwrap();
        s
    }

    #[test]
    fn reads_the_total_from_meminfo() {
        let pi = "MemTotal:         927916 kB\nMemFree:          101000 kB\n";
        assert_eq!(parse_meminfo(pi), Some(906));
        assert_eq!(parse_meminfo("MemFree: 1 kB\n"), None);
        assert!(system_mb().is_some_and(|mb| mb > 0));
    }

    #[test]
    fn memory_for_the_display_isnt_free() {
        let pi = "MemTotal: 927916 kB\nMemAvailable: 219136 kB\nCmaFree: 14336 kB\n";
        assert_eq!(parse_free(pi), Some(200));
        assert_eq!(parse_free("MemAvailable: 2048 kB\n"), Some(2));
        assert_eq!(parse_free("MemFree: 2048 kB\n"), None);
    }

    #[test]
    fn the_video_goes_when_memory_stays_low() {
        let mut w = Watch::default();
        w.look(LOW_MB - 1, true);
        w.look(LOW_MB, true);
        w.look(LOW_MB - 1, true);
        assert!(w.videos());
        w.look(LOW_MB - 1, true);
        assert!(!w.videos());
        // Not back in the same song, but in the next one.
        w.look(500, true);
        assert!(!w.videos());
        w.frame(0.0, false);
        assert!(w.videos());
    }

    #[test]
    fn only_little_memory_is_asked() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        assert_eq!(due(&s, Some(700), true), Some(1));
        assert_eq!(due(&s, Some(3800), true), None);
        // A Raspberry Pi with 1 GB plays videos well.
        #[cfg(not(windows))]
        assert_eq!(due(&s, Some(906), true), None);
        assert_eq!(due(&s, None, true), None);
        // No FFmpeg: there are no videos to do without.
        assert_eq!(due(&s, Some(700), false), None);
    }

    #[test]
    fn yes_sets_the_visualizer_and_is_asked_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(dir.path());
        answer(&mut s, 1, true);
        let bg = |s: &ConfigStore| s.settings().video.song_background;
        assert_eq!(bg(&s), SongBackground::VisualizerOnly);
        // Going back to videos later is the player's choice.
        s.set("settings.video.song_background", json!("videos_or_images"))
            .unwrap();
        assert_eq!(due(&s, Some(700), true), None);
    }

    #[test]
    fn no_keeps_the_setting_and_is_asked_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(dir.path());
        let before = s.settings().video.song_background;
        answer(&mut s, 1, false);
        assert_eq!(s.settings().video.song_background, before);
        assert_eq!(due(&s, Some(700), true), None);
    }

    #[test]
    fn nothing_to_ask_without_videos() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(dir.path());
        s.set("settings.video.song_background", json!("visualizer_only"))
            .unwrap();
        assert_eq!(due(&s, Some(700), true), None);
        s.set("settings.video.song_background", json!("videos_or_images"))
            .unwrap();
        s.set("settings.video.quality", json!("low")).unwrap();
        assert_eq!(due(&s, Some(700), true), None);
    }
}
