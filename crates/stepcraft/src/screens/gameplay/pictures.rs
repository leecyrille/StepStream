//! The song's own pictures, decoded on threads while the loading screen is
//! up (docs/SPEC.md "The start of a song").

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use stepcraft_render::Image;

use crate::images::{decode_file, Decode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Picture {
    Background,
    Banner,
    /// The banner again, in the size the results show it.
    Results,
}

/// Pictures on their way.
#[derive(Default)]
pub(super) struct Pictures {
    loading: Vec<(Picture, Receiver<Option<Image>>)>,
}

impl Pictures {
    /// Starts decoding `path` on a thread of its own.
    pub fn load(&mut self, what: Picture, path: PathBuf, decode: Decode) {
        let (tx, rx) = channel();
        let work = move || {
            let img = decode_file(&path, decode)
                .map_err(|e| log::warn!("{what:?} picture: {e:#}"))
                .ok();
            // Nobody listens any more if the song was left meanwhile.
            let _ = tx.send(img);
        };
        let spawned = std::thread::Builder::new()
            .name("song-picture".into())
            .spawn(work);
        match spawned {
            Ok(_) => self.loading.push((what, rx)),
            Err(e) => log::warn!("{what:?} picture: {e}"),
        }
    }

    /// A picture that arrived since the last call. One that can't be shown
    /// is dropped.
    pub fn next(&mut self) -> Option<(Picture, Image)> {
        let mut arrived = None;
        self.loading.retain(|(what, rx)| {
            if arrived.is_some() {
                return true;
            }
            match rx.try_recv() {
                Err(TryRecvError::Empty) => true,
                Ok(Some(img)) => {
                    arrived = Some((*what, img));
                    false
                }
                Ok(None) | Err(TryRecvError::Disconnected) => false,
            }
        });
        arrived
    }

    pub fn waits_for(&self, what: Picture) -> bool {
        self.loading.iter().any(|(w, _)| *w == what)
    }

    pub fn done(&self) -> bool {
        self.loading.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_arrive_and_broken_ones_are_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("banner.png");
        image::RgbaImage::from_pixel(8, 4, image::Rgba([9, 9, 9, 255]))
            .save(&good)
            .unwrap();
        let broken = dir.path().join("background.png");
        std::fs::write(&broken, b"not a picture").unwrap();
        let fit = Decode::Fit { max_w: 4, max_h: 4 };
        let mut p = Pictures::default();
        assert!(p.done());
        p.load(Picture::Banner, good, fit);
        p.load(Picture::Background, broken, fit);
        assert!(p.waits_for(Picture::Banner) && p.waits_for(Picture::Background));
        let mut got = Vec::new();
        let start = std::time::Instant::now();
        while !p.done() {
            got.extend(p.next().map(|(what, img)| (what, img.width, img.height)));
            assert!(start.elapsed().as_secs() < 60, "never done");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(got, [(Picture::Banner, 4, 2)]);
    }
}
