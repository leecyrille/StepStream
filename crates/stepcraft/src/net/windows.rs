//! Network folders on Windows: `\\computer\share` opens like any folder, and
//! Windows keeps the sign-in itself (Credential Manager), encrypted for this
//! account. The game stores no password.

use std::net::IpAddr;
use std::path::{Path, PathBuf, Prefix};

use stepcraft_config::netpath::Address;
use windows_sys::Win32::Foundation as w;
use windows_sys::Win32::NetworkManagement::NetManagement::NetApiBufferFree;
use windows_sys::Win32::NetworkManagement::WNet::{
    WNetAddConnection2W, WNetGetConnectionW, CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK,
};
use windows_sys::Win32::Security::Credentials::{
    CredDeleteW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_DOMAIN_PASSWORD,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, NetShareEnum, SHARE_INFO_1,
};
use windows_sys::Win32::System::WindowsProgramming::{
    DRIVE_CDROM, DRIVE_FIXED, DRIVE_REMOTE, DRIVE_REMOVABLE,
};

use super::{Drive, Fail, Share, SignIn};

/// Zero-terminated UTF-16.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Text up to the first zero.
fn text(b: &[u16]) -> String {
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..n])
}

fn drive_type(letter: u8) -> u32 {
    let root = wide(&format!("{}:\\", letter as char));
    // SAFETY: `root` is zero-terminated and outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) }
}

/// A folder on another computer: `\\server\share` or a mapped drive. Asks
/// Windows' own list, never the other computer.
pub fn is_network(path: &Path) -> bool {
    match path.components().next() {
        Some(std::path::Component::Prefix(p)) => match p.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => drive_type(d) == DRIVE_REMOTE,
            _ => false,
        },
        _ => false,
    }
}

/// Drive letters. Names of network drives come from Windows' list, so one
/// whose computer is off costs no time.
pub fn drives() -> Vec<Drive> {
    // SAFETY: no arguments.
    let bits = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| bits & (1 << i) != 0)
        .filter_map(|i| {
            let letter = b'A' + i;
            let name = format!("{}:", letter as char);
            let kind = drive_type(letter);
            let label = match kind {
                DRIVE_REMOTE => match remote_name(&name) {
                    Some(r) => format!("{r} ({name})"),
                    None => format!("Network drive ({name})"),
                },
                DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM => match volume_name(&name) {
                    Ok(v) if !v.is_empty() => format!("{v} ({name})"),
                    Ok(_) if kind == DRIVE_FIXED => format!("Local disk ({name})"),
                    Ok(_) => format!("Drive ({name})"),
                    // An empty card reader or disc drive.
                    Err(()) => return None,
                },
                _ => return None,
            };
            Some(Drive {
                label,
                dir: PathBuf::from(format!("{name}\\")),
                network: kind == DRIVE_REMOTE,
            })
        })
        .collect()
}

fn volume_name(drive: &str) -> Result<String, ()> {
    let root = wide(&format!("{drive}\\"));
    let mut buf = [0u16; 261];
    // SAFETY: `root` is zero-terminated, `buf` is as long as said, and the
    // unwanted outputs may be null.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 {
        Ok(text(&buf))
    } else {
        Err(())
    }
}

/// `\\server\share` behind a mapped drive.
fn remote_name(drive: &str) -> Option<String> {
    let d = wide(drive);
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `d` is zero-terminated and `len` holds `buf`'s length.
    let e = unsafe { WNetGetConnectionW(d.as_ptr(), buf.as_mut_ptr(), &mut len) };
    // ERROR_CONNECTION_UNAVAIL: remembered, not connected now; the name is given.
    (e == 0 || e == w::ERROR_CONNECTION_UNAVAIL)
        .then(|| text(&buf))
        .filter(|s| !s.is_empty())
}

fn fail(code: u32) -> Fail {
    match code {
        w::ERROR_ACCESS_DENIED
        | w::ERROR_LOGON_FAILURE
        | w::ERROR_INVALID_PASSWORD
        | w::ERROR_ACCOUNT_RESTRICTION
        | w::ERROR_BAD_USERNAME
        | w::ERROR_SMB_GUEST_LOGON_BLOCKED => Fail::SignIn,
        w::ERROR_BAD_NET_NAME => Fail::NoShare,
        w::ERROR_BAD_NETPATH | w::ERROR_NETNAME_DELETED | w::ERROR_NO_NET_OR_BAD_PATH => {
            Fail::NoComputer
        }
        w::ERROR_SESSION_CREDENTIAL_CONFLICT => Fail::Missing(
            "Windows is still signed in there with another name. Sign out of Windows and back in, then try again",
        ),
        w::ERROR_ACCOUNT_LOCKED_OUT => {
            Fail::Other("the account is locked after too many tries".into())
        }
        c => Fail::Other(std::io::Error::from_raw_os_error(c as i32).to_string()),
    }
}

/// Connects without a drive letter, for this Windows session.
fn add_connection(remote: &str, who: Option<&SignIn>) -> Result<(), Fail> {
    let mut remote = wide(remote);
    let who = who.map(|s| (wide(&s.name), wide(&s.password)));
    let res = NETRESOURCEW {
        dwType: RESOURCETYPE_DISK,
        lpRemoteName: remote.as_mut_ptr(),
        ..Default::default()
    };
    let (name, password) = who
        .as_ref()
        .map_or((std::ptr::null(), std::ptr::null()), |(n, p)| {
            (n.as_ptr(), p.as_ptr())
        });
    // SAFETY: every string is zero-terminated and outlives the call; null
    // name and password mean the saved ones or this Windows account.
    match unsafe { WNetAddConnection2W(&res, password, name, CONNECT_TEMPORARY) } {
        0 => Ok(()),
        e => Err(fail(e)),
    }
}

pub fn connect(_: &Path, at: &Address, _: IpAddr) -> Result<(), Fail> {
    match add_connection(&at.root().unc(), None) {
        Err(e @ (Fail::SignIn | Fail::NoShare | Fail::NoComputer)) => Err(e),
        Err(e) => {
            // Opening the folder tells more.
            log::debug!("{}: {e:?}", at.unc());
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

pub fn shares(_: &Path, server: &str, _: IpAddr) -> Result<Vec<Share>, Fail> {
    let name = wide(&format!("\\\\{server}"));
    let mut out = Vec::new();
    let mut resume = 0u32;
    loop {
        let mut buf: *mut u8 = std::ptr::null_mut();
        let (mut read, mut total) = (0u32, 0u32);
        // SAFETY: `name` is zero-terminated; Windows allocates `buf`, which
        // holds `read` SHARE_INFO_1 and is freed below.
        let e = unsafe {
            NetShareEnum(
                name.as_ptr(),
                1,
                &mut buf,
                u32::MAX,
                &mut read,
                &mut total,
                &mut resume,
            )
        };
        if !buf.is_null() {
            if e == 0 || e == w::ERROR_MORE_DATA {
                // SAFETY: as above; the strings inside point into `buf` or are
                // zero-terminated strings that live as long.
                let list = unsafe {
                    std::slice::from_raw_parts(buf.cast::<SHARE_INFO_1>(), read as usize)
                };
                for s in list.iter().filter(|s| s.shi1_type & 0xffff == 0) {
                    out.push(Share {
                        name: from_ptr(s.shi1_netname),
                        comment: from_ptr(s.shi1_remark),
                    });
                }
            }
            // SAFETY: allocated by NetShareEnum, freed once.
            unsafe { NetApiBufferFree(buf.cast()) };
        }
        match e {
            0 => return Ok(out),
            w::ERROR_MORE_DATA if read > 0 => {}
            e => return Err(fail(e)),
        }
    }
}

fn from_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a zero-terminated string from Windows.
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

pub fn sign_in(_: &Path, at: &Address, _: IpAddr, who: Option<&SignIn>) -> Result<(), Fail> {
    let share = if at.share.is_empty() {
        format!("\\\\{}\\IPC$", at.server)
    } else {
        at.root().unc()
    };
    let mut target = wide(&at.server);
    let Some(who) = who else {
        // SAFETY: zero-terminated; a sign-in that isn't there is fine.
        unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_DOMAIN_PASSWORD, 0) };
        return add_connection(&share, None);
    };
    add_connection(&share, Some(who))?;
    // "Remember my credentials", as Explorer does it.
    let mut name = wide(&who.name);
    let mut password: Vec<u16> = who.password.encode_utf16().collect();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_DOMAIN_PASSWORD,
        TargetName: target.as_mut_ptr(),
        UserName: name.as_mut_ptr(),
        CredentialBlob: password.as_mut_ptr().cast(),
        CredentialBlobSize: (password.len() * 2) as u32,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: every pointer in `cred` outlives the call and has the length said.
    if unsafe { CredWriteW(&cred, 0) } == 0 {
        log::warn!(
            "Windows didn't keep the sign-in for {}: {}",
            at.server,
            std::io::Error::last_os_error()
        );
    }
    Ok(())
}
