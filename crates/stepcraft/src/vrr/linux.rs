//! Variable refresh on Linux: the kernel knows whether the display can do it
//! (`vrr_capable` of the connector) and whether the desktop has switched it on
//! for what is shown now (`VRR_ENABLED` of the display controller). Anybody
//! who may use the graphics card can read both.
//!
//! NVIDIA's own driver under X11 doesn't use these, so there it stays unknown
//! or not in use.

use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;

use super::Answer;

/// The graphics cards are looked up at each question: a cable may have moved.
#[derive(Debug)]
pub struct Driver;

impl Driver {
    pub fn open() -> Self {
        Driver
    }

    /// About the displays that run at `hz`, or all of them.
    pub fn ask(&mut self, hz: Option<f32>) -> Answer {
        let mut shown = Vec::new();
        let mut cards = 0;
        let mut why = "no graphics card to ask".to_string();
        for i in 0..16 {
            let path = format!("/dev/dri/card{i}");
            match OpenOptions::new().read(true).write(true).open(&path) {
                Ok(card) => {
                    cards += 1;
                    shown.extend(displays(&card));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => why = format!("{path}: {e}"),
            }
        }
        if cards == 0 {
            return Answer::unknown(why);
        }
        answer(&shown, hz)
    }
}

/// A display that shows something.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    hz: f32,
    capable: bool,
    enabled: bool,
}

fn answer(all: &[Shown], hz: Option<f32>) -> Answer {
    let same = |s: &&Shown| hz.is_some_and(|hz| (s.hz - hz).abs() < 1.0);
    let mut here: Vec<_> = all.iter().filter(same).collect();
    if here.is_empty() {
        here = all.iter().collect();
    }
    let on = here.iter().filter(|s| s.capable && s.enabled).count();
    if here.is_empty() {
        Answer::unknown("the graphics driver names no display")
    } else if on == here.len() {
        Answer::new(Some(true), "the desktop switched it on")
    } else if on > 0 {
        Answer::unknown("only on one of the displays")
    } else if here.iter().any(|s| s.capable) {
        Answer::new(Some(false), "possible, but not switched on for this window")
    } else {
        Answer::new(Some(false), "not possible on this display")
    }
}

// From the kernel's drm.h and drm_mode.h, whose layout never changes.

#[repr(C)]
#[derive(Default)]
struct CardRes {
    fbs: u64,
    crtcs: u64,
    connectors: u64,
    encoders: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    size: [u32; 4],
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct ModeInfo {
    clock: u32,
    /// hdisplay, hsync_start, hsync_end, htotal, hskew, then the same for v.
    h: [u16; 5],
    v: [u16; 5],
    refresh: u32,
    flags: u32,
    kind: u32,
    name: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
struct Crtc {
    connectors: u64,
    count_connectors: u32,
    id: u32,
    fb: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: ModeInfo,
}

#[repr(C)]
#[derive(Default)]
struct Connector {
    encoders: u64,
    modes: u64,
    props: u64,
    prop_values: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder: u32,
    id: u32,
    kind: u32,
    kind_id: u32,
    connection: u32,
    mm: [u32; 2],
    subpixel: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct Encoder {
    id: u32,
    kind: u32,
    crtc: u32,
    possible: [u32; 2],
}

#[repr(C)]
#[derive(Default)]
struct ObjectProps {
    props: u64,
    values: u64,
    count: u32,
    id: u32,
    kind: u32,
}

#[repr(C)]
#[derive(Default)]
struct Property {
    values: u64,
    enums: u64,
    id: u32,
    flags: u32,
    name: [u8; 32],
    count_values: u32,
    count_enums: u32,
}

const CRTC: u32 = 0xcccc_cccc;
const CONNECTOR: u32 = 0xc0c0_c0c0;
const CONNECTED: u32 = 1;

/// Asks the kernel; `data` is one of the structs above, as `nr` wants it.
fn call<T>(card: &File, nr: u32, data: &mut T) -> Option<()> {
    // _IOWR('d', nr, T)
    let request = 3 << 30 | (std::mem::size_of::<T>() as u32) << 16 | 0x64 << 8 | nr;
    // SAFETY: the kernel reads and writes `size_of::<T>()` bytes there, and
    // the lists that `data` points to, whose lengths it is told.
    let r = unsafe { libc::ioctl(card.as_raw_fd(), request as _, std::ptr::from_mut(data)) };
    (r == 0).then_some(())
}

fn displays(card: &File) -> Vec<Shown> {
    // Whoever opens a card first owns the display. That is the desktop, but
    // in case it isn't there yet, give that right back (fails otherwise).
    // SAFETY: _IO('d', 0x1f) takes nothing.
    unsafe { libc::ioctl(card.as_raw_fd(), 0x641f as _, 0) };
    let connectors = connectors(card).unwrap_or_default();
    connectors
        .into_iter()
        .filter_map(|id| shown(card, id))
        .collect()
}

fn connectors(card: &File) -> Option<Vec<u32>> {
    let mut res = CardRes::default();
    call(card, 0xa0, &mut res)?;
    let mut ids = vec![0u32; res.count_connectors as usize];
    let mut res = CardRes {
        connectors: ids.as_mut_ptr() as u64,
        count_connectors: res.count_connectors,
        ..CardRes::default()
    };
    call(card, 0xa0, &mut res)?;
    // There may be fewer by now, or more, which are left out.
    ids.truncate(res.count_connectors as usize);
    Some(ids)
}

/// What the display on this connector shows, if there is one.
fn shown(card: &File, id: u32) -> Option<Shown> {
    let mut mode = ModeInfo::default();
    let mut c = Connector {
        id,
        // Asking for no modes at all can make the kernel look at the cable.
        modes: std::ptr::from_mut(&mut mode) as u64,
        count_modes: 1,
        ..Connector::default()
    };
    call(card, 0xa7, &mut c)?;
    if c.connection != CONNECTED || c.encoder == 0 {
        return None;
    }
    let mut e = Encoder {
        id: c.encoder,
        ..Encoder::default()
    };
    call(card, 0xa6, &mut e)?;
    let mut crtc = Crtc {
        id: e.crtc,
        ..Crtc::default()
    };
    call(card, 0xa1, &mut crtc)?;
    if crtc.mode_valid == 0 {
        return None;
    }
    Some(Shown {
        hz: refresh(&crtc.mode),
        capable: property(card, id, CONNECTOR, "vrr_capable") == Some(1),
        enabled: property(card, e.crtc, CRTC, "VRR_ENABLED") == Some(1),
    })
}

fn refresh(m: &ModeInfo) -> f32 {
    let pixels = f32::from(m.h[3]) * f32::from(m.v[3]);
    if pixels > 0.0 {
        m.clock as f32 * 1000.0 / pixels
    } else {
        m.refresh as f32
    }
}

fn property(card: &File, id: u32, kind: u32, name: &str) -> Option<u64> {
    let ask = |props: &mut [u32], values: &mut [u64]| {
        let mut o = ObjectProps {
            props: props.as_mut_ptr() as u64,
            values: values.as_mut_ptr() as u64,
            count: props.len() as u32,
            id,
            kind,
        };
        call(card, 0xb9, &mut o).map(|()| o.count as usize)
    };
    let n = ask(&mut [], &mut [])?;
    let (mut props, mut values) = (vec![0u32; n], vec![0u64; n]);
    ask(&mut props, &mut values)?;
    props.iter().zip(values).find_map(|(prop, value)| {
        let mut p = Property {
            id: *prop,
            ..Property::default()
        };
        call(card, 0xaa, &mut p)?;
        let len = p.name.iter().position(|b| *b == 0)?;
        (&p.name[..len] == name.as_bytes()).then_some(value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    /// As in the kernel's headers: the size is part of each request.
    #[test]
    fn the_structs_have_the_kernels_sizes() {
        assert_eq!(size_of::<CardRes>(), 64);
        assert_eq!(size_of::<ModeInfo>(), 68);
        assert_eq!(size_of::<Crtc>(), 104);
        assert_eq!(size_of::<Connector>(), 80);
        assert_eq!(size_of::<Encoder>(), 20);
        assert_eq!(size_of::<ObjectProps>(), 32);
        assert_eq!(size_of::<Property>(), 64);
    }

    #[test]
    fn the_display_the_game_is_on_counts() {
        let s = |hz, capable, enabled| Shown {
            hz,
            capable,
            enabled,
        };
        let (follows, plain) = (s(143.97, true, true), s(59.95, false, false));
        let on = |all: &[Shown], hz| answer(all, hz).on;
        assert_eq!(on(&[follows, plain], Some(144.0)), Some(true));
        assert_eq!(on(&[follows, plain], Some(60.0)), Some(false));
        // Which one it is on can't be told.
        assert_eq!(on(&[follows, plain], None), None);
        assert_eq!(on(&[follows], Some(75.0)), Some(true));
        assert_eq!(on(&[s(144.0, true, false)], Some(144.0)), Some(false));
        // Switched on, but the display can't.
        assert_eq!(on(&[s(60.0, false, true)], Some(60.0)), Some(false));
        assert_eq!(on(&[], Some(60.0)), None);
    }
}
