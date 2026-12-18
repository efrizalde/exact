//! Sprite look types (`Order`, `Blend`, `Region`, `Sprite`) and CPU-side [`Atlas`].

use crate::encode::uv;
use crate::{refusal, Picture, Shown};
use exact_game_core::math::Vec2;
use exact_game_render_core::Filter;

/// How two records on the same layer are ordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Order {
    /// Ordered by the owner's world `y` at the tick: lower on screen draws later.
    Y,
    /// Ordered by an explicit key: higher keys draw later.
    Key(i32),
}

impl Default for Order {
    fn default() -> Order {
        Order::Key(0)
    }
}

/// How a sprite or shape joins what the target already holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Blend {
    /// Replaces what is behind it and writes depth.
    #[default]
    Opaque,
    /// Covers what is behind it by alpha, drawn after opaque records without writing depth.
    Alpha,
    /// Adds source colour times its alpha; destination alpha stays unchanged.
    Add,
}

/// Which rectangle of the atlas a [`Sprite`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Region {
    /// A cell of the atlas's uniform grid, counted along rows from the top left.
    Cell(u16),
    /// A sub-rectangle in atlas pixels from the top left.
    Rect {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    /// A rectangle `[x, y, width, height]` in pixels of a layer of the array sampled
    /// by `filter` (`Sprites::layers`).
    Layer {
        filter: Filter,
        layer: u32,
        rect: [u32; 4],
    },
    /// Rectangle `frame` of a picture from a file ([`Sprite::of`]): its index,
    /// or a named rectangle's key ([`Rectangle::frame`](exact_game_asset::Rectangle::frame)).
    /// It is drawn from where it arrived (`Sprites::pictures`): a named
    /// rectangle about its own pivot, a grid's cell or a whole picture about
    /// `Sprite::pivot`. Until it has arrived, for a frame past its picture's
    /// last, and for a picture a producer keeps as its own texture, it draws
    /// its placeholder: nothing, and in a development build a rectangle of
    /// magenta.
    Picture { picture: Picture, frame: u32 },
}

/// A textured quad drawn at its owner's pose.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Sprite {
    pub region: Region,
    pub size: Vec2,
    pub tint: [u8; 4],
    pub layer: i16,
    pub order: Order,
    pub blend: Blend,
    /// Point in the unit square placed at the pose: `(0.5, 0.5)` centre, `(0, 0)` bottom-left.
    pub pivot: Vec2,
    /// Mirrors texels horizontally (`flip[0]`) and vertically (`flip[1]`).
    pub flip: [bool; 2],
}

impl Sprite {
    /// An opaque, centered, unflipped sprite showing atlas grid `cell`.
    pub fn cell(cell: u16, size: Vec2) -> Sprite {
        Sprite {
            region: Region::Cell(cell),
            size,
            tint: [255; 4],
            layer: 0,
            order: Order::Key(0),
            blend: Blend::Opaque,
            pivot: Vec2::new(0.5, 0.5),
            flip: [false, false],
        }
    }

    /// An opaque, centered, unflipped sprite showing a pixel sub-rectangle.
    pub fn rect(x: u32, y: u32, width: u32, height: u32, size: Vec2) -> Sprite {
        Sprite {
            region: Region::Rect {
                x,
                y,
                width,
                height,
            },
            ..Sprite::cell(0, size)
        }
    }

    /// An opaque, centered, unflipped sprite showing a picture from a file: its
    /// first rectangle (its whole, or the first cell of its grid:
    /// [`Sprite::frame`]), or a named rectangle
    /// ([`Rectangle`](exact_game_asset::Rectangle)) about the pivot it states.
    pub fn of(shown: impl Shown) -> Sprite {
        let (picture, frame) = shown.shown();
        Sprite {
            region: Region::Picture { picture, frame },
            ..Sprite::cell(0, Vec2::ONE)
        }
    }

    /// The sprite of rectangle `frame` of its picture, counted along rows from
    /// the top left; a sprite of no picture is unchanged.
    pub fn frame(mut self, frame: u32) -> Sprite {
        if let Region::Picture { picture, .. } = self.region {
            self.region = Region::Picture { picture, frame };
        }
        self
    }

    /// An opaque, centered, unflipped sprite showing a rectangle `[x, y, width,
    /// height]` of a layer of the array sampled by `filter`, in layer pixels.
    pub fn in_layer(filter: Filter, layer: u32, rect: [u32; 4], size: Vec2) -> Sprite {
        Sprite {
            region: Region::Layer {
                filter,
                layer,
                rect,
            },
            ..Sprite::cell(0, size)
        }
    }
}
setters!(Sprite, region: Region, size: Vec2, tint: [u8; 4], layer: i16, order: Order, blend: Blend, pivot: Vec2, flip: [bool; 2]);

/// A texture a game provides as RGBA bytes, optionally cut into a uniform grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Atlas {
    pub(crate) size: [u32; 2],
    pub(crate) grid: [u32; 2],
    pub(crate) rgba: Vec<u8>,
}

impl Atlas {
    /// An atlas of `size` pixels, `grid` cells across and down, from RGBA bytes.
    ///
    /// # Panics
    /// When the bytes are not `size`'s pixels, or `grid` does not divide `size`.
    pub fn new(size: [u32; 2], grid: [u32; 2], rgba: Vec<u8>) -> Atlas {
        let [w, h] = size;
        let pixels = w as usize * h as usize;
        if !(pixels > 0 && rgba.len() == pixels * 4) {
            refusal::atlas_size(w, h, pixels * 4, rgba.len());
        }
        let [gw, gh] = grid;
        if !(gw > 0 && gh > 0 && w.is_multiple_of(gw) && h.is_multiple_of(gh)) {
            refusal::atlas_grid(gw, gh, w, h);
        }
        Atlas { size, grid, rgba }
    }

    /// A non-grid atlas of `size` pixels for [`Region::Rect`] sub-rectangles.
    pub fn from_rgba(size: [u32; 2], rgba: Vec<u8>) -> Atlas {
        Atlas::new(size, [1, 1], rgba)
    }

    /// An atlas whose cells are flat colours, `cell` pixels square, `columns` across.
    pub fn flat(cell: u32, columns: u32, colours: &[[u8; 4]]) -> Atlas {
        let rows = (colours.len() as u32).div_ceil(columns).max(1);
        let size = [cell * columns, cell * rows];
        let mut rgba = Vec::with_capacity((size[0] * size[1] * 4) as usize);
        for y in 0..size[1] {
            for x in 0..size[0] {
                let index = (y / cell * columns + x / cell) as usize;
                rgba.extend(colours.get(index).copied().unwrap_or([0; 4]));
            }
        }
        Atlas::new(size, [columns, rows], rgba)
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn cells(&self) -> u32 {
        self.grid[0] * self.grid[1]
    }
    pub fn colour(&self, cell: u32) -> [u8; 4] {
        let step = [self.size[0] / self.grid[0], self.size[1] / self.grid[1]];
        self.pixel(cell % self.grid[0] * step[0], cell / self.grid[0] * step[1])
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * self.size[0] + x) * 4) as usize;
        self.rgba[at..at + 4].try_into().expect("rgba pixel")
    }

    pub(crate) fn sample_region(&self, region: Region, flip: [bool; 2]) -> ([f32; 4], [u8; 4]) {
        let rect = self.region_rect(region);
        (uv(rect, self.size, flip), self.pixel(rect[0], rect[1]))
    }

    pub(crate) fn region_rect(&self, region: Region) -> [u32; 4] {
        let [aw, ah] = self.size;
        match region {
            Region::Cell(c) => {
                if (c as u32) >= self.cells() {
                    refusal::cell(c, self.cells());
                }
                let (sw, sh) = (aw / self.grid[0], ah / self.grid[1]);
                [
                    (c as u32 % self.grid[0]) * sw,
                    (c as u32 / self.grid[0]) * sh,
                    sw,
                    sh,
                ]
            }
            Region::Rect {
                x,
                y,
                width,
                height,
            } => {
                if !(width > 0
                    && height > 0
                    && x.checked_add(width).is_some_and(|e| e <= aw)
                    && y.checked_add(height).is_some_and(|e| e <= ah))
                {
                    refusal::region(x, y, width, height, aw, ah);
                }
                [x, y, width, height]
            }
            // Sprites that asked for no layers, or for no pictures, have no picture for it.
            Region::Layer { rect, .. } => refusal::region(rect[0], rect[1], rect[2], rect[3], 0, 0),
            Region::Picture { .. } => {
                #[cfg(debug_assertions)]
                panic!("a sprite names a picture, and its sprites were given no shelf: build them with `Sprites::pictures`");
                #[allow(unreachable_code)]
                refusal::region(0, 0, 0, 0, 0, 0)
            }
        }
    }
}
