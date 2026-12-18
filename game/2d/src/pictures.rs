//! Sprites of pictures from files (LLP 1183.006 B9): the arrays a catalogue
//! places pictures in, and the pictures a producer keeps as its own texture (a
//! tile atlas, a glyph set's image). A game that names no picture calls none
//! of it.

use crate::layers::{self, Arrays, Layers, GLYPH_STRIDE};
use crate::text::{self, CustomSets, GlyphSource, PreparedSet};
use crate::{refusal, Atlas, Glyph, GlyphSet, GlyphSetId, KindTag, Sprites};
use exact_game_asset::{Cells, Picture, Place, Rectangle, Shelf, Texture};
use exact_game_render_core::Filter;
use std::cell::RefCell;
use std::rc::Rc;

/// What [`Sprite::of`](crate::Sprite::of) shows: a picture's first rectangle,
/// or a named rectangle of one. A [`Texture`] is not one: its producer draws it.
pub trait Shown {
    /// The picture and the frame that names the rectangle.
    fn shown(self) -> (Picture, u32);
}

impl Shown for Picture {
    fn shown(self) -> (Picture, u32) {
        (self, 0)
    }
}

impl Shown for Rectangle {
    fn shown(self) -> (Picture, u32) {
        (self.picture, self.frame())
    }
}

impl Sprites {
    fn arrays(&mut self) -> &mut dyn layers::Pictures {
        self.layers
            .get_or_insert_with(|| Box::new(Arrays::default()))
            .as_mut()
    }

    /// Asks for `count` layers of `size` pixels sampled by `filter`, for pictures a
    /// host writes after start ([`write`](crate::write)) and sprites show
    /// ([`Sprite::in_layer`](crate::Sprite::in_layer)). A producer that asks for
    /// none binds no array; asking again replaces the ask.
    ///
    /// # Panics
    /// When `count` is zero or past [`MAX_LAYERS`](crate::MAX_LAYERS), or a side
    /// of `size` is zero.
    pub fn layers(mut self, filter: Filter, count: u32, size: [u32; 2]) -> Self {
        self.arrays().ask(filter, Layers::new(count, size));
        self
    }

    /// Draws pictures from files by handle ([`Sprite::of`](crate::Sprite::of))
    /// from where `shelf` places them: asks for the layers its catalogue states,
    /// and resolves each picture's rectangle through it. A sprite of a picture
    /// that has not arrived, of a frame past its picture's last, or of a picture
    /// a producer keeps as its own texture draws nothing (a development build,
    /// a rectangle of magenta).
    pub fn pictures(self, shelf: &Shelf) -> Self {
        self.pictures_with::<true>(shelf)
    }

    /// Selects sprite waiting at build time. With `WAIT = false`, sprite pictures
    /// must be ready before their first look; an earlier look is refused with
    /// the remedy to enable waiting. Particle frame waiting is independent.
    pub fn pictures_with<const WAIT: bool>(mut self, shelf: &Shelf) -> Self {
        let (side, pools) = shelf.arrays().unwrap_or((0, [0, 0]));
        for (filter, count) in [(Filter::Nearest, pools[0]), (Filter::Linear, pools[1])] {
            if count > 0 {
                self = self.layers(filter, count, [side, side]);
            }
        }
        self.arrays().shelve(shelf.clone());
        if WAIT {
            self.arrays()
                .waiting(Box::new(crate::late::Pending::new(shelf)));
        }
        self
    }

    /// A producer whose computed atlas is `texture`, baked `tiles` (or
    /// `glyphs`): the size of its file, cut by its grid, sampled from an array
    /// of its own that is clear until the picture arrives. A sprite of a cell of
    /// the picture is `Sprite::of(Picture(texture.0)).frame(cell)`: past the
    /// picture's cells it draws the placeholder. What [`exact_game_tiles`]'s
    /// `Tiles::of` draws through.
    ///
    /// # Panics
    /// When the catalogue `shelf` holds has no such picture kept as its
    /// producer's own (bake it with `tiles` beside it).
    #[doc(hidden)]
    pub fn kept(shelf: &Shelf, texture: Texture) -> Sprites {
        Self::kept_with::<true>(shelf, texture)
    }

    /// Selects kept-picture waiting at build time, as [`Sprites::pictures_with`].
    #[doc(hidden)]
    pub fn kept_with<const WAIT: bool>(shelf: &Shelf, texture: Texture) -> Sprites {
        let (size, _) = own(shelf, texture);
        // Clear, so an opaque look's transparent texels are cut out as an
        // atlas's are.
        let mut sprites = Sprites::new(Atlas::flat(1, 1, &[[255, 255, 255, 0]]));
        let arrays = sprites.arrays();
        arrays.shelve(shelf.clone());
        arrays.keep_atlas(texture.0, size);
        if WAIT {
            arrays.waiting(Box::new(crate::late::Pending::new(shelf)));
        }
        sprites
    }

    /// Adds a glyph set whose image is `texture`, baked `glyphs`, and draws
    /// text: `set`'s cells are in the picture's pixels, and its image is the
    /// picture's, clear until it arrives. Its text is drawn as a set's given
    /// as bytes ([`Sprites::glyph_set`]). Any number of sets may share a
    /// picture; one producer draws from four pictures at most, each an array
    /// of its own.
    ///
    /// # Panics
    /// As [`Sprites::glyph_set`]; when the catalogue `shelf` holds has no such
    /// picture kept as its producer's own (bake it with `glyphs` beside it);
    /// and for a fifth picture.
    pub fn glyph_picture(mut self, shelf: &Shelf, texture: Texture, set: GlyphSet) -> Self {
        if set.id == GlyphSetId::BUILTIN {
            refusal::glyph_set_builtin();
        }
        let (size, _) = own(shelf, texture);
        let arrays = self.arrays();
        arrays.shelve(shelf.clone());
        let (shared, at) = arrays.keep_glyphs(texture.0, size);
        let first = shared.borrow().sets.is_empty();
        // Taken apart, never dropped whole: a second caller of a glyph set's
        // drop would move it out of line on every page that draws text.
        let GlyphSet {
            id,
            line_height,
            baseline,
            replacement,
            glyphs,
            kerning,
            ..
        } = set;
        shared.borrow_mut().sets.push(Pending {
            id,
            line_height,
            baseline,
            replacement,
            glyphs,
            kerning,
            at,
            size,
        });
        self = self.text();
        if first {
            // `text` added the kind. A closure that made it here would be the
            // text kind's code twice, folded into one under either name.
            let kind = self.ensure_kind(KindTag::Text, || unreachable!("text() adds the kind"));
            let slot = kind.custom_sets().expect("text kind");
            // Moved, never dropped here: a second caller of the slot's drop
            // would move it out of line on every page that draws text.
            let computed = match slot.take() {
                Some(computed) => vec![computed],
                None => Vec::new(),
            };
            let sets = PictureSets {
                computed,
                shared,
                prepared: Vec::new(),
            };
            std::mem::forget(slot.replace(Box::new(sets)));
        }
        self
    }
}

/// The size and grid of a picture its producer keeps as its own.
fn own(shelf: &Shelf, texture: Texture) -> ([u32; 2], [u32; 2]) {
    let entry = shelf.entry(texture.0);
    let own = entry.filter(|e| e.place == Place::Own);
    let Some(e) = own else {
        panic!("a producer keeps a picture as its own texture that the catalogue does not: bake it with `tiles` or `glyphs` beside it, and shelve the catalogue first");
    };
    let grid = match e.cells {
        Cells::Grid(grid) => grid,
        _ => [1, 1],
    };
    (e.size, grid)
}

/// The text kind's glyph sets when some are drawn from pictures: the sets
/// given as bytes, kept as a producer with none from pictures keeps them (one
/// state, or none), and the sets from pictures, whose cells are placed a pixel
/// past the computed atlas, `GLYPH_STRIDE` apart a picture, where the shader
/// finds them. Nothing here is a second caller of what the computed sets'
/// state calls, so a page that draws only those links what it did.
struct PictureSets {
    computed: Vec<Box<dyn CustomSets>>,
    shared: Rc<RefCell<layers::GlyphPictures>>,
    prepared: Vec<PreparedSet>,
}

impl CustomSets for PictureSets {
    fn push(&mut self, set: GlyphSet) {
        match self.computed.first_mut() {
            Some(computed) => computed.push(set),
            None => self.computed.insert(0, text::computed_sets(set)),
        }
    }

    fn prepare(&mut self) -> ([u32; 2], Vec<u8>) {
        let (size, rgba) = match self.computed.first_mut() {
            Some(computed) => computed.prepare(),
            None => (
                crate::font::ASCII_ATLAS_SIZE,
                crate::font::ascii_atlas_rgba(),
            ),
        };
        let mut shared = self.shared.borrow_mut();
        shared.atlas = size;
        for set in std::mem::take(&mut shared.sets) {
            let found = |p: &PreparedSet| p.id == set.id;
            let computed = self.computed.first().and_then(|c| c.find(set.id));
            if self.prepared.iter().any(found) || computed.is_some() {
                refusal::glyph_set_id(set.id.get());
            }
            let past = size[0] + 1 + set.at * GLYPH_STRIDE;
            let n = self.prepared.len();
            self.prepared.insert(n, prepared(set, past));
        }
        (size, rgba)
    }

    fn find(&self, id: GlyphSetId) -> Option<&dyn GlyphSource> {
        match self.prepared.iter().find(|s| s.id == id) {
            Some(set) => Some(set),
            None => self.computed.first().and_then(|c| c.find(id)),
        }
    }
}

/// A glyph set over a picture, as `Sprites::glyph_picture` was given it: its
/// picture's place among the producer's glyph pictures, and the picture's size.
pub(crate) struct Pending {
    id: GlyphSetId,
    line_height: f32,
    baseline: f32,
    replacement: char,
    glyphs: Vec<Glyph>,
    kerning: Vec<((char, char), f32)>,
    at: u32,
    size: [u32; 2],
}

/// A glyph set over a picture, checked as a set given as bytes is, its glyphs
/// in order and its cells moved `past` pixels across.
fn prepared(set: Pending, past: u32) -> PreparedSet {
    let (id, size) = (set.id.get(), set.size);
    if size[0] > GLYPH_STRIDE || size[1] > GLYPH_STRIDE {
        refusal::glyph_image_limit(id, size[0], size[1], GLYPH_STRIDE);
    }
    if !(set.line_height.is_finite() && set.line_height > 0.0 && set.baseline.is_finite()) {
        refusal::glyph_lines(id);
    }
    let n = set.glyphs.len();
    for at in 0..n {
        for before in 0..at {
            if set.glyphs[before].character == set.glyphs[at].character {
                refusal::glyph_duplicate(id);
            }
        }
    }
    for g in &set.glyphs {
        let [x, y, w, h] = g.cell;
        let inside = |at: u32, len: u32, side: u32| {
            len > 0 && at.checked_add(len).is_some_and(|e| e <= side)
        };
        if !(inside(x, w, size[0]) && inside(y, h, size[1])) {
            refusal::glyph_cell(id, g.character as u32);
        }
        if !g.advance.is_finite() || g.advance < 0.0 {
            refusal::glyph_advance(id, g.character as u32);
        }
        if !g.offset.x.is_finite() || !g.offset.y.is_finite() {
            refusal::glyph_offset(id, g.character as u32);
        }
    }
    let mut last = None;
    for &(pair, amount) in &set.kerning {
        if !amount.is_finite() || last.is_some_and(|p| p >= pair) {
            refusal::glyph_kerning(id);
        }
        last = Some(pair);
    }
    // In order by character, each inserted where it goes.
    let mut glyphs: Vec<Glyph> = Vec::with_capacity(n);
    for g in &set.glyphs {
        let at = glyphs.iter().position(|h| h.character > g.character);
        let mut g = *g;
        g.cell[0] += past;
        glyphs.insert(at.unwrap_or(glyphs.len()), g);
    }
    let replacement = glyphs
        .binary_search_by_key(&set.replacement, |g| g.character)
        .unwrap_or_else(|_| refusal::glyph_replacement(id, set.replacement as u32));
    PreparedSet {
        id: set.id,
        line_height: set.line_height,
        baseline: set.baseline,
        replacement,
        glyphs,
        kerning: set.kerning,
    }
}

impl crate::SyncState<'_> {
    #[inline(always)]
    pub(crate) fn resolve_region(
        &self,
        region: crate::Region,
        flip: [bool; 2],
        pivot: &mut exact_game_core::math::Vec2,
    ) -> Option<([f32; 4], [u8; 4], u32)> {
        match (region, self.layers) {
            (crate::Region::Layer { .. } | crate::Region::Picture { .. }, Some(layers)) => {
                layers.place(region, flip, pivot)
            }
            _ => {
                let (uv, sample) = self.atlas.sample_region(region, flip);
                Some((uv, sample, 0))
            }
        }
    }
}

impl crate::SyncState<'_> {
    pub(crate) fn particle_region(&self, frame: exact_game_fx::Frame) -> Option<[u8; 48]> {
        use crate::{Sprite, Vec2};
        use exact_game_fx::Frame;
        let sprite = match frame {
            Frame::Cell(cell) => Sprite::cell(cell, Vec2::ONE),
            Frame::Rect([x, y, w, h]) => Sprite::rect(x, y, w, h, Vec2::ONE),
            Frame::Picture { picture, frame } => Sprite::of(picture).frame(frame),
        };
        let mut pivot = sprite.pivot;
        let (uv, sample, kind) = self.resolve_region(sprite.region, sprite.flip, &mut pivot)?;
        Some(crate::encode_payload(
            [1.0, 1.0, pivot.x, pivot.y],
            uv,
            [0.0; 2],
            u32::from_le_bytes(sample),
            kind,
        ))
    }
}
pub(crate) fn pending_particle() -> [u8; 48] {
    let mut bytes = [0; 48];
    for (at, value) in [1.0_f32, 1.0, 0.5, 0.5].into_iter().enumerate() {
        bytes[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[44] = if cfg!(debug_assertions) { 13 } else { 15 };
    bytes
}
pub(crate) fn resolve_pending(
    pending: &mut Vec<(usize, exact_game_fx::Frame)>,
    payloads: &mut [[u8; 48]],
    mut resolve: impl FnMut(exact_game_fx::Frame) -> Option<[u8; 48]>,
    mut write: impl FnMut(usize, &[u8; 48]),
) {
    pending.retain(|&(slot, frame)| {
        let Some(bytes) = resolve(frame) else {
            return true;
        };
        payloads[slot] = bytes;
        write(slot, &bytes);
        false
    });
}

#[cfg(all(test, debug_assertions))]
#[path = "../tests/unit/particle_pending.rs"]
mod particle_pending;

impl crate::SyncState<'_> {
    pub(crate) fn shelf_ready(&self) -> bool {
        self.layers
            .and_then(|layers| layers.shelf())
            .is_some_and(|(shelf, _)| shelf.ready())
    }
    pub(crate) fn wait_for_shelf(&self, out: &mut exact_game_render_core::Records<'_>) {
        if let Some((shelf, key)) = self
            .layers
            .and_then(|layers| layers.shelf())
            .filter(|(shelf, _)| !shelf.ready())
        {
            let shelf = shelf.clone();
            out.wait_for_ready(key, move || shelf.ready());
        }
    }
}

#[cfg(debug_assertions)]
impl Sprites {
    /// Seeds dispatch-only resolution (1) or missing registration (2) for state checks.
    #[doc(hidden)]
    pub fn seed_particle_sync(&mut self, seed: std::rc::Rc<std::cell::Cell<u8>>) {
        self.debug.arrival_seed = seed;
    }
}
impl crate::SyncState<'_> {
    pub(crate) fn arrival_seed(&self, seed: u8) -> bool {
        #[cfg(debug_assertions)]
        return self.debug.arrival_seed.get() == seed;
        #[cfg(not(debug_assertions))]
        {
            let _ = seed;
            false
        }
    }
}
