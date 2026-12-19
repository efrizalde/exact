//! Canonical `#![no_std]` `#[repr(C)]` layout environment, foldable posture, viewport sample and
//! content owner records at the host-engine boundary (LLP 1245.000 S1 and S3).

use super::{Engine, SafeAreaInsets, Verdict, Viewport};

/// A mounted route root. A reused node number alone cannot identify an owner.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentOwnerId {
    pub node: u32,
    pub generation: u32,
}

/// The route controller's allocation and remaining safe area, in points.
/// Exclude clearance already applied by the host from both measurements.
/// Cover (1) leaves the band available for observations without insetting the
/// root. Contain (0) lays the root inside all four edges.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnerSample {
    pub width: f32,
    pub height: f32,
    pub safe_area: SafeAreaInsets,
    pub cover: u32,
}

/// One observation of a mounted scroll port, in native points.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollMeasurement {
    pub adjusted: SafeAreaInsets,
    pub frame: SegmentRect,
    pub content: SegmentRect,
}

/// A scroll port's reach to the controller edges, remaining unsafe overlap,
/// and keyboard occlusion measured from the extended port.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollTerms {
    pub reach: SafeAreaInsets,
    pub overlap: SafeAreaInsets,
    pub keyboard: SafeAreaInsets,
}

/// Padding moves the rows. Only its matching inset share reduces host clearance.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollClearance {
    pub padding: SafeAreaInsets,
    pub credit: SafeAreaInsets,
}

/// Matching inset reads in physical top, right, bottom, left bit order.
/// A zero measurement still identifies the source of the padding.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NavigationClearance {
    pub padding: SafeAreaInsets,
    pub credit: SafeAreaInsets,
    pub edges: u8,
}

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

    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 0.0
            && self.height >= 0.0
    }
}

/// Canonical foldable posture, hinge/crease geometry, and row-major viewport segments.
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
    pub hinge_x: f32,
    pub hinge_w: f32,
    pub hinge_y: f32,
    pub hinge_h: f32,
    /// Active entries in `segments`: `0` for `1×1`, otherwise `cols * rows <= 4`.
    pub segment_count: u8,
    pub segments: [SegmentRect; 4],
}

impl Default for ViewportFold {
    fn default() -> Self {
        Self::continuous()
    }
}

impl ViewportFold {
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

    /// Validate canonical invariants matching `kernel_style::Env::segments_consistent`.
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

    /// Lookup segment `(x, y)` in row-major order (`y * cols + x`), or `None` when undefined.
    pub fn segment(&self, x: u8, y: u8) -> Option<SegmentRect> {
        if self.segment_count == 0 || x >= self.cols || y >= self.rows {
            return None;
        }
        let idx = usize::from(y) * usize::from(self.cols) + usize::from(x);
        (idx < usize::from(self.segment_count))
            .then(|| self.segments.get(idx).copied())
            .flatten()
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

    /// Return `[top, right, bottom, left]` for `region` (`0..5`) when `present` is true,
    /// otherwise fall back to `safe_area`.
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
}

/// Session-owned document layout environment in CSS points (`LLP 1245.000` S1).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutEnv {
    pub safe_area: [f32; 4],
    pub viewport: [f32; 2],
    pub regions: LayoutRegions,
    pub fold: ViewportFold,
    pub keyboard_height: f32,
}

impl Default for LayoutEnv {
    fn default() -> Self {
        Self {
            safe_area: [0.0; 4],
            viewport: [0.0; 2],
            regions: LayoutRegions::none(),
            fold: ViewportFold::continuous(),
            keyboard_height: 0.0,
        }
    }
}

/// Complete atomic host viewport sample (`LLP 1245.000` S1).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportSample {
    pub width: f32,
    pub height: f32,
    pub font: f32,
    pub safe_area: SafeAreaInsets,
    pub regions: LayoutRegions,
    pub keyboard_height: f32,
    pub fold: ViewportFold,
    /// System preferences in plan order. Bit 30 requests compact automatic splits.
    /// Bit 31 marks a linked, available pane controller.
    pub preferences: u32,
}

impl Default for ViewportSample {
    fn default() -> Self {
        Self::from_viewport(super::DEFAULT_VIEWPORT)
    }
}

impl ViewportSample {
    pub const fn from_viewport(viewport: Viewport) -> Self {
        Self {
            width: viewport.width,
            height: viewport.height,
            font: viewport.font,
            safe_area: SafeAreaInsets {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: 0.0,
            },
            regions: LayoutRegions::none(),
            keyboard_height: 0.0,
            fold: ViewportFold::continuous(),
            preferences: 0,
        }
    }

    pub const fn viewport(&self) -> Viewport {
        Viewport {
            width: self.width,
            height: self.height,
            font: self.font,
        }
    }

    /// Derive the canonical document [`LayoutEnv`] carried by this sample.
    pub const fn layout_env(&self) -> LayoutEnv {
        LayoutEnv {
            safe_area: [
                self.safe_area.top,
                self.safe_area.right,
                self.safe_area.bottom,
                self.safe_area.left,
            ],
            viewport: [self.width, self.height],
            regions: self.regions,
            fold: self.fold,
            keyboard_height: self.keyboard_height,
        }
    }

    /// Validate all fields before mutating any engine state (`P13`).
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.width.is_finite()
            || !self.height.is_finite()
            || !self.font.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
            || self.font <= 0.0
        {
            return Err("viewport width, height, and font must be finite and positive");
        }
        for edge in [
            self.safe_area.top,
            self.safe_area.right,
            self.safe_area.bottom,
            self.safe_area.left,
        ] {
            if !edge.is_finite() || edge < 0.0 {
                return Err("safe area insets must be finite and non-negative");
            }
        }
        if !self.keyboard_height.is_finite() || self.keyboard_height < 0.0 {
            return Err("keyboard_height must be finite and non-negative");
        }
        self.regions.validate()?;
        self.fold.validate()
    }
}

/// Optional atomic viewport/environment receiver (`LLP 1245.000` S1).
///
/// Applies `(width, height, font, safe_area, regions, keyboard_height, fold, preferences)` in one staged turn
/// with full rollback on refusal, keeping `exactViewport()`, `env(...)`, and split column rects
/// consistent without breaking existing `InsetViewport` implementors.
pub trait EnvViewport: Engine {
    fn resize_with_sample(&mut self, sample: ViewportSample) -> Verdict;
}
