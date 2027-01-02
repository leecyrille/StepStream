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
    let _ = free_at_start();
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

/// On a computer with little memory: parts of the program that are used from
/// now on stay in memory. Linux drops them when it runs short, as during a
/// song with a video, because they can be read again from the disk; on an SD
/// card that stopped the picture for 0.2 s as the results of the next song
/// opened. Call it when the game has started: what only the start needed can
/// still go.
pub fn keep_program() {
    #[cfg(target_os = "linux")]
    if little() {
        let Ok(maps) = std::fs::read_to_string("/proc/self/smaps") else {
            return;
        };
        let own = std::env::current_exe().unwrap_or_default();
        let (mut kept, mut refused) = (0, None);
        for (start, len) in program_parts(&maps, &own.to_string_lossy()) {
            // Everything read so far would count as used. Forgotten here, it
            // is still in Linux's memory for files and comes back without the
            // disk when it is needed.
            //
            // SAFETY: these parts are as they are in their files
            // (`program_parts`), and can't be written to. So forgetting them
            // loses nothing: they come back the same when they are read.
            unsafe { libc::madvise(start as *mut libc::c_void, len, libc::MADV_DONTNEED) };
            // SAFETY: changes nothing about what the memory holds, or who may
            // use it. The flag: only what is in use, now or later.
            let r = unsafe {
                libc::syscall(
                    libc::SYS_mlock2,
                    start,
                    len,
                    libc::MLOCK_ONFAULT as libc::c_int,
                )
            };
            if r == 0 {
                kept += len;
            } else {
                refused = Some(std::io::Error::last_os_error());
            }
        }
        log::debug!(
            "the program stays in memory once used: up to {} MB",
            kept >> 20
        );
        if let Some(e) = refused {
            log::debug!("not all of it: {e}");
        }
    }
}

/// Where the program's code is in memory, its libraries' too, and what else
/// it only reads from its own file: start and length of each part, from
/// `/proc/self/smaps`. Only parts that are as they are in the file: some are
/// changed as the program starts, and can't be written to after that.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn program_parts(smaps: &str, own: &str) -> Vec<(usize, usize)> {
    let part = |line: &str| {
        let mut words = line.split_whitespace();
        let (range, may) = (words.next()?, words.next()?);
        let file = line.find('/').map(|at| &line[at..])?;
        if !(may.starts_with("r-x") || may.starts_with("r--") && file == own) {
            return None;
        }
        let (a, b) = range.split_once('-')?;
        let a = usize::from_str_radix(a, 16).ok()?;
        let b = usize::from_str_radix(b, 16).ok()?;
        Some((a, b.checked_sub(a)?))
    };
    let mut parts = Vec::new();
    let mut current = None;
    for line in smaps.lines() {
        // What the part is made of follows its first line: "Anonymous" is
        // what differs from the file.
        if let Some(changed) = line.strip_prefix("Anonymous:") {
            if changed.trim() == "0 kB" {
                parts.extend(current.take());
            }
        } else if line.split(' ').next().is_some_and(|w| w.contains('-')) {
            current = part(line);
        }
    }
    parts
}

/// How often this thread has waited for something to be read back from the
/// disk, for the log.
pub fn disk_waits() -> i64 {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: plain numbers, for which zero is a value, filled in by the
        // call.
        unsafe {
            let mut used: libc::rusage = std::mem::zeroed();
            if libc::getrusage(libc::RUSAGE_THREAD, &mut used) == 0 {
                return used.ru_majflt as i64;
            }
        }
    }
    0
}

/// Computers with less than this get by with less, MB: fewer threads for
/// videos, fewer pictures kept. Windows needs more for itself.
const LITTLE_MB: u64 = if cfg!(windows) { 2560 } else { 1536 };

/// Computers with less than this are asked, MB. A Raspberry Pi 4 with 1 GB
/// (it says 906) plays videos well and has 100 MB left; when it hasn't, the
/// video goes by itself ([`Watch`]). Windows can't say what is left and
/// hasn't been measured, so there one with 2 GB is asked.
const ASK_MB: u64 = if cfg!(windows) { 2560 } else { 800 };

/// What was free as the game started, in MB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtStart {
    /// For programs, as Linux counts it.
    pub programs: u64,
    /// For the graphics driver, counted like [`free_mb`].
    pub graphics: u64,
}

/// What projectM (MilkDrop) needs on a computer with little memory. Measured
/// on a Raspberry Pi 4 limited to 1 GB (January 2027): beside Batocera's menu
/// programs can have 300 MB and songs ran out. Without it they can have 620,
/// and the graphics driver 300 to 530 of them: songs at 1080p took 300, half
/// of it for graphics. An imitation with 600 and 120 ran out too.
const MILKDROP_MB: AtStart = AtStart {
    programs: 450,
    graphics: 250,
};

/// Whether projectM (MilkDrop) fits beside a song, from the memory of the
/// computer in MB and what was free as the game started. Not measured on
/// Windows.
pub fn fits_milkdrop(total_mb: Option<u64>, start: Option<AtStart>) -> bool {
    let need = MILKDROP_MB;
    cfg!(windows)
        || !is_little(total_mb)
        || start.is_some_and(|s| s.programs >= need.programs && s.graphics >= need.graphics)
}

/// What was free as the game started. Nothing on Windows.
pub fn free_at_start() -> Option<AtStart> {
    static START: std::sync::OnceLock<Option<AtStart>> = std::sync::OnceLock::new();
    *START.get_or_init(|| parse_start(&std::fs::read_to_string("/proc/meminfo").ok()?))
}

fn parse_start(meminfo: &str) -> Option<AtStart> {
    Some(AtStart {
        programs: meminfo_kb(meminfo, "MemAvailable:")? / 1024,
        graphics: parse_free(meminfo)?,
    })
}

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
/// has little, its songs could play videos and nobody has answered yet. Never
/// where projectM doesn't fit: the built-in lines are no good swap for a video.
pub fn due(
    store: &ConfigStore,
    total_mb: Option<u64>,
    start: Option<AtStart>,
    can_play_videos: bool,
) -> Option<u64> {
    let mb = total_mb.filter(|mb| *mb > 0 && *mb < ASK_MB)?;
    let videos = store.settings().video.song_background != SongBackground::VisualizerOnly
        && store.machine().video.quality == Quality::High
        && can_play_videos;
    if !videos || !fits_milkdrop(total_mb, start) {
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

#[cfg(any(windows, target_os = "macos"))]
fn free_mb() -> Option<u64> {
    // Windows and macOS make room by themselves, in a file on the disk.
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn free_mb() -> Option<u64> {
    parse_free(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// What programs and the graphics driver can still get. Memory kept for the
/// display (CMA, half of a 1 GB Raspberry Pi) counts as free there, but a
/// graphics driver can't have it.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn parse_free(text: &str) -> Option<u64> {
    let free = meminfo_kb(text, "MemAvailable:")?;
    Some(free.saturating_sub(meminfo_kb(text, "CmaFree:").unwrap_or(0)) / 1024)
}

/// One line of `/proc/meminfo`, in kB.
fn meminfo_kb(text: &str, name: &str) -> Option<u64> {
    let rest = text.lines().find_map(|l| l.strip_prefix(name))?;
    rest.split_whitespace().next()?.parse().ok()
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

#[cfg(target_os = "macos")]
fn system_mb() -> Option<u64> {
    let mut bytes = 0u64;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: the name ends in a zero, and `size` is the room in `bytes`.
    let r = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (r == 0).then_some(bytes >> 20)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_mb() -> Option<u64> {
    parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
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
    fn finds_the_program_in_memory() {
        let maps = "\
5500-5600 r--p 00000000 b3:02 77 /game/step craft
Rss: 100 kB
Anonymous:             0 kB
VmFlags: rd mr mw me
5600-5a00 r-xp 00100000 b3:02 77 /game/step craft
Anonymous:             0 kB
5a00-5b00 r--p 00500000 b3:02 77 /game/step craft
Anonymous:           256 kB
5b00-5c00 rw-p 00600000 b3:02 77 /game/step craft
Anonymous:             0 kB
6000-6800 rw-p 00000000 00:00 0
Anonymous:             0 kB
7000-7100 r--p 00000000 b3:02 78 /usr/lib/libc.so.6
Anonymous:             0 kB
7100-7300 r-xp 00100000 b3:02 78 /usr/lib/libc.so.6
Anonymous:             0 kB
7300-7400 r-xp 00100000 b3:02 79 /usr/lib/changed.so
Anonymous:             4 kB
7f00-7f10 r-xp 00000000 00:00 0 [vdso]
Anonymous:             0 kB
";
        assert_eq!(
            program_parts(maps, "/game/step craft"),
            [(0x5500, 0x100), (0x5600, 0x400), (0x7100, 0x200)]
        );
        // This program finds itself.
        #[cfg(target_os = "linux")]
        {
            let own = std::env::current_exe().unwrap();
            let maps = std::fs::read_to_string("/proc/self/smaps").unwrap();
            assert!(program_parts(&maps, &own.to_string_lossy()).len() >= 2);
        }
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
        let asked = cfg!(windows).then_some(1);
        assert_eq!(due(&s, Some(700), None, true), asked);
        assert_eq!(due(&s, Some(3800), None, true), None);
        // A Raspberry Pi with 1 GB plays videos well.
        #[cfg(not(windows))]
        assert_eq!(due(&s, Some(906), None, true), None);
        assert_eq!(due(&s, None, None, true), None);
        // No FFmpeg: there are no videos to do without.
        assert_eq!(due(&s, Some(700), None, false), None);
    }

    #[test]
    fn milkdrop_needs_room_as_the_game_starts() {
        let fits = |programs, graphics| {
            let start = AtStart { programs, graphics };
            fits_milkdrop(Some(906), Some(start))
        };
        // A Raspberry Pi with 1 GB: beside Batocera's menu, without it, and
        // where the graphics driver gets little of what is free.
        assert_eq!(fits(306, 290), cfg!(windows));
        assert!(fits(607, 444));
        assert!(fits(621, 303));
        assert_eq!(fits(598, 118), cfg!(windows));
        assert_eq!(fits_milkdrop(Some(906), None), cfg!(windows));
        assert!(fits_milkdrop(Some(1900), None));
        assert!(fits_milkdrop(None, None));
        let pi = "MemTotal: 927916 kB\nMemAvailable: 622516 kB\nCmaFree: 167508 kB\n";
        let start = AtStart {
            programs: 607,
            graphics: 444,
        };
        assert_eq!(parse_start(pi), Some(start));
        #[cfg(target_os = "linux")]
        assert!(free_at_start().is_some_and(|s| s.programs > 0));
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
        assert_eq!(due(&s, Some(700), None, true), None);
    }

    #[test]
    fn no_keeps_the_setting_and_is_asked_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(dir.path());
        let before = s.settings().video.song_background;
        answer(&mut s, 1, false);
        assert_eq!(s.settings().video.song_background, before);
        assert_eq!(due(&s, Some(700), None, true), None);
    }

    #[test]
    fn nothing_to_ask_without_videos() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(dir.path());
        s.set("settings.video.song_background", json!("visualizer_only"))
            .unwrap();
        assert_eq!(due(&s, Some(700), None, true), None);
        s.set("settings.video.song_background", json!("videos_or_images"))
            .unwrap();
        s.set("settings.video.quality", json!("low")).unwrap();
        assert_eq!(due(&s, Some(700), None, true), None);
    }
}
