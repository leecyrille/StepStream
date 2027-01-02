//! Writes the image onto a card and reads it back.

use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};

use crate::package::Package;

const BLOCK: usize = 4 << 20;
/// Cards opened without Windows' cache want memory that starts at a whole
/// sector.
const ALIGN: usize = 4096;

pub struct Block {
    memory: Vec<u8>,
    from: usize,
}

impl Block {
    fn new() -> Self {
        let memory = vec![0; BLOCK + ALIGN];
        let from = memory.as_ptr().align_offset(ALIGN);
        Self { memory, from }
    }

    fn bytes(&mut self) -> &mut [u8] {
        &mut self.memory[self.from..self.from + BLOCK]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Writing,
    Checking,
}

fn fill(from: &mut impl Read, block: &mut [u8]) -> std::io::Result<()> {
    from.read_exact(block)
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The first block goes last: a card that was pulled out halfway doesn't start,
/// and Windows doesn't look at it in between.
pub fn write_card(
    package: &Package,
    settings: &str,
    card: &mut (impl Read + Write + Seek),
    stop: &AtomicBool,
    mut progress: impl FnMut(Step, f32),
) -> Result<()> {
    let about = &package.about;
    ensure!(
        settings.len() == about.settings_len,
        "the settings don't fit"
    );
    ensure!(
        about.size.is_multiple_of(BLOCK as u64),
        "the card image has an odd size"
    );
    let blocks = about.size / BLOCK as u64;
    let mut image = package.image()?;
    let (mut packed, mut written) = (Sha256::new(), Sha256::new());
    let (mut block, mut first) = (Block::new(), Block::new());
    for n in 0..blocks {
        if stop.load(Ordering::Relaxed) {
            bail!("Stopped. This card isn't finished.");
        }
        let at = n * BLOCK as u64;
        let data = if n == 0 { first.bytes() } else { block.bytes() };
        fill(&mut image, data).context("the card image is damaged, download the program again")?;
        packed.update(&*data);
        put(data, at, about.settings_at, settings.as_bytes());
        written.update(&*data);
        if n > 0 {
            card.seek(SeekFrom::Start(at))?;
            card.write_all(data)
                .context("the card stopped taking data")?;
        }
        progress(Step::Writing, (n + 1) as f32 / blocks as f32);
    }
    ensure!(
        hex(packed) == about.sha256,
        "the card image is damaged, download the program again"
    );
    card.seek(SeekFrom::Start(0))?;
    card.write_all(first.bytes())
        .context("the card stopped taking data")?;
    card.flush()?;

    let mut read = Sha256::new();
    card.seek(SeekFrom::Start(0))?;
    for n in 0..blocks {
        if stop.load(Ordering::Relaxed) {
            bail!("Stopped before the check. The card may work.");
        }
        fill(card, block.bytes()).context("the card can't be read back")?;
        read.update(block.bytes());
        progress(Step::Checking, (n + 1) as f32 / blocks as f32);
    }
    ensure!(
        hex(read) == hex(written),
        "This card gives back something else than was written. Use another card."
    );
    Ok(())
}

/// Lays `new` over the part of `data` that it meets; `data` starts at `at`.
fn put(data: &mut [u8], at: u64, new_at: u64, new: &[u8]) {
    let (from, to) = (
        at.max(new_at),
        (at + data.len() as u64).min(new_at + new.len() as u64),
    );
    if from < to {
        data[(from - at) as usize..(to - at) as usize]
            .copy_from_slice(&new[(from - new_at) as usize..(to - new_at) as usize]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{About, MAGIC};
    use std::io::Cursor;

    /// Three blocks, with the settings across a border.
    fn package(dir: &std::path::Path, break_it: bool) -> Package {
        let mut image: Vec<u8> = (0..3 * BLOCK).map(|i| (i / 4096) as u8).collect();
        let at = BLOCK - 100;
        image[at..at + 200].fill(b'\n');
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&image).unwrap();
        let gz = gz.finish().unwrap();
        if break_it {
            image[5] ^= 1;
        }
        let about = About {
            version: "1".into(),
            size: image.len() as u64,
            sha256: hex(Sha256::new_with_prefix(&image)),
            packed: gz.len() as u64,
            settings_at: at as u64,
            settings_len: 200,
        };
        let json = serde_json::to_vec(&about).unwrap();
        let path = dir.join("maker.exe");
        let mut file = b"the program".to_vec();
        file.extend(&gz);
        file.extend(&json);
        file.extend((json.len() as u32).to_le_bytes());
        file.extend(MAGIC);
        std::fs::write(&path, file).unwrap();
        Package::open(&path).unwrap()
    }

    #[test]
    fn the_card_holds_the_image_with_the_settings() {
        let dir = tempfile::tempdir().unwrap();
        let p = package(dir.path(), false);
        assert_eq!(p.settings().unwrap(), "\n".repeat(200));
        let mut card = Cursor::new(vec![0xee; 4 * BLOCK]);
        let new = "x".repeat(200);
        write_card(&p, &new, &mut card, &AtomicBool::new(false), |_, _| {}).unwrap();
        let card = card.into_inner();
        assert_eq!(&card[BLOCK - 101..BLOCK - 99], [1023u32 as u8, b'x']);
        assert_eq!(&card[BLOCK - 100..BLOCK + 100], new.as_bytes());
        assert_eq!(card[BLOCK + 100], 0);
        assert!(card[3 * BLOCK..].iter().all(|b| *b == 0xee));
    }

    #[test]
    fn a_damaged_image_leaves_a_card_that_does_not_start() {
        let dir = tempfile::tempdir().unwrap();
        let p = package(dir.path(), true);
        let mut card = Cursor::new(vec![0xee; 4 * BLOCK]);
        let new = "x".repeat(200);
        assert!(write_card(&p, &new, &mut card, &AtomicBool::new(false), |_, _| {}).is_err());
        assert!(card.into_inner()[..BLOCK].iter().all(|b| *b == 0xee));
    }
}
