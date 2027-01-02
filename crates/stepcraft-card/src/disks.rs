//! Cards that are plugged in, and writing to a whole one.

/// A card or USB stick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    /// Windows' number for it.
    pub number: u32,
    pub size: u64,
    /// "Generic SD Card Reader".
    pub model: String,
    /// "E: HOLIDAY", for each of its drives.
    pub drives: Vec<String>,
}

impl Disk {
    /// How it is called in the list: "32 GB, E: HOLIDAY (Generic Reader)".
    pub fn name(&self) -> String {
        let mut name = self.short_name();
        if !self.model.is_empty() {
            name.push_str(&format!(" ({})", self.model));
        }
        name
    }

    /// "32 GB, E: HOLIDAY".
    pub fn short_name(&self) -> String {
        let gb = self.size as f64 / 1e9;
        let size = if gb < 1.0 {
            format!("{:.0} MB", gb * 1000.0)
        } else {
            format!("{gb:.0} GB")
        };
        let mut name = size;
        if !self.drives.is_empty() {
            name.push_str(&format!(", {}", self.drives.join(", ")));
        }
        name
    }
}

#[cfg(windows)]
pub use self::windows::{home_wifi, list, region, Card};

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::ptr::{null, null_mut};

    use anyhow::{anyhow, bail, ensure, Context, Result};
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    use windows_sys::Win32::Storage::FileSystem::{
        BusTypeMmc, BusTypeSd, BusTypeUsb, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose,
        GetVolumeInformationW, GetVolumePathNamesForVolumeNameW, FILE_FLAG_NO_BUFFERING,
        FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    use windows_sys::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceProperty, FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME,
        GET_LENGTH_INFORMATION, IOCTL_DISK_DELETE_DRIVE_LAYOUT, IOCTL_DISK_GET_LENGTH_INFO,
        IOCTL_DISK_UPDATE_PROPERTIES, IOCTL_STORAGE_EJECT_MEDIA, IOCTL_STORAGE_GET_DEVICE_NUMBER,
        IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER,
        STORAGE_PROPERTY_QUERY,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    use super::Disk;

    /// Bigger ones are backup disks rather than cards.
    const BIGGEST: u64 = 2_100_000_000_000;
    const SMALLEST: u64 = 3_500_000_000;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn narrow(s: &[u16]) -> String {
        String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
    }

    /// Asks a device driver. Returns how many bytes it answered.
    fn ask(file: &File, code: u32, input: &[u8], output: &mut [u8]) -> std::io::Result<usize> {
        let mut got = 0;
        let (from, to) = (
            if input.is_empty() {
                null()
            } else {
                input.as_ptr().cast::<c_void>()
            },
            if output.is_empty() {
                null_mut()
            } else {
                output.as_mut_ptr().cast::<c_void>()
            },
        );
        // SAFETY: both buffers live through the call and come with their length.
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle() as HANDLE,
                code,
                from,
                input.len() as u32,
                to,
                output.len() as u32,
                &mut got,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(got as usize)
    }

    /// An answer that is a plain structure.
    fn ask_for<T: Copy + Default>(file: &File, code: u32) -> std::io::Result<T> {
        let mut out = vec![0u8; size_of::<T>()];
        let got = ask(file, code, &[], &mut out)?;
        if got < size_of::<T>() {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        // SAFETY: only used for the driver's structures of plain numbers.
        Ok(unsafe { out.as_ptr().cast::<T>().read_unaligned() })
    }

    /// Opens without asking for reading or writing, which needs no rights.
    fn look_at(path: &str) -> std::io::Result<File> {
        OpenOptions::new()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(path)
    }

    fn disk_of(volume: &File) -> Option<u32> {
        ask_for::<STORAGE_DEVICE_NUMBER>(volume, IOCTL_STORAGE_GET_DEVICE_NUMBER)
            .ok()
            .map(|n| n.DeviceNumber)
    }

    struct Volume {
        /// `\\?\Volume{...}`, without the slash at the end.
        path: String,
        disk: u32,
    }

    fn volumes() -> Vec<Volume> {
        let mut found = Vec::new();
        let mut name = [0u16; 260];
        // SAFETY: the buffer comes with its length; the handle is closed below.
        let search = unsafe { FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32) };
        if search == INVALID_HANDLE_VALUE {
            return found;
        }
        loop {
            let path = narrow(&name).trim_end_matches('\\').to_string();
            if let Some(disk) = look_at(&path).ok().and_then(|v| disk_of(&v)) {
                found.push(Volume { path, disk });
            }
            // SAFETY: as above.
            if unsafe { FindNextVolumeW(search, name.as_mut_ptr(), name.len() as u32) } == 0 {
                break;
            }
        }
        // SAFETY: the handle from FindFirstVolumeW.
        unsafe { FindVolumeClose(search) };
        found
    }

    impl Volume {
        /// "E: HOLIDAY", if it has a letter.
        fn name(&self) -> Option<String> {
            let root = wide(&format!("{}\\", self.path));
            let (mut names, mut len) = ([0u16; 512], 0);
            // SAFETY: the buffers come with their lengths.
            let ok = unsafe {
                GetVolumePathNamesForVolumeNameW(
                    root.as_ptr(),
                    names.as_mut_ptr(),
                    names.len() as u32,
                    &mut len,
                )
            };
            let letter = narrow(&names).trim_end_matches('\\').to_string();
            if ok == 0 || letter.is_empty() {
                return None;
            }
            let mut label = [0u16; 64];
            // SAFETY: as above; what isn't wanted is null.
            unsafe {
                GetVolumeInformationW(
                    root.as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    0,
                )
            };
            Some(
                format!("{letter} {}", narrow(&label))
                    .trim_end()
                    .to_string(),
            )
        }
    }

    /// The bus, whether the medium can be taken out, and the model.
    fn describe(disk: &File) -> Option<(i32, bool, String)> {
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        // SAFETY: a structure of plain numbers, read as its bytes.
        let query = unsafe {
            std::slice::from_raw_parts(
                (&raw const query).cast::<u8>(),
                size_of::<STORAGE_PROPERTY_QUERY>(),
            )
        };
        let mut out = [0u8; 1024];
        let got = ask(disk, IOCTL_STORAGE_QUERY_PROPERTY, query, &mut out).ok()?;
        if got < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
            return None;
        }
        // SAFETY: the driver filled at least this structure.
        let d = unsafe {
            out.as_ptr()
                .cast::<STORAGE_DEVICE_DESCRIPTOR>()
                .read_unaligned()
        };
        let text = |at: u32| {
            let rest = out.get(at as usize..).filter(|_| at > 0).unwrap_or(&[]);
            let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
            String::from_utf8_lossy(&rest[..end]).trim().to_string()
        };
        let model = format!("{} {}", text(d.VendorIdOffset), text(d.ProductIdOffset));
        Some((d.BusType, d.RemovableMedia, model.trim().to_string()))
    }

    fn size_of_disk(disk: &File) -> Option<u64> {
        ask_for::<GET_LENGTH_INFORMATION>(disk, IOCTL_DISK_GET_LENGTH_INFO)
            .ok()
            .map(|l| l.Length as u64)
    }

    fn read_only(path: &str) -> std::io::Result<File> {
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(path)
    }

    /// SD cards and USB sticks, never the disk that Windows runs from, and no
    /// USB hard disks, whose medium can't be taken out.
    pub fn list() -> Vec<Disk> {
        let windows = std::env::var("SystemDrive").unwrap_or("C:".into());
        let windows = look_at(&format!(r"\\.\{windows}"))
            .ok()
            .and_then(|v| disk_of(&v));
        let volumes = volumes();
        let mut found = Vec::new();
        for number in (0..64).filter(|n| Some(*n) != windows) {
            let Ok(disk) = read_only(&format!(r"\\.\PhysicalDrive{number}")) else {
                continue;
            };
            let Some((bus, removable, model)) = describe(&disk) else {
                continue;
            };
            let card = bus == BusTypeSd || bus == BusTypeMmc || bus == BusTypeUsb && removable;
            // An empty slot of a card reader has no size.
            let Some(size) = size_of_disk(&disk).filter(|s| (SMALLEST..BIGGEST).contains(s)) else {
                continue;
            };
            if card {
                let drives = volumes.iter().filter(|v| v.disk == number);
                found.push(Disk {
                    number,
                    size,
                    model,
                    drives: drives.filter_map(Volume::name).collect(),
                });
            }
        }
        found
    }

    /// A whole card, opened for writing. Its drives stay locked as long as
    /// this lives, so nothing else writes to it.
    pub struct Card {
        disk: File,
        _locked: Vec<File>,
    }

    impl Card {
        /// How big that disk is now.
        pub fn size(number: u32) -> Option<u64> {
            read_only(&format!(r"\\.\PhysicalDrive{number}"))
                .ok()
                .and_then(|d| size_of_disk(&d))
        }

        /// `size` is what the list said: another card in the same reader is
        /// not the one the person picked.
        pub fn open(number: u32, size: u64) -> Result<Self> {
            let path = format!(r"\\.\PhysicalDrive{number}");
            ensure!(
                Self::size(number) == Some(size),
                "This card isn't there any more. Pick it again."
            );
            let mut locked = Vec::new();
            for volume in volumes().iter().filter(|v| v.disk == number) {
                locked.push(lock(&volume.path)?);
            }
            let disk = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH)
                .open(&path)
                .map_err(|e| match e.raw_os_error() {
                    Some(5) => anyhow!("Windows doesn't allow writing to this card. Start this program as administrator."),
                    Some(19) => anyhow!("This card is write-protected. Slide the small switch on its side up."),
                    _ => anyhow!("Windows can't open this card: {e}"),
                })?;
            // Windows forgets the old drives. It fails on a card without any.
            let _ = ask(&disk, IOCTL_DISK_DELETE_DRIVE_LAYOUT, &[], &mut []);
            Ok(Self {
                disk,
                _locked: locked,
            })
        }

        /// Hands the card out of the reader, so that Windows doesn't write
        /// to it again.
        pub fn eject(self) {
            let _ = ask(&self.disk, IOCTL_STORAGE_EJECT_MEDIA, &[], &mut []);
        }

        /// Lets Windows see the new drive, for the test.
        pub fn show(self) {
            let _ = ask(&self.disk, IOCTL_DISK_UPDATE_PROPERTIES, &[], &mut []);
        }
    }

    /// Takes a drive away from Windows for as long as the answer is open.
    fn lock(path: &str) -> Result<File> {
        for n in 0..20 {
            // A handle from before a dismount is of no use after it.
            let volume = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(path)
                .context("Windows can't open the drive on this card")?;
            if ask(&volume, FSCTL_LOCK_VOLUME, &[], &mut []).is_ok() {
                ask(&volume, FSCTL_DISMOUNT_VOLUME, &[], &mut [])?;
                return Ok(volume);
            }
            // Something has a file open there, often only a folder window or a
            // virus scanner. After a while it loses it: the card gets erased anyway.
            if n >= 8 {
                let _ = ask(&volume, FSCTL_DISMOUNT_VOLUME, &[], &mut []);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
        bail!("Another program is using this card. Close its windows and try again.")
    }

    impl Read for Card {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.disk.read(buf)
        }
    }
    impl Write for Card {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.disk.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.disk.sync_all().or(Ok(()))
        }
    }
    impl Seek for Card {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.disk.seek(pos)
        }
    }

    /// The country of this computer's language setting, "CA".
    pub fn region() -> Option<String> {
        let mut name = [0u16; 85];
        // SAFETY: the buffer comes with its length.
        unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
        let name = narrow(&name);
        name.rsplit('-')
            .next()
            .filter(|c| c.len() == 2)
            .map(str::to_uppercase)
    }

    /// The name and password of the Wi-Fi this computer is using, from
    /// Windows' own files of it. They are XML, the same in every language.
    pub fn home_wifi() -> Result<(String, String)> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let netsh = |args: &[&str]| {
            std::process::Command::new(format!(
                r"{}\System32\netsh.exe",
                std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into())
            ))
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        };
        let now = netsh(&["wlan", "show", "interfaces"])?;
        let now = String::from_utf8_lossy(&now.stdout).into_owned();
        let name = now
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(key, _)| key.trim() == "SSID")
            .map(|(_, v)| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .context("This computer isn't on Wi-Fi. Type the name and password in.")?;
        let dir = std::env::temp_dir().join(format!("stepstream-wifi-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let exported = netsh(&[
            "wlan",
            "export",
            "profile",
            &format!("name={name}"),
            "key=clear",
            &format!("folder={}", dir.display()),
        ]);
        let text = std::fs::read_dir(&dir)
            .ok()
            .and_then(|mut d| d.next()?.ok())
            .and_then(|f| std::fs::read_to_string(f.path()).ok());
        // It has the password in it.
        let _ = std::fs::remove_dir_all(&dir);
        exported?;
        let password = text
            .as_deref()
            .and_then(super::key_in_profile)
            .unwrap_or_default();
        Ok((name, password))
    }
}

#[cfg(not(windows))]
pub use self::trial::{home_wifi, list, region, Card};

/// Only Windows has the real thing. Elsewhere the file in
/// `STEPSTREAM_CARD_FILE` plays the card, to try the window.
#[cfg(not(windows))]
mod trial {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Seek, SeekFrom, Write};

    use anyhow::{bail, Context, Result};

    use super::Disk;

    pub fn list() -> Vec<Disk> {
        let file = std::env::var_os("STEPSTREAM_CARD_FILE");
        let size = file
            .and_then(|f| std::fs::metadata(f).ok())
            .map(|m| m.len());
        let disk = |size| Disk {
            number: 1,
            size,
            model: "Generic SD Card Reader".into(),
            drives: vec!["E: HOLIDAY".into()],
        };
        size.map(disk).into_iter().collect()
    }

    pub struct Card(File);

    impl Card {
        pub fn open(_number: u32, _size: u64) -> Result<Self> {
            let path = std::env::var_os("STEPSTREAM_CARD_FILE").context("no card")?;
            Ok(Self(OpenOptions::new().read(true).write(true).open(path)?))
        }

        pub fn eject(self) {}
    }

    impl Read for Card {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }
    impl Write for Card {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }
    impl Seek for Card {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.0.seek(pos)
        }
    }

    pub fn region() -> Option<String> {
        Some("CA".into())
    }

    pub fn home_wifi() -> Result<(String, String)> {
        bail!("This works on Windows only.")
    }
}

/// The password in a Wi-Fi profile that Windows wrote.
#[cfg_attr(not(windows), allow(dead_code))]
fn key_in_profile(xml: &str) -> Option<String> {
    let key = xml
        .split_once("<keyMaterial>")?
        .1
        .split_once("</keyMaterial>")?
        .0;
    Some(
        key.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_passwords() {
        let disk = Disk {
            number: 2,
            size: 31_914_983_424,
            model: "Generic Reader".into(),
            drives: vec!["E: HOLIDAY".into()],
        };
        assert_eq!(disk.name(), "32 GB, E: HOLIDAY (Generic Reader)");
        let xml = "<sharedKey><keyMaterial>a&lt;b&amp;lt;</keyMaterial></sharedKey>";
        assert_eq!(key_in_profile(xml).as_deref(), Some("a<b&lt;"));
        assert_eq!(key_in_profile("<open/>"), None);
    }
}
