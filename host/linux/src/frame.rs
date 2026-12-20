//! A frame of whole pixels and the few shapes the painter draws into it. Every edge is on
//! a pixel boundary and a pixel is in a shape when its centre is, so nothing is
//! antialiased: the display shows each pixel as it is stored.

use crate::font;

/// A rectangle of whole pixels. An empty one has no width or no height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

// Adding half a pixel in f32 would round the neighbour below 0.5 up to one.
pub(crate) fn pixel(n: f32) -> i32 {
    (f64::from(n) + 0.5_f64.copysign(n.into())) as i32
}

impl Rect {
    /// A layout rectangle with each edge moved to the nearest pixel boundary, so that
    /// boxes that share an edge in layout share it on the display.
    pub fn snap(x: f32, y: f32, w: f32, h: f32) -> Self {
        let [left, top, right, bottom] = [x, y, x + w, y + h].map(pixel);
        Self {
            x: left,
            y: top,
            w: right.saturating_sub(left).max(0),
            h: bottom.saturating_sub(top).max(0),
        }
    }

    pub fn intersect(self, other: Self) -> Self {
        let (left, top) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        Self {
            x: left,
            y: top,
            w: (right - left).max(0),
            h: (bottom - top).max(0),
        }
    }

    pub fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// The rectangle `by` pixels inside each edge: top, right, bottom, left.
    pub fn inset(self, by: [i32; 4]) -> Self {
        Self {
            x: self.x + by[3],
            y: self.y + by[0],
            w: (self.w - by[1] - by[3]).max(0),
            h: (self.h - by[0] - by[2]).max(0),
        }
    }
}

/// Each painted edge and its inverse use the same whole-pixel rounding.
/// Staging and input can refer to different grids until presentation succeeds.
#[derive(Clone, Copy)]
pub struct Grid {
    layout: (u32, u32),
    pixels: (u32, u32),
}

impl Grid {
    pub const ONE: Self = Self {
        layout: (1, 1),
        pixels: (1, 1),
    };

    pub fn new(layout: (u32, u32), pixels: (u32, u32)) -> Self {
        assert!(layout.0 != 0 && layout.1 != 0 && pixels.0 != 0 && pixels.1 != 0);
        Self { layout, pixels }
    }

    pub fn scale(self) -> (f32, f32) {
        (
            self.pixels.0 as f32 / self.layout.0 as f32,
            self.pixels.1 as f32 / self.layout.1 as f32,
        )
    }

    pub fn logical(self, x: i32, y: i32) -> (f32, f32) {
        // Pick the last layout edge that rounds to this pixel or earlier.
        // A centre exactly on an edge belongs to the preceding cell.
        let cell = |p: i32, layout: u32, pixels: u32| {
            let n = (2 * i128::from(p) + 1) * i128::from(layout) - 1;
            n.div_euclid(2 * i128::from(pixels)) as f32
        };
        (
            cell(x, self.layout.0, self.pixels.0),
            cell(y, self.layout.1, self.pixels.1),
        )
    }

    fn x(self, n: i32) -> i32 {
        edge(n, self.layout.0, self.pixels.0)
    }

    fn y(self, n: i32) -> i32 {
        edge(n, self.layout.1, self.pixels.1)
    }

    pub fn rect(self, r: Rect) -> Rect {
        if self.layout == self.pixels {
            return r;
        }
        let x = self.x(r.x);
        let y = self.y(r.y);
        Rect {
            x,
            y,
            w: self.x(r.x + r.w) - x,
            h: self.y(r.y + r.h) - y,
        }
    }

    pub(crate) fn radii(self, radii: Radii) -> Radii {
        if self.layout == self.pixels {
            return radii;
        }
        radii.map(|(x, y)| (self.x(x), self.y(y)))
    }

    pub(crate) fn widths(self, rect: Rect, [top, right, bottom, left]: [i32; 4]) -> [i32; 4] {
        if self.layout == self.pixels {
            return [top, right, bottom, left];
        }
        let x = rect.x + rect.w;
        let y = rect.y + rect.h;
        [
            self.y(rect.y + top) - self.y(rect.y),
            self.x(x) - self.x(x - right),
            self.y(y) - self.y(y - bottom),
            self.x(rect.x + left) - self.x(rect.x),
        ]
    }

    pub fn clip(self, clip: Clip) -> Clip {
        Clip {
            rect: self.rect(clip.rect),
            round: clip
                .round
                .map(|(rect, radii)| (self.rect(rect), self.radii(radii))),
        }
    }
}

fn edge(n: i32, logical: u32, pixels: u32) -> i32 {
    let logical = i64::from(logical);
    (i64::from(n) * i64::from(pixels) + logical / 2).div_euclid(logical) as i32
}

/// A scene colour, `0xRRGGBBAA`, as the frame stores an opaque one: `0xFFRRGGBB`.
pub fn opaque(rgba: u32) -> u32 {
    0xff00_0000 | rgba >> 8
}

/// `rgba` with its alpha scaled by `alpha` of 255.
pub fn faded(rgba: u32, alpha: u32) -> u32 {
    (rgba & !0xff) | ((rgba & 0xff) * alpha / 255)
}

/// Each corner's horizontal and vertical radius in whole pixels: top left, top right,
/// bottom right, bottom left.
pub type Radii = [(i32, i32); 4];

/// Corners with no radius.
pub const SQUARE: Radii = [(0, 0); 4];

// Solve the ellipse at the row centre in doubled coordinates. The
// horizontal reach includes one pixel per odd half-pixel distance.
#[cold]
fn large_cut(rx: i32, ry: i32, row: i32) -> i32 {
    let (x, y, h) = (rx as u128, ry as u128, 2 * row as u128 + 1);
    let reach = (h * (4 * y - h) * x * x).isqrt() / y;
    rx - reach.div_ceil(2) as i32
}

/// How many pixels a corner of radii `(rx, ry)` cuts from the row `row` rows from its edge.
fn cut((rx, ry): (i32, i32), row: i32) -> i32 {
    if !(0..ry).contains(&row) || rx <= 0 {
        return if row < 0 { rx } else { 0 };
    }
    // A short scan is cheaper on ordinary corners. Bound both its length
    // and the products squared below, even for a nearly hidden ellipse.
    if rx > 128 || ry > 65_535 {
        return large_cut(rx, ry, row);
    }
    // Centres are at half pixels: compare in doubled units, on the ellipse's own scale.
    let (rx, ry) = (i64::from(rx), i64::from(ry));
    let dy = (2 * (ry - i64::from(row)) - 1) * rx;
    let outside = |column: &i64| {
        let dx = (2 * (rx - column) - 1) * ry;
        dx * dx + dy * dy > 4 * rx * rx * ry * ry
    };
    (0..rx).take_while(outside).count() as i32
}

/// `radii` as CSS fits them to `rect`: where two corners would overlap along a side, all
/// are scaled down together (CSS Backgrounds 3, section 5.5).
pub(crate) fn fitted(rect: Rect, radii: Radii) -> Radii {
    let [tl, tr, br, bl] = radii.map(|(rx, ry)| (rx.max(0), ry.max(0)));
    let sides = [
        (rect.w, tl.0 + tr.0),
        (rect.h, tr.1 + br.1),
        (rect.w, bl.0 + br.0),
        (rect.h, tl.1 + bl.1),
    ];
    let over = sides
        .iter()
        .filter(|(side, sum)| sum > side)
        .min_by(|a, b| (i64::from(a.0) * i64::from(b.1)).cmp(&(i64::from(b.0) * i64::from(a.1))));
    match over {
        Some(&(side, sum)) => {
            let (side, sum) = (i64::from(side.max(0)), i64::from(sum));
            [tl, tr, br, bl].map(|(rx, ry)| {
                (
                    (i64::from(rx) * side / sum) as i32,
                    (i64::from(ry) * side / sum) as i32,
                )
            })
        }
        None => [tl, tr, br, bl],
    }
}

/// The columns of `rect` inside its rounded shape on row `y`.
fn span(rect: Rect, radii: Radii, y: i32) -> (i32, i32) {
    let [tl, tr, br, bl] = fitted(rect, radii);
    let (above, below) = (y - rect.y, rect.y + rect.h - 1 - y);
    let left = cut(tl, above).max(cut(bl, below));
    let right = cut(tr, above).max(cut(br, below));
    (rect.x + left, rect.x + rect.w - right)
}

/// The padding edge of a box with a border: the box `widths` inside each edge (top, right,
/// bottom, left), each corner's radii less the borders beside it (CSS Backgrounds 3,
/// section 5.3). The outer radii are fitted first, as the border's outer edge is.
pub fn inner(rect: Rect, radii: Radii, widths: [i32; 4]) -> (Rect, Radii) {
    let [top, right, bottom, left] = widths;
    let [tl, tr, br, bl] = fitted(rect, radii);
    let less = |(rx, ry): (i32, i32), across: i32, down: i32| match (rx - across, ry - down) {
        (rx, ry) if rx > 0 && ry > 0 => (rx, ry),
        _ => (0, 0),
    };
    let radii = [
        less(tl, left, top),
        less(tr, right, top),
        less(br, right, bottom),
        less(bl, left, bottom),
    ];
    (rect.inset(widths), radii)
}

/// What a subtree is seen through: a rectangle, and within it the rounded padding edge
/// of the nearest box that clips with rounded corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    pub rect: Rect,
    pub round: Option<(Rect, Radii)>,
}

impl Clip {
    pub fn to(rect: Rect) -> Self {
        Self { rect, round: None }
    }

    /// This clip within `rect` as well.
    pub fn within(self, rect: Rect) -> Self {
        Self {
            rect: self.rect.intersect(rect),
            ..self
        }
    }

    /// The part of columns `from..to` of row `y` that shows.
    pub fn columns(self, y: i32, from: i32, to: i32) -> (i32, i32) {
        if y < self.rect.y || y >= self.rect.y + self.rect.h {
            return (0, 0);
        }
        let (mut from, mut to) = (from.max(self.rect.x), to.min(self.rect.x + self.rect.w));
        if let Some((shape, radii)) = self.round {
            let (left, right) = span(shape, radii, y);
            (from, to) = (from.max(left), to.min(right));
        }
        (from, to)
    }
}

/// A picture an app gives for an image: its pixels row by row from the top left, each a
/// scene colour, `0xRRGGBBAA`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

/// Centre the fitted picture in its box, before snapping to display pixels.
pub(crate) fn image_box(fit: u32, w: i32, h: i32, iw: f64, ih: f64) -> [f64; 4] {
    let (w, h) = (f64::from(w), f64::from(h));
    let (x, y) = (w / iw, h / ih);
    let scale = match fit {
        2 => x.min(y),
        3 => x.max(y),
        4 => 1.,
        5 => 1f64.min(x).min(y),
        _ => return [0., 0., w, h],
    };
    let (width, height) = (iw * scale, ih * scale);
    [(w - width) / 2., (h - height) / 2., width, height]
}

/// The pixels of one presented frame, row by row from the top left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Each pixel as `0xFFRRGGBB`. With hardware commands, an empty
    /// buffer represents the uniform ground below the commands. A single
    /// word in a desktop viewport fills the surface until a partial draw.
    pub pixels: Vec<u32>,
}

impl Frame {
    pub fn new(width: u32, height: u32, ground: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![opaque(ground); (width * height) as usize],
        }
    }

    fn solid(&self) -> Option<u32> {
        match self.pixels.as_slice() {
            [] => Some(opaque(crate::paint::GROUND)),
            [ink] => Some(*ink),
            _ => None,
        }
    }

    pub fn bounds(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.width as i32,
            h: self.height as i32,
        }
    }

    pub fn pixel(&self, x: i32, y: i32) -> Option<u32> {
        self.bounds().contains(x, y).then(|| {
            self.solid()
                .unwrap_or_else(|| self.pixels[(y as u32 * self.width + x as u32) as usize])
        })
    }

    fn materialize(&mut self) {
        if let Some(ink) = self.solid() {
            self.pixels.resize((self.width * self.height) as usize, ink);
        }
    }

    /// Paint what `clip` shows of columns `from..to` of row `y` with `rgba`, over what is
    /// there.
    fn row(&mut self, clip: Clip, y: i32, from: i32, to: i32, rgba: u32) {
        let alpha = rgba & 0xff;
        let (from, to) = clip.within(self.bounds()).columns(y, from, to);
        if alpha == 0 || from >= to {
            return;
        }
        let start = (y as u32 * self.width) as usize;
        for pixel in &mut self.pixels[start + from as usize..start + to as usize] {
            *pixel = if alpha == 255 {
                opaque(rgba)
            } else {
                let channel = |shift: u32| {
                    let (over, under) = (rgba >> (shift + 8) & 0xff, *pixel >> shift & 0xff);
                    ((over * alpha + under * (255 - alpha) + 127) / 255) << shift
                };
                0xff00_0000 | channel(16) | channel(8) | channel(0)
            };
        }
    }

    /// Fill `rect`'s rounded shape with `rgba`.
    pub fn fill(&mut self, rect: Rect, radii: Radii, clip: Clip, rgba: u32) {
        let seen = rect.intersect(clip.rect).intersect(self.bounds());
        if seen.is_empty() || rgba & 0xff == 0 {
            return;
        }
        if rgba & 0xff == 255 && clip.round.is_none() && radii == [radii[0]; 4] {
            // Equal corners cut the same columns on both sides. Fit once.
            let corner = fitted(rect, radii)[0];
            let ink = opaque(rgba);
            if self.pixels.len() == 1 && seen == self.bounds() && corner == (0, 0) {
                self.pixels[0] = ink;
                return;
            }
            self.materialize();
            for y in seen.y..seen.y + seen.h {
                let edge = (y - rect.y).min(rect.y + rect.h - 1 - y);
                let inset = cut(corner, edge);
                let left = seen.x.max(rect.x + inset);
                let right = (seen.x + seen.w).min(rect.x + rect.w - inset);
                if left < right {
                    let row = y as usize * self.width as usize;
                    self.pixels[row + left as usize..row + right as usize].fill(ink);
                }
            }
            return;
        }
        self.materialize();
        for y in seen.y..seen.y + seen.h {
            let (left, right) = span(rect, radii, y);
            self.row(clip, y, left, right, rgba);
        }
    }

    /// Paint `rect`'s border: what its rounded shape holds outside the shape `widths`
    /// inside it (top, right, bottom, left), each side in its own colour. A corner
    /// belongs to the top or bottom side.
    pub fn border(
        &mut self,
        rect: Rect,
        radii: Radii,
        widths: [i32; 4],
        colours: [u32; 4],
        clip: Clip,
    ) {
        self.materialize();
        let seen = rect.intersect(clip.rect).intersect(self.bounds());
        let (inner, inner_radii) = inner(rect, radii, widths);
        let [top, right_w, bottom, left_w] = widths;
        for y in seen.y..seen.y + seen.h {
            let (left, right) = span(rect, radii, y);
            if y < rect.y + top {
                self.row(clip, y, left, right, colours[0]);
            } else if y >= rect.y + rect.h - bottom {
                self.row(clip, y, left, right, colours[2]);
            } else if inner.w > 0 && inner.h > 0 {
                let (hole_left, hole_right) = span(inner, inner_radii, y);
                self.row(clip, y, left, hole_left, colours[3]);
                self.row(clip, y, hole_right, right, colours[1]);
            } else {
                let left_end = (rect.x + left_w).min(right);
                let right_start = (rect.x + rect.w - right_w).max(left_end);
                self.row(clip, y, left, left_end, colours[3]);
                self.row(clip, y, right_start, right, colours[1]);
            }
        }
    }

    /// Swap ink and ground in `rect`'s rounded shape: how the display shows the control
    /// the keys are on.
    pub fn invert(&mut self, rect: Rect, radii: Radii, clip: Clip) {
        self.materialize();
        let seen = rect.intersect(clip.rect).intersect(self.bounds());
        for y in seen.y..seen.y + seen.h {
            let (left, right) = span(rect, radii, y);
            let (from, to) = clip.within(self.bounds()).columns(y, left, right);
            if from < to {
                let start = (y as u32 * self.width) as usize;
                for pixel in &mut self.pixels[start + from as usize..start + to as usize] {
                    *pixel ^= 0x00ff_ffff;
                }
            }
        }
    }

    /// Draw one line of `text` with its top left at `(x, y)`, each font pixel `scale`
    /// frame pixels across.
    pub fn text(&mut self, text: &str, x: i32, y: i32, scale: u32, clip: Clip, rgba: u32) {
        self.materialize();
        let visible = clip.rect.intersect(self.bounds());
        let bottom = i64::from(y) + i64::from(font::LINE) * i64::from(scale);
        if visible.is_empty() || y >= visible.y + visible.h || bottom <= i64::from(visible.y) {
            return;
        }
        let direct = scale == 1
            && rgba & 0xff == 255
            && clip.round.is_none()
            && y >= visible.y
            && bottom <= i64::from(visible.y + visible.h);
        let cell_width = i64::from(u16::BITS) * i64::from(scale);
        let (scale, mut pen) = (scale as i32, x);
        for character in text.chars() {
            if pen >= visible.x + visible.w {
                break;
            }
            let (advance, rows) = font::glyph(character);
            // An opaque cell entirely inside a rectangular clip can write
            // its set bits directly. Each font row starts at the high bit.
            if direct && pen >= visible.x && visible.x + visible.w - pen >= 16 {
                let mut base = y as usize * self.width as usize + pen as usize;
                for &row in rows {
                    let mut bits = row;
                    while bits != 0 {
                        let column = 15 - bits.trailing_zeros() as usize;
                        self.pixels[base + column] = opaque(rgba);
                        bits &= bits - 1;
                    }
                    base += self.width as usize;
                }
            } else if i64::from(pen) + cell_width > i64::from(visible.x) {
                for (line, bits) in rows.iter().enumerate().filter(|(_, bits)| **bits != 0) {
                    for column in (0..16).filter(|column| bits & 0x8000 >> column != 0) {
                        let dot = Rect {
                            x: pen + column * scale,
                            y: y + line as i32 * scale,
                            w: scale,
                            h: scale,
                        };
                        self.fill(dot, SQUARE, clip, rgba);
                    }
                }
            }
            pen += advance as i32 * scale;
        }
    }

    /// Draw `picture` over `rect`, each of the rectangle's pixels taking the picture's
    /// pixel nearest it: a picture the size of its box is drawn pixel for pixel.
    pub fn picture(&mut self, picture: &Picture, rect: Rect, clip: Clip) {
        self.paint_picture(picture, rect, clip, 255);
    }

    pub(crate) fn paint_picture(&mut self, picture: &Picture, rect: Rect, clip: Clip, alpha: u32) {
        self.paint_picture_tinted(picture, rect, clip, alpha, None);
    }

    /// As `paint_picture`, with every pixel recoloured to `tint`'s
    /// ink at the pixel's own coverage: a symbol glyph (or a raster
    /// silhouette) is drawn in its colour, not the provider's.
    pub(crate) fn paint_picture_tinted(
        &mut self,
        picture: &Picture,
        rect: Rect,
        clip: Clip,
        alpha: u32,
        tint: Option<u32>,
    ) {
        self.materialize();
        let (w, h) = (picture.width as usize, picture.height as usize);
        let seen = rect.intersect(clip.rect).intersect(self.bounds());
        if seen.is_empty() || w == 0 || h == 0 || w.checked_mul(h) != Some(picture.pixels.len()) {
            return;
        }
        for y in seen.y..seen.y + seen.h {
            let src_y = (y - rect.y) as usize * h / rect.h as usize;
            let row = &picture.pixels[src_y * w..][..w];
            for x in seen.x..seen.x + seen.w {
                let src_x = (x - rect.x) as usize * w / rect.w as usize;
                let pixel = match tint {
                    Some(ink) => {
                        let coverage = (row[src_x] & 255) * (ink & 255) / 255;
                        (ink & !255) | coverage
                    }
                    None => row[src_x],
                };
                self.row(clip, y, x, x + 1, faded(pixel, alpha));
            }
        }
    }

    /// The frame for a display `scale` times as dense: each pixel repeated `scale` times
    /// each way, so that a pixel stays a square with hard edges.
    pub fn scaled(&self, scale: u32) -> Self {
        let scale = scale.max(1);
        if let Some(ink) = self.solid() {
            return Self::new(self.width * scale, self.height * scale, ink.rotate_left(8));
        }
        let mut pixels = Vec::with_capacity(self.pixels.len() * (scale * scale) as usize);
        for row in self.pixels.chunks(self.width.max(1) as usize) {
            let wide: Vec<u32> = row
                .iter()
                .flat_map(|&pixel| std::iter::repeat_n(pixel, scale as usize))
                .collect();
            for _ in 0..scale {
                pixels.extend_from_slice(&wide);
            }
        }
        Self {
            width: self.width * scale,
            height: self.height * scale,
            pixels,
        }
    }

    /// The frame as a binary PPM image, for a person or a test to look at.
    pub fn ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        if let Some(ink) = self.solid() {
            for _ in 0..self.width * self.height {
                out.extend_from_slice(&ink.to_be_bytes()[1..]);
            }
        } else {
            for pixel in &self.pixels {
                out.extend_from_slice(&pixel.to_be_bytes()[1..]);
            }
        }
        out
    }
}
