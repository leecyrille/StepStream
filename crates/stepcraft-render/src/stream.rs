//! Pictures another thread makes all the time (the visualizer, a song's
//! video).
//!
//! A 4K frame is 33 MB: copying it on the thread that draws the game would
//! cost a frame now and then. Here the producer writes straight into mapped
//! GPU upload buffers on its own thread, and the drawing thread only tells
//! the GPU to copy the newest one into a texture.

use std::sync::{Arc, Mutex};

use crate::yuv::{planes, Plane};

/// Upload buffers in use at most, for a stream of which only the newest
/// frame counts (one being written, one waiting, one the GPU is copying).
const BUFFERS: usize = 3;

pub(crate) struct Ready {
    pub buffer: wgpu::Buffer,
    pub size: [u32; 2],
    /// Which of the stream's frames it is.
    pub number: u64,
}

#[derive(Default)]
struct State {
    /// Mapped buffers, ready to write.
    free: Vec<wgpu::Buffer>,
    ready: Option<Ready>,
    /// Buffers of `bytes` in existence.
    made: usize,
    bytes: u64,
    /// Frames so far, of any size.
    frames: u64,
}

impl State {
    /// For buffers of `bytes` from now on.
    fn hold(&mut self, bytes: u64) {
        if self.bytes != bytes {
            // A new size: the old buffers go as they come back.
            *self = State {
                bytes,
                frames: self.frames,
                ..State::default()
            };
        }
    }
}

/// The producer's end of a stream of RGBA8 frames (cheap to clone).
#[derive(Clone)]
pub struct FrameStream {
    device: wgpu::Device,
    state: Arc<Mutex<State>>,
    buffers: usize,
}

/// A frame ready for the GPU, to show whenever it is due
/// ([`crate::Renderer::show_video`]) or to drop.
pub struct Upload(pub(crate) Arc<Lent>);

/// A frame whose buffer goes back to its stream once nobody has it any more.
pub(crate) struct Lent {
    pub frame: Ready,
    stream: FrameStream,
}

impl Drop for Lent {
    fn drop(&mut self) {
        self.stream.recycle(&self.frame.buffer);
    }
}

/// A frame of RGBA8 pixels.
pub(crate) fn rgba(size: [u32; 2]) -> Plane {
    Plane { size, bytes: 4 }
}

impl FrameStream {
    /// With `buffers` frames in existence at most (`None`: as many as
    /// [`push`](Self::push) needs).
    pub(crate) fn new(device: wgpu::Device, buffers: Option<usize>) -> Self {
        Self {
            device,
            state: Arc::default(),
            buffers: buffers.unwrap_or(BUFFERS),
        }
    }

    /// Publishes a frame (RGBA8 without a transparent pixel, four bytes for
    /// each) in place of one not shown yet. Returns false if it had to be
    /// dropped because every buffer is still in use. Call from any thread.
    pub fn push(&self, size: [u32; 2], data: &[u8]) -> bool {
        let Some(new) = self.fill(size, &[rgba(size)], data) else {
            return false;
        };
        let bytes = new.buffer.size();
        let old = match self.state.lock() {
            Ok(mut s) if s.bytes == bytes => s.ready.replace(new),
            _ => None,
        };
        if let Some(old) = old {
            self.recycle(&old.buffer);
        }
        true
    }

    /// Copies a video frame to be shown later: YUV 4:2:0, one plane after
    /// the other (FFmpeg's `yuv420p`), of even width and height. `None` while
    /// every buffer is in use. Call from any thread.
    pub fn upload_video(&self, size: [u32; 2], data: &[u8]) -> Option<Upload> {
        let ready = self.fill(size, &planes(size), data).or_else(|| {
            // Buffers come back when somebody asks, and the drawing thread
            // may be waiting for this very frame.
            let _ = self.device.poll(wgpu::PollType::Poll);
            None
        })?;
        Some(Upload(Arc::new(self.lend(ready))))
    }

    /// Makes all the buffers for [`upload_video`](Self::upload_video) now
    /// instead of one by one with the first frames. Call from any thread.
    pub fn reserve_video(&self, size: [u32; 2]) {
        let bytes = planes(size).iter().map(Plane::room).sum();
        for _ in 0..self.buffers {
            let Ok(mut s) = self.state.lock() else { return };
            s.hold(bytes);
            if s.made < self.buffers {
                let b = self.make(&mut s);
                s.free.push(b);
            }
        }
    }

    /// One more buffer.
    fn make(&self, s: &mut State) -> wgpu::Buffer {
        s.made += 1;
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame stream"),
            size: s.bytes,
            usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        })
    }

    fn lend(&self, frame: Ready) -> Lent {
        Lent {
            frame,
            stream: self.clone(),
        }
    }

    /// Writes a frame of these `planes` into a free buffer.
    fn fill(&self, size: [u32; 2], planes: &[Plane], data: &[u8]) -> Option<Ready> {
        let need: usize = planes.iter().map(|p| p.line() * p.size[1] as usize).sum();
        if need == 0 || data.len() < need {
            return None;
        }
        let bytes = planes.iter().map(Plane::room).sum();
        let (buffer, number) = {
            let mut s = self.state.lock().ok()?;
            s.hold(bytes);
            s.frames += 1;
            let number = s.frames;
            let buffer = match s.free.pop() {
                Some(b) => b,
                None if s.made < self.buffers => self.make(&mut s),
                None => return None,
            };
            (buffer, number)
        };
        match buffer.get_mapped_range_mut(..) {
            Ok(mut to) => {
                let (mut from, mut at) = (data, 0);
                for p in planes {
                    let (line, row) = (p.line(), p.row() as usize);
                    let (now, rest) = from.split_at(line * p.size[1] as usize);
                    if row == line {
                        to.slice(at..at + now.len()).copy_from_slice(now);
                    } else {
                        for (y, src) in now.chunks_exact(line).enumerate() {
                            let at = at + y * row;
                            to.slice(at..at + line).copy_from_slice(src);
                        }
                    }
                    from = rest;
                    at += p.room() as usize;
                }
            }
            Err(e) => {
                log::warn!("frame stream: {e}");
                self.lost(bytes);
                return None;
            }
        }
        buffer.unmap();
        Some(Ready {
            buffer,
            size,
            number,
        })
    }

    /// Gives the buffers back until the next frame comes (the producer
    /// pauses). Call from any thread.
    pub fn rest(&self) {
        if let Ok(mut s) = self.state.lock() {
            *s = State {
                frames: s.frames,
                ..State::default()
            };
        }
    }

    /// The newest frame, if one came since the last call.
    pub(crate) fn take(&self) -> Option<Lent> {
        let ready = self.state.lock().ok()?.ready.take()?;
        Some(self.lend(ready))
    }

    /// Hands a buffer back once the GPU is done with it. The commands that
    /// read it must have been submitted.
    fn recycle(&self, buffer: &wgpu::Buffer) {
        let (stream, b) = (self.clone(), buffer.clone());
        buffer.map_async(wgpu::MapMode::Write, .., move |r| {
            if r.is_err() {
                return stream.lost(b.size());
            }
            if let Ok(mut s) = stream.state.lock() {
                if s.bytes == b.size() && s.free.len() < stream.buffers {
                    s.free.push(b);
                }
            }
        });
    }

    /// A buffer that isn't coming back: another may be made for it.
    fn lost(&self, bytes: u64) {
        if let Ok(mut s) = self.state.lock() {
            if s.bytes == bytes {
                s.made = s.made.saturating_sub(1);
            }
        }
    }
}
