//! Sprites, the GPU instance format and the batched draw list.

use bytemuck::{Pod, Zeroable};

use crate::color::Color;
use crate::math::UvRect;

/// Handle of a GPU texture. [`TextureId::ATLAS`] holds the built-in shapes and glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureId(pub(crate) u32);

impl TextureId {
    /// The shared atlas (shapes + glyph cache).
    pub const ATLAS: TextureId = TextureId(0);
    /// What was drawn into the tone layer this frame.
    pub(crate) const LAYER: TextureId = TextureId(u32::MAX);
}

/// How a sprite combines with what is behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    /// Normal (premultiplied) alpha blending.
    #[default]
    Alpha,
    /// Additive (glows, flashes). Uses the same pipeline: premultiplied colour with zero alpha.
    Additive,
}

/// A textured, tinted, rotated quad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    /// Texture to sample.
    pub texture: TextureId,
    /// Region of the texture.
    pub uv: UvRect,
    /// Centre in canvas pixels.
    pub center: [f32; 2],
    /// Width and height in canvas pixels.
    pub size: [f32; 2],
    /// Clockwise rotation in radians (y is down).
    pub rotation: f32,
    /// Tint (multiplies the texture).
    pub color: Color,
    /// Blend mode.
    pub blend: Blend,
}

impl Sprite {
    /// An untinted, unrotated sprite of a whole texture.
    pub fn new(texture: TextureId, center: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            texture,
            uv: UvRect::FULL,
            center,
            size,
            rotation: 0.0,
            color: Color::WHITE,
            blend: Blend::Alpha,
        }
    }
}

/// One quad as uploaded to the GPU (per-instance vertex data).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Instance {
    /// Centre, canvas pixels.
    pub pos: [f32; 2],
    /// Size, canvas pixels.
    pub size: [f32; 2],
    /// `u0, v0, u1, v1`.
    pub uv: [f32; 4],
    /// Premultiplied tint.
    pub color: [f32; 4],
    /// `cos, sin` of the rotation.
    pub rot: [f32; 2],
    /// `[kind, a, b, c]`: 0 samples the texture (in grey where `a` is 1); the others are drawn from
    /// their geometry with smooth edges at any resolution, `uv` and `a..c`
    /// holding their dimensions in canvas pixels (see `sprite.wgsl`).
    pub shape: [f32; 4],
}

/// [`Instance::shape`] kinds.
const KIND_BOX: f32 = 1.0;
const KIND_RING: f32 = 2.0;
const KIND_TRIANGLE: f32 = 3.0;
const KIND_SLANT: f32 = 4.0;

/// Canvas pixels a smooth-edged quad reaches past its shape, so the outer
/// half of the edge isn't cut off (enough down to half-size windows).
pub(crate) const EDGE: f32 = 1.0;

impl Instance {
    /// Build from parts.
    #[inline]
    pub fn new(
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        uv: UvRect,
        color: Color,
        blend: Blend,
    ) -> Self {
        let mut c = color.premultiplied();
        if blend == Blend::Additive {
            c[3] = 0.0;
        }
        let (s, co) = if rotation == 0.0 {
            (0.0, 1.0)
        } else {
            rotation.sin_cos()
        };
        Self {
            pos: center,
            size,
            uv: [uv.u0, uv.v0, uv.u1, uv.v1],
            color: c,
            rot: [co, s],
            shape: [0.0; 4],
        }
    }

    /// A textured quad drawn without its colours (or, `false`, as it is).
    #[inline]
    pub fn greyed(mut self, grey: bool) -> Self {
        self.shape[1] = f32::from(grey);
        self
    }

    /// The part inside `quad` of a filled box `rect` with corners of
    /// `radius`, or with `thickness` of only its outline, drawn inside it.
    pub(crate) fn rounded(
        quad: crate::Rect,
        rect: crate::Rect,
        radius: f32,
        thickness: Option<f32>,
        color: Color,
        blend: Blend,
    ) -> Self {
        let (q, c) = (quad.center(), rect.center());
        let mut i = Self::new(q, [quad.w, quad.h], 0.0, UvRect::FULL, color, blend);
        i.uv = [c[0] - q[0], c[1] - q[1], rect.w * 0.5, rect.h * 0.5];
        i.shape = match thickness {
            None => [KIND_BOX, radius, 0.0, 0.0],
            Some(t) => [KIND_RING, radius, t, 0.0],
        };
        i
    }

    /// A filled box with smooth edges, turned by `rotation`.
    pub(crate) fn smooth_box(
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        radius: f32,
        color: Color,
        blend: Blend,
    ) -> Self {
        let quad = [size[0] + 2.0 * EDGE, size[1] + 2.0 * EDGE];
        let mut i = Self::new(center, quad, rotation, UvRect::FULL, color, blend);
        i.uv = [0.0, 0.0, size[0] * 0.5, size[1] * 0.5];
        i.shape = [KIND_BOX, radius, 0.0, 0.0];
        i
    }

    /// A filled triangle with smooth edges.
    pub(crate) fn triangle(p: [[f32; 2]; 3], color: Color) -> Self {
        let lo = |k: usize| p[0][k].min(p[1][k]).min(p[2][k]) - EDGE;
        let hi = |k: usize| p[0][k].max(p[1][k]).max(p[2][k]) + EDGE;
        let c = [(lo(0) + hi(0)) * 0.5, (lo(1) + hi(1)) * 0.5];
        let size = [hi(0) - lo(0), hi(1) - lo(1)];
        let mut i = Self::new(c, size, 0.0, UvRect::FULL, color, Blend::Alpha);
        let l = |q: [f32; 2]| [q[0] - c[0], q[1] - c[1]];
        let (a, b, d) = (l(p[0]), l(p[1]), l(p[2]));
        i.uv = [a[0], a[1], b[0], b[1]];
        i.shape = [KIND_TRIANGLE, d[0], d[1], 0.0];
        i
    }

    /// A box whose sides lean: `rect` is where it sits at its middle height,
    /// and it moves `lean` pixels to the right for every pixel further up.
    pub(crate) fn slant(rect: crate::Rect, lean: f32, color: Color) -> Self {
        let quad = [
            rect.w + rect.h * lean.abs() + 2.0 * EDGE,
            rect.h + 2.0 * EDGE,
        ];
        let mut i = Self::new(rect.center(), quad, 0.0, UvRect::FULL, color, Blend::Alpha);
        i.uv = [0.0, 0.0, rect.w * 0.5, rect.h * 0.5];
        i.shape = [KIND_SLANT, lean, 0.0, 0.0];
        i
    }

    /// Makes it `by` times as big, seen from `centre`.
    pub(crate) fn zoom(&mut self, centre: [f32; 2], by: f32) {
        for (p, c) in self.pos.iter_mut().zip(centre) {
            *p = c + (*p - c) * by;
        }
        self.size = self.size.map(|v| v * by);
        let [kind, a, b, _] = &mut self.shape;
        if *kind == 0.0 {
            return;
        }
        self.uv = self.uv.map(|v| v * by);
        *b *= by;
        if *kind != KIND_SLANT {
            *a *= by; // not a length there
        }
    }

    /// The cheapest shader that can draw it.
    #[inline]
    fn shader(&self) -> Shader {
        match self.shape {
            [k, grey, ..] if k == 0.0 && grey == 0.0 => Shader::Plain,
            [k, ..] if k == KIND_BOX || k == KIND_RING => Shader::Box,
            [k, ..] if k == KIND_SLANT => Shader::Slant,
            _ => Shader::Full,
        }
    }

    /// The part between two heights (`axis` 1) or two places across (`axis` 0)
    /// in canvas pixels (`y0 < y1`, both inside it), or `None` for what can't be cut along them: turned quads,
    /// triangles and leaning boxes.
    fn between(&self, axis: usize, y0: f32, y1: f32) -> Option<Self> {
        let textured = self.shape[0] == 0.0;
        if self.rot != [1.0, 0.0] || !(textured || self.shader() == Shader::Box) {
            return None;
        }
        let mut i = *self;
        i.pos[axis] = (y0 + y1) * 0.5;
        i.size[axis] = y1 - y0;
        if textured {
            let top = self.pos[axis] - self.size[axis] * 0.5;
            let (v0, v1) = (self.uv[axis], self.uv[axis + 2]);
            let v = |y: f32| v0 + (v1 - v0) * (y - top) / self.size[axis];
            (i.uv[axis], i.uv[axis + 2]) = (v(y0), v(y1));
        } else {
            // Where the box's middle is, seen from the quad's.
            i.uv[axis] += self.pos[axis] - i.pos[axis];
        }
        Some(i)
    }

    /// Of one colour: drawn from its geometry, or from the texture's plain
    /// white patch at `white`.
    pub(crate) fn solid(&self, white: UvRect) -> bool {
        self.shape[0] != 0.0 || self.uv == [white.u0, white.v0, white.u1, white.v1]
    }

    /// The four corners in canvas space (for tests and hit-testing).
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let [c, s] = self.rot;
        let mut out = [[0.0; 2]; 4];
        for (i, (dx, dy)) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)]
            .into_iter()
            .enumerate()
        {
            let (lx, ly) = (dx * self.size[0], dy * self.size[1]);
            out[i] = [self.pos[0] + lx * c - ly * s, self.pos[1] + lx * s + ly * c];
        }
        out
    }
}

/// A contiguous run of instances sharing one texture (one draw call).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Batch {
    /// Texture bound for the run.
    pub texture: TextureId,
    /// First instance.
    pub start: u32,
    /// One past the last instance.
    pub end: u32,
    /// Where the run is drawn.
    pub kind: BatchKind,
    /// What draws the run.
    pub shader: Shader,
    /// Scissor rectangle in canvas pixels `[x, y, w, h]` (`None` = the
    /// whole canvas). See [`DrawList::set_clip`].
    pub clip: Option<[i32; 4]>,
    /// Instead of `clip`: only the screen pixels whose centre lies between
    /// these edges, `[x0, y0, x1, y1]` in canvas pixels. Areas side by side
    /// share no pixel and leave none out.
    pub pane: Option<[f32; 4]>,
}

/// An edge that what is drawn fades out towards, see [`DrawList::set_fade`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    /// The height up to which everything is as it is, canvas pixels.
    pub from: f32,
    /// The height where nothing is left. Smaller than `from`: the fade goes up.
    pub to: f32,
}

impl Fade {
    /// What is left at height `y`, 0..1.
    fn left(self, y: f32) -> f32 {
        ((self.to - y) / (self.to - self.from)).clamp(0.0, 1.0)
    }

    fn cut(self, inst: Instance, out: impl FnMut(Instance)) {
        let soft = [self.from.min(self.to), self.from.max(self.to)];
        cut(inst, 1, &[soft], |y| self.left(y), out);
    }
}

/// A place for a line too long for it, see [`DrawList::set_slot`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// Its left edge, canvas pixels.
    pub x0: f32,
    /// Its right edge.
    pub x1: f32,
    /// How far inside the left and the right edge things start to fade. 0:
    /// nothing is cut off on that side.
    pub fade: [f32; 2],
}

impl Slot {
    /// What is left at `x`, 0..1.
    fn left(self, x: f32) -> f32 {
        let side = |into: f32, fade: f32| {
            if fade > 0.0 {
                (into / fade).clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        side(x - self.x0, self.fade[0]) * side(self.x1 - x, self.fade[1])
    }

    fn cut(self, inst: Instance, out: impl FnMut(Instance)) {
        let soft = [
            [self.x0, self.x0 + self.fade[0]],
            [self.x1 - self.fade[1], self.x1],
        ];
        cut(inst, 0, &soft, |x| self.left(x), out);
    }
}

/// Hands `inst` to `out` in strips along `axis` that share their edges
/// exactly: thin ones in the `soft` stretches, whole ones between them, each
/// as strong as `left` says at its middle.
fn cut(
    inst: Instance,
    axis: usize,
    soft: &[[f32; 2]],
    left: impl Fn(f32) -> f32,
    mut out: impl FnMut(Instance),
) {
    /// Canvas pixels to a strip.
    const STEP: f32 = 1.0;
    let mut put = |mut i: Instance, left: f32| {
        i.color = i.color.map(|c| c * left);
        if left > 0.0 {
            out(i);
        }
    };
    let half = inst.size[axis] * 0.5;
    let (mut y, end) = (inst.pos[axis] - half, inst.pos[axis] + half);
    while y < end {
        let next = match soft.iter().find(|[lo, hi]| (*lo..*hi).contains(&y)) {
            Some([lo, hi]) => (lo + (((y - lo) / STEP).floor() + 1.0) * STEP).min(*hi),
            None => soft
                .iter()
                .map(|s| s[0])
                .filter(|lo| *lo > y)
                .fold(end, f32::min),
        }
        .min(end);
        let Some(strip) = inst.between(axis, y, next) else {
            return put(inst, left(inst.pos[axis]));
        };
        put(strip, left((y + next) * 0.5));
        y = next;
    }
}

/// The fragment shaders, cheapest first. A weak GPU pays for every branch of
/// [`Shader::Full`] on every pixel, so most of the screen avoids it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shader {
    /// Textured quads in their own colours.
    #[default]
    Plain,
    /// Filled boxes and box outlines, with rounded corners.
    Box,
    /// Leaning boxes.
    Slant,
    /// Triangles, grey pictures, and all the others but leaning boxes.
    Full,
    /// Pictures through the frame's tone map.
    Tone,
    /// The picture behind everything, in unblended pieces (`simplify.rs`).
    Backdrop,
    /// The same, through the tone map.
    ToneBackdrop,
}

/// Where a [`Batch`] is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatchKind {
    /// Straight onto the frame.
    #[default]
    Main,
    /// Into the tone layer (an offscreen canvas composited later).
    Layer,
    /// The tone layer composited onto the frame through the tone map
    /// (one canvas-sized quad).
    Composite,
    /// A [`crate::ScenePart`] straight onto the frame (`texture` is unused).
    Scene,
}

/// Instances in painter's order, split into batches when the texture changes.
/// Buffers are reused frame to frame (no per-frame allocation once warmed up).
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    /// All instances.
    pub instances: Vec<Instance>,
    /// Draw calls.
    pub batches: Vec<Batch>,
    /// Instances pushed now go into the tone layer.
    in_layer: bool,
    /// Instances pushed now are clipped to this canvas rectangle.
    clip: Option<[i32; 4]>,
    /// Instances pushed now fade out towards an edge.
    fade: Option<Fade>,
    /// Instances pushed now only show in this slot.
    slot: Option<Slot>,
}

impl DrawList {
    /// Forget everything (keeps capacity).
    pub fn clear(&mut self) {
        self.instances.clear();
        self.batches.clear();
        self.in_layer = false;
        self.clip = None;
        self.fade = None;
        self.slot = None;
    }

    /// Fades following instances out towards an edge, whatever is behind
    /// them, or stops that with `None`. They are cut into strips for it, but
    /// need no more draw calls: fine for a row at the end of a list.
    pub fn set_fade(&mut self, fade: Option<Fade>) {
        self.fade = fade;
    }

    /// Shows following instances only between two places across, fading out
    /// towards them, or stops that with `None`: for a line that scrolls. Cut
    /// into strips like [`set_fade`](Self::set_fade), and goes together with it.
    pub fn set_slot(&mut self, slot: Option<Slot>) {
        self.slot = slot;
    }

    /// Clip following instances to `rect` (canvas pixels, rounded out to
    /// whole pixels), or stop clipping with `None`. Each change starts a new
    /// batch, so keep clipped runs short and few (a preview box, a list).
    pub fn set_clip(&mut self, rect: Option<crate::Rect>) {
        self.clip = rect.map(|r| {
            let x0 = r.x.floor() as i32;
            let y0 = r.y.floor() as i32;
            let x1 = (r.x + r.w).ceil() as i32;
            let y1 = (r.y + r.h).ceil() as i32;
            [x0, y0, (x1 - x0).max(0), (y1 - y0).max(0)]
        });
    }

    /// The clip rectangle in effect (canvas pixels `[x, y, w, h]`).
    pub fn clip(&self) -> Option<[i32; 4]> {
        self.clip
    }

    /// Append one instance.
    #[inline]
    pub fn push(&mut self, texture: TextureId, inst: Instance) {
        match self.fade {
            None => self.push_slotted(texture, inst),
            Some(fade) => fade.cut(inst, |i| self.push_slotted(texture, i)),
        }
    }

    #[inline]
    fn push_slotted(&mut self, texture: TextureId, inst: Instance) {
        match self.slot {
            None => self.append(texture, inst),
            Some(slot) => slot.cut(inst, |i| self.append(texture, i)),
        }
    }

    #[inline]
    fn append(&mut self, texture: TextureId, inst: Instance) {
        let i = self.instances.len() as u32;
        self.instances.push(inst);
        let kind = if self.in_layer {
            BatchKind::Layer
        } else {
            BatchKind::Main
        };
        let shader = inst.shader();
        match self.batches.last_mut() {
            Some(b)
                if b.texture == texture
                    && b.end == i
                    && b.kind == kind
                    && b.shader == shader
                    && b.clip == self.clip =>
            {
                b.end = i + 1
            }
            _ => self.batches.push(Batch {
                texture,
                start: i,
                end: i + 1,
                kind,
                shader,
                clip: self.clip,
                pane: None,
            }),
        }
    }

    /// Following instances go into the tone layer, until [`end_layer`](Self::end_layer).
    pub fn begin_layer(&mut self) {
        self.in_layer = true;
    }

    /// Back to the frame: composites the layer here as `quad` (a canvas-sized
    /// instance). Does nothing unless a layer was begun.
    pub fn end_layer(&mut self, quad: Instance) {
        if !std::mem::take(&mut self.in_layer) {
            return;
        }
        let i = self.instances.len() as u32;
        self.instances.push(quad);
        self.batches.push(Batch {
            texture: TextureId::LAYER,
            start: i,
            end: i + 1,
            kind: BatchKind::Composite,
            shader: Shader::Tone,
            clip: None,
            pane: None,
        });
    }

    /// The one picture the layer holds, if that is all there is in it.
    pub(crate) fn lone_layer_picture(&self) -> Option<(TextureId, Instance)> {
        let last = self.batches.last().filter(|_| self.in_layer)?;
        let before = self.batches.len().checked_sub(2);
        let alone = before.is_none_or(|b| self.batches[b].kind != BatchKind::Layer);
        let picture = alone
            && last.kind == BatchKind::Layer
            && last.end - last.start == 1
            && last.shader == Shader::Plain
            && last.clip.is_none();
        picture.then(|| (last.texture, self.instances[last.start as usize]))
    }

    /// Like [`end_layer`](Self::end_layer) for a layer of one picture that
    /// needs no layer: it is drawn onto the frame through the tone map.
    pub(crate) fn end_layer_directly(&mut self, picture: Instance) {
        self.in_layer = false;
        if let (Some(b), Some(i)) = (self.batches.last_mut(), self.instances.last_mut()) {
            *i = picture;
            b.kind = BatchKind::Composite;
            b.shader = Shader::Tone;
        }
    }

    /// Like [`end_layer`](Self::end_layer) for a layer of one picture that
    /// goes through the tone map on its way into the layer (`picture`, for
    /// [`Shader::ToneBackdrop`]) and is drawn from there as `quad`.
    pub(crate) fn end_toned_layer(&mut self, picture: Instance, quad: Instance) {
        self.in_layer = false;
        if let (Some(b), Some(i)) = (self.batches.last_mut(), self.instances.last_mut()) {
            *i = picture;
            b.shader = Shader::ToneBackdrop;
        }
        self.push(TextureId::LAYER, quad);
    }

    /// Back to the frame without compositing: what went into the layer is
    /// drawn straight onto the frame instead. The same picture, for a layer
    /// whose tone map changes nothing.
    pub fn flatten_layer(&mut self) {
        if !std::mem::take(&mut self.in_layer) {
            return;
        }
        for b in &mut self.batches {
            if b.kind == BatchKind::Layer {
                b.kind = BatchKind::Main;
            }
        }
    }

    /// Every instance in the layer, if they are all single-colour shapes with
    /// normal blending; else `None`. `white`: [`crate::Shape::White`]'s place;
    /// `most`: how big they may be, in canvas pixels.
    pub(crate) fn solid_layer(&mut self, white: UvRect, most: f32) -> Option<Vec<&mut Instance>> {
        if !self.in_layer {
            return None;
        }
        let first = self
            .batches
            .iter()
            .find(|b| b.kind == BatchKind::Layer)
            .map_or(self.instances.len(), |b| b.start as usize);
        let layer = &mut self.instances[first..];
        // Alpha 0 with colour is additive light.
        let solid =
            |i: &Instance| i.solid(white) && i.color[3] > 0.0 && i.size[0].max(i.size[1]) <= most;
        layer.iter().all(solid).then(|| layer.iter_mut().collect())
    }

    /// A picture of [`crate::Scene`] filling `quad`. Nothing inside the tone
    /// layer.
    pub fn scene(&mut self, quad: Instance) {
        if self.in_layer {
            return;
        }
        let i = self.instances.len() as u32;
        self.instances.push(quad);
        self.batches.push(Batch {
            texture: TextureId::ATLAS,
            start: i,
            end: i + 1,
            kind: BatchKind::Scene,
            shader: Shader::Full,
            clip: self.clip,
            pane: None,
        });
    }

    /// True while instances go into the tone layer.
    pub fn in_layer(&self) -> bool {
        self.in_layer
    }

    /// Append a sprite.
    #[inline]
    pub fn sprite(&mut self, s: &Sprite) {
        self.push(
            s.texture,
            Instance::new(s.center, s.size, s.rotation, s.uv, s.color, s.blend),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_cuts_and_thins_out() {
        let mut dl = DrawList::default();
        dl.set_fade(Some(Fade {
            from: 10.0,
            to: 20.0,
        }));
        let size = [4.0, 20.0];
        let at = [2.0, 15.0];
        let uv = UvRect::FULL;
        let quad = Instance::new(at, size, 0.0, uv, Color::WHITE, Blend::Alpha);
        dl.push(TextureId::ATLAS, quad);
        // From 5 to 10 whole, then in strips, and nothing past 20.
        let strips: Vec<_> = dl
            .instances
            .iter()
            .map(|i| (i.pos[1] - i.size[1] * 0.5, i.size[1], i.color[3]))
            .collect();
        assert_eq!(strips.len(), 11);
        assert_eq!(strips[0], (5.0, 5.0, 1.0));
        for (k, (y, h, left)) in strips[1..].iter().enumerate() {
            assert_eq!((*y, *h), (10.0 + k as f32, 1.0));
            assert!((left - (0.95 - 0.1 * k as f32)).abs() < 1e-5);
        }
        assert_eq!(dl.batches.len(), 1);
        // Each strip shows its own part of the picture.
        assert_eq!(dl.instances[0].uv, [0.0, 0.0, 1.0, 0.25]);
        assert_eq!(dl.instances[2].uv, [0.0, 0.3, 1.0, 0.35]);

        // Upwards, a rounded box: its middle stays where it was.
        dl.clear();
        dl.set_fade(Some(Fade {
            from: 20.0,
            to: 10.0,
        }));
        let b = Instance::smooth_box(at, size, 0.0, 2.0, Color::WHITE, Blend::Alpha);
        dl.push(TextureId::ATLAS, b);
        assert!(dl.instances[0].pos[1] > 10.0);
        for i in &dl.instances {
            assert_eq!(i.pos[1] + i.uv[1], 15.0);
            assert_eq!(i.uv[3], 10.0);
        }
        assert_eq!(dl.instances.last().map(|i| i.color[3]), Some(1.0));

        // What can't be cut is as strong as the fade is at its middle.
        dl.clear();
        dl.set_fade(Some(Fade {
            from: 10.0,
            to: 20.0,
        }));
        let turned = Instance::new(at, size, 1.0, uv, Color::WHITE, Blend::Alpha);
        dl.push(TextureId::ATLAS, turned);
        assert_eq!(dl.instances.len(), 1);
        assert_eq!(dl.instances[0].color[3], 0.5);
    }

    #[test]
    fn a_slot_cuts_off_both_sides() {
        let mut dl = DrawList::default();
        dl.set_slot(Some(Slot {
            x0: 10.0,
            x1: 40.0,
            fade: [4.0, 2.0],
        }));
        let quad = |x: f32, w: f32| {
            let (at, size) = ([x + w * 0.5, 5.0], [w, 10.0]);
            Instance::new(at, size, 0.0, UvRect::FULL, Color::WHITE, Blend::Alpha)
        };
        dl.push(TextureId::ATLAS, quad(0.0, 50.0));
        let strips: Vec<_> = dl
            .instances
            .iter()
            .map(|i| (i.pos[0] - i.size[0] * 0.5, i.size[0], i.color[3]))
            .collect();
        assert_eq!(strips.len(), 4 + 1 + 2);
        assert_eq!(strips[0], (10.0, 1.0, 0.125));
        assert_eq!(strips[4], (14.0, 24.0, 1.0));
        assert_eq!(strips[6], (39.0, 1.0, 0.25));
        assert_eq!(dl.instances[4].uv, [0.28, 0.0, 0.76, 1.0]);
        // Wholly outside or inside.
        dl.clear();
        dl.set_slot(Some(Slot {
            x0: 10.0,
            x1: 40.0,
            fade: [4.0, 0.0],
        }));
        dl.push(TextureId::ATLAS, quad(0.0, 9.0));
        assert!(dl.instances.is_empty());
        // Nothing hidden on the right: letters may hang over that edge.
        dl.push(TextureId::ATLAS, quad(20.0, 21.0));
        let widths: f32 = dl.instances.iter().map(|i| i.size[0]).sum();
        assert_eq!(widths, 21.0);
        assert!(dl.instances.iter().all(|i| i.color[3] == 1.0));
    }

    #[test]
    fn clip_changes_start_new_batches() {
        let mut dl = DrawList::default();
        let i = Instance::new(
            [0.0; 2],
            [1.0; 2],
            0.0,
            UvRect::FULL,
            Color::WHITE,
            Blend::Alpha,
        );
        dl.push(TextureId::ATLAS, i);
        dl.set_clip(Some(crate::Rect::new(10.2, 20.0, 30.5, 40.0)));
        dl.push(TextureId::ATLAS, i);
        dl.push(TextureId::ATLAS, i);
        dl.set_clip(None);
        dl.push(TextureId::ATLAS, i);
        let clips: Vec<_> = dl
            .batches
            .iter()
            .map(|b| (b.end - b.start, b.clip))
            .collect();
        assert_eq!(
            clips,
            vec![(1, None), (2, Some([10, 20, 31, 40])), (1, None)]
        );
    }

    #[test]
    fn batches_split_only_on_texture_change() {
        let mut dl = DrawList::default();
        let a = TextureId::ATLAS;
        let b = TextureId(3);
        for _ in 0..100 {
            dl.push(a, Instance::default());
        }
        dl.push(b, Instance::default());
        dl.push(a, Instance::default());
        assert_eq!(dl.batches.len(), 3);
        assert_eq!(
            dl.batches[0],
            Batch {
                texture: a,
                start: 0,
                end: 100,
                kind: BatchKind::Main,
                shader: Shader::Plain,
                clip: None,
                pane: None,
            }
        );
        assert_eq!(
            dl.batches[2],
            Batch {
                texture: a,
                start: 101,
                end: 102,
                kind: BatchKind::Main,
                shader: Shader::Plain,
                clip: None,
                pane: None,
            }
        );
        let cap = dl.instances.capacity();
        dl.clear();
        assert!(dl.instances.is_empty() && dl.instances.capacity() == cap);
    }

    #[test]
    fn layer_batches_split_and_composite() {
        let mut dl = DrawList::default();
        let a = TextureId::ATLAS;
        dl.push(a, Instance::default());
        dl.begin_layer();
        dl.push(a, Instance::default());
        dl.push(a, Instance::default());
        dl.end_layer(Instance::default());
        dl.push(a, Instance::default());
        let kinds: Vec<_> = dl
            .batches
            .iter()
            .map(|b| (b.kind, b.end - b.start))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (BatchKind::Main, 1),
                (BatchKind::Layer, 2),
                (BatchKind::Composite, 1),
                (BatchKind::Main, 1),
            ]
        );
        // end_layer without begin_layer adds nothing.
        dl.end_layer(Instance::default());
        assert_eq!(dl.batches.len(), 4);
        dl.begin_layer();
        dl.clear();
        assert!(!dl.in_layer());
    }

    #[test]
    fn runs_take_the_cheapest_shader() {
        let mut dl = DrawList::default();
        let a = TextureId::ATLAS;
        let r = crate::Rect::new(0.0, 0.0, 10.0, 10.0);
        dl.push(a, Instance::default());
        dl.push(a, Instance::default().greyed(false));
        dl.push(
            a,
            Instance::smooth_box([5.0; 2], [9.0; 2], 0.0, 2.0, Color::WHITE, Blend::Alpha),
        );
        dl.push(a, Instance::slant(r, 0.2, Color::WHITE));
        dl.push(a, Instance::default().greyed(true));
        dl.push(a, Instance::default());
        let runs: Vec<_> = dl
            .batches
            .iter()
            .map(|b| (b.shader, b.end - b.start))
            .collect();
        assert_eq!(
            runs,
            vec![
                (Shader::Plain, 2),
                (Shader::Box, 1),
                (Shader::Slant, 1),
                (Shader::Full, 1),
                (Shader::Plain, 1)
            ]
        );
    }

    #[test]
    fn a_flattened_layer_is_drawn_on_the_frame() {
        let mut dl = DrawList::default();
        dl.begin_layer();
        dl.push(TextureId::ATLAS, Instance::default());
        dl.flatten_layer();
        assert!(!dl.in_layer());
        assert_eq!(dl.batches.len(), 1);
        assert_eq!(dl.batches[0].kind, BatchKind::Main);
    }

    #[test]
    fn rotation_and_additive() {
        let inst = Instance::new(
            [10.0, 10.0],
            [4.0, 2.0],
            std::f32::consts::FRAC_PI_2,
            UvRect::FULL,
            Color::rgba(1.0, 0.0, 0.0, 0.5),
            Blend::Additive,
        );
        assert_eq!(inst.color, [0.5, 0.0, 0.0, 0.0]);
        let c = inst.corners();
        // Rotated 90° clockwise: the top-left corner moves to the top-right.
        assert!(
            (c[0][0] - 11.0).abs() < 1e-5 && (c[0][1] - 8.0).abs() < 1e-5,
            "{:?}",
            c[0]
        );
    }

    #[test]
    fn instance_layout_is_tight() {
        assert_eq!(std::mem::size_of::<Instance>(), 72);
    }
}
