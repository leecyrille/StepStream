//! Fewer pixels for the same picture.
//!
//! On built-in graphics a full-screen quad at 4K costs milliseconds, most of
//! it reading and writing memory, and blending costs twice what covering
//! does. A song's frame starts with a picture over the whole screen, and
//! then shades large parts of it: behind the lanes, behind the numbers. So
//! before a frame is drawn, this
//! * drops everything under the last picture that hides the whole canvas;
//! * cuts that picture into pieces along the edges of the plain boxes above
//!   it and works the boxes into the pieces' colours. Each pixel is then
//!   written once, unblended. What was drawn between the two (the light of a
//!   combo, the lines of the built-in visualizer) comes after that, as dark
//!   as the boxes over it would have made it.
//!
//! The result is the same up to the rounding of 8-bit colours, except that
//! added light which went past white under a box is a little lighter.

use crate::math::UvRect;
use crate::sprite::{Batch, BatchKind, DrawList, Instance, Shader, TextureId};

/// Boxes smaller than this share of the canvas are left alone.
const MIN_BOX: f32 = 0.004;
/// Pieces at most (a stop for odd screens; a song has about 40).
const MAX_PIECES: usize = 200;
/// Boxes this big are worth moving what lies under them.
const HUGE_BOX: f32 = 0.1;
/// Quads to move at most.
const MAX_MOVED: usize = 2000;

/// Cells of the map of what has been drawn so far.
const COLS: usize = 128;
const ROWS: usize = 72;

/// `[x0, y0, x1, y1]` in canvas pixels.
type Edges = [f32; 4];

fn overlap(a: Edges, b: Edges) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// What boxes do to something under them: `colour * keep + add * alpha`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shade {
    keep: f32,
    add: [f32; 3],
}

impl Shade {
    const NONE: Shade = Shade {
        keep: 1.0,
        add: [0.0; 3],
    };

    /// One more box, of the premultiplied colour `c`.
    fn cover(&mut self, c: [f32; 4]) {
        let k = 1.0 - c[3];
        self.keep *= k;
        for (a, c) in self.add.iter_mut().zip(c) {
            *a = *a * k + c;
        }
    }

    /// The premultiplied colour `c` under the boxes.
    fn over(&self, c: [f32; 4]) -> [f32; 4] {
        let rgb = |n: usize| c[n] * self.keep + self.add[n] * c[3];
        [rgb(0), rgb(1), rgb(2), c[3]]
    }
}

/// A part of the picture and what the boxes over it do to it:
/// `min(texture * tint + light, 1)` under `shade`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    at: Edges,
    light: [f32; 3],
    shade: Shade,
    /// What the boxes do to the quads between them and the picture.
    between: Shade,
}

impl Piece {
    fn whole([w, h]: [f32; 2]) -> Self {
        Self {
            at: [0.0, 0.0, w, h],
            light: [0.0; 3],
            shade: Shade::NONE,
            between: Shade::NONE,
        }
    }

    fn cover(&mut self, c: [f32; 4]) {
        if c[3] == 0.0 {
            for (l, c) in self.light.iter_mut().zip(c) {
                *l += c;
            }
            return;
        }
        self.shade.cover(c);
    }
}

/// A quad that is still drawn by itself.
struct Quad {
    at: Edges,
    instance: u32,
    batch: usize,
    /// Of one colour.
    solid: bool,
}

/// Which cells something was drawn in.
struct Drawn {
    rows: [u128; ROWS],
    /// Cells per canvas pixel.
    per_px: [f32; 2],
}

impl Drawn {
    fn new(canvas: [f32; 2]) -> Self {
        Self {
            rows: [0; ROWS],
            per_px: [COLS as f32 / canvas[0], ROWS as f32 / canvas[1]],
        }
    }

    /// The rows and the columns (as a mask) `e`, inside the canvas, touches;
    /// maybe one more. Without `floor` and `ceil`: a program that runs on any
    /// 64-bit processor calls a function for each of them.
    fn cells(&self, e: Edges) -> (std::ops::Range<usize>, u128) {
        let span = |lo: f32, hi: f32, per_px: f32, n: usize| {
            let a = ((lo * per_px) as usize).min(n - 1);
            let b = ((hi * per_px) as usize).min(n - 1);
            (a, b.max(a))
        };
        let (a, b) = span(e[0], e[2], self.per_px[0], COLS);
        let mask = (u128::MAX >> (COLS - 1 - (b - a))) << a;
        let (top, bottom) = span(e[1], e[3], self.per_px[1], ROWS);
        (top..bottom + 1, mask)
    }

    fn mark(&mut self, e: Edges) {
        let (rows, mask) = self.cells(e);
        for r in &mut self.rows[rows] {
            *r |= mask;
        }
    }

    fn touches(&self, e: Edges) -> bool {
        let (rows, mask) = self.cells(e);
        self.rows[rows].iter().any(|r| r & mask != 0)
    }
}

/// The box round everything `i` may draw (`straight`: it isn't turned).
fn bounds(i: &Instance, straight: bool) -> Edges {
    let [c, s] = if straight { [1.0, 0.0] } else { i.rot };
    let hw = 0.5 * ((i.size[0] * c).abs() + (i.size[1] * s).abs());
    let hh = 0.5 * ((i.size[0] * s).abs() + (i.size[1] * c).abs());
    [i.pos[0] - hw, i.pos[1] - hh, i.pos[0] + hw, i.pos[1] + hh]
}

fn covers(e: Edges, [w, h]: [f32; 2]) -> bool {
    e[0] <= 0.0 && e[1] <= 0.0 && e[2] >= w && e[3] >= h
}

/// What a draw list needs to know about the frame.
pub(crate) struct Look<'a> {
    pub canvas: [f32; 2],
    /// [`crate::Shape::White`]'s place in the atlas.
    pub white: UvRect,
    /// Textures without a transparent pixel.
    pub opaque: &'a dyn Fn(TextureId) -> bool,
}

impl Look<'_> {
    fn is_white(&self, b: &Batch, i: &Instance) -> bool {
        let w = self.white;
        b.texture == TextureId::ATLAS && i.uv == [w.u0, w.v0, w.u1, w.v1]
    }

    /// `i` hides the whole canvas.
    fn hides_all(&self, b: &Batch, i: &Instance) -> bool {
        let whole = match (b.kind, b.shader) {
            (BatchKind::Main, Shader::Plain) => {
                self.is_white(b, i) || (b.texture != TextureId::ATLAS && (self.opaque)(b.texture))
            }
            (BatchKind::Composite, Shader::Tone) => (self.opaque)(b.texture),
            _ => false,
        };
        whole && b.clip.is_none() && i.color[3] >= 1.0 && hides_canvas(i, self.canvas)
    }

    /// `i` is a plain box to work into the picture.
    fn is_box(&self, b: &Batch, i: &Instance) -> bool {
        b.kind == BatchKind::Main
            && b.shader == Shader::Plain
            && b.clip.is_none()
            && i.rot == [1.0, 0.0]
            && self.is_white(b, i)
    }
}

/// Does all of the above to `draw`. Boxes worked into the picture stay in
/// the instance list without a size, so that the batches needn't move.
pub(crate) fn simplify(draw: &mut DrawList, look: &Look<'_>) {
    let Some((first, at)) = draw.batches.iter().enumerate().rev().find_map(|(n, b)| {
        (b.start..b.end)
            .rev()
            .find(|&i| look.hides_all(b, &draw.instances[i as usize]))
            .map(|i| (n, i))
    }) else {
        return;
    };
    let picture = draw.batches[first];
    let back = draw.instances[at as usize];
    let [w, h] = look.canvas;
    let mut pieces = vec![Piece::whole(look.canvas)];
    let mut drawn = Drawn::new(look.canvas);
    // What is left as it is, for the exact look.
    let mut left: Vec<Quad> = Vec::with_capacity(draw.instances.len());
    let mut movable = true;
    // Those of them that go between the picture and later boxes, and the
    // first instance after them.
    let mut moved: Option<(Vec<Quad>, u32)> = None;
    for (n, b) in draw.batches.iter().enumerate().skip(first) {
        if b.kind == BatchKind::Layer {
            movable = false;
            continue;
        }
        for i in b.start.max(at + 1)..b.end {
            let inst = &mut draw.instances[i as usize];
            let e = bounds(inst, false);
            let e = [e[0].max(0.0), e[1].max(0.0), e[2].min(w), e[3].min(h)];
            if e[0] >= e[2] || e[1] >= e[3] {
                continue;
            }
            let share = (e[2] - e[0]) * (e[3] - e[1]) / (w * h);
            if share >= MIN_BOX && pieces.len() < MAX_PIECES && look.is_box(b, inst) {
                // The map is quick, but can't tell boxes side by side apart.
                let mut free = !drawn.touches(e) || !left.iter().any(|l| overlap(l.at, e));
                if !free
                    && moved.is_none()
                    && movable
                    && share >= HUGE_BOX
                    && left.len() <= MAX_MOVED
                {
                    moved = Some((std::mem::take(&mut left), i));
                    drawn = Drawn::new(look.canvas);
                    free = true;
                }
                // A colour can't be worked into a quad of many colours.
                let mixes = inst.color[..3] == [0.0; 3]
                    || !moved
                        .iter()
                        .flat_map(|m| &m.0)
                        .any(|q| !q.solid && overlap(q.at, e));
                if free && mixes && work_in(&mut pieces, e, inst.color, moved.is_some()) {
                    inst.size = [0.0; 2];
                    continue;
                }
            }
            movable &= b.kind == BatchKind::Main && b.clip.is_none();
            drawn.mark(e);
            left.push(Quad {
                at: e,
                instance: i,
                batch: n,
                solid: inst.solid(look.white),
            });
        }
    }

    // The picture's pieces go to the end of the list and are drawn first.
    let start = draw.instances.len() as u32;
    let place = bounds(&back, true);
    let solid = look.is_white(&picture, &back);
    draw.instances
        .extend(pieces.iter().map(|p| encode(p, &back, place, solid)));
    let backdrop = Batch {
        start,
        end: draw.instances.len() as u32,
        kind: BatchKind::Main,
        shader: match picture.kind {
            BatchKind::Composite => Shader::ToneBackdrop,
            _ => Shader::Backdrop,
        },
        ..picture
    };
    let (quads, rest) = moved.unwrap_or((Vec::new(), at + 1));
    let between = move_quads(draw, &pieces, &quads);
    // What fills the tone layer stays if the picture is made from it.
    let needs_layer = picture.texture == TextureId::LAYER;
    let rest = draw.batches[first..]
        .iter()
        .filter(|b| b.end > rest)
        .map(|b| Batch {
            start: b.start.max(rest),
            ..*b
        });
    draw.batches = draw.batches[..first]
        .iter()
        .filter(|b| b.kind == BatchKind::Layer && needs_layer)
        .copied()
        .chain([backdrop])
        .chain(between)
        .chain(rest)
        .collect();
}

/// Draws the `quads` that lie between the picture and the boxes worked into
/// its `pieces` again, each with the colours it has under those boxes.
/// Returns the batches.
fn move_quads(draw: &mut DrawList, pieces: &[Piece], quads: &[Quad]) -> Vec<Batch> {
    let inside = |a: Edges, b: Edges| a[0] >= b[0] && a[1] >= b[1] && a[2] <= b[2] && a[3] <= b[3];
    let mut whole = Vec::new();
    let mut cut = Vec::new();
    for p in pieces.iter().filter(|p| p.between.keep > 0.0) {
        let here = || quads.iter().filter(|q| overlap(q.at, p.at));
        let pane = here().any(|q| !inside(q.at, p.at)).then_some(p.at);
        let batches = if pane.is_some() { &mut cut } else { &mut whole };
        for q in here() {
            batches.push((q.batch, q.instance, p.between, pane));
        }
    }
    let mut batches: Vec<Batch> = Vec::new();
    for (batch, instance, shade, pane) in whole.into_iter().chain(cut) {
        let b = draw.batches[batch];
        let mut i = draw.instances[instance as usize];
        i.color = shade.over(i.color);
        let n = draw.instances.len() as u32;
        draw.instances.push(i);
        match batches.last_mut() {
            Some(l) if (l.texture, l.shader, l.pane) == (b.texture, b.shader, pane) => {
                l.end = n + 1;
            }
            _ => batches.push(Batch {
                start: n,
                end: n + 1,
                pane,
                ..b
            }),
        }
    }
    batches
}

/// Works a box of colour `c` into the `pieces` it lies over, cutting those
/// it covers in part. False (and nothing changed) if it can't be done.
/// `between`: there are quads under it that aren't part of the picture.
fn work_in(pieces: &mut Vec<Piece>, e: Edges, c: [f32; 4], between: bool) -> bool {
    // Light over a box that is there already would have to come after it.
    let shaded = |p: &Piece| p.shade != Shade::NONE && overlap(p.at, e);
    if c[3] == 0.0 && pieces.iter().any(shaded) {
        return false;
    }
    for n in 0..pieces.len() {
        let p = pieces[n];
        let a = p.at;
        if !overlap(a, e) {
            continue;
        }
        let inside = [
            a[0].max(e[0]),
            a[1].max(e[1]),
            a[2].min(e[2]),
            a[3].min(e[3]),
        ];
        let around = [
            [a[0], a[1], a[2], inside[1]],
            [a[0], inside[3], a[2], a[3]],
            [a[0], inside[1], inside[0], inside[3]],
            [inside[2], inside[1], a[2], inside[3]],
        ];
        pieces.extend(
            around
                .into_iter()
                .filter(|r| r[0] < r[2] && r[1] < r[3])
                .map(|at| Piece { at, ..p }),
        );
        pieces[n].at = inside;
        pieces[n].cover(c);
        if between {
            pieces[n].between.cover(c);
        }
    }
    true
}

/// The whole of `picture`, which hides the canvas, for `vs_backdrop`.
pub(crate) fn whole(picture: &Instance, canvas: [f32; 2]) -> Instance {
    encode(&Piece::whole(canvas), picture, bounds(picture, true), false)
}

/// `picture`, not turned, reaches over the whole canvas.
pub(crate) fn hides_canvas(picture: &Instance, canvas: [f32; 2]) -> bool {
    picture.rot == [1.0, 0.0] && covers(bounds(picture, true), canvas)
}

/// `p` of the picture `back`, which lies at `place`, for `vs_backdrop` in
/// `sprite.wgsl`: corners instead of a centre and a size, so that pieces
/// next to each other share their edge to the last bit and leave no gap.
fn encode(p: &Piece, back: &Instance, place: Edges, solid: bool) -> Instance {
    let u =
        |x: f32| back.uv[0] + (back.uv[2] - back.uv[0]) * (x - place[0]) / (place[2] - place[0]);
    let v =
        |y: f32| back.uv[1] + (back.uv[3] - back.uv[1]) * (y - place[1]) / (place[3] - place[1]);
    let [x0, y0, x1, y1] = p.at;
    let uv = if solid {
        let (u, v) = (
            0.5 * (back.uv[0] + back.uv[2]),
            0.5 * (back.uv[1] + back.uv[3]),
        );
        [u, v, u, v]
    } else {
        [u(x0), v(y0), u(x1), v(y1)]
    };
    let [r, g, b, _] = back.color;
    Instance {
        pos: [x0, y0],
        size: [x1, y1],
        uv,
        color: [r, g, b, p.shade.keep],
        rot: [p.light[0], p.light[1]],
        shape: [p.light[2], p.shade.add[0], p.shade.add[1], p.shade.add[2]],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Blend, Color};

    const CANVAS: [f32; 2] = [1920.0, 1080.0];
    const WHITE: UvRect = UvRect {
        u0: 0.1,
        v0: 0.1,
        u1: 0.2,
        v1: 0.2,
    };
    const PICTURE: TextureId = TextureId(7);

    fn quad(e: Edges, uv: UvRect, color: Color, blend: Blend) -> Instance {
        Instance::new(
            [(e[0] + e[2]) * 0.5, (e[1] + e[3]) * 0.5],
            [e[2] - e[0], e[3] - e[1]],
            0.0,
            uv,
            color,
            blend,
        )
    }

    fn picture(draw: &mut DrawList) {
        let all = [0.0, 0.0, CANVAS[0], CANVAS[1]];
        draw.push(PICTURE, quad(all, UvRect::FULL, Color::WHITE, Blend::Alpha));
    }

    fn plain(draw: &mut DrawList, e: Edges, a: f32) {
        let c = Color::BLACK.with_alpha(a);
        draw.push(TextureId::ATLAS, quad(e, WHITE, c, Blend::Alpha));
    }

    fn glyph(draw: &mut DrawList, e: Edges) {
        draw.push(
            TextureId::ATLAS,
            quad(e, UvRect::FULL, Color::WHITE, Blend::Alpha),
        );
    }

    fn run(draw: &mut DrawList) -> Vec<Instance> {
        let look = Look {
            canvas: CANVAS,
            white: WHITE,
            opaque: &|t| t == PICTURE,
        };
        simplify(draw, &look);
        let b = draw.batches[0];
        if b.shader != Shader::Backdrop {
            return Vec::new();
        }
        draw.instances[b.start as usize..b.end as usize].to_vec()
    }

    fn area(p: &[Instance]) -> f32 {
        p.iter()
            .map(|i| (i.size[0] - i.pos[0]) * (i.size[1] - i.pos[1]))
            .sum()
    }

    #[test]
    fn boxes_go_into_the_picture_and_cover_it_once() {
        let mut d = DrawList::default();
        picture(&mut d);
        plain(&mut d, [100.0, 0.0, 700.0, 1080.0], 0.5);
        plain(&mut d, [500.0, 300.0, 1000.0, 1200.0], 0.5);
        let p = run(&mut d);
        assert!((area(&p) - 1920.0 * 1080.0).abs() < 1.0, "{}", area(&p));
        // Nothing else is left to draw.
        assert!(d.instances[1..3].iter().all(|i| i.size == [0.0; 2]));
        let at = |x: f32, y: f32| {
            let hit: Vec<_> = p
                .iter()
                .filter(|i| {
                    (i.pos[0]..i.size[0]).contains(&x) && (i.pos[1]..i.size[1]).contains(&y)
                })
                .collect();
            assert_eq!(hit.len(), 1, "at {x}, {y}");
            hit[0].color[3]
        };
        assert_eq!(at(50.0, 50.0), 1.0);
        assert_eq!(at(200.0, 50.0), 0.5);
        assert_eq!(at(600.0, 500.0), 0.25);
        assert_eq!(at(900.0, 500.0), 0.5);
    }

    #[test]
    fn a_box_over_something_drawn_stays_where_it_is() {
        let mut d = DrawList::default();
        picture(&mut d);
        d.set_clip(Some(crate::Rect::new(300.0, 300.0, 20.0, 40.0)));
        glyph(&mut d, [300.0, 300.0, 340.0, 340.0]);
        d.set_clip(None);
        plain(&mut d, [200.0, 200.0, 900.0, 900.0], 0.5);
        // Lies over the box that stayed, though not over the letter.
        plain(&mut d, [600.0, 600.0, 1200.0, 900.0], 0.5);
        // Beside both, but closer than the map can tell.
        plain(&mut d, [1201.0, 0.0, 1920.0, 1080.0], 0.5);
        run(&mut d);
        let kept: Vec<_> = d.instances[1..5].iter().map(|i| i.size[0] > 0.0).collect();
        assert_eq!(kept, [true, true, true, false]);
    }

    #[test]
    fn what_lies_under_a_box_is_drawn_after_it_and_darker() {
        let mut d = DrawList::default();
        picture(&mut d);
        // Beside the box, under it, and half and half.
        glyph(&mut d, [100.0, 100.0, 140.0, 140.0]);
        glyph(&mut d, [1300.0, 100.0, 1340.0, 140.0]);
        glyph(&mut d, [980.0, 100.0, 1020.0, 140.0]);
        plain(&mut d, [1000.0, 0.0, 1920.0, 1080.0], 0.75);
        glyph(&mut d, [1300.0, 100.0, 1340.0, 140.0]);
        // Over what stays: not worked in.
        plain(&mut d, [1200.0, 0.0, 1920.0, 1080.0], 0.5);
        let p = run(&mut d);
        assert_eq!(p.len(), 2);
        let seen: Vec<_> = d.batches[1..]
            .iter()
            .flat_map(|b| {
                let i = &d.instances[b.start as usize..b.end as usize];
                i.iter()
                    .filter(|i| i.size[0] > 0.0)
                    .map(|i| (i.pos[0], i.color[0], b.pane))
            })
            .collect();
        let (left, right) = ([0.0, 0.0, 1000.0, 1080.0], [1000.0, 0.0, 1920.0, 1080.0]);
        let mut under: Vec<_> = seen[..4].to_vec();
        under.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)));
        assert_eq!(
            under,
            [
                (120.0, 1.0, Some(left)),
                (1000.0, 1.0, Some(left)),
                (1000.0, 0.25, Some(right)),
                (1320.0, 0.25, Some(right)),
            ]
        );
        assert_eq!(seen[4..], [(1320.0, 1.0, None), (1560.0, 0.0, None)]);
    }

    #[test]
    fn everything_under_the_last_whole_picture_goes() {
        let mut d = DrawList::default();
        glyph(&mut d, [0.0, 0.0, 50.0, 50.0]);
        picture(&mut d);
        glyph(&mut d, [0.0, 0.0, 50.0, 50.0]);
        plain(&mut d, [0.0, 0.0, CANVAS[0], CANVAS[1]], 1.0);
        glyph(&mut d, [0.0, 0.0, 60.0, 60.0]);
        let p = run(&mut d);
        assert_eq!(p.len(), 1);
        assert_eq!(d.batches.len(), 2);
        let last = d.batches[1];
        assert_eq!((last.start, last.end), (4, 5));
    }

    #[test]
    fn light_comes_before_shade() {
        let all = [0.0, 0.0, CANVAS[0], CANVAS[1]];
        let gold = Color::rgba(1.0, 0.5, 0.0, 0.5);
        let mut d = DrawList::default();
        picture(&mut d);
        d.push(TextureId::ATLAS, quad(all, WHITE, gold, Blend::Additive));
        plain(&mut d, [0.0, 0.0, 960.0, 1080.0], 0.5);
        // Over the shade: has to stay.
        d.push(TextureId::ATLAS, quad(all, WHITE, gold, Blend::Additive));
        let p = run(&mut d);
        assert!(p.iter().all(|i| i.rot == [0.5, 0.25]));
        assert_eq!(d.instances[1].size, [0.0; 2]);
        assert!(d.instances[3].size[0] > 0.0);
    }

    #[test]
    fn a_picture_with_holes_is_left_alone() {
        let mut d = DrawList::default();
        let all = [0.0, 0.0, CANVAS[0], CANVAS[1]];
        d.push(
            TextureId(9),
            quad(all, UvRect::FULL, Color::WHITE, Blend::Alpha),
        );
        plain(&mut d, all, 0.5);
        let before = d.batches.clone();
        run(&mut d);
        assert_eq!(d.batches, before);
    }
}
