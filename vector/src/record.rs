//! The vector record: what a host needs to draw one `svg` subtree, computed
//! at build so that no host parses SVG (SVG 2 §8.2, §9.3, §10, §13).
//!
//! A record is bounded: at most 65,535 nodes, each a group or one shape, in
//! document order, every parent before its children.

use serde::Serialize;

/// One `svg` element's drawing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Record {
    /// `viewBox` as min-x, min-y, width, height; `None` draws user units as points.
    pub view_box: Option<[f32; 4]>,
    /// `preserveAspectRatio`'s alignment.
    pub align: Align,
    /// `preserveAspectRatio`'s `slice` (otherwise `meet`).
    pub slice: bool,
    /// The literal accessible name, if present. Android and UIKit read bound names
    /// from the scene so instances can share a drawing.
    pub label: Option<String>,
    /// Groups and shapes in document order.
    pub nodes: Vec<Node>,
    /// The values the engine sets after build, each a row (see [`Row`]).
    pub rows: Vec<Row>,
}

/// `preserveAspectRatio`'s alignment: `none`, or x and y each min, mid or max.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Align {
    None,
    /// x then y, each 0 (min), 1 (mid) or 2 (max).
    Fit(u8, u8),
}

impl Default for Align {
    fn default() -> Self {
        Self::Fit(1, 1)
    }
}

/// A group or a shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Node {
    /// Index of the enclosing group; `None` for a child of the `svg`.
    pub parent: Option<u16>,
    /// The node's own `transform` as `[a, b, c, d, e, f]`; ancestors' are theirs.
    pub transform: Option<[f32; 6]>,
    /// Group opacity, composited as one layer (SVG 2 §13.6, CSS Color 4 §15).
    pub opacity: f32,
    /// `None` for a group (`g`).
    pub shape: Option<Shape>,
}

/// A shape with its resolved paint: SVG's inherited paint properties are
/// resolved at build, so a host never cascades.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    pub geometry: Geometry,
    pub fill: Paint,
    pub fill_opacity: f32,
    pub even_odd: bool,
    pub stroke: Paint,
    pub stroke_opacity: f32,
    /// Stroke width in user units: the host's transform scales it once.
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    pub miter: f32,
    /// Dash lengths in user units, already repeated to an even count; empty is solid.
    pub dashes: Vec<f32>,
    pub dash_offset: f32,
}

/// What a shape draws, in its own user units.
///
/// Path data, points, `line`, `polyline` and `polygon` are segments. A
/// circle, an ellipse and a rect keep their compact forms: 4 and 6 numbers
/// against 26 and up to 34 as segments. Their outline, start point and
/// direction are SVG 2 §10's, rebuilt by [`Geometry::segments`] and by the host.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Geometry {
    Path(Vec<Seg>),
    Ellipse { cx: f32, cy: f32, rx: f32, ry: f32 },
    Rect { x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32 },
}

/// One absolute segment. Relative and shorthand commands, implicit repeats,
/// quadratics (elevated exactly) and arcs (as cubics of at most 90°) are
/// resolved by the build.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A fill or stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Paint {
    None,
    /// `currentColor` where the subtree sets no `color`: the host's
    /// inherited text colour, which follows light and dark.
    Current,
    /// RGBA under a light and a dark scheme (equal when fixed).
    Color {
        light: u32,
        dark: u32,
    },
    /// A value the engine supplies: the index of a [`Row`].
    Row(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

/// A value bound to state: the engine evaluates the binding and the host
/// updates the corresponding layer without replacing the vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The plan node whose binding supplies the value.
    pub site: u32,
    pub what: Dynamic,
}

/// The properties that may change after build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Dynamic {
    Fill,
    Stroke,
    /// `color`, which every `currentColor` below it reads.
    Color,
    /// Bound path data in a baked catalogue names its receiving shape.
    Path(u16),
    Radius(u16),
    StrokeWidth(u16),
    StrokeOpacity(u16),
}

impl Dynamic {
    pub(crate) fn tag(self) -> u8 {
        match self {
            Self::Fill => 0,
            Self::Stroke => 1,
            Self::Color => 2,
            Self::Path(_) => 3,
            Self::Radius(_) => 4,
            Self::StrokeWidth(_) => 5,
            Self::StrokeOpacity(_) => 6,
        }
    }
}

const KAPPA: f32 = 0.552_284_8;

impl Geometry {
    /// The outline as segments, as SVG 2 §10 defines each shape's path.
    pub fn segments(&self) -> Vec<Seg> {
        use Seg::*;
        match *self {
            Geometry::Path(ref s) => s.clone(),
            Geometry::Ellipse { cx, cy, rx, ry } => {
                let (kx, ky) = (rx * KAPPA, ry * KAPPA);
                vec![
                    Move(cx + rx, cy),
                    Cubic(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry),
                    Cubic(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy),
                    Cubic(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry),
                    Cubic(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy),
                    Close,
                ]
            }
            Geometry::Rect { x, y, w, h, rx, ry } => {
                if rx <= 0.0 || ry <= 0.0 {
                    return vec![Move(x, y), Line(x + w, y), Line(x + w, y + h), Line(x, y + h), Close];
                }
                let (kx, ky, r, b) = (rx * KAPPA, ry * KAPPA, x + w, y + h);
                vec![
                    Move(x + rx, y),
                    Line(r - rx, y),
                    Cubic(r - rx + kx, y, r, y + ry - ky, r, y + ry),
                    Line(r, b - ry),
                    Cubic(r, b - ry + ky, r - rx + kx, b, r - rx, b),
                    Line(x + rx, b),
                    Cubic(x + rx - kx, b, x, b - ry + ky, x, b - ry),
                    Line(x, y + ry),
                    Cubic(x, y + ry - ky, x + rx - kx, y, x + rx, y),
                    Close,
                ]
            }
        }
    }
}

/// The binary form a host reads: little-endian, no padding.
///
/// ```text
/// record  := flags:u8 align:u8 nodes:u16 rows:u16 [viewBox:4f32] [label:u16 len, utf8]
///            node* row*
/// flags   := 1 viewBox | 2 slice | 4 label
/// align   := 0 none | 1 + x + 3y (x, y in 0..3)
/// node    := parent:u16 (0xffff none) kind:u8 (0 group 1 path 2 ellipse 3 rect)
///            bits:u8 [transform:6f32] [opacity:f32] shape?
/// bits    := 1 transform | 2 opacity | 4 even-odd | 8 stroke | 16 dashes
///            | 32 fill-opacity | 64 stroke-opacity
/// shape   := paint(fill) [fill-opacity:f32] [paint(stroke) width:f32 cap:u8 join:u8
///            miter:f32 [count:u8 dash:f32* offset:f32] [stroke-opacity:f32]] geometry
/// paint   := 0 none | 1 current | 2 rgba:u32 | 3 light:u32 dark:u32 | 4 row:u16
/// path    := count:u16 verb:u8* point:2f32* (verbs 0 move 1 line 2 cubic 3 close)
/// ellipse := 4f32; rect := 6f32
/// row     := site:u32 what:u8 (0 fill 1 stroke 2 color 3 path 4 r 5 width 6 alpha) [shape target:u16]
/// ```
pub fn encode(r: &Record) -> Vec<u8> {
    try_encode(r).expect("vector record exceeds binary wire limits")
}

/// Checked binary encoding; refuses any record that exceeds the wire format's integer limits.
pub fn try_encode(r: &Record) -> Result<Vec<u8>, String> {
    let node_count = u16::try_from(r.nodes.len()).map_err(|_| {
        format!("record has {} nodes (limit {}); simplify the svg to at most 65,535 nodes", r.nodes.len(), u16::MAX)
    })?;
    let row_count = u16::try_from(r.rows.len()).map_err(|_| {
        format!(
            "record has {} dynamic paint rows (limit {}); reduce state-bound paints to at most 65,535",
            r.rows.len(),
            u16::MAX
        )
    })?;
    let mut o = Vec::new();
    let flags = r.view_box.is_some() as u8 | (r.slice as u8) << 1 | (r.label.is_some() as u8) << 2;
    o.push(flags);
    o.push(match r.align {
        Align::None => 0,
        Align::Fit(x, y) => 1 + x + 3 * y,
    });
    o.extend(node_count.to_le_bytes());
    o.extend(row_count.to_le_bytes());
    let f = |o: &mut Vec<u8>, v: f32| o.extend(v.to_le_bytes());
    if let Some(vb) = r.view_box {
        vb.iter().for_each(|v| f(&mut o, *v));
    }
    if let Some(label) = &r.label {
        let len = u16::try_from(label.len()).map_err(|_| {
            format!(
                "accessible label is {} bytes (limit {}); shorten the svg aria-label to at most 65,535 UTF-8 bytes",
                label.len(),
                u16::MAX
            )
        })?;
        o.extend(len.to_le_bytes());
        o.extend(label.as_bytes());
    }
    for n in &r.nodes {
        if n.parent == Some(u16::MAX) {
            return Err(
                "node parent 0xffff collides with the root sentinel; simplify the svg to at most 65,535 nodes".into()
            );
        }
        o.extend(n.parent.unwrap_or(u16::MAX).to_le_bytes());
        let s = n.shape.as_ref();
        o.push(match s.map(|s| &s.geometry) {
            None => 0,
            Some(Geometry::Path(_)) => 1,
            Some(Geometry::Ellipse { .. }) => 2,
            Some(Geometry::Rect { .. }) => 3,
        });
        let stroke = s.is_some_and(|s| s.stroke != Paint::None);
        let bits = n.transform.is_some() as u8
            | ((n.opacity != 1.0) as u8) << 1
            | (s.is_some_and(|s| s.even_odd) as u8) << 2
            | (stroke as u8) << 3
            | ((stroke && s.is_some_and(|s| !s.dashes.is_empty())) as u8) << 4
            | (s.is_some_and(|s| s.fill_opacity != 1.0) as u8) << 5
            | ((stroke && s.is_some_and(|s| s.stroke_opacity != 1.0)) as u8) << 6;
        o.push(bits);
        if let Some(t) = n.transform {
            t.iter().for_each(|v| f(&mut o, *v));
        }
        if n.opacity != 1.0 {
            f(&mut o, n.opacity);
        }
        let Some(s) = s else { continue };
        paint(&mut o, s.fill);
        if s.fill_opacity != 1.0 {
            f(&mut o, s.fill_opacity);
        }
        if stroke {
            paint(&mut o, s.stroke);
            f(&mut o, s.width);
            o.push(s.cap as u8);
            o.push(s.join as u8);
            f(&mut o, s.miter);
            if !s.dashes.is_empty() {
                let dash_count = u8::try_from(s.dashes.len()).map_err(|_| {
                    format!(
                        "stroke-dasharray has {} entries (limit {}); shorten the dash list to at most 255 entries",
                        s.dashes.len(),
                        u8::MAX
                    )
                })?;
                o.push(dash_count);
                s.dashes.iter().for_each(|v| f(&mut o, *v));
                f(&mut o, s.dash_offset);
            }
            if s.stroke_opacity != 1.0 {
                f(&mut o, s.stroke_opacity);
            }
        }
        match &s.geometry {
            Geometry::Path(segs) => {
                let seg_count = u16::try_from(segs.len()).map_err(|_| {
                    format!(
                        "path has {} segments (limit {}); simplify or split the path to at most 65,535 segments",
                        segs.len(),
                        u16::MAX
                    )
                })?;
                o.extend(seg_count.to_le_bytes());
                for seg in segs {
                    o.push(match seg {
                        Seg::Move(..) => 0,
                        Seg::Line(..) => 1,
                        Seg::Cubic(..) => 2,
                        Seg::Close => 3,
                    });
                }
                for seg in segs {
                    match *seg {
                        Seg::Move(x, y) | Seg::Line(x, y) => [x, y].iter().for_each(|v| f(&mut o, *v)),
                        Seg::Cubic(a, b, c, d, e, g) => [a, b, c, d, e, g].iter().for_each(|v| f(&mut o, *v)),
                        Seg::Close => {}
                    }
                }
            }
            Geometry::Ellipse { cx, cy, rx, ry } => [cx, cy, rx, ry].iter().for_each(|v| f(&mut o, **v)),
            Geometry::Rect { x, y, w, h, rx, ry } => [x, y, w, h, rx, ry].iter().for_each(|v| f(&mut o, **v)),
        }
    }
    for row in &r.rows {
        o.extend(row.site.to_le_bytes());
        o.push(row.what.tag());
        if let Dynamic::Path(node) | Dynamic::Radius(node) | Dynamic::StrokeWidth(node) | Dynamic::StrokeOpacity(node) =
            row.what
        {
            if r.nodes.get(node as usize).is_none_or(|n| n.shape.is_none()) {
                return Err("invalid path row target".into());
            }
            o.extend(node.to_le_bytes());
        }
    }
    Ok(o)
}

/// Runtime ceilings for untrusted/streamed `VectorScene` records (`LLP 1210.000` D6.2).
pub const RUNTIME_MAX_NODES: usize = 256;
pub const RUNTIME_MAX_SEGMENTS: usize = 2_048;
pub const RUNTIME_MAX_DEPTH: usize = 8;
pub const RUNTIME_MAX_WIRE_BYTES: usize = 65_536;
pub const RUNTIME_MAX_COMPUTED_DASHES: usize = 1_000;
pub const RUNTIME_MIN_DASH_PERIOD: f32 = 0.25;
pub const RUNTIME_MAX_COORD: f32 = 100_000.0;
pub const RUNTIME_MAX_STROKE_WIDTH: f32 = 64.0;
pub const RUNTIME_MAX_MITER_LIMIT: f32 = 10.0;

/// Conservative upper bound on a shape's perimeter/arc length for dash-budgeting.
pub fn estimate_path_length(g: &Geometry) -> f32 {
    match g {
        Geometry::Ellipse { rx, ry, .. } => {
            if !rx.is_finite() || !ry.is_finite() || *rx <= 0.0 || *ry <= 0.0 {
                return 0.0;
            }
            std::f32::consts::TAU * rx.hypot(*ry)
        }
        Geometry::Rect { w, h, .. } => {
            if !w.is_finite() || !h.is_finite() || *w <= 0.0 || *h <= 0.0 {
                return 0.0;
            }
            2.0 * (w + h)
        }
        Geometry::Path(segs) => {
            let (mut x, mut y, mut sx, mut sy, mut total) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for seg in segs {
                match *seg {
                    Seg::Move(nx, ny) => {
                        x = nx;
                        y = ny;
                        sx = nx;
                        sy = ny;
                    }
                    Seg::Line(nx, ny) => {
                        total += (nx - x).hypot(ny - y);
                        x = nx;
                        y = ny;
                    }
                    Seg::Cubic(x1, y1, x2, y2, nx, ny) => {
                        total += (x1 - x).hypot(y1 - y) + (x2 - x1).hypot(y2 - y1) + (nx - x2).hypot(ny - y2);
                        x = nx;
                        y = ny;
                    }
                    Seg::Close => {
                        total += (sx - x).hypot(sy - y);
                        x = sx;
                        y = sy;
                    }
                }
            }
            total
        }
    }
}

/// Validates dash-array period and total computed dash count before 64x path expansion.
pub fn check_dash_budget(g: &Geometry, dashes: &[f32]) -> Result<(), &'static str> {
    if dashes.is_empty() {
        return Ok(());
    }
    let mut period = 0.0f32;
    for &d in dashes {
        if !d.is_finite() || d < 0.0 {
            return Err("stroke-dasharray entry must be finite and non-negative");
        }
        period += d;
    }
    if !period.is_finite() {
        return Err("stroke-dasharray period must be finite");
    }
    if period < RUNTIME_MIN_DASH_PERIOD {
        return Err("stroke-dasharray period is below minimum 0.25 user units");
    }
    let len = estimate_path_length(g);
    if !len.is_finite() || (len / period) * (dashes.len() as f32) > RUNTIME_MAX_COMPUTED_DASHES as f32 {
        return Err("stroke-dasharray exceeds maximum 1,000 computed dashes");
    }
    Ok(())
}

/// Validates a binary vector record against runtime security ceilings without panicking.
pub fn validate_runtime_wire(bytes: &[u8]) -> Result<(), &'static str> {
    decode_runtime(bytes).map(|_| ())
}

/// Decodes and validates a binary vector record against runtime security ceilings without panicking.
pub fn decode_runtime(bytes: &[u8]) -> Result<Record, &'static str> {
    if bytes.len() > RUNTIME_MAX_WIRE_BYTES {
        return Err("vector wire exceeds 64 KiB budget");
    }
    let mut at = 0usize;
    let take = |at: &mut usize, n: usize| -> Result<&[u8], &'static str> {
        let end = at.checked_add(n).filter(|&e| e <= bytes.len()).ok_or("truncated")?;
        let slice = &bytes[*at..end];
        *at = end;
        Ok(slice)
    };
    let u8r = |at: &mut usize| -> Result<u8, &'static str> { Ok(take(at, 1)?[0]) };
    let u16r =
        |at: &mut usize| -> Result<u16, &'static str> { Ok(u16::from_le_bytes(take(at, 2)?.try_into().unwrap())) };
    let u32r =
        |at: &mut usize| -> Result<u32, &'static str> { Ok(u32::from_le_bytes(take(at, 4)?.try_into().unwrap())) };
    let f32r = |at: &mut usize| -> Result<f32, &'static str> {
        let v = f32::from_le_bytes(take(at, 4)?.try_into().unwrap());
        if !v.is_finite() {
            return Err("non-finite float");
        }
        Ok(v)
    };
    let coord = |at: &mut usize| -> Result<f32, &'static str> {
        let v = f32r(at)?;
        if v.abs() > RUNTIME_MAX_COORD {
            return Err("coordinate out of [-1e5, 1e5] range");
        }
        Ok(v)
    };
    let flags = u8r(&mut at)?;
    let align_byte = u8r(&mut at)?;
    let align = match align_byte {
        0 => Align::None,
        1..=9 => Align::Fit((align_byte - 1) % 3, (align_byte - 1) / 3),
        _ => return Err("unknown alignment"),
    };
    let count = usize::from(u16r(&mut at)?);
    let row_count = usize::from(u16r(&mut at)?);
    if count > RUNTIME_MAX_NODES {
        return Err("node count exceeds 256 limit");
    }
    let view_box =
        if flags & 1 != 0 { Some([coord(&mut at)?, coord(&mut at)?, coord(&mut at)?, coord(&mut at)?]) } else { None };
    let label = if flags & 4 != 0 {
        let n = usize::from(u16r(&mut at)?);
        let s = take(&mut at, n)?;
        Some(core::str::from_utf8(s).map_err(|_| "invalid utf8 label")?.to_string())
    } else {
        None
    };
    let read_paint = |at: &mut usize| -> Result<Paint, &'static str> {
        match u8r(at)? {
            0 => Ok(Paint::None),
            1 => Ok(Paint::Current),
            2 => {
                let c = u32r(at)?;
                Ok(Paint::Color { light: c, dark: c })
            }
            3 => Ok(Paint::Color { light: u32r(at)?, dark: u32r(at)? }),
            4 => {
                let idx = u16r(at)?;
                if usize::from(idx) >= row_count {
                    return Err("paint row index out of range");
                }
                Ok(Paint::Row(idx))
            }
            _ => Err("unknown paint tag"),
        }
    };
    let mut depths = Vec::with_capacity(count);
    let mut nodes: Vec<Node> = Vec::with_capacity(count);
    let mut total_segs = 0usize;
    for i in 0..count {
        let parent_raw = u16r(&mut at)?;
        let (parent, depth) = if parent_raw == u16::MAX {
            (None, 0usize)
        } else {
            let p = usize::from(parent_raw);
            if p >= i {
                return Err("parent must precede child");
            }
            if nodes[p].shape.is_some() {
                return Err("parent must be a group");
            }
            (Some(parent_raw), depths[p] + 1)
        };
        if depth > RUNTIME_MAX_DEPTH {
            return Err("group nesting exceeds depth 8");
        }
        depths.push(depth);
        let kind = u8r(&mut at)?;
        let bits = u8r(&mut at)?;
        let transform = if bits & 1 != 0 {
            Some([coord(&mut at)?, coord(&mut at)?, coord(&mut at)?, coord(&mut at)?, coord(&mut at)?, coord(&mut at)?])
        } else {
            None
        };
        let opacity = if bits & 2 != 0 { f32r(&mut at)? } else { 1.0 };
        let shape = if kind != 0 {
            let fill = read_paint(&mut at)?;
            let fill_opacity = if bits & 32 != 0 { f32r(&mut at)? } else { 1.0 };
            let mut stroke = Paint::None;
            let mut width = 0.0;
            let mut cap = Cap::Butt;
            let mut join = Join::Miter;
            let mut miter = 4.0;
            let mut dashes = Vec::new();
            let mut dash_offset = 0.0;
            let mut stroke_opacity = 1.0;
            if bits & 8 != 0 {
                stroke = read_paint(&mut at)?;
                width = f32r(&mut at)?;
                if !(0.0..=RUNTIME_MAX_STROKE_WIDTH).contains(&width) {
                    return Err("stroke width exceeds 64 limit");
                }
                cap = match u8r(&mut at)? {
                    1 => Cap::Round,
                    2 => Cap::Square,
                    _ => Cap::Butt,
                };
                join = match u8r(&mut at)? {
                    1 => Join::Round,
                    2 => Join::Bevel,
                    _ => Join::Miter,
                };
                miter = f32r(&mut at)?;
                if !(1.0..=RUNTIME_MAX_MITER_LIMIT).contains(&miter) {
                    return Err("miter limit out of [1, 10]");
                }
                if bits & 16 != 0 {
                    let n = usize::from(u8r(&mut at)?);
                    dashes.reserve(n);
                    for _ in 0..n {
                        dashes.push(f32r(&mut at)?);
                    }
                    dash_offset = f32r(&mut at)?;
                }
                if bits & 64 != 0 {
                    stroke_opacity = f32r(&mut at)?;
                }
            }
            let geometry = match kind {
                1 => {
                    let n = usize::from(u16r(&mut at)?);
                    total_segs = total_segs.saturating_add(n);
                    if total_segs > RUNTIME_MAX_SEGMENTS {
                        return Err("total segments exceed 2,048 limit");
                    }
                    let verbs = take(&mut at, n)?.to_vec();
                    let mut segs = Vec::with_capacity(n);
                    for v in verbs {
                        segs.push(match v {
                            0 => Seg::Move(coord(&mut at)?, coord(&mut at)?),
                            1 => Seg::Line(coord(&mut at)?, coord(&mut at)?),
                            2 => Seg::Cubic(
                                coord(&mut at)?,
                                coord(&mut at)?,
                                coord(&mut at)?,
                                coord(&mut at)?,
                                coord(&mut at)?,
                                coord(&mut at)?,
                            ),
                            3 => Seg::Close,
                            _ => return Err("unknown path verb"),
                        });
                    }
                    Geometry::Path(segs)
                }
                2 => {
                    total_segs = total_segs.saturating_add(6);
                    if total_segs > RUNTIME_MAX_SEGMENTS {
                        return Err("total segments exceed 2,048 limit");
                    }
                    Geometry::Ellipse {
                        cx: coord(&mut at)?,
                        cy: coord(&mut at)?,
                        rx: coord(&mut at)?,
                        ry: coord(&mut at)?,
                    }
                }
                3 => {
                    total_segs = total_segs.saturating_add(10);
                    if total_segs > RUNTIME_MAX_SEGMENTS {
                        return Err("total segments exceed 2,048 limit");
                    }
                    Geometry::Rect {
                        x: coord(&mut at)?,
                        y: coord(&mut at)?,
                        w: coord(&mut at)?,
                        h: coord(&mut at)?,
                        rx: coord(&mut at)?,
                        ry: coord(&mut at)?,
                    }
                }
                _ => return Err("unknown node kind"),
            };
            check_dash_budget(&geometry, &dashes)?;
            Some(Shape {
                geometry,
                fill,
                fill_opacity,
                even_odd: bits & 4 != 0,
                stroke,
                stroke_opacity,
                width,
                cap,
                join,
                miter,
                dashes,
                dash_offset,
            })
        } else {
            None
        };
        nodes.push(Node { parent, transform, opacity, shape });
    }
    if row_count > (bytes.len() - at) / 5 {
        return Err("truncated");
    }
    let mut rows = Vec::with_capacity(row_count);
    for _ in 0..row_count {
        let site = u32r(&mut at)?;
        let what = match u8r(&mut at)? {
            0 => Dynamic::Fill,
            1 => Dynamic::Stroke,
            2 => Dynamic::Color,
            _ => return Err("invalid runtime vector row"),
        };
        rows.push(Row { site, what });
    }
    if at != bytes.len() {
        return Err("trailing bytes");
    }
    Ok(Record { view_box, align, slice: flags & 2 != 0, label, nodes, rows })
}

fn paint(o: &mut Vec<u8>, p: Paint) {
    match p {
        Paint::None => o.push(0),
        Paint::Current => o.push(1),
        Paint::Color { light, dark } if light == dark => {
            o.push(2);
            o.extend(light.to_le_bytes());
        }
        Paint::Color { light, dark } => {
            o.push(3);
            o.extend(light.to_le_bytes());
            o.extend(dark.to_le_bytes());
        }
        Paint::Row(i) => {
            o.push(4);
            o.extend(i.to_le_bytes());
        }
    }
}
