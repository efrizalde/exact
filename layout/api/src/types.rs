#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::TextOrientation;
use exact_layout_unit::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeKey {
    pub index: u32,
    pub generation: u32,
}
impl NodeKey {
    /// The generation bit that marks an anonymous text key. A tree's own
    /// generations stay below it.
    pub const ANONYMOUS_TEXT: u32 = 1 << 31;
    /// The anonymous block box that holds this node's own text where it
    /// becomes a flex or grid item (CSS Display 3 §2.5, CSS Flexbox 1 §4,
    /// CSS Grid 2 §6). A tree answers for this key: no children, the
    /// owner's text and text style, and a block style that inherits
    /// the owner's writing mode, direction and text orientation.
    pub fn anonymous_text(self) -> Self {
        Self {
            index: self.index,
            generation: self.generation | Self::ANONYMOUS_TEXT,
        }
    }
    pub fn is_anonymous_text(self) -> bool {
        self.generation & Self::ANONYMOUS_TEXT != 0
    }
    /// The node whose text an anonymous text key holds; the key itself
    /// otherwise.
    pub fn owner(self) -> Self {
        Self {
            index: self.index,
            generation: self.generation & !Self::ANONYMOUS_TEXT,
        }
    }
}
macro_rules! id_types {
    ($($name:ident: $raw:ty),+ $(,)?) => {
        $(
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
            pub struct $name(pub $raw);
        )+
    };
}
pub(crate) use id_types;

id_types! {
    SpaceId: u32, FragmentId: u32, LinesId: u32,
    ExclusionSpaceId: u32, BreakTokenId: u32, BreakRules: u32,
    Epoch: u64, EnvRevision: u64, EstimateRevision: u64, Definite: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WritingMode {
    #[default]
    HorizontalTb,
    VerticalRl,
    VerticalLr,
    SidewaysRl,
    SidewaysLr,
}
impl WritingMode {
    #[inline]
    pub const fn is_vertical(self) -> bool {
        !matches!(self, Self::HorizontalTb)
    }

    #[inline]
    pub const fn is_unsupported(self) -> bool {
        matches!(self, Self::SidewaysRl | Self::SidewaysLr)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
    #[default]
    Ltr,
    Rtl,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Writing {
    pub mode: WritingMode,
    pub direction: Direction,
}

impl TextOrientation {
    /// CSS Writing Modes 4 §4.2 keeps the alphabetic baseline for sideways text.
    pub fn uses_central_baseline(self, mode: WritingMode) -> bool {
        mode.is_vertical() && self == Self::Mixed
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MarginStrut {
    pub positive: LayoutUnit,
    pub negative: LayoutUnit,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Fragmentainer {
    pub available_block: LayoutUnit,
    pub break_rules: BreakRules,
}
impl BreakRules {
    pub const COLUMN: Self = Self(0);
    pub const COLUMN_CONTENT: Self = Self(1);
}

/// The column behavior of a break before or after an in-flow box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColumnBreak {
    #[default]
    Auto,
    Avoid,
    Force,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HeightProof {
    Definite,
    Measured,
    #[default]
    Unproved,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Baselines {
    pub first: Option<LayoutUnit>,
    pub last: Option<LayoutUnit>,
}
impl Baselines {
    /// A missing last baseline falls back to the first line.
    pub fn for_alignment(self, last: bool) -> Option<LayoutUnit> {
        if last {
            self.last.or(self.first)
        } else {
            self.first
        }
    }

    /// A flex or grid container without a shared baseline exports the
    /// baselines of its edge items. Only matching block progressions
    /// can supply a line directly in the container's coordinates.
    pub fn for_export(
        self,
        parent: WritingMode,
        orientation: TextOrientation,
        item: WritingMode,
        block: LayoutUnit,
    ) -> [LayoutUnit; 2] {
        let fallback = if orientation.uses_central_baseline(parent) {
            LayoutUnit::from_raw(block.raw() / 2)
        } else if parent == WritingMode::VerticalLr {
            LayoutUnit::ZERO
        } else {
            block
        };
        [false, true].map(|last| {
            self.for_alignment(last)
                .filter(|_| parent == item)
                .unwrap_or(fallback)
        })
    }

    /// Offset from the container's logical start and whether the group
    /// aligns to its end. CSS Align 3 §9 pairs opposite preferences when
    /// the items' lines progress in opposite directions.
    pub fn in_axis(
        self,
        parent: Writing,
        orientation: TextOrientation,
        axis: usize,
        item: WritingMode,
        size: LayoutUnit,
        last: bool,
    ) -> (LayoutUnit, bool) {
        let physical = axis ^ usize::from(parent.mode.is_vertical());
        let reversed = parent.reversed_physical_axes()[physical];
        let vertical = physical == 0;
        let from_right = match item {
            WritingMode::HorizontalTb => vertical && reversed,
            WritingMode::VerticalRl | WritingMode::SidewaysRl => vertical,
            WritingMode::VerticalLr | WritingMode::SidewaysLr => false,
        };
        let line = self
            .for_alignment(last)
            .filter(|_| vertical == item.is_vertical());
        let offset = match line {
            Some(b) if from_right => size - b,
            Some(b) => b,
            // Synthesize from the border box using the parent's dominant
            // baseline. The alphabetic edges are the bottom and the left.
            None if orientation.uses_central_baseline(parent.mode) => {
                LayoutUnit::from_raw(size.raw() / 2)
            }
            None if vertical => LayoutUnit::ZERO,
            None => size,
        };
        (
            if reversed { size - offset } else { offset },
            last ^ reversed ^ from_right,
        )
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct OutOfFlow {
    pub node: NodeKey,
    /// Physical coordinates of the margin-box start corner, relative to
    /// the exporting fragment's border box and before applying start margins.
    pub static_position: LayoutPoint,
    /// The producing formatting context determines which sides are starts.
    pub static_writing: Writing,
    /// A rectangle uses its physical top-left corner as `static_position`.
    pub static_rect: Option<StaticPositionRect>,
    pub containing_block: Option<PositioningContainer>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StaticAlignment {
    #[default]
    Near,
    Far,
    Center,
    SafeCenterNear,
    SafeCenterFar,
    /// Far, or near when the box overflows the rectangle.
    SafeFar,
    /// Near, or far when the box overflows the rectangle.
    SafeNear,
    /// The four below are resolved by the containing block, in the space
    /// its padding box leaves around the static position (CSS Position 3
    /// §4): the exporter cannot know that box. The position is the
    /// rectangle's centre, or its end on the side `static_writing` ends.
    SpaceCenter,
    SpaceEnd,
    /// The same, held at the start of the space when the box overflows it.
    SafeSpaceCenter,
    SafeSpaceEnd,
    /// The rectangle's start on the side `static_writing` starts, held at
    /// the start of the space, in the containing block's direction, when
    /// the box overflows it.
    SafeSpaceStart,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StaticPositionRect {
    pub size: LayoutSize,
    pub align: [StaticAlignment; 2],
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PositioningContainer {
    /// Padding rectangle in the same coordinates as the static corner.
    pub padding_box: LayoutRect,
    pub writing: Writing,
}
/// Inline and block extents do not depend on which edge is the start.
#[inline]
pub fn logical_size(writing: Writing, size: LayoutSize) -> [LayoutUnit; 2] {
    if writing.mode.is_vertical() {
        [size.height, size.width]
    } else {
        [size.width, size.height]
    }
}

#[inline]
pub fn physical_size(writing: Writing, [inline, block]: [LayoutUnit; 2]) -> LayoutSize {
    let [width, height] = if writing.mode.is_vertical() {
        [block, inline]
    } else {
        [inline, block]
    };
    LayoutSize { width, height }
}

#[inline]
pub fn physical_sides([top, right, bottom, left]: [LayoutUnit; 4]) -> LayoutSides {
    LayoutSides {
        top,
        right,
        bottom,
        left,
    }
}

impl Writing {
    /// Physical low and high sides of the inline (0) or block (1) axis,
    /// indexed into top, right, bottom, left.
    pub fn axis_sides(self, axis: usize) -> [usize; 2] {
        if axis == usize::from(self.mode.is_vertical()) {
            [3, 1]
        } else {
            [0, 2]
        }
    }

    /// The same indices ordered from logical start to logical end.
    pub fn logical_sides(self, axis: usize) -> [usize; 2] {
        let mut sides = self.axis_sides(axis);
        if self.reversed_physical_axes()[axis ^ usize::from(self.mode.is_vertical())] {
            sides.reverse();
        }
        sides
    }

    /// Whether each physical start side is the right or bottom side.
    pub fn reversed_physical_axes(self) -> [bool; 2] {
        let rtl = self.direction == Direction::Rtl;
        match self.mode {
            WritingMode::HorizontalTb => [rtl, false],
            WritingMode::VerticalRl | WritingMode::SidewaysRl => [true, rtl],
            WritingMode::VerticalLr => [false, rtl],
            WritingMode::SidewaysLr => [false, !rtl],
        }
    }
}
impl OutOfFlow {
    /// The space a box with both insets of `axis` automatic is sized and
    /// aligned in, between `origin` and `origin + bound`: its low edge and
    /// its size (CSS Position 3 §4). An end position leaves the space up to
    /// it, a start position the space after it, and a centred one the
    /// largest space centred on it. The centre a containing block resolves
    /// is the rectangle's start, as `static_writing` reads it, plus half
    /// its size toward zero.
    fn static_space(
        self,
        axis: usize,
        origin: LayoutUnit,
        bound: LayoutUnit,
    ) -> (LayoutUnit, LayoutUnit) {
        use StaticAlignment::*;
        let at = [self.static_position.x, self.static_position.y][axis];
        let ends_low = self.static_writing.reversed_physical_axes()[axis];
        let end = origin + bound;
        let (align, span) = match self.static_rect {
            Some(rect) => (rect.align[axis], [rect.size.width, rect.size.height][axis]),
            None if ends_low => (Far, LayoutUnit::ZERO),
            None => (Near, LayoutUnit::ZERO),
        };
        let half = LayoutUnit::from_raw(span.raw() / 2);
        let in_space = matches!(align, SpaceCenter | SafeSpaceCenter);
        match align {
            Center | SafeCenterNear | SafeCenterFar | SpaceCenter | SafeSpaceCenter => {
                let point = at
                    + if in_space && ends_low {
                        span - half
                    } else {
                        half
                    };
                // A point outside the containing block leaves no space.
                let reach = (point - origin).min(end - point).max(LayoutUnit::ZERO);
                (point - reach, reach + reach)
            }
            SpaceEnd | SafeSpaceEnd if ends_low => (at, end - at),
            SafeSpaceStart if !ends_low => (at, end - at),
            Far | SafeFar | SpaceEnd | SafeSpaceEnd | SafeSpaceStart => {
                (origin, at + span - origin)
            }
            _ => (at, end - at),
        }
    }

    /// The border-box offset of a box with both insets of `axis` automatic.
    /// An alignment in a space is resolved here, by the box that is the
    /// containing block, with its padding box and its own direction: spare
    /// space is halved toward zero from the space's start in that
    /// direction, and a safe alignment holds a box that overflows the space
    /// at that start.
    pub fn static_offset(
        self,
        axis: usize,
        extent: LayoutUnit,
        margins: LayoutSides,
        containing: PositioningContainer,
    ) -> LayoutUnit {
        use StaticAlignment::*;
        let (at, low, high) = if axis == 0 {
            (self.static_position.x, margins.left, margins.right)
        } else {
            (self.static_position.y, margins.top, margins.bottom)
        };
        let ends_low = self.static_writing.reversed_physical_axes()[axis];
        if let Some(rect) = self.static_rect {
            let align = rect.align[axis];
            let centre = matches!(align, SpaceCenter | SafeSpaceCenter);
            let start = align == SafeSpaceStart;
            if centre || start || matches!(align, SpaceEnd | SafeSpaceEnd) {
                let cb = containing.padding_box;
                let (origin, bound) = [(cb.x, cb.width), (cb.y, cb.height)][axis];
                let (low_edge, space) = self.static_space(axis, origin, bound);
                let free = space - extent - low - high;
                let reversed = containing.writing.reversed_physical_axes()[axis];
                let safe = matches!(align, SafeSpaceCenter | SafeSpaceEnd | SafeSpaceStart);
                // One rule for every alignment: a safe one holds the box
                // that overflows its space at the space's start.
                let from_start = if safe && free < LayoutUnit::ZERO {
                    LayoutUnit::ZERO
                } else if centre {
                    LayoutUnit::from_raw(free.raw() / 2)
                } else if (ends_low == reversed) != start {
                    free
                } else {
                    LayoutUnit::ZERO
                };
                return if reversed {
                    low_edge + space - from_start - high - extent
                } else {
                    low_edge + from_start + low
                };
            }
            let size = [rect.size.width, rect.size.height][axis];
            let free = size - extent - low - high;
            return at
                + low
                + match align {
                    Far => free,
                    Center => LayoutUnit::from_raw(free.raw() / 2),
                    SafeCenterNear => LayoutUnit::from_raw(free.raw().max(0) / 2),
                    SafeCenterFar => LayoutUnit::from_raw(if free.raw() < 0 {
                        free.raw()
                    } else {
                        free.raw() / 2
                    }),
                    SafeFar => free.max(LayoutUnit::ZERO),
                    SafeNear => free.min(LayoutUnit::ZERO),
                    _ => LayoutUnit::ZERO,
                };
        }
        if ends_low {
            at - high - extent
        } else {
            at + low
        }
    }

    /// Space for fit-content sizing with both insets automatic.
    pub fn static_offer(self, axis: usize, origin: LayoutUnit, size: LayoutUnit) -> LayoutUnit {
        self.static_space(axis, origin, size).1
    }

    pub fn forwarded(
        mut self,
        offset: LayoutPoint,
        fragment: &crate::Fragment,
        tree: &dyn crate::LayoutTree,
    ) -> Self {
        self.static_position.x = self.static_position.x + offset.x;
        self.static_position.y = self.static_position.y + offset.y;
        if let Some(cb) = &mut self.containing_block {
            cb.padding_box.x = cb.padding_box.x + offset.x;
            cb.padding_box.y = cb.padding_box.y + offset.y;
        } else {
            let style = tree.style(fragment.node);
            if style.position != crate::Position::Static
                && tree.style(self.node).position != crate::Position::Fixed
            {
                let border = style.padding_edge_inset();
                self.containing_block = Some(PositioningContainer {
                    padding_box: LayoutRect {
                        x: offset.x + border.left,
                        y: offset.y + border.top,
                        width: fragment.size.width - border.left - border.right,
                        height: fragment.size.height - border.top - border.bottom,
                    },
                    writing: style.writing,
                });
            }
        }
        self
    }
}

/// Counts rather than sticky flags: replacing one contribution preserves its siblings'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubtreeDeps {
    pub percentage: [u32; 2],
    pub calc: [u32; 2],
    pub available_block: u32,
    pub viewport: u32,
    pub clearance: u32,
    pub nan_lengths: u32,
}
impl SubtreeDeps {
    /// Edges count as inline dependencies even when an orthogonal item
    /// receives the containing block's inline size on its block axis.
    pub fn reads_basis(&self, axis: usize, orthogonal_flow: bool) -> bool {
        let reads = |a: usize| self.percentage[a] != 0 || self.calc[a] != 0;
        reads(axis) || (axis == 1 && orthogonal_flow && reads(0))
    }

    pub(crate) fn replace(&mut self, old: Self, new: Self) {
        for axis in 0..2 {
            self.percentage[axis] =
                self.percentage[axis] - old.percentage[axis] + new.percentage[axis];
            self.calc[axis] = self.calc[axis] - old.calc[axis] + new.calc[axis];
        }
        self.available_block = self.available_block - old.available_block + new.available_block;
        self.viewport = self.viewport - old.viewport + new.viewport;
        self.clearance = self.clearance - old.clearance + new.clearance;
        self.nan_lengths = self.nan_lengths - old.nan_lengths + new.nan_lengths;
    }
}

/// Subtree-wide optimization invariants and node-local firewall flags.
/// Default-deny (`UNPROVEN`) when a tree does not track them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubtreeHints {
    /// Default-deny count of nodes in this subtree not positively proven natural-height invariant.
    pub unproven_natural_height: u32,
    /// Count of nodes in this subtree whose inline intrinsic size can depend on block constraints.
    pub intrinsic_depends_on_block: u32,
    /// Purely node-local firewall flags (never summed across children in `replace`).
    pub node_flags: u8,
}
const _: () = assert!(core::mem::size_of::<SubtreeDeps>() <= 32);
const _: () = assert!(core::mem::size_of::<SubtreeHints>() <= 12);
impl SubtreeHints {
    pub const NODE_NO_OWN_INLINE_BASIS: u8 = 1 << 0;
    pub const NODE_FIXED_PX_INLINE: u8 = 1 << 1;

    /// Conservative default-deny summary for trees or synthetic nodes that do not track hints.
    pub const UNPROVEN: Self = Self {
        unproven_natural_height: 1,
        intrinsic_depends_on_block: 1,
        node_flags: 0,
    };

    #[inline(always)]
    pub const fn node_no_own_inline_basis(&self) -> bool {
        (self.node_flags & Self::NODE_NO_OWN_INLINE_BASIS) != 0
    }

    #[inline(always)]
    pub const fn node_fixed_px_inline(&self) -> bool {
        (self.node_flags & Self::NODE_FIXED_PX_INLINE) != 0
    }

    #[inline(always)]
    pub(crate) const fn counts_equal(self, other: Self) -> bool {
        self.unproven_natural_height == other.unproven_natural_height
            && self.intrinsic_depends_on_block == other.intrinsic_depends_on_block
    }

    pub(crate) fn replace(&mut self, old: Self, new: Self) {
        self.unproven_natural_height = self.unproven_natural_height - old.unproven_natural_height
            + new.unproven_natural_height;
        self.intrinsic_depends_on_block = self.intrinsic_depends_on_block
            - old.intrinsic_depends_on_block
            + new.intrinsic_depends_on_block;
    }
}
