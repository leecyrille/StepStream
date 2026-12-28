//! Text: TTF loading (fontdue), a glyph cache living in the shared atlas, and layout.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

use fontdue::{Font, FontSettings};

use crate::atlas::{PackerMark, ShelfPacker};
use crate::color::Color;
use crate::math::UvRect;
use crate::runs::{Key, Letter, Runs};

/// Handle of a loaded font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontId(pub(crate) u16);

/// Horizontal alignment relative to the text position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Position is the left edge.
    #[default]
    Left,
    /// Position is the centre.
    Center,
    /// Position is the right edge.
    Right,
}

/// How to draw a piece of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Font size in canvas pixels (em height).
    pub px: f32,
    /// Fill colour.
    pub color: Color,
    /// Horizontal alignment.
    pub align: Align,
    /// Outline colour and thickness in canvas pixels (drawn as 8 offset copies).
    pub outline: Option<(Color, f32)>,
    /// Drop shadow colour and offset.
    pub shadow: Option<(Color, [f32; 2])>,
    /// Draw the letters' soft shape instead of the letters: a real blur of
    /// each glyph, for halos with no steps or edges.
    pub soft: Option<Soft>,
    /// Add the colour to what is behind instead of covering it (light).
    pub additive: bool,
    /// Drawn this many times bigger about the anchor, with the glyphs still
    /// rasterized at `px`: for text that pops, so an animation doesn't
    /// rasterize (and blur) every size on the way.
    pub zoom: f32,
    /// Letter-spaced: this much more between letters, which stand each on
    /// their own (no kerning, outlined one by one).
    pub spacing: Option<f32>,
}

/// A softened glyph: grown by `grow` pixels all round, then blurred to fade
/// out over about `blur` pixels. Whole pixels at the drawn size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Soft {
    /// Pixels the letter is thickened by, with round corners.
    pub grow: u8,
    /// Pixels the edge fades over (0: a clean, anti-aliased outline shape).
    pub blur: u8,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            px: 32.0,
            color: Color::WHITE,
            align: Align::Left,
            outline: None,
            shadow: None,
            soft: None,
            additive: false,
            zoom: 1.0,
            spacing: None,
        }
    }
}

impl TextStyle {
    /// Plain text of size `px`.
    pub fn new(px: f32) -> Self {
        Self {
            px,
            ..Self::default()
        }
    }

    /// Builder: colour.
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Builder: alignment.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Builder: outline.
    pub fn outline(mut self, color: Color, width: f32) -> Self {
        self.outline = Some((color, width));
        self
    }

    /// Builder: draw the letters' blurred shape (see [`Soft`]).
    pub fn soft(mut self, grow: u8, blur: u8) -> Self {
        self.soft = Some(Soft { grow, blur });
        self
    }

    /// Builder: draw `zoom` times bigger about the anchor.
    pub fn zoom(mut self, zoom: f32) -> Self {
        self.zoom = zoom;
        self
    }

    /// Builder: letter-spaced by `spacing` canvas pixels.
    pub fn spacing(mut self, spacing: f32) -> Self {
        self.spacing = Some(spacing);
        self
    }

    /// Builder: add light instead of covering.
    pub fn additive(mut self) -> Self {
        self.additive = true;
        self
    }

    /// Builder: drop shadow.
    pub fn shadow(mut self, color: Color, offset: [f32; 2]) -> Self {
        self.shadow = Some((color, offset));
        self
    }
}

/// A cached glyph bitmap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub uv: UvRect,
    pub w: f32,
    pub h: f32,
    /// Offset of the bitmap's left edge from the pen.
    pub xmin: f32,
    /// Offset of the bitmap's top edge above the baseline (positive = up).
    pub top: f32,
}

/// A glyph bitmap waiting to be uploaded to the GPU atlas.
pub(crate) struct PendingUpload {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// `pending` with neighbours in one row of the atlas joined, so a screen's
/// new letters are a few dozen uploads instead of hundreds.
pub(crate) fn join_uploads(mut pending: Vec<PendingUpload>) -> Vec<PendingUpload> {
    pending.sort_by_key(|p| (p.y, p.x));
    let mut out = Vec::new();
    for row in pending.chunk_by(|a, b| a.y == b.y && a.x + a.w == b.x) {
        // Rows are as high as their highest glyph, so what is under the
        // others is free.
        let w = row.iter().map(|p| p.w).sum::<u32>();
        let h = row.iter().map(|p| p.h).max().unwrap_or(0);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for p in row {
            for (y, line) in p.rgba.chunks_exact((p.w * 4) as usize).enumerate() {
                let start = (y * w as usize + (p.x - row[0].x) as usize) * 4;
                rgba[start..start + line.len()].copy_from_slice(line);
            }
        }
        let (x, y) = (row[0].x, row[0].y);
        out.push(PendingUpload { x, y, w, h, rgba });
    }
    out
}

/// Glyph bitmaps cached in the shared atlas.
pub(crate) struct GlyphCache {
    map: HashMap<(u16, u16, u16, Option<Soft>), Option<Glyph>>,
    pub pending: Vec<PendingUpload>,
    mark: Option<PackerMark>,
    /// How many times every glyph lost its place in the atlas.
    flushes: u32,
}

/// Fonts plus the glyph cache (separate fields so both can be borrowed at once).
pub(crate) struct TextSystem {
    pub fonts: Vec<Font>,
    pub glyphs: GlyphCache,
    /// Fonts tried, in order, for characters the requested font lacks
    /// (Korean, Japanese and Chinese song titles, mostly).
    pub fallbacks: Vec<u16>,
    /// Fallback fonts not loaded yet: loaded on a background thread the
    /// first time text needs a character in their ranges.
    lazy: Vec<(FallbackSource, LazyState)>,
    loaded_tx: Sender<(usize, Option<Font>)>,
    loaded_rx: Receiver<(usize, Option<Font>)>,
    /// Texts laid out before, with their glyphs as they were after
    /// `laid_out_after` flushes of the atlas.
    runs: Runs<Vec<Letter>>,
    laid_out_after: u32,
    sizes: RefCell<Runs<[f32; 2]>>,
}

/// A fallback font for some Unicode ranges, loaded only when needed.
#[derive(Clone, Debug)]
pub struct FallbackSource {
    /// Short name for the log ("Korean").
    pub name: String,
    /// Inclusive code point ranges this font is for.
    pub ranges: Vec<(u32, u32)>,
    /// Candidate files; the first that exists is used.
    pub paths: Vec<PathBuf>,
    /// Face index inside a .ttc collection.
    pub index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LazyState {
    Idle,
    Loading,
    Done,
}

/// A font plus the fallbacks to use for characters it has no glyph for.
#[derive(Clone, Copy)]
pub struct FontChain<'a> {
    pub fonts: &'a [Font],
    pub id: u16,
    pub fallbacks: &'a [u16],
}

impl<'a> FontChain<'a> {
    /// A single font with no fallbacks.
    pub fn single(font: &'a Font) -> Self {
        Self {
            fonts: std::slice::from_ref(font),
            id: 0,
            fallbacks: &[],
        }
    }

    fn primary(&self) -> &'a Font {
        &self.fonts[self.id as usize]
    }

    /// The font (index) and glyph to draw `c` with: the primary font when it
    /// has the glyph, else the first fallback that does, else the primary's
    /// missing-glyph box.
    fn pick(&self, c: char) -> (u16, u16) {
        let idx = self.primary().lookup_glyph_index(c);
        if idx != 0 || c.is_control() {
            return (self.id, idx);
        }
        for &f in self.fallbacks {
            if let Some(font) = self.fonts.get(f as usize) {
                let i = font.lookup_glyph_index(c);
                if i != 0 {
                    return (f, i);
                }
            }
        }
        (self.id, idx)
    }
}

/// Size key: text is rasterized at whole-pixel sizes. A fractional size
/// uses the next whole size up, drawn scaled down (see [`raster`]).
pub(crate) fn size_key(px: f32) -> u16 {
    (px - 1e-3).ceil().clamp(1.0, 1024.0) as u16
}

/// The whole-pixel size text at `px` is rasterized at, and the scale it is
/// drawn at. Whole sizes draw 1:1 snapped to pixels (crisp); fractional
/// ones scale smoothly, so text that grows (the song wheel's selected
/// row) changes size without stepping a pixel at a time.
pub(crate) fn raster(px: f32) -> (f32, f32) {
    let r = size_key(px) as f32;
    let k = px.clamp(1.0, 1024.0) / r;
    if (k - 1.0).abs() < 1e-4 {
        (r, 1.0)
    } else {
        (r, k)
    }
}

/// The whole-pixel size to rasterize text at `px` canvas pixels for a screen
/// with `scale` pixels per canvas pixel, and the canvas pixels one bitmap
/// pixel covers. Text at a whole canvas size is still: its bitmaps land 1:1
/// on screen pixels (the size rounded to a whole one). Fractional sizes are
/// text that grows or shrinks, scaled smoothly from the next size up.
pub(crate) fn screen_raster(px: f32, scale: f32) -> (f32, f32) {
    let px = px.clamp(1.0, 1024.0);
    if raster(px).1 == 1.0 {
        let r = (px * scale).round().max(1.0);
        if r <= 1024.0 {
            return (r, 1.0 / scale);
        }
    }
    let r = f32::from(size_key(px * scale));
    (r, px / r)
}

impl Soft {
    /// Halos blurred at least this much are drawn at canvas resolution and
    /// stretched: nobody can tell, and blurring them at 4K takes 8x as long.
    const WIDE: u8 = 4;

    /// The widest blur of a bitmap. A wider one is drawn smaller and stretched:
    /// without it, one song's letters filled the atlas, and blurring them held
    /// up a Raspberry Pi 4 for over a second (Dec 2026).
    const MOST: f32 = 12.0;

    /// How much smaller than the canvas this halo is drawn.
    pub(crate) fn shrink(self) -> f32 {
        (Self::MOST / f32::from(self.blur).max(1.0)).min(1.0)
    }

    /// `grow` and `blur` in the pixels of its bitmap.
    fn drawn(self) -> (f32, f32) {
        let k = self.shrink();
        let grow = match self.grow {
            0 => 0.0,
            // The brush starts at the middle of the letter's outermost
            // pixel, half a pixel inside its edge, whatever a pixel's size.
            g => (f32::from(g) - 0.5) * k + 0.5,
        };
        (grow, f32::from(self.blur) * k)
    }

    /// This halo for a screen with `scale` pixels per canvas pixel, and the
    /// scale to rasterize it for.
    pub(crate) fn on_screen(self, scale: f32) -> (Soft, f32) {
        if self.blur >= Self::WIDE {
            return (self, self.shrink());
        }
        let k = |v: u8| (f32::from(v) * scale).round().min(255.0) as u8;
        let s = Soft {
            grow: k(self.grow),
            blur: k(self.blur),
        };
        (s, scale)
    }
}

impl TextSystem {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            fonts: Vec::new(),
            glyphs: GlyphCache {
                map: HashMap::new(),
                pending: Vec::new(),
                mark: None,
                flushes: 0,
            },
            fallbacks: Vec::new(),
            lazy: Vec::new(),
            loaded_tx: tx,
            loaded_rx: rx,
            runs: Runs::new(),
            laid_out_after: 0,
            sizes: RefCell::new(Runs::new()),
        }
    }

    /// Set the lazily loaded fallback fonts (replaces any not loaded yet).
    pub fn set_lazy_fallbacks(&mut self, sources: Vec<FallbackSource>) {
        self.lazy = sources.into_iter().map(|s| (s, LazyState::Idle)).collect();
        self.forget_layouts();
    }

    /// Text may lay out differently from now on.
    fn forget_layouts(&mut self) {
        self.runs.clear();
        self.sizes.get_mut().clear();
    }

    /// Another frame starts.
    pub fn next_frame(&mut self) {
        self.poll_loaded();
        self.runs.next_frame();
        self.sizes.get_mut().next_frame();
    }

    /// `text`'s letters with their places around its anchor, laid out as
    /// `style` says, the glyphs rasterized (blurred by `soft`) at
    /// `screen_px`. Blank ones are left out.
    pub fn letters(
        &mut self,
        packer: &mut ShelfPacker,
        id: FontId,
        text: &str,
        style: &TextStyle,
        screen_px: f32,
        soft: Option<Soft>,
    ) -> &[Letter] {
        if self.fonts.get(id.0 as usize).is_none() {
            return &[];
        }
        if self.laid_out_after != self.glyphs.flushes {
            self.laid_out_after = self.glyphs.flushes;
            self.runs.clear();
        }
        let key = Key {
            font: id.0,
            px: [style.px, screen_px],
            align: style.align,
            soft,
            spacing: style.spacing,
        };
        self.request_for(id, text);
        let Self {
            fonts,
            glyphs,
            fallbacks,
            runs,
            ..
        } = self;
        let chain = FontChain {
            fonts,
            id: id.0,
            fallbacks,
        };
        runs.get(key, text, || {
            let mut out = Vec::with_capacity(text.len());
            let mut emit = |font, index, pen| {
                let f = &chain.fonts[font as usize];
                let g = glyphs.get(packer, FontId(font), f, index, screen_px, soft);
                out.extend(g.map(|glyph| Letter { glyph, pen }));
            };
            match style.spacing {
                Some(s) => layout_spaced(chain, text, style.px, style.align, s, emit),
                None => layout(chain, text, style.px, style.align, &mut emit),
            }
            out
        })
    }

    /// [`measure_chain`] for one of this system's fonts.
    pub fn measure(&self, id: FontId, text: &str, px: f32) -> [f32; 2] {
        let key = Key {
            font: id.0,
            px: [px, 0.0],
            align: Align::Left,
            soft: None,
            spacing: None,
        };
        let make = || measure_chain(self.chain(id), text, px);
        *self.sizes.borrow_mut().get(key, text, make)
    }

    /// Start loading the fallbacks for any character in `text` that no
    /// loaded font has. Cheap for ASCII.
    fn request_for(&mut self, id: FontId, text: &str) {
        if text.is_ascii() || self.lazy.is_empty() {
            return;
        }
        let mut want: Vec<usize> = Vec::new();
        for c in text.chars().filter(|c| !c.is_ascii() && !c.is_whitespace()) {
            if self.chain(id).pick(c).1 != 0 {
                continue;
            }
            let cp = c as u32;
            // The first source for this character that isn't done yet: load
            // it unless it's already on its way (the next one is only tried
            // once this one turns out not to have the character).
            let covers = |s: &FallbackSource| s.ranges.iter().any(|&(a, b)| (a..=b).contains(&cp));
            if let Some(i) = self
                .lazy
                .iter()
                .position(|(s, st)| *st != LazyState::Done && covers(s))
            {
                if self.lazy[i].1 == LazyState::Idle && !want.contains(&i) {
                    want.push(i);
                }
            }
        }
        for i in want {
            self.lazy[i].1 = LazyState::Loading;
            let src = self.lazy[i].0.clone();
            let tx = self.loaded_tx.clone();
            std::thread::Builder::new()
                .name(format!("font {}", src.name))
                .spawn(move || {
                    let t = std::time::Instant::now();
                    let font = src.paths.iter().find(|p| p.is_file()).and_then(|p| {
                        let bytes = std::fs::read(p).ok()?;
                        let settings = FontSettings {
                            collection_index: src.index,
                            ..FontSettings::default()
                        };
                        match Font::from_bytes(bytes, settings) {
                            Ok(f) => {
                                log::info!(
                                    "fallback font {} ({}) loaded in {} ms",
                                    src.name,
                                    p.display(),
                                    t.elapsed().as_millis()
                                );
                                Some(f)
                            }
                            Err(e) => {
                                log::warn!("fallback font {}: {e}", p.display());
                                None
                            }
                        }
                    });
                    if font.is_none() {
                        log::info!("no {} fallback font on this system", src.name);
                    }
                    let _ = tx.send((i, font));
                })
                .ok();
        }
    }

    /// Take in fallback fonts that finished loading.
    fn poll_loaded(&mut self) {
        while let Ok((i, font)) = self.loaded_rx.try_recv() {
            if let Some(slot) = self.lazy.get_mut(i) {
                slot.1 = LazyState::Done;
            }
            if let Some(f) = font {
                self.add_fallback(f);
            }
            // Without a font too: then the next one is asked for.
            self.forget_layouts();
        }
    }

    /// Remember where the permanent atlas content ends so the cache can be flushed.
    pub fn set_mark(&mut self, mark: PackerMark) {
        self.glyphs.mark = Some(mark);
    }

    /// `up_to`: curves stay smooth up to this size in pixels (`None`: for
    /// ordinary text).
    pub fn add_font(&mut self, bytes: &[u8], up_to: Option<f32>) -> Result<FontId, String> {
        let mut settings = FontSettings::default();
        if let Some(px) = up_to {
            settings.scale = px;
        }
        let font = Font::from_bytes(bytes, settings).map_err(|e| e.to_string())?;
        self.fonts.push(font);
        Ok(FontId((self.fonts.len() - 1) as u16))
    }

    /// Add an already parsed font as a fallback for every other font.
    pub fn add_fallback(&mut self, font: Font) -> FontId {
        self.fonts.push(font);
        let id = (self.fonts.len() - 1) as u16;
        self.fallbacks.push(id);
        self.forget_layouts();
        FontId(id)
    }

    pub fn font(&self, id: FontId) -> &Font {
        &self.fonts[id.0 as usize]
    }

    /// `id` with this system's fallbacks.
    pub fn chain(&self, id: FontId) -> FontChain<'_> {
        FontChain {
            fonts: &self.fonts,
            id: id.0,
            fallbacks: &self.fallbacks,
        }
    }
}

impl GlyphCache {
    /// Forget every glyph (the atlas was rebuilt, or the caller rolls the
    /// packer back too).
    pub fn clear(&mut self) {
        self.flushes = self.flushes.wrapping_add(1);
        self.map.clear();
        self.pending.clear();
    }

    /// Where the permanent atlas content ends.
    pub fn mark(&self) -> Option<&PackerMark> {
        self.mark.as_ref()
    }

    /// Whether a glyph is ready (see [`get`](Self::get)).
    pub fn has(&self, font_id: FontId, index: u16, px: f32, soft: Option<Soft>) -> bool {
        self.map
            .contains_key(&(font_id.0, index, size_key(px), soft))
    }

    /// Look up (rasterizing on a miss) a glyph. `None` for blank glyphs (space).
    pub fn get(
        &mut self,
        packer: &mut ShelfPacker,
        font_id: FontId,
        font: &Font,
        index: u16,
        px: f32,
        soft: Option<Soft>,
    ) -> Option<Glyph> {
        let key = (font_id.0, index, size_key(px), soft);
        if let Some(g) = self.map.get(&key) {
            return *g;
        }
        let (m, coverage) = font.rasterize_indexed(index, key.2 as f32);
        if m.width == 0 || m.height == 0 {
            self.map.insert(key, None);
            return None;
        }
        let (coverage, w, h, pad) = match soft {
            Some(s) => {
                let (grow, blur) = s.drawn();
                soften(&coverage, m.width, m.height, grow, blur)
            }
            None => (coverage, m.width, m.height, 0),
        };
        let (w, h, pad) = (w as u32, h as u32, pad as f32);
        let rect = match packer.pack(w, h) {
            Some(r) => r,
            None => {
                // Atlas full: drop every cached glyph and start over.
                log::warn!("glyph atlas full; flushing the glyph cache");
                let mark = self.mark.as_ref()?;
                packer.reset_to(mark);
                self.clear();
                packer.pack(w, h)?
            }
        };
        // The empty margin is uploaded too: after a flush it still holds
        // pieces of old glyphs, and scaled text samples half a pixel past
        // its edge, which showed as straight lines around soft halos.
        let m_px = packer.padding();
        let (uw, uh) = (w + 2 * m_px, h + 2 * m_px);
        let mut rgba = vec![0u8; (uw * uh * 4) as usize];
        for (y, row) in coverage.chunks_exact(w as usize).enumerate() {
            let start = ((y as u32 + m_px) * uw + m_px) as usize * 4;
            for (px, &a) in rgba[start..].chunks_exact_mut(4).zip(row) {
                px.fill(a);
            }
        }
        self.pending.push(PendingUpload {
            x: rect.x - m_px,
            y: rect.y - m_px,
            w: uw,
            h: uh,
            rgba,
        });
        let g = Glyph {
            uv: UvRect::from_pixels(rect.x, rect.y, w, h, packer.size()),
            w: w as f32,
            h: h as f32,
            xmin: m.xmin as f32 - pad,
            top: m.ymin as f32 + h as f32 - pad,
        };
        self.map.insert(key, Some(g));
        Some(g)
    }
}

/// `coverage` (`w` x `h`) grown by `grow` pixels and blurred over `blur`.
/// Returns the new bitmap, its size, and the margin added on every side.
fn soften(
    coverage: &[u8],
    w: usize,
    h: usize,
    grow: f32,
    blur: f32,
) -> (Vec<u8>, usize, usize, usize) {
    let reach = blur.ceil() as usize;
    let pad = grow.ceil() as usize + reach + 1;
    let (nw, nh) = (w + 2 * pad, h + 2 * pad);
    let mut img = vec![0.0f32; nw * nh];
    for (y, row) in coverage.chunks_exact(w).enumerate() {
        let start = (y + pad) * nw + pad;
        for (to, &c) in img[start..start + w].iter_mut().zip(row) {
            *to = f32::from(c) / 255.0;
        }
    }
    if grow > 0.0 {
        // The brightest pixel within a round brush whose rim is
        // anti-aliased, so the grown edge stays as smooth as the letter's.
        let g = grow.ceil() as isize;
        let mut brush = Vec::new();
        for dy in -g..=g {
            for dx in -g..=g {
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                let k = (grow + 0.5 - d).clamp(0.0, 1.0);
                if k > 0.0 {
                    brush.push((dy * nw as isize + dx, k));
                }
            }
        }
        let src = img.clone();
        for y in pad..pad + h {
            for i in y * nw + pad..y * nw + pad + w {
                let v = src[i];
                // Inside the letter the brush reaches nothing that it
                // doesn't reach from the edge.
                let inside = || {
                    [i - 1, i + 1, i - nw, i + nw]
                        .iter()
                        .all(|&n| src[n] >= 1.0)
                };
                if v <= 0.0 || (v >= 1.0 && inside()) {
                    continue;
                }
                for &(to, k) in &brush {
                    let to = &mut img[i.wrapping_add_signed(to)];
                    *to = to.max(v * k);
                }
            }
        }
    }
    if reach > 0 {
        // Gaussian, cut off at `blur` (2.5 sigma, so the cut never shows).
        let sigma = blur / 2.5;
        let mut kernel: Vec<f32> = (0..=2 * reach)
            .map(|i| {
                let d = i as f32 - reach as f32;
                (-d * d / (2.0 * sigma * sigma)).exp()
            })
            .collect();
        let sum: f32 = kernel.iter().sum();
        kernel.iter_mut().for_each(|k| *k /= sum);
        // The margin has room for all of it. Along the rows, then across
        // them, a row at a time.
        let mut out = vec![0.0f32; img.len()];
        for (from, to) in img.chunks_exact(nw).zip(out.chunks_exact_mut(nw)) {
            for x in reach..nw - reach {
                let v = from[x];
                if v > 0.0 {
                    let to = &mut to[x - reach..=x + reach];
                    to.iter_mut().zip(&kernel).for_each(|(t, k)| *t += v * k);
                }
            }
        }
        img.fill(0.0);
        for (y, from) in out.chunks_exact(nw).enumerate() {
            if y < reach || y + reach >= nh {
                continue;
            }
            for (to, k) in img[(y - reach) * nw..].chunks_exact_mut(nw).zip(&kernel) {
                to.iter_mut().zip(from).for_each(|(t, v)| *t += v * k);
            }
        }
    }
    let out = img
        .iter()
        .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect();
    (out, nw, nh, pad)
}

/// Line height for a font at `px`.
pub fn line_height(font: &Font, px: f32) -> f32 {
    font.horizontal_line_metrics(px)
        .map(|m| m.new_line_size)
        .unwrap_or(px * 1.2)
}

/// Ascent (baseline distance from the line top) for a font at `px`.
pub fn ascent(font: &Font, px: f32) -> f32 {
    font.horizontal_line_metrics(px)
        .map(|m| m.ascent)
        .unwrap_or(px * 0.8)
}

/// Distance from the line top to the middle of the capital letters, so
/// labels can be centred on a line visually.
pub fn cap_middle(font: &Font, px: f32) -> f32 {
    let cap = font.metrics('H', px).height as f32;
    ascent(font, px) - cap * 0.5
}

fn chain_line_width(chain: FontChain<'_>, line: &str, px: f32) -> f32 {
    let mut w = 0.0;
    layout_line(chain, line, px, |_, _, _| {}, &mut w);
    w
}

/// Size `[width, height]` of (possibly multi-line) text.
pub fn measure(font: &Font, text: &str, px: f32) -> [f32; 2] {
    measure_chain(FontChain::single(font), text, px)
}

/// [`measure`] with fallback fonts for missing characters.
pub fn measure_chain(chain: FontChain<'_>, text: &str, px: f32) -> [f32; 2] {
    let (px, k) = raster(px);
    let mut w: f32 = 0.0;
    let mut lines = 0;
    for line in text.split('\n') {
        w = w.max(chain_line_width(chain, line, px));
        lines += 1;
    }
    [w * k, lines as f32 * line_height(chain.primary(), px) * k]
}

/// Walk a line, calling `emit(font_index, glyph_index, pen_x)` per
/// character; writes the width.
pub fn layout_line(
    chain: FontChain<'_>,
    line: &str,
    px: f32,
    mut emit: impl FnMut(u16, u16, f32),
    width: &mut f32,
) {
    let mut pen = 0.0f32;
    let mut prev: Option<(u16, u16)> = None;
    for c in line.chars() {
        let (fi, idx) = chain.pick(c);
        let font = &chain.fonts[fi as usize];
        if let Some((pf, p)) = prev {
            if pf == fi {
                pen += font.horizontal_kern_indexed(p, idx, px).unwrap_or(0.0);
            }
        }
        emit(fi, idx, pen);
        pen += font.metrics_indexed(idx, px).advance_width;
        prev = Some((fi, idx));
    }
    *width = pen;
}

/// Where the letters of text at `px` canvas pixels go on a screen with `scale`
/// pixels per canvas pixel. Still text (a whole size, see [`screen_raster`])
/// snaps to the pixels of the screen.
pub fn snap(px: f32, scale: f32) -> impl Fn(f32) -> f32 {
    let still = raster(px).1 == 1.0;
    move |v| {
        if still {
            (v * scale).round() / scale
        } else {
            v
        }
    }
}

/// Lay out text around its top-left/centre/right anchor; calls
/// `emit(font_index, glyph_index, [pen_x, baseline_y])` for every character,
/// in canvas pixels from the anchor.
pub fn layout(
    chain: FontChain<'_>,
    text: &str,
    px: f32,
    align: Align,
    mut emit: impl FnMut(u16, u16, [f32; 2]),
) {
    let (px, k) = raster(px);
    let font = chain.primary();
    let lh = line_height(font, px);
    let mut baseline = ascent(font, px);
    for line in text.split('\n') {
        let x0 = match align {
            Align::Left => 0.0,
            Align::Center => -chain_line_width(chain, line, px) * 0.5,
            Align::Right => -chain_line_width(chain, line, px),
        };
        let y = baseline * k;
        let mut w = 0.0;
        layout_line(
            chain,
            line,
            px,
            |f, g, x| emit(f, g, [(x0 + x) * k, y]),
            &mut w,
        );
        baseline += lh;
    }
}

/// [`layout`] of one letter-spaced line: every letter has its own width and
/// `spacing` canvas pixels after it.
pub fn layout_spaced(
    chain: FontChain<'_>,
    text: &str,
    px: f32,
    align: Align,
    spacing: f32,
    mut emit: impl FnMut(u16, u16, [f32; 2]),
) {
    let (px, k) = raster(px);
    let y = ascent(chain.primary(), px) * k;
    let step = |(font, index): (u16, u16)| {
        let m = chain.fonts[font as usize].metrics_indexed(index, px);
        m.advance_width * k + spacing
    };
    let picked = || text.chars().map(|c| chain.pick(c));
    let width = || picked().map(step).sum::<f32>() - spacing;
    let mut x = match align {
        Align::Left => 0.0,
        Align::Center => -width() * 0.5,
        Align::Right => -width(),
    };
    for (font, index) in picked() {
        emit(font, index, [x, y]);
        x += step((font, index));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titan() -> Font {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../brand/fonts/TitanOne-Regular.ttf"
        );
        Font::from_bytes(std::fs::read(path).unwrap(), FontSettings::default()).unwrap()
    }

    #[test]
    fn soft_glyphs_grow_and_fade_smoothly() {
        // One solid 6x6 block, grown 2 and blurred over 8.
        let (img, w, h, pad) = soften(&[255; 36], 6, 6, 2.0, 8.0);
        assert_eq!((w, h, pad), (28, 28, 11));
        let row = &img[14 * w..15 * w];
        // Brightest in the middle, nothing at the border, never a jump.
        assert!(row[13] > 150, "{row:?}");
        assert!(row[0] <= 2 && row[w - 1] <= 2, "{row:?}");
        assert!(
            row.windows(2).all(|p| p[0].abs_diff(p[1]) < 40),
            "a step in the halo: {row:?}"
        );
        // Symmetric, so it sits centred under the letter.
        assert!((0..w).all(|x| row[x].abs_diff(row[w - 1 - x]) <= 1));
        // No blur: just the grown shape, with a clean edge.
        let (img, w, _, pad) = soften(&[255; 36], 6, 6, 2.0, 0.0);
        assert_eq!(pad, 3);
        assert_eq!(img[6 * w + 1], 128);
        assert_eq!(img[6 * w + 2], 255);
        assert_eq!(img[6 * w], 0);
    }

    #[test]
    fn measure_grows_with_text_and_size() {
        let f = titan();
        let a = measure(&f, "7", 100.0);
        let b = measure(&f, "7  8  9", 100.0);
        assert!(b[0] > a[0] * 3.0);
        let c = measure(&f, "7  8  9", 200.0);
        assert!((c[0] / b[0] - 2.0).abs() < 0.05);
        let two = measure(&f, "A\nB", 50.0);
        assert!((two[1] - 2.0 * line_height(&f, 50.0)).abs() < 1e-3);
    }

    #[test]
    fn fractional_sizes_scale_between_whole_ones() {
        let f = titan();
        let a = measure(&f, "MARVELOUS", 27.0)[0];
        let b = measure(&f, "MARVELOUS", 27.5)[0];
        let c = measure(&f, "MARVELOUS", 28.0)[0];
        assert!(a < b && b < c, "{a} {b} {c}");
        assert_eq!(raster(27.0), (27.0, 1.0));
        let (r, k) = raster(27.5);
        assert_eq!(r, 28.0);
        assert!((k - 27.5 / 28.0).abs() < 1e-6);
    }

    #[test]
    fn still_text_lands_on_screen_pixels() {
        // 4K: twice the size, half a canvas pixel per bitmap pixel.
        assert_eq!(screen_raster(64.0, 2.0), (128.0, 0.5));
        assert_eq!(screen_raster(27.0, 1.0), raster(27.0));
        // 1440p: the nearest whole size, still 1:1 on the screen.
        let (r, k) = screen_raster(26.0, 4.0 / 3.0);
        assert!(r == 35.0 && (k - 0.75).abs() < 1e-5);
        // Growing text scales smoothly instead.
        let (r, k) = screen_raster(27.5, 2.0);
        assert!(r == 55.0 && (k * r - 27.5).abs() < 1e-4);
        let (r, k) = screen_raster(1000.0, 2.0);
        assert!(r == 1024.0 && (k * r - 1000.0).abs() < 1e-2);
        let f = titan();
        layout(
            FontChain::single(&f),
            "PAUSED",
            64.0,
            Align::Left,
            |_, _, [x, y]| {
                let at = snap(64.0, 2.0);
                assert_eq!((at(100.3 + x) * 2.0).fract(), 0.0);
                assert_eq!((at(50.2 + y) * 2.0).fract(), 0.0);
            },
        );
        // Wide halos stay at canvas resolution, tight ones don't.
        let s = |grow, blur| Soft { grow, blur };
        assert_eq!(s(3, 12).on_screen(2.0), (s(3, 12), 1.0));
        assert_eq!(s(3, 24).on_screen(2.0), (s(3, 24), 0.5));
        assert_eq!(s(2, 0).on_screen(2.0), (s(4, 0), 2.0));
    }

    #[test]
    fn alignment_positions_lines() {
        let f = titan();
        let w = chain_line_width(FontChain::single(&f), "MARVELOUS", 64.0);
        let mut xs = Vec::new();
        layout(
            FontChain::single(&f),
            "MARVELOUS",
            64.0,
            Align::Center,
            |_, _, [x, _]| xs.push(960.0 + x),
        );
        assert!((xs[0] - (960.0 - w * 0.5)).abs() <= 1.0);
        let mut xs = Vec::new();
        layout(
            FontChain::single(&f),
            "MARVELOUS",
            64.0,
            Align::Right,
            |_, _, [x, _]| xs.push(960.0 + x),
        );
        assert!(xs.iter().all(|&x| x < 960.0));
        let mut ys = Vec::new();
        layout(
            FontChain::single(&f),
            "a\nb",
            40.0,
            Align::Left,
            |_, _, [_, y]| ys.push(100.0 + y),
        );
        assert!(ys[0] > 100.0 && ys[1] > ys[0]);
    }

    /// Wide halos are drawn small and stretched. They must look like ones
    /// drawn at full size.
    #[test]
    fn a_halo_drawn_small_looks_the_same() {
        let font = titan();
        let halo = |c: char, px: f32, grow: f32, blur: f32| {
            let (m, coverage) = font.rasterize(c, px);
            let (img, w, h, pad) = soften(&coverage, m.width, m.height, grow, blur);
            let left = m.xmin as f32 - pad as f32;
            let top = (m.ymin + m.height as i32) as f32 + pad as f32;
            // Its light at a point `x` right of the pen and `y` above it.
            move |x: f32, y: f32| {
                let (x, y) = (x - left - 0.5, top - y - 0.5);
                let at = |x: f32, y: f32| {
                    let inside = x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32;
                    if inside {
                        f32::from(img[y as usize * w + x as usize])
                    } else {
                        0.0
                    }
                };
                let (x0, y0) = (x.floor(), y.floor());
                let (fx, fy) = (x - x0, y - y0);
                let row = |y: f32| at(x0, y) * (1.0 - fx) + at(x0 + 1.0, y) * fx;
                row(y0) * (1.0 - fy) + row(y0 + 1.0) * fy
            }
        };
        for (px, grow, blur) in [(52.0, 3, 23), (60.0, 4, 14), (76.0, 4, 33)] {
            let soft = Soft { grow, blur };
            let k = soft.shrink();
            assert!(k < 1.0);
            for c in "8MK%".chars() {
                let full = halo(c, px, f32::from(grow), f32::from(blur));
                let (g, b) = soft.drawn();
                let small = f32::from(size_key(px * k));
                let k = small / px;
                let small = halo(c, small, g, b);
                let (mut most, mut sum, mut lit) = (0.0f32, 0.0, 0.0);
                for y in -60..120 {
                    for x in -60..140 {
                        let (x, y) = (x as f32, y as f32);
                        let (a, b) = (full(x, y), small(x * k, y * k));
                        most = most.max((a - b).abs());
                        sum += b - a;
                        lit += a;
                    }
                }
                assert!(most < 8.0, "{c} {px} {soft:?}: off by {most} of 255");
                let all = sum / lit;
                assert!(all.abs() < 0.03, "{c} {px} {soft:?}: {all} brighter");
            }
        }
    }

    #[test]
    fn glyphs_are_cached_in_the_atlas() {
        let mut ts = TextSystem::new();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../brand/fonts/Yellowtail-Regular.ttf"
        ))
        .unwrap();
        let id = ts.add_font(&bytes, None).unwrap();
        let mut packer = ShelfPacker::new(256, 256, 1);
        ts.set_mark(packer.mark());
        let idx = ts.font(id).lookup_glyph_index('S');
        let TextSystem { fonts, glyphs, .. } = &mut ts;
        let font = &fonts[0];
        let g1 = glyphs.get(&mut packer, id, font, idx, 48.0, None).unwrap();
        // 47.8 px draws the 48 px glyph scaled down.
        let g2 = glyphs.get(&mut packer, id, font, idx, 47.8, None).unwrap();
        assert_eq!(g1, g2);
        assert_eq!(glyphs.pending.len(), 1);
        let space = font.lookup_glyph_index(' ');
        assert!(glyphs
            .get(&mut packer, id, font, space, 48.0, None)
            .is_none());
        // Fill the tiny atlas until it flushes; it must keep working.
        for px in 20..120 {
            assert!(
                glyphs
                    .get(&mut packer, id, font, idx, px as f32, None)
                    .is_some(),
                "px {px}"
            );
        }
    }

    #[test]
    fn joined_uploads_put_every_glyph_where_it_was() {
        const SIZE: usize = 128;
        let mut packer = ShelfPacker::new(SIZE as u32, SIZE as u32, 0);
        let mut pending = Vec::new();
        for i in 0..40u32 {
            let (w, h) = (5 + i * 7 % 11, 6 + i * 5 % 13);
            let r = packer.pack(w, h).unwrap();
            // Some are in the atlas already.
            if i % 9 != 4 {
                pending.push(PendingUpload {
                    x: r.x,
                    y: r.y,
                    w,
                    h,
                    rgba: vec![i as u8 + 1; (w * h * 4) as usize],
                });
            }
        }
        // What was there before must stay, except where a new glyph's row is.
        let draw = |uploads: &[PendingUpload]| {
            let mut atlas = vec![0u8; SIZE * SIZE];
            for u in uploads {
                for y in 0..u.h {
                    for x in 0..u.w {
                        let v = u.rgba[((y * u.w + x) * 4) as usize];
                        let at = &mut atlas[(u.y + y) as usize * SIZE + (u.x + x) as usize];
                        assert_eq!(*at, 0, "two uploads in one place");
                        *at = v;
                    }
                }
            }
            atlas
        };
        let (before, apart) = (pending.len(), draw(&pending));
        let joined = join_uploads(pending);
        assert!(joined.len() * 2 < before, "{} of {before}", joined.len());
        assert!(draw(&joined) == apart);
    }

    /// After a flush, a new glyph's margin must not show the old glyphs that
    /// were there (Lee, Dec 24: a line at the edge of the accuracy glow).
    #[test]
    fn glyph_margins_are_clean_after_a_flush() {
        const SIZE: usize = 256;
        let mut ts = TextSystem::new();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../brand/fonts/Yellowtail-Regular.ttf"
        ))
        .unwrap();
        let id = ts.add_font(&bytes, None).unwrap();
        let mut packer = ShelfPacker::new(SIZE as u32, SIZE as u32, 2);
        ts.set_mark(packer.mark());
        let TextSystem { fonts, glyphs, .. } = &mut ts;
        let font = &fonts[0];
        let mut atlas = vec![0u8; SIZE * SIZE];
        let mut flushes = 0;
        for px in 20..120 {
            let soft = (px % 2 == 0).then_some(Soft { grow: 1, blur: 4 });
            for c in "S8".chars() {
                let before = glyphs.map.len();
                let g = glyphs
                    .get(
                        &mut packer,
                        id,
                        font,
                        font.lookup_glyph_index(c),
                        px as f32,
                        soft,
                    )
                    .unwrap();
                flushes += usize::from(glyphs.map.len() <= before);
                for u in glyphs.pending.drain(..) {
                    for y in 0..u.h {
                        for x in 0..u.w {
                            atlas[(u.y + y) as usize * SIZE + (u.x + x) as usize] =
                                u.rgba[((y * u.w + x) * 4) as usize];
                        }
                    }
                }
                let (x0, y0) = (
                    (g.uv.u0 * SIZE as f32).round() as usize,
                    (g.uv.v0 * SIZE as f32).round() as usize,
                );
                let (w, h) = (g.w as usize, g.h as usize);
                for y in y0 - 1..=y0 + h {
                    for x in x0 - 1..=x0 + w {
                        let inside = (x0..x0 + w).contains(&x) && (y0..y0 + h).contains(&y);
                        assert!(
                            inside || atlas[y * SIZE + x] == 0,
                            "px {px}: old glyph in the margin at {x},{y}"
                        );
                    }
                }
            }
        }
        assert!(flushes > 0, "the atlas never filled up");
    }
}
