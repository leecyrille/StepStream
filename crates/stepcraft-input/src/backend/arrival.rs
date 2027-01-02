//! Lets the controller thread ([`super::poller`]) sleep until a controller
//! has something to say (cfg(windows)).
//!
//! Windows hands every report of a game controller to Raw Input as it
//! arrives: dance pads and other DirectInput devices, and XInput controllers
//! through their `IG_` HID face. Nothing is read from those packets here. They
//! only wake the thread, which then lets SDL read the controllers as always,
//! so bindings, device names and mappings don't depend on this.
//!
//! A process has one Raw Input registration per kind of device, and
//! [`super::rawhid`] needs the same ones: only one of the two may run.

use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
    TIMER_ALL_ACCESS,
};
use windows_sys::Win32::UI::Input::{
    RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW,
    HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_INPUT,
};

/// HID usage page "generic desktop" and its game controllers.
const GENERIC: u16 = 1;
const JOYSTICK: u16 = 4;
const GAMEPAD: u16 = 5;
/// Packets taken off the queue at a time, so a controller that never stops
/// talking can't keep the thread from reading.
const BATCH: usize = 64;

/// A hidden window that gets the controllers' packets, and a timer. Belongs
/// to the thread that made it.
pub struct Arrivals {
    hwnd: HWND,
    timer: HANDLE,
    listening: bool,
}

impl Arrivals {
    pub fn new() -> Result<Self, String> {
        let class: Vec<u16> = "Message".encode_utf16().chain(Some(0)).collect();
        // SAFETY: plain Win32 calls; the class name is NUL-terminated and
        // outlives the call. Window and timer are used by this thread only
        // and freed in `drop`.
        unsafe {
            let timer = CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            );
            if timer.is_null() {
                return Err("no high resolution timer".into()); // before Windows 10 1803
            }
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if hwnd.is_null() {
                CloseHandle(timer);
                return Err("CreateWindowExW failed".into());
            }
            Ok(Arrivals {
                hwnd,
                timer,
                listening: false,
            })
        }
    }

    /// Asks for the controllers' packets, or stops asking. Returns whether
    /// they come.
    pub fn listen(&mut self, on: bool) -> bool {
        if on != self.listening {
            self.listening = register(self.hwnd, on) && on;
        }
        self.listening
    }

    /// Sleeps until a packet arrives, at most `limit`. True if one did.
    pub fn wait(&mut self, limit: Duration) -> bool {
        // Negative: from now on, in steps of 100 ns.
        let due = -(limit.as_nanos() as i64 / 100).max(1);
        // SAFETY: the timer is ours and `due` outlives the call; the message
        // functions touch only this thread's queue, and dispatching lets the
        // default window procedure free each packet.
        unsafe {
            if SetWaitableTimer(self.timer, &due, 0, None, std::ptr::null(), 0) == 0 {
                std::thread::sleep(limit);
                return false;
            }
            let woke =
                MsgWaitForMultipleObjectsEx(1, &self.timer, 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if woke == WAIT_OBJECT_0 {
                return false;
            }
            let mut packet = false;
            let mut msg: MSG = std::mem::zeroed();
            for _ in 0..BATCH {
                if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                packet |= msg.message == WM_INPUT;
                DispatchMessageW(&msg);
            }
            packet
        }
    }
}

impl Drop for Arrivals {
    fn drop(&mut self) {
        self.listen(false);
        // SAFETY: both were made in `new` by this thread and are still open.
        unsafe {
            DestroyWindow(self.hwnd);
            CloseHandle(self.timer);
        }
    }
}

fn register(hwnd: HWND, on: bool) -> bool {
    let devices = [JOYSTICK, GAMEPAD].map(|usage| RAWINPUTDEVICE {
        usUsagePage: GENERIC,
        usUsage: usage,
        // Also in the background, like SDL's own reading.
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        // Removing wants no window.
        hwndTarget: if on { hwnd } else { std::ptr::null_mut() },
    });
    // SAFETY: a valid array of two entries, with its entry size.
    unsafe {
        RegisterRawInputDevices(
            devices.as_ptr(),
            devices.len() as u32,
            std::mem::size_of::<RAWINPUTDEVICE>() as u32,
        ) != 0
    }
}
