//! StepStream as an Android app, tried on Amazon's Fire TV sticks
//! (docs/SPEC.md "Android"). The activity (packaging/android) unpacks the
//! game's files, says where they are in environment variables and has SDL call
//! [`SDL_main`] on a thread of its own.
#![cfg(target_os = "android")]

use std::ffi::{c_char, c_int, CStr, OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

/// The name SDL's activity looks for.
///
/// # Safety
/// `argv` holds `argc` strings, as for C's `main`.
#[no_mangle]
pub unsafe extern "C" fn SDL_main(argc: c_int, argv: *const *const c_char) -> c_int {
    let args: Vec<OsString> = (0..usize::try_from(argc).unwrap_or(0))
        // SAFETY: see above.
        .map(|i| unsafe { CStr::from_ptr(*argv.add(i)) })
        .map(|a| OsStr::from_bytes(a.to_bytes()).to_owned())
        .collect();
    show_what_is_printed();
    give_sound_the_app();
    match stepcraft::run_with(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e:#}");
            1
        }
    }
}

/// The sound library looks the outputs up through Java and needs the app's
/// virtual machine and activity for that.
fn give_sound_the_app() {
    use sdl3::sys::system::{SDL_GetAndroidActivity, SDL_GetAndroidJNIEnv};
    // Its number in JNIEnv's table, from the JNI specification:
    // `jint GetJavaVM(JNIEnv *env, JavaVM **vm)`.
    const GET_JAVA_VM: usize = 219;
    type GetJavaVm =
        unsafe extern "system" fn(*mut std::ffi::c_void, *mut *mut std::ffi::c_void) -> c_int;
    // SAFETY: SDL gives this thread's JNIEnv, a pointer to the table of its
    // functions. The activity is a local reference that stays valid: this is
    // the thread's outermost Java call, and it lasts as long as the game.
    unsafe {
        let env = SDL_GetAndroidJNIEnv();
        let activity = SDL_GetAndroidActivity();
        if env.is_null() || activity.is_null() {
            return;
        }
        let table = *env.cast::<*const GetJavaVm>();
        let mut vm = std::ptr::null_mut();
        if (*table.add(GET_JAVA_VM))(env, &mut vm) == 0 && !vm.is_null() {
            ndk_context::initialize_android_context(vm, activity.cast());
        }
    }
}

/// Android throws away what a program prints; `adb logcat -s StepStream` shows
/// it. The game's log file has most of it too, but not what goes wrong before.
fn show_what_is_printed() {
    use std::io::{BufRead, BufReader};
    use std::os::fd::AsRawFd;

    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    const INFO: c_int = 4;

    let Ok((reader, writer)) = std::io::pipe() else {
        return;
    };
    for to in [libc::STDOUT_FILENO, libc::STDERR_FILENO] {
        // SAFETY: both are open; the copy lives on without `writer`.
        unsafe { libc::dup2(writer.as_raw_fd(), to) };
    }
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            if let Ok(line) = std::ffi::CString::new(line) {
                // SAFETY: two strings that end in a zero.
                unsafe { __android_log_write(INFO, c"StepStream".as_ptr(), line.as_ptr()) };
            }
        }
    });
}
