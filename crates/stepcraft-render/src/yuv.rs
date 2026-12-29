//! Video frames the way decoders make them: brightness at full size, colour
//! at a quarter of it (YUV 4:2:0).
//!
//! That is 1.4 MB for 1280x720 instead of 3.7 MB as RGBA, on a computer
//! where the decoder and a GPU without memory of its own fight over the same
//! memory. The GPU turns each frame into a picture once, through a table of
//! finished colours, so that a tone map costs nothing on top.
//!
//! All of that in one go makes the game's frame it falls into twice as long
//! as the others on such a GPU. A frame that is there before it is due is
//! therefore made ready in [`STEPS`] steps, spread over the game's frames until
//! then ([`crate::Renderer::prepare_video`]), in a second picture.
//!
//! The upper and the lower half of the brightness are two layers of a
//! texture: a Raspberry Pi has a unit of its own for copies, but only for
//! those that fill a layer. Its 3D cores do the others.

use crate::sprite::TextureId;
use crate::stream::Ready;

/// Colours along each side of the table.
const SIDE: u32 = 64;

/// The table's size.
const CUBE: wgpu::Extent3d = wgpu::Extent3d {
    width: SIDE,
    height: SIDE,
    depth_or_array_layers: SIDE,
};

/// One plane of a frame, in memory and in an upload buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plane {
    pub size: [u32; 2],
    /// Bytes per pixel.
    pub bytes: u32,
}

impl Plane {
    /// Bytes of a row of pixels.
    pub fn line(&self) -> usize {
        (self.size[0] * self.bytes) as usize
    }

    /// Bytes of a row in an upload buffer.
    pub fn row(&self) -> u32 {
        (self.size[0] * self.bytes).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
    }

    /// Bytes in an upload buffer.
    pub fn room(&self) -> u64 {
        u64::from(self.row()) * u64::from(self.size[1])
    }

    /// Copies the whole of it from `at` in `buffer`.
    pub fn copy(
        &self,
        to: &mut wgpu::CommandEncoder,
        buffer: &wgpu::Buffer,
        at: u64,
        t: &wgpu::Texture,
    ) {
        self.copy_to_layer(to, buffer, at, t, 0);
    }

    /// Copies the whole of it to one `layer` of `t`.
    fn copy_to_layer(
        &self,
        to: &mut wgpu::CommandEncoder,
        buffer: &wgpu::Buffer,
        at: u64,
        t: &wgpu::Texture,
        layer: u32,
    ) {
        let mut into = t.as_image_copy();
        into.origin.z = layer;
        to.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: at,
                    bytes_per_row: Some(self.row()),
                    rows_per_image: Some(self.size[1]),
                },
            },
            into,
            extent(self.size),
        );
    }
}

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

/// The planes of a frame of `size` (even numbers).
pub(crate) fn planes([w, h]: [u32; 2]) -> [Plane; 3] {
    let plane = |size| Plane { size, bytes: 1 };
    let small = plane([w / 2, h / 2]);
    [plane([w, h]), small, small]
}

/// The upper or the lower half of a plane.
fn half(Plane { size, bytes }: Plane) -> Plane {
    let size = [size[0], size[1] / HALVES];
    Plane { size, bytes }
}

/// The colours a video is shown in: a finished RGB colour for every
/// combination of its three channels.
pub struct VideoColors(Vec<u8>);

impl VideoColors {
    /// `finish` gets the RGBA8 pixels of the picture's own colours (BT.601,
    /// limited range) and may change them.
    pub fn new(finish: impl FnOnce(&mut [u8])) -> Self {
        let mut data = Vec::with_capacity((SIDE * SIDE * SIDE * 4) as usize);
        let at = |i: u32| i as f32 / (SIDE - 1) as f32 * 255.0;
        for v in 0..SIDE {
            for u in 0..SIDE {
                for y in 0..SIDE {
                    let [r, g, b] = rgb(at(y), at(u), at(v));
                    data.extend([r, g, b, 255]);
                }
            }
        }
        finish(&mut data);
        Self(data)
    }
}

/// BT.601, limited range: what FFmpeg makes of a video that doesn't say.
fn rgb(y: f32, u: f32, v: f32) -> [u8; 3] {
    let y = (y - 16.0) * 255.0 / 219.0;
    let (u, v) = ((u - 128.0) * 255.0 / 224.0, (v - 128.0) * 255.0 / 224.0);
    [
        y + 1.402 * v,
        y - 0.344_136 * u - 0.714_136 * v,
        y + 1.772 * u,
    ]
    .map(|c| (c + 0.5).clamp(0.0, 255.0) as u8)
}

/// Turns frames into pictures.
pub(crate) struct YuvPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl YuvPipeline {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("yuv"),
            source: wgpu::ShaderSource::Wgsl(include_str!("yuv.wgsl").into()),
        });
        let texture = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("yuv"),
            entries: &[
                texture(0, wgpu::TextureViewDimension::D2Array),
                texture(1, wgpu::TextureViewDimension::D2),
                texture(2, wgpu::TextureViewDimension::D2),
                texture(3, wgpu::TextureViewDimension::D3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("yuv"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("yuv"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_yuv"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_yuv"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout }
    }
}

/// Layers of the brightness.
const HALVES: u32 = 2;

/// Making a frame ready: half the brightness, the other half, the colour,
/// and the picture from all three.
const STEPS: u32 = 4;

/// Where a video's frames are shown ([`crate::Renderer::show_video`]). Free
/// it with [`crate::Renderer::free_video`].
pub struct VideoScreen {
    /// The picture on show and the one the next frame goes into.
    pub(crate) pictures: [TextureId; 2],
    views: [wgpu::TextureView; 2],
    size: [u32; 2],
    planes: [wgpu::Texture; 3],
    table: wgpu::Texture,
    group: wgpu::BindGroup,
    /// The frame being made ready and its steps done.
    next: Option<(u64, u32)>,
}

impl VideoScreen {
    /// The newest frame shown.
    pub fn texture(&self) -> TextureId {
        self.pictures[0]
    }

    /// For frames of `size` drawn into `pictures`.
    pub(crate) fn new(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &YuvPipeline,
        sampler: &wgpu::Sampler,
        pictures: [(TextureId, wgpu::Texture); 2],
        size: [u32; 2],
    ) -> Self {
        let new = |dimension, size, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("video"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let (d2, d3) = (wgpu::TextureDimension::D2, wgpu::TextureDimension::D3);
        let [y, u, v] = planes(size);
        let halves = wgpu::Extent3d {
            depth_or_array_layers: HALVES,
            ..extent(half(y).size)
        };
        let planes = [halves, extent(u.size), extent(v.size)]
            .map(|s| new(d2, s, wgpu::TextureFormat::R8Unorm));
        let table = new(d3, CUBE, wgpu::TextureFormat::Rgba8Unorm);
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let views = [&planes[0], &planes[1], &planes[2], &table].map(view);
        let mut entries: Vec<_> = (0..)
            .zip(&views)
            .map(|(binding, v)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(v),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: 4,
            resource: wgpu::BindingResource::Sampler(sampler),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("video"),
            layout: &pipeline.layout,
            entries: &entries,
        });
        let mut screen = Self {
            pictures: [pictures[0].0, pictures[1].0],
            views: [view(&pictures[0].1), view(&pictures[1].1)],
            size,
            planes,
            table,
            group,
            next: None,
        };
        // Everything is used once now (the empty table makes it black), so
        // that the first real frame finds nothing left to set up.
        for _ in 0..2 {
            screen.draw(pipeline, encoder);
            screen.views.swap(0, 1);
        }
        screen
    }

    /// The colours for the frames from now on.
    pub(crate) fn color(&self, queue: &wgpu::Queue, colors: &VideoColors) {
        queue.write_texture(
            self.table.as_image_copy(),
            &colors.0,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIDE * 4),
                rows_per_image: Some(SIDE),
            },
            CUBE,
        );
    }

    /// Does the next step for `frame`, starting over if another one was being
    /// made ready. False if there is nothing to do.
    pub(crate) fn step(
        &mut self,
        frame: &Ready,
        pipeline: &YuvPipeline,
        encoder: &mut wgpu::CommandEncoder,
    ) -> bool {
        let from = planes(self.size);
        if frame.size != self.size || frame.buffer.size() != from.iter().map(Plane::room).sum() {
            return false;
        }
        let done = match self.next {
            Some((n, done)) if n == frame.number => done,
            _ => 0,
        };
        let [y, u, v] = &from;
        match done {
            0..HALVES => {
                let (half, luma) = (half(*y), &self.planes[0]);
                let at = half.room() * u64::from(done);
                half.copy_to_layer(encoder, &frame.buffer, at, luma, done);
            }
            2 => {
                u.copy(encoder, &frame.buffer, y.room(), &self.planes[1]);
                v.copy(encoder, &frame.buffer, y.room() + u.room(), &self.planes[2]);
            }
            3 => self.draw(pipeline, encoder),
            _ => return false,
        }
        self.next = Some((frame.number, done + 1));
        true
    }

    /// Steps left to do for `frame`.
    pub(crate) fn steps_left(&self, frame: &Ready) -> u32 {
        match self.next {
            Some((n, done)) if n == frame.number => STEPS - done,
            _ => STEPS,
        }
    }

    /// All steps for `frame` are done.
    pub(crate) fn is_ready(&self, frame: &Ready) -> bool {
        self.next == Some((frame.number, STEPS))
    }

    /// Shows `frame` if it is ready.
    pub(crate) fn flip(&mut self, frame: &Ready) {
        if self.is_ready(frame) {
            self.next = None;
            self.pictures.swap(0, 1);
            self.views.swap(0, 1);
        }
    }

    fn draw(&self, pipeline: &YuvPipeline, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.views[1],
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_has_a_quarter_of_the_colour() {
        let p = planes([1280, 720]);
        let bytes: usize = p.iter().map(|p| p.line() * p.size[1] as usize).sum();
        assert_eq!(bytes, 1280 * 720 * 3 / 2);
        assert_eq!([p[1].line(), p[1].row() as usize], [640, 768]);
    }

    #[test]
    fn the_usual_colours() {
        assert_eq!(rgb(16.0, 128.0, 128.0), [0, 0, 0]);
        assert_eq!(rgb(235.0, 128.0, 128.0), [255, 255, 255]);
        let [r, g, b] = rgb(81.0, 90.0, 240.0);
        assert!(r >= 253 && g <= 2 && b <= 2, "{r} {g} {b}");
    }

    /// Whole frames through the GPU against the same sums for each pixel
    /// (skipped without a GPU adapter).
    #[test]
    fn frames_come_out_in_their_colours() {
        use crate::{Blend, Color, RenderConfig, RenderError, Renderer, Shape, ToneMap};
        const SIZE: [u32; 2] = [220, 60];
        let mut r = match Renderer::new_headless(RenderConfig {
            canvas: SIZE,
            ..RenderConfig::default()
        }) {
            Ok(r) => r,
            Err(RenderError::NoAdapter(_)) => return,
            Err(e) => panic!("renderer init failed: {e}"),
        };
        let mut early = 0;
        for brightness in [1.0, 0.7, 0.45, 0.2] {
            let tone = ToneMap::for_brightness(brightness);
            let colors = VideoColors::new(|px| tone.apply_rgba8(px));
            let mut screen = r.create_video(SIZE);
            r.color_video(&screen, &colors);
            let stream = r.upload_stream(2);
            stream.reserve_video(SIZE);
            for [u, v] in [[128, 128], [100, 150], [160, 110], [90, 120], [128, 200]] {
                // Every brightness in one colour: from left to right in the
                // upper half, from right to left in the lower one.
                let mut frame: Vec<u8> = (0..30).flat_map(|_| 16..236).collect();
                frame.extend((0..30).flat_map(|_| (16..236).rev()));
                frame.extend([u; 110 * 30]);
                frame.extend([v; 110 * 30]);
                let upload = loop {
                    if let Some(f) = stream.upload_video(SIZE, &frame) {
                        break f;
                    }
                };
                // Another one that came to nothing.
                if let Some(f) = stream.upload_video(SIZE, &vec![200; frame.len()]) {
                    for _ in 0..early {
                        r.prepare_video(&f, &mut screen, 4);
                    }
                }
                // At once, or some steps earlier.
                for _ in 0..early {
                    r.prepare_video(&upload, &mut screen, 4);
                }
                early = (early + 1) % 6;
                r.show_video(&upload, &mut screen);
                r.request_screen_screenshot();
                let mut f = r.begin_frame();
                f.background(screen.texture(), 1.0);
                // Something over it, as in the game.
                f.shape(
                    Shape::White,
                    [110.0, 55.0],
                    [220.0, 10.0],
                    0.0,
                    Color::BLACK,
                    Blend::Alpha,
                );
                f.end().unwrap();
                let shot = r.take_screenshot().unwrap();
                for (x, y) in (0..220).flat_map(|x| [0, 20, 29, 30, 45].map(|y| (x, y))) {
                    let luma = if y < 30 { 16 + x } else { 235 - x };
                    let [cr, cg, cb] = rgb(luma as f32, u.into(), v.into());
                    let mut want = [cr, cg, cb, 255];
                    tone.apply_rgba8(&mut want);
                    let at = (y * 220 + x) * 4;
                    let got = &shot.data[at..at + 3];
                    for (g, w) in got.iter().zip(want) {
                        assert!(
                            g.abs_diff(w) <= 4,
                            "brightness {brightness}, colour {u} {v}, luma {luma}, row {y}: {got:?} for {want:?}"
                        );
                    }
                }
            }
            r.free_video(screen);
        }
    }
}
