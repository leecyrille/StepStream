//! The buffer with the frame's quads, as the graphics chip reads it.
//!
//! Built-in graphics read the quads straight from the memory the game writes
//! them to, from a different buffer in each frame. Until December 2026 the
//! chip copied them to a single buffer first, and a Raspberry Pi 4 showed
//! about ten frames a second without the background, whose pieces are the last
//! in the list. It also saves a copy.

use crate::sprite::Instance;
use std::sync::mpsc::{channel, Receiver, Sender};

/// How many buffers to make at the start: one being written, and those of the
/// frames that the chip hasn't finished.
const READY: usize = 4;

pub(crate) struct InstanceBuffers {
    /// How many quads a buffer has room for.
    cap: usize,
    current: wgpu::Buffer,
    /// Buffers that the chip has finished with, mapped again. None: there is
    /// only `current`, and the driver copies the quads into it.
    free: Option<(Sender<wgpu::Buffer>, Receiver<wgpu::Buffer>)>,
    /// `current` holds the frame that is being drawn.
    written: bool,
}

impl InstanceBuffers {
    /// `direct`: the device can read vertices from mapped memory
    /// (`MAPPABLE_PRIMARY_BUFFERS`).
    pub(crate) fn new(device: &wgpu::Device, direct: bool) -> Self {
        let cap = 4096;
        let free = direct.then(channel);
        if let Some((back, _)) = &free {
            for _ in 1..READY {
                let _ = back.send(create(device, cap, direct));
            }
        }
        Self {
            cap,
            current: create(device, cap, direct),
            free,
            written: false,
        }
    }

    /// The buffer with the quads of the last [`write`](Self::write).
    pub(crate) fn current(&self) -> &wgpu::Buffer {
        &self.current
    }

    pub(crate) fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, quads: &[Instance]) {
        if quads.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(quads);
        let grow = quads.len() > self.cap;
        if grow {
            self.cap = quads.len().next_power_of_two();
        }
        let Some((_, free)) = &self.free else {
            if grow {
                self.current = create(device, self.cap, false);
            }
            queue.write_buffer(&self.current, 0, bytes);
            return;
        };
        // Those made before the list grew are dropped here.
        let big = size(self.cap);
        self.current = free
            .try_iter()
            .find(|b| b.size() >= big)
            .unwrap_or_else(|| create(device, self.cap, true));
        match self.current.get_mapped_range_mut(..bytes.len() as u64) {
            Ok(mut to) => to.copy_from_slice(bytes),
            Err(e) => log::warn!("the frame's quads: {e}"),
        }
        self.current.unmap();
        self.written = true;
    }

    /// The commands that read [`current`](Self::current) were handed over:
    /// the buffer comes back once the chip has finished them.
    pub(crate) fn submitted(&mut self) {
        let Some((back, _)) = &self.free else {
            return;
        };
        if std::mem::take(&mut self.written) {
            let (back, buffer) = (back.clone(), self.current.clone());
            self.current
                .map_async(wgpu::MapMode::Write, .., move |mapped| {
                    if mapped.is_ok() {
                        let _ = back.send(buffer);
                    }
                });
        }
    }
}

fn size(cap: usize) -> u64 {
    (cap * std::mem::size_of::<Instance>()) as u64
}

fn create(device: &wgpu::Device, cap: usize, direct: bool) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: size(cap),
        usage: wgpu::BufferUsages::VERTEX
            | if direct {
                wgpu::BufferUsages::MAP_WRITE
            } else {
                wgpu::BufferUsages::COPY_DST
            },
        mapped_at_creation: direct,
    })
}
