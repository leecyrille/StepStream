//! Pictures another thread makes all the time (the visualizer, a song's
//! video).
//!
//! A 4K frame is 33 MB: copying it on the thread that draws the game would
//! cost a frame now and then. Here the producer writes straight into mapped
//! GPU upload buffers on its own thread, and the drawing thread only tells
//! the GPU to copy the newest one into a texture.

use std::sync::{Arc, Mutex};

/// Upload buffers in use at most, for a stream of which only the newest
/// frame counts (one being written, one waiting, one the GPU is copying).
const BUFFERS: usize = 3;

pub(crate) struct Ready {
    pub buffer: wgpu::Buffer,
    pub size: [u32; 2],
    /// Bytes per row in the buffer.
    pub row: u32,
}

#[derive(Default)]
struct State {
    /// Mapped buffers, ready to write.
    free: Vec<wgpu::Buffer>,
    ready: Option<Ready>,
    /// Buffers of `bytes` in existence.
    made: usize,
    bytes: u64,
}

/// The producer's end of a stream of RGBA8 frames (cheap to clone).
#[derive(Clone)]
pub struct FrameStream {
    device: wgpu::Device,
    state: Arc<Mutex<State>>,
    buffers: usize,
}

/// A frame ready for the GPU, to show whenever it is due
/// ([`crate::Renderer::show_upload`]) or to drop.
pub struct Upload {
    ready: Option<Ready>,
    stream: FrameStream,
}

impl Upload {
    pub(crate) fn ready(&self) -> Option<&Ready> {
        self.ready.as_ref()
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if let Some(r) = self.ready.take() {
            self.stream.recycle(r.buffer);
        }
    }
}

fn row_bytes(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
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
        let Some(new) = self.fill(size, data) else {
            return false;
        };
        let bytes = new.buffer.size();
        let old = match self.state.lock() {
            Ok(mut s) if s.bytes == bytes => s.ready.replace(new),
            _ => None,
        };
        if let Some(old) = old {
            self.recycle(old.buffer);
        }
        true
    }

    /// The same for a frame to be shown later: `None` while every buffer is
    /// in use. Call from any thread.
    pub fn upload(&self, size: [u32; 2], data: &[u8]) -> Option<Upload> {
        let ready = self.fill(size, data).or_else(|| {
            // Buffers come back when somebody asks, and the drawing thread
            // may be waiting for this very frame.
            let _ = self.device.poll(wgpu::PollType::Poll);
            None
        })?;
        Some(Upload {
            ready: Some(ready),
            stream: self.clone(),
        })
    }

    /// Writes a frame into a free buffer.
    fn fill(&self, size: [u32; 2], data: &[u8]) -> Option<Ready> {
        let [w, h] = size;
        let (line, row) = (w as usize * 4, row_bytes(w));
        if w == 0 || h == 0 || data.len() < line * h as usize {
            return None;
        }
        let bytes = u64::from(row) * u64::from(h);
        let buffer = {
            let mut s = self.state.lock().ok()?;
            if s.bytes != bytes {
                // A new size: the old buffers go as they come back.
                *s = State {
                    bytes,
                    ..State::default()
                };
            }
            match s.free.pop() {
                Some(b) => b,
                None if s.made < self.buffers => {
                    s.made += 1;
                    self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("frame stream"),
                        size: bytes,
                        usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                        mapped_at_creation: true,
                    })
                }
                None => return None,
            }
        };
        match buffer.get_mapped_range_mut(..) {
            Ok(mut to) if row as usize == line => {
                to.slice(..).copy_from_slice(&data[..line * h as usize]);
            }
            Ok(mut to) => {
                for (y, src) in data.chunks_exact(line).take(h as usize).enumerate() {
                    let at = y * row as usize;
                    to.slice(at..at + line).copy_from_slice(src);
                }
            }
            Err(e) => {
                log::warn!("frame stream: {e}");
                self.lost(bytes);
                return None;
            }
        }
        buffer.unmap();
        Some(Ready { buffer, size, row })
    }

    /// The newest frame, if one came since the last call.
    pub(crate) fn take(&self) -> Option<Ready> {
        self.state.lock().ok()?.ready.take()
    }

    /// Hands a buffer back once the GPU is done with it.
    pub(crate) fn recycle(&self, buffer: wgpu::Buffer) {
        let (stream, b) = (self.clone(), buffer.clone());
        buffer.map_async(wgpu::MapMode::Write, .., move |r| {
            if r.is_err() {
                return stream.lost(b.size());
            }
            if let Ok(mut s) = stream.state.lock() {
                if s.bytes == b.size() {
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
