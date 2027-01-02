//! GPU time from the Linux kernel, where OpenGL can't tell.
//!
//! A Raspberry Pi 4's driver answers timer queries with 0, so every preset
//! would look free. Its kernel driver counts the time of each program's work
//! instead, for each opened device on its own, in `/proc/self/fdinfo`
//! (<https://docs.kernel.org/gpu/drm-usage-stats.html>). OpenGL opens the GPU
//! for itself, so its count is projectM's alone, without the game's own
//! drawing.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// Frames between two looks at the count.
const EVERY: u32 = 10;

/// What one `fdinfo` file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Usage {
    client: u64,
    /// Time spent drawing so far.
    ns: u64,
}

/// `None` unless it is a GPU whose driver counts its drawing.
fn parse(text: &str) -> Option<Usage> {
    let (mut client, mut ns) = (None, None);
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let number = || value.split_whitespace().next()?.parse::<u64>().ok();
        match key {
            "drm-client-id" => client = number(),
            // The rest (binning, copies) runs beside it.
            "drm-engine-render" => ns = number(),
            _ => {}
        }
    }
    Some(Usage {
        client: client?,
        ns: ns?,
    })
}

/// The GPU connections this process has open, each with one of its files.
#[derive(Debug, Clone, Default)]
pub struct Clients(BTreeMap<u64, PathBuf>);

impl Clients {
    pub fn now() -> Self {
        let Ok(dir) = std::fs::read_dir("/proc/self/fdinfo") else {
            return Self::default();
        };
        Clients(
            dir.flatten()
                .filter_map(|e| {
                    let usage = parse(&std::fs::read_to_string(e.path()).ok()?)?;
                    Some((usage.client, e.path()))
                })
                .collect(),
        )
    }

    /// The one opened since `before`, if it is just one.
    pub fn new_since(&self, before: &Clients) -> Option<PathBuf> {
        let mut new = self.0.iter().filter(|(id, _)| !before.0.contains_key(id));
        let (_, path) = new.next()?;
        new.next().is_none().then(|| path.clone())
    }
}

/// Times projectM's frames by the kernel's count.
pub struct DrmClock {
    path: PathBuf,
    /// The preset being timed, the count when that began, and its frames.
    from: Option<(usize, u64)>,
    frames: u32,
}

impl DrmClock {
    pub fn new(path: PathBuf) -> Self {
        DrmClock {
            path,
            from: None,
            frames: 0,
        }
    }

    fn ns(&self) -> Option<u64> {
        Some(parse(&std::fs::read_to_string(&self.path).ok()?)?.ns)
    }

    /// All the time so far, ms.
    pub fn ms(&self) -> Option<f64> {
        self.ns().map(|ns| ns as f64 / 1.0e6)
    }

    /// Starts over: what is drawn from here on costs something else.
    pub fn reset(&mut self) {
        self.from = None;
    }

    /// A frame of `preset` went to the GPU. Every few frames `out` gets what
    /// they took on average, once for each of them.
    pub fn frame(&mut self, preset: usize, out: &mut Vec<(usize, f32)>) {
        if let Some((_, start)) = self.from.filter(|(p, _)| *p == preset) {
            self.frames += 1;
            if self.frames < EVERY {
                return;
            }
            let Some(now) = self.ns() else {
                return;
            };
            let ms = now.saturating_sub(start) as f32 / 1.0e6 / self.frames as f32;
            out.extend((0..self.frames).map(|_| (preset, ms)));
            self.from = Some((preset, now));
        } else {
            self.from = self.ns().map(|ns| (preset, ns));
        }
        self.frames = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PI: &str = "pos:\t0\nflags:\t02100002\ndrm-driver:\tv3d\ndrm-client-id:\t12\n\
        drm-engine-bin: \t1005 ns\nv3d-jobs-bin: \t3 jobs\ndrm-engine-render: \t2000000 ns\n";

    #[test]
    fn reads_the_drivers_count() {
        assert_eq!(
            parse(PI),
            Some(Usage {
                client: 12,
                ns: 2_000_000
            })
        );
        assert_eq!(parse("pos:\t0\nflags:\t02\n"), None);
    }

    #[test]
    fn finds_the_one_opened_since() {
        let clients = |ids: &[u64]| {
            Clients(
                ids.iter()
                    .map(|i| (*i, PathBuf::from(i.to_string())))
                    .collect(),
            )
        };
        let game = clients(&[3, 4]);
        assert_eq!(clients(&[3, 4, 9]).new_since(&game), Some("9".into()));
        assert_eq!(clients(&[3, 4]).new_since(&game), None);
        // Which of them draws isn't known.
        assert_eq!(clients(&[3, 4, 9, 10]).new_since(&game), None);
    }

    #[test]
    fn a_frames_time_is_the_average_of_a_few() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("7");
        let count = |ms: u64| {
            let text = format!(
                "drm-client-id: 1\ndrm-engine-render: {} ns\n",
                ms * 1_000_000
            );
            std::fs::write(&file, text).unwrap();
        };
        count(100);
        let mut clock = DrmClock::new(file.clone());
        let mut out = Vec::new();
        clock.frame(5, &mut out);
        for _ in 1..EVERY {
            clock.frame(5, &mut out);
        }
        assert!(out.is_empty());
        count(130);
        clock.frame(5, &mut out);
        assert_eq!(out, vec![(5, 3.0); EVERY as usize]);
        // Another preset starts over.
        out.clear();
        count(900);
        clock.frame(6, &mut out);
        assert!(out.is_empty());
    }
}
