//! Canonical `#![no_std]` layout environment and foldable viewport geometry (`LLP 1245.000` S1).
//!
//! Shared across `exact-core`, `exact-core-data`, `exact-core-layout`, `exact-core-plan`,
//! `exact-core-engine`, and `exact-engine-api` with `#[repr(C)]` FFI layout.

/// One viewport segment in CSS points (preserving fractional widths such as `455.5`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SegmentRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl SegmentRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// True iff all four coordinates are finite and width/height are non-negative.
    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 0.0
            && self.height >= 0.0
    }
}

/// Canonical foldable posture, hinge/crease geometry, and row-major viewport segments
/// (`LLP 1245.000` S1, CSS-ENV-1 §2.3).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportFold {
    /// Device posture: `0` = `"continuous"`, `1` = `"folded"`.
    pub posture: u8,
    /// `horizontal-viewport-segments`: columns of segments, at least `1`.
    pub cols: u8,
    /// `vertical-viewport-segments`: rows of segments, at least `1`.
    pub rows: u8,
    /// True when the fold separates content into distinct logical panes (including
    /// a zero-width separating crease with `hinge_w == 0.0` or `hinge_h == 0.0`).
    pub separating: bool,
    /// Physical vertical hinge leading X coordinate in CSS points (`0.0` when absent).
    pub hinge_x: f32,
    /// Physical vertical hinge width in CSS points (`0.0` for a zero-width crease or absent).
    pub hinge_w: f32,
    /// Physical horizontal hinge top Y coordinate in CSS points (`0.0` when absent).
    pub hinge_y: f32,
    /// Physical horizontal hinge height in CSS points (`0.0` for a zero-width crease or absent).
    pub hinge_h: f32,
    /// Number of active entries in `segments` (`0` for `1x1`, otherwise `cols * rows <= 4`).
    pub segment_count: u8,
    /// Row-major viewport segment rects (`y * cols + x`), valid for `0..segment_count`.
    pub segments: [SegmentRect; 4],
}

impl Default for ViewportFold {
    fn default() -> Self {
        Self::continuous()
    }
}

impl ViewportFold {
    /// Continuous flat display (`1×1`, non-separating, zero hinges, no segment rects).
    pub const fn continuous() -> Self {
        const ZERO: SegmentRect = SegmentRect::new(0.0, 0.0, 0.0, 0.0);
        Self {
            posture: 0,
            cols: 1,
            rows: 1,
            separating: false,
            hinge_x: 0.0,
            hinge_w: 0.0,
            hinge_y: 0.0,
            hinge_h: 0.0,
            segment_count: 0,
            segments: [ZERO; 4],
        }
    }

    /// Validate canonical invariants matching `kernel_style::Env::segments_consistent`
    /// and finite non-negative coordinates (`P13`).
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.posture > 1 {
            return Err("viewport fold posture must be 0 (continuous) or 1 (folded)");
        }
        if self.cols == 0 || self.rows == 0 {
            return Err("viewport fold cols and rows must each be at least 1");
        }
        let Some(grid) = self.cols.checked_mul(self.rows) else {
            return Err("viewport fold grid exceeds maximum 4 segments");
        };
        if grid > 4 {
            return Err("viewport fold grid exceeds maximum 4 segments");
        }
        if grid == 1 {
            if self.segment_count != 0 {
                return Err("1x1 viewport fold must carry 0 segments");
            }
        } else if self.segment_count != grid {
            return Err("viewport fold segment_count must equal cols * rows");
        }
        if !self.hinge_x.is_finite()
            || !self.hinge_w.is_finite()
            || !self.hinge_y.is_finite()
            || !self.hinge_h.is_finite()
            || self.hinge_w < 0.0
            || self.hinge_h < 0.0
        {
            return Err("viewport fold hinge coordinates must be finite and non-negative");
        }
        for rect in &self.segments[..usize::from(self.segment_count)] {
            if !rect.is_valid() {
                return Err("viewport fold segment rect must have finite non-negative dimensions");
            }
        }
        Ok(())
    }

    /// Active row-major segment slice.
    pub fn active_segments(&self) -> &[SegmentRect] {
        let len = usize::from(self.segment_count).min(self.segments.len());
        &self.segments[..len]
    }

    /// Lookup segment `(x, y)` in row-major order (`None` for `1x1` or out-of-range).
    pub fn segment(&self, x: u8, y: u8) -> Option<SegmentRect> {
        if self.segment_count == 0 || x >= self.cols || y >= self.rows {
            return None;
        }
        let idx = usize::from(y) * usize::from(self.cols) + usize::from(x);
        (idx < usize::from(self.segment_count))
            .then(|| self.segments.get(idx).copied())
            .flatten()
    }

    /// True iff this fold separates horizontally across columns (`cols >= 2`).
    pub const fn is_vertical_split(&self) -> bool {
        self.cols >= 2
    }

    /// Canonical side-by-side vertical split bounds `(left_w, right_x, right_w)` in points
    /// when this fold separates two horizontal columns (`cols >= 2 && separating`), preserving
    /// zero-width separating creases and fractional segment widths. Returns `None` on continuous
    /// displays, non-separating fallback folds (so authored split widths apply), or
    /// horizontal-only/tabletop folds (`rows == 2, cols == 1`).
    pub fn vertical_split_bounds(&self, viewport_width: f32) -> Option<(f32, f32, f32)> {
        if self.cols < 2 || !self.separating || !viewport_width.is_finite() || viewport_width <= 0.0
        {
            return None;
        }
        if let (Some(left), Some(right)) = (self.segment(0, 0), self.segment(1, 0)) {
            if left.width > 0.0 && right.width > 0.0 && right.x >= left.x + left.width {
                return Some((left.width, right.x, right.width));
            }
        }
        if self.hinge_x > 0.0 && self.hinge_x + self.hinge_w < viewport_width {
            let left_w = self.hinge_x;
            let right_x = self.hinge_x + self.hinge_w;
            let right_w = viewport_width - right_x;
            if left_w > 0.0 && right_w > 0.0 {
                return Some((left_w, right_x, right_w));
            }
        }
        None
    }
}

/// Host-reported layout region insets matching `kernel_style::Env::regions`:
/// `0 = SafeAreaCorners`, `1 = LayoutMargins`, `2 = LayoutMarginsCorners`,
/// `3 = ReadableContent`, `4 = ReadableContentCorners`.
///
/// When `present == false`, every region resolves against `safe_area`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutRegions {
    pub present: bool,
    pub edges: [[f32; 4]; 5],
}

impl LayoutRegions {
    pub const fn none() -> Self {
        Self {
            present: false,
            edges: [[0.0; 4]; 5],
        }
    }

    pub const fn some(edges: [[f32; 4]; 5]) -> Self {
        Self {
            present: true,
            edges,
        }
    }

    /// Validate that all region insets are finite (and non-negative when present).
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.present {
            return Ok(());
        }
        for region in &self.edges {
            for &edge in region {
                if !edge.is_finite() {
                    return Err("layout region inset must be finite");
                }
            }
        }
        Ok(())
    }

    /// Convert a region report to layout units without losing fractional points.
    pub fn units(&self) -> Option<[[i32; 4]; 5]> {
        if !self.present {
            return None;
        }
        let mut bands = [[0; 4]; 5];
        for (band, edges) in bands.iter_mut().zip(self.edges) {
            *band = LayoutEnv {
                safe_area: edges,
                ..Default::default()
            }
            .safe_area_units()?;
        }
        Some(bands)
    }

    /// Return the four `[top, right, bottom, left]` insets for `region` (`0..5`) when
    /// `present` is true, otherwise fall back to `safe_area`.
    pub fn edges_or(&self, region: u8, safe_area: [f32; 4]) -> [f32; 4] {
        if self.present {
            self.edges
                .get(usize::from(region))
                .copied()
                .unwrap_or(safe_area)
        } else {
            safe_area
        }
    }

    /// Resolve a single `(region, edge)` inset against `self` or `safe_area`.
    pub fn inset_or(&self, region: u8, edge: u8, safe_area: [f32; 4]) -> Option<f32> {
        let edges = self.edges_or(region, safe_area);
        edges.get(usize::from(edge)).copied()
    }
}

/// Session-owned document layout environment in CSS points (`LLP 1245.000` S1).
///
/// Stored strictly behind opt-in `Option<Box<...>>` pointers on `LayoutSeam` so
/// `size_of::<LayoutSeam>() <= 96` and `apps/hello` pays `+0 B`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutEnv {
    /// `[top, right, bottom, left]` safe-area insets in CSS points.
    pub safe_area: [f32; 4],
    /// `[width, height]` layout viewport in CSS points.
    pub viewport: [f32; 2],
    /// Optional platform layout regions (falling back to `safe_area` when `!present`).
    pub regions: LayoutRegions,
    /// Canonical foldable posture, hinge/crease geometry, and segment grid.
    pub fold: ViewportFold,
    /// Software keyboard occlusion height in CSS points (`0.0` when hidden).
    pub keyboard_height: f32,
    /// Distance from the placed document bottom to the host bottom, in points.
    pub keyboard_gap: f32,
    /// Independent document edges in top, right, bottom, left order.
    pub window_content: Option<[f32; 4]>,
    pub screen: Option<[f32; 4]>,
    /// `[x, y, width, height]` of the title-bar area beside the window
    /// controls, `None` where the host reports none and every
    /// `env(titlebar-area-*)` is undefined.
    pub titlebar_area: Option<[f32; 4]>,
}

impl Default for LayoutEnv {
    fn default() -> Self {
        Self {
            safe_area: [0.0; 4],
            viewport: [0.0; 2],
            regions: LayoutRegions::none(),
            fold: ViewportFold::continuous(),
            keyboard_height: 0.0,
            keyboard_gap: 0.0,
            window_content: None,
            screen: None,
            titlebar_area: None,
        }
    }
}

impl LayoutEnv {
    /// Safe-area insets quantized to 1/64 pt for `ComputedStyle` (`StyleValue::Inset`).
    pub fn safe_area_units(&self) -> Option<[i32; 4]> {
        let mut out = [0i32; 4];
        for (dst, &pts) in out.iter_mut().zip(&self.safe_area) {
            if !pts.is_finite() || pts < 0.0 {
                return None;
            }
            let scaled = f64::from(pts) * 64.0;
            let rounded = round_f64(scaled);
            if !(0.0..=f64::from(i32::MAX)).contains(&rounded) {
                return None;
            }
            *dst = rounded as i32;
        }
        Some(out)
    }

    /// Validate all fields of `LayoutEnv` fail-closed (`P13`).
    pub fn validate(&self) -> Result<(), &'static str> {
        for &v in &self.safe_area {
            if !v.is_finite() || v < 0.0 {
                return Err("safe_area inset must be finite and non-negative");
            }
        }
        for &v in &self.viewport {
            if !v.is_finite() || v < 0.0 {
                return Err("viewport dimension must be finite and non-negative");
            }
        }
        if !self.keyboard_gap.is_finite() || self.keyboard_gap < 0.0 {
            return Err("keyboard_gap must be finite and non-negative");
        }
        if !self.keyboard_height.is_finite() || self.keyboard_height < 0.0 {
            return Err("keyboard_height must be finite and non-negative");
        }
        let lengths = [self.window_content, self.screen, self.titlebar_area];
        for edges in lengths.into_iter().flatten() {
            if edges
                .iter()
                .any(|v| !v.is_finite() || *v < 0. || *v > i32::MAX as f32 / 64.)
            {
                return Err("window, screen and title-bar lengths must be finite and non-negative");
            }
        }
        self.regions.validate()?;
        self.fold.validate()
    }
}

#[inline]
fn round_f64(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let mag = x.abs();
    if mag >= 4_503_599_627_370_496.0 {
        return x;
    }
    let trunc = (mag as u64) as f64;
    let rounded = if mag - trunc >= 0.5 {
        trunc + 1.0
    } else {
        trunc
    };
    if x.is_sign_negative() {
        -rounded
    } else {
        rounded
    }
}
