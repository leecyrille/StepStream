//! The card image, packed behind the program's own code in the same file:
//! the image (gzip), what is in it (JSON), the length of that in four bytes,
//! [`MAGIC`]. `packaging/pi-image/pack-card-maker.py` puts it there.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Take};
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use flate2::bufread::GzDecoder;

pub const MAGIC: &[u8; 8] = b"SSCARD01";

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct About {
    pub version: String,
    /// The image as it gets onto the card.
    pub size: u64,
    pub sha256: String,
    /// The image in the package.
    pub packed: u64,
    /// Where `stepstream.txt` is in the image, one piece of this length.
    pub settings_at: u64,
    pub settings_len: usize,
}

pub struct Package {
    file: File,
    start: u64,
    pub about: About,
}

pub type Image = GzDecoder<BufReader<Take<File>>>;

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).with_context(|| path.display().to_string())?;
        let end = file.seek(SeekFrom::End(0))?;
        ensure!(end > 12, "no card image in this file");
        file.seek(SeekFrom::End(-12))?;
        let mut tail = [0; 12];
        file.read_exact(&mut tail)?;
        if &tail[4..] != MAGIC {
            bail!("no card image in this file");
        }
        let len = u64::from(u32::from_le_bytes(tail[..4].try_into().unwrap()));
        ensure!(len < 10_000 && len + 12 < end, "the card image is damaged");
        file.seek(SeekFrom::Start(end - 12 - len))?;
        let mut json = vec![0; len as usize];
        file.read_exact(&mut json)?;
        let about: About = serde_json::from_slice(&json)?;
        ensure!(
            about.packed + len + 12 <= end,
            "the card image is damaged or only partly downloaded"
        );
        Ok(Self {
            file,
            start: end - 12 - len - about.packed,
            about,
        })
    }

    /// The image from its beginning, unpacked while it is read.
    pub fn image(&self) -> Result<Image> {
        let mut file = self.file.try_clone()?;
        file.seek(SeekFrom::Start(self.start))?;
        Ok(GzDecoder::new(BufReader::with_capacity(
            1 << 20,
            file.take(self.about.packed),
        )))
    }

    /// `stepstream.txt` as it is in the image.
    pub fn settings(&self) -> Result<String> {
        let mut image = self.image()?;
        std::io::copy(
            &mut image.by_ref().take(self.about.settings_at),
            &mut std::io::sink(),
        )?;
        let mut text = vec![0; self.about.settings_len];
        image.read_exact(&mut text)?;
        Ok(String::from_utf8(text)?)
    }
}
