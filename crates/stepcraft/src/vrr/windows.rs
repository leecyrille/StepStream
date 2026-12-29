//! Variable refresh on Windows: only the graphics driver knows. Direct3D's
//! "allow tearing" says that Windows could do it, nothing about the display.
//!
//! NVIDIA's NVAPI answers it (`nvapi64.dll`, part of the driver). The numbers
//! and the struct are from NVIDIA's nvapi.h and nvapi_interface.h (MIT).
//! AMD's and Intel's drivers aren't asked: AMD's library (ADLX) says whether
//! FreeSync is switched on, not whether it is in use, and there was no such
//! card to try it on (Dec 2026).

use std::ffi::{c_char, c_void};
use std::fmt;

use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use super::Answer;

type QueryInterface = unsafe extern "C" fn(u32) -> *const c_void;
type Initialize = unsafe extern "C" fn() -> i32;
type DisplayIdByName = unsafe extern "C" fn(*const c_char, *mut u32) -> i32;
type GetVrrInfo = unsafe extern "C" fn(u32, *mut VrrInfo) -> i32;

const INITIALIZE: u32 = 0x0150_e828;
const DISPLAY_ID_BY_NAME: u32 = 0xae45_7190;
const GET_VRR_INFO: u32 = 0xdf8f_da57;

/// `NV_GET_VRR_INFO_V1`.
#[repr(C)]
#[derive(Default)]
struct VrrInfo {
    version: u32,
    flags: u32,
    reserved: [u32; 4],
}

/// `NV_GET_VRR_INFO_VER1`: the struct's size and version.
const VRR_INFO_VERSION: u32 = std::mem::size_of::<VrrInfo>() as u32 | 1 << 16;

// The bits of `flags`. On Lee's PC (G-SYNC on, desktop, Dec 2026): possible and
// display mode are set, enabled and requested aren't.
const ENABLED: u32 = 1;
const POSSIBLE: u32 = 1 << 1;
const REQUESTED: u32 = 1 << 2;
const DISPLAY_MODE: u32 = 1 << 4;

pub struct Driver(Result<Nvidia, String>);

struct Nvidia {
    display_id: DisplayIdByName,
    vrr_info: GetVrrInfo,
}

impl fmt::Debug for Driver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Driver").field(&self.0.is_ok()).finish()
    }
}

impl Driver {
    /// Finds the driver's library. Fine if there is none.
    pub fn open() -> Self {
        Driver(Nvidia::open())
    }

    /// About the display that the window in front is on.
    pub fn ask(&mut self, _: Option<f32>) -> Answer {
        match &self.0 {
            Ok(n) => match n.flags() {
                Ok(flags) => answer(flags),
                Err(e) => Answer::unknown(e),
            },
            Err(e) => Answer::unknown(e),
        }
    }
}

impl Nvidia {
    fn open() -> Result<Self, String> {
        // SAFETY: a library of the graphics driver, from Windows' own folder
        // only. It is never unloaded, so its functions stay valid.
        unsafe {
            let lib = Library::load_with_flags("nvapi64.dll", LOAD_LIBRARY_SEARCH_SYSTEM32)
                .map_err(|_| "no NVIDIA driver".to_string())?;
            let query: QueryInterface = *lib
                .get(b"nvapi_QueryInterface\0")
                .map_err(|e| format!("NVIDIA: {e}"))?;
            std::mem::forget(lib);
            let find = |id: u32| {
                let f = query(id);
                (!f.is_null())
                    .then_some(f)
                    .ok_or_else(|| format!("NVIDIA: this driver has no {id:#x}"))
            };
            let initialize = std::mem::transmute::<*const c_void, Initialize>(find(INITIALIZE)?);
            let display_id =
                std::mem::transmute::<*const c_void, DisplayIdByName>(find(DISPLAY_ID_BY_NAME)?);
            let vrr_info = std::mem::transmute::<*const c_void, GetVrrInfo>(find(GET_VRR_INFO)?);
            match initialize() {
                0 => Ok(Nvidia {
                    display_id,
                    vrr_info,
                }),
                e => Err(format!("NVIDIA: error {e}")),
            }
        }
    }

    fn flags(&self) -> Result<u32, String> {
        let name = display_name().ok_or("no display")?;
        let mut id = 0;
        // SAFETY: `name` ends with a zero, and `id` is there to be written.
        let e = unsafe { (self.display_id)(name.as_ptr().cast(), &mut id) };
        if e != 0 {
            // One of another graphics chip.
            return Err(format!("not an NVIDIA display, {e}"));
        }
        let mut info = VrrInfo {
            version: VRR_INFO_VERSION,
            ..VrrInfo::default()
        };
        // SAFETY: the driver checks the size in `version` and writes no more.
        match unsafe { (self.vrr_info)(id, &mut info) } {
            0 => Ok(info.flags),
            e => Err(format!("NVIDIA: error {e}")),
        }
    }
}

/// Windows' name (`\\.\DISPLAY1`, with a zero at the end) of the display that
/// the window in front is on. The driver is only asked while that is the
/// game's; without one it is the main display.
fn display_name() -> Option<Vec<u8>> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: plain calls; `info` says how big it is.
    let ok = unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, (&raw mut info).cast())
    };
    let name = info.szDevice.iter().take_while(|c| **c != 0);
    let mut name: Vec<u8> = name.map(|c| u8::try_from(*c).unwrap_or(b'?')).collect();
    name.push(0);
    (ok != 0 && name.len() > 1).then_some(name)
}

fn answer(flags: u32) -> Answer {
    let on = flags & ENABLED != 0;
    let why = match flags {
        _ if on => "G-SYNC",
        f if f & POSSIBLE == 0 => "NVIDIA: not possible on this display",
        f if f & DISPLAY_MODE == 0 => "G-SYNC is possible and switched off",
        f if f & REQUESTED == 0 => "G-SYNC is switched on, but not for this window",
        _ => "G-SYNC is switched on and asked for",
    };
    Answer::new(Some(on), format!("{why}, {flags:#x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_enabled_counts() {
        // As read on a desktop with G-SYNC switched on.
        let a = answer(0b10010);
        assert_eq!(a.on, Some(false));
        assert!(a.what.contains("not for this window"), "{a:?}");
        assert_eq!(answer(0b10111).on, Some(true));
        assert_eq!(answer(0).on, Some(false));
        assert_eq!(VRR_INFO_VERSION, 0x10018);
    }
}
