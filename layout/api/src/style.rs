//! Computed values and the tree read between mutation turns.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{
    shaper::{FeatureSetId, FontId, Lang},
    types::*,
    AspectRatio, AuthoredPercentage, LayoutRefusal, SizeKeyword,
};
use exact_layout_unit::*;

mod order;
mod resolve;
mod state;
mod tree;
mod undo;
pub use resolve::*;
pub(crate) use undo::{AncestorUndo, NodeFieldsSnapshot, RemovedNode, StyleChangeKind};

macro_rules! keywords {
    ($($name:ident { $first:ident $(, $rest:ident)* });+ $(;)?) => {
        $(
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
            pub enum $name {
                #[default]
                $first,
                $($rest),*
            }
        )+
    };
}
keywords! {
    Display { Inline, None, Block, FlowRoot, InlineBlock, Flex, InlineFlex, Grid, InlineGrid, GridLanes, InlineGridLanes, Table, TableRow, TableCell, Contents };
    BoxSizing { ContentBox, BorderBox };
    Position { Static, Relative, Absolute, Fixed, Sticky };
    FlexDirection { Row, RowReverse, Column, ColumnReverse };
    FlexWrap { Nowrap, Wrap, WrapReverse };
    JustifyContent { Normal, FlexStart, FlexEnd, Start, End, Center, SpaceBetween, SpaceAround, SpaceEvenly, Stretch };
    AlignItems { Normal, Stretch, Start, End, FlexStart, FlexEnd, Center, Baseline, LastBaseline };
    AlignSelf { Auto, Normal, Stretch, Start, End, FlexStart, FlexEnd, Center, Baseline, LastBaseline };
    AlignContent { Normal, Stretch, Start, End, FlexStart, FlexEnd, Center, SpaceBetween, SpaceAround, SpaceEvenly, Baseline, LastBaseline };
    Overflow { Visible, Hidden, Clip, Scroll, Auto };
    FloatSide { None, Left, Right, InlineStart, InlineEnd };
    ClearSide { None, Left, Right, Both, InlineStart, InlineEnd };
    WhiteSpace { Normal, Nowrap, Pre, PreWrap, PreLine, BreakSpaces };
    LineBreak { Auto, Loose, Normal, Strict, Anywhere };
    WordBreak { Normal, BreakAll, KeepAll, BreakWord };
    OverflowWrap { Normal, BreakWord, Anywhere };
    TextWrap { Wrap, Nowrap, Balance };
    TextAlign { Start, End, Left, Right, Center, Justify };
    TextOrientation { Mixed, Sideways };
    UnicodeBidi { Normal, Embed, Isolate, BidiOverride, IsolateOverride, Plaintext }
}
impl Display {
    /// Route a child after its parent has checked eligibility for the layout path.
    #[inline]
    pub fn child_solver(self) -> crate::Solver {
        use crate::Solver;
        match self {
            Self::Flex | Self::InlineFlex => Solver::Flex,
            d if d.is_grid_like() => Solver::Grid,
            Self::Table => Solver::Table,
            _ => Solver::Block,
        }
    }

    /// True for CSS Grid Level 3 Grid Lanes (`display: grid-lanes` / `inline-grid-lanes`).
    #[inline]
    pub fn is_grid_lanes(self) -> bool {
        matches!(self, Self::GridLanes | Self::InlineGridLanes)
    }
    /// True for CSS Grid and Grid Lanes displays routed to `Solver::Grid`.
    #[inline]
    pub fn is_grid_like(self) -> bool {
        matches!(
            self,
            Self::Grid | Self::InlineGrid | Self::GridLanes | Self::InlineGridLanes
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CalcId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum LengthValue {
    #[default]
    Auto,
    Px(f32),
    Percent(f32),
    AuthoredPercent(AuthoredPercentage),
    Calc(CalcId),
    Keyword(SizeKeyword),
}
impl LengthValue {
    fn has_nan(self, calc: &CalcTable) -> bool {
        match self {
            Self::Auto | Self::Keyword(_) => false,
            Self::Px(n) | Self::Percent(n) => n.is_nan(),
            Self::AuthoredPercent(_) => false,
            Self::Calc(id) => calc.get(id).has_nan(),
        }
    }
    pub fn is_percentage(self) -> bool {
        matches!(self, Self::Percent(_) | Self::AuthoredPercent(_))
    }
    /// Whether this value is literally `0px` (positive or negative zero).
    #[inline]
    pub fn is_zero_px(self) -> bool {
        matches!(self, Self::Px(px) if (px.to_bits() & 0x7fff_ffff) == 0)
    }
    /// Whether this value is a finite, non-negative pixel length (`Px(v)` with `v >= 0`).
    #[inline]
    pub fn is_nonneg_finite_px(self) -> bool {
        matches!(self, Self::Px(px) if {
            let bits = px.to_bits();
            (bits & 0x7fff_ffff) == 0 || bits < 0x7f80_0000
        })
    }
    /// Whether this value can never read a percentage basis (`Auto`, `Px`, or `Keyword`).
    #[inline]
    pub fn is_non_basis(self) -> bool {
        matches!(self, Self::Auto | Self::Px(_) | Self::Keyword(_))
    }
    /// Whether this value is an intrinsic sizing keyword (`min-content`, `max-content`, `fit-content`).
    #[inline]
    pub fn is_intrinsic_keyword(self) -> bool {
        matches!(self, Self::Keyword(k) if k.is_intrinsic())
    }
    /// Extract the intrinsic sizing keyword, if any.
    #[inline]
    pub fn intrinsic_keyword(self) -> Option<SizeKeyword> {
        match self {
            Self::Keyword(k) if k.is_intrinsic() => Some(k),
            _ => None,
        }
    }
    /// Whether this value is `SizeKeyword::Stretch`.
    #[inline]
    pub fn is_stretch(self) -> bool {
        matches!(self, Self::Keyword(SizeKeyword::Stretch))
    }
    /// Whether this value is `Auto` or an intrinsic keyword (non-definite without intrinsic resolution).
    #[inline]
    pub fn is_auto_or_intrinsic(self) -> bool {
        matches!(self, Self::Auto) || self.is_intrinsic_keyword()
    }
    /// Whether resolving this value needs the percentage basis.
    #[inline]
    pub fn reads_basis(self, calc: &CalcTable) -> bool {
        match self {
            Self::Percent(_) | Self::AuthoredPercent(_) => true,
            Self::Calc(id) => Self::calc_reads_basis(id, calc),
            _ => false,
        }
    }
    #[inline(never)]
    fn calc_reads_basis(id: CalcId, calc: &CalcTable) -> bool {
        calc.get(id).reads_basis()
    }
    /// A percentage, or a `calc()` whose only term is one: CSS Values 4
    /// §10.10 simplifies `calc(p%)` to `p%`, so both take one path.
    pub fn is_percentage_in(self, calc: &CalcTable) -> bool {
        match self {
            Self::Calc(id) => {
                let e = calc.get(id);
                e.px == 0. && e.reads_basis()
            }
            other => other.is_percentage(),
        }
    }
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum VerticalAlign {
    #[default]
    Baseline,
    Sub,
    Super,
    Top,
    TextTop,
    Middle,
    Bottom,
    TextBottom,
    Length(LengthValue),
}

/// A `calc()` length: pixels, a programmatic binary fraction of the basis
/// and an authored decimal percentage of it, summed against the typed basis
/// and rounded once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CalcExpression {
    pub px: f64,
    pub fraction: f64,
    pub percent: AuthoredPercentage,
}
impl CalcExpression {
    /// Pixels. Scaling by 64 is exact, so a sum without a percentage term
    /// equals `px + fraction * basis`.
    pub fn at(self, basis: LayoutUnit) -> f64 {
        let raw =
            self.px * 64. + self.fraction * f64::from(basis.raw()) + self.percent.raw_units(basis);
        raw / 64.
    }
    pub fn reads_basis(&self) -> bool {
        self.fraction != 0. || !self.percent.is_zero()
    }
    pub(crate) fn has_nan(self) -> bool {
        self.px.is_nan() || self.fraction.is_nan()
    }
}
/// The pixels of a comparison entry against a basis, not a number for any
/// other entry (`calculation.rs`).
pub(crate) type Compare = fn(&CalcTable, CalcId, LayoutUnit) -> f64;
#[derive(Default, Debug)]
pub struct CalcTable {
    #[cfg(test)]
    box_scans: core::cell::Cell<usize>,
    pub(crate) expressions: Vec<CalcExpression>,
    /// Set only when a comparison is inserted, so a table without one links
    /// no comparison evaluator.
    pub(crate) compare: Option<Compare>,
}
impl CalcTable {
    /// Store a linear expression. One whose fraction is not finite is stored
    /// as not a number, refused as any is: an infinite fraction marks a
    /// comparison's entry, which only `insert_value` writes.
    pub fn insert(&mut self, mut expression: CalcExpression) -> CalcId {
        if expression.fraction.is_infinite() {
            expression.px = f64::NAN;
        }
        let id = CalcId(
            self.expressions
                .len()
                .try_into()
                .expect("calc table exhausted"),
        );
        self.expressions.push(expression);
        id
    }
    pub fn get(&self, id: CalcId) -> &CalcExpression {
        &self.expressions[id.0 as usize]
    }
    pub fn resolve(
        &self,
        id: CalcId,
        basis: LayoutUnit,
        round: Rounding,
    ) -> Result<LayoutUnit, UnitDiagnostic> {
        let expr = self.get(id);
        let px = match self.compare {
            Some(compare) if expr.fraction.is_infinite() => compare(self, id, basis),
            _ => expr.at(basis),
        };
        LayoutUnit::saturating_from_f64(px, round)
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum GridTrackSize {
    #[default]
    Auto,
    MinContent,
    MaxContent,
    Length(LengthValue),
    Fr(f32),
    MinMax(Box<(GridTrackSize, GridTrackSize)>),
    FitContent(LengthValue),
    MinLength([LengthValue; 2]),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridStyle {
    pub columns: Vec<GridTrackSize>,
    pub rows: Vec<GridTrackSize>,
}
keywords! {
    GridFlowAxis { Row, Column };
    GridPacking { Sparse, Dense };
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridAutoFlow {
    pub axis: GridFlowAxis,
    pub packing: GridPacking,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridLine {
    #[default]
    Auto,
    /// CSS grid lines are one-based. Negative lines count from the explicit end.
    Line(i32),
    Span(u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridAlignment {
    Standard(AlignSelf),
    Safe(AlignSelf),
    SelfStart { safe: bool },
    SelfEnd { safe: bool },
    Left { safe: bool },
    Right { safe: bool },
}
impl Default for GridAlignment {
    fn default() -> Self {
        Self::Standard(AlignSelf::Auto)
    }
}
/// CSS Grid Level 3 `flow-tolerance` / `item-tolerance` tie threshold for Grid Lanes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum GridFlowTolerance {
    /// `normal`: resolves to `1em` per CSS Grid Level 3.
    #[default]
    Normal,
    /// Explicit `<length-percentage>` tie threshold (`Px(0.)` = strict shortest lane).
    Length(LengthValue),
    /// `infinite`: all candidate tracks tie, preserving strict flow order.
    Infinite,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridContainerStyle {
    pub auto_flow: GridAutoFlow,
    /// Implicit track patterns for the inline and block axes.
    pub auto_tracks: [Vec<GridTrackSize>; 2],
    pub auto_repeat: [Option<GridAutoRepeat>; 2],
    pub justify_items: GridAlignment,
    pub align_items: GridAlignment,
    pub flow_tolerance: GridFlowTolerance,
    /// Optional per-container track limit override (e.g. HTML tables laid out as
    /// grids, which allow up to `i16::MAX` rows). `None` uses `MAX_GRID_TRACKS`.
    pub track_limit: Option<u32>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GridAutoRepeat {
    /// Index in the fixed template where the repeat is inserted.
    pub at: usize,
    pub tracks: Vec<GridTrackSize>,
    pub fit: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridItemStyle {
    /// Start and end lines for the inline and block axes.
    pub placement: [[GridLine; 2]; 2],
    pub justify_self: GridAlignment,
    pub align_self: GridAlignment,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum IntrinsicSizeKeyword {
    MinContent = 1,
    MaxContent,
    FitContent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlexItemKeywords(u8);

impl FlexItemKeywords {
    fn get(self, shift: u8) -> Option<IntrinsicSizeKeyword> {
        match self.0 >> shift & 3 {
            1 => Some(IntrinsicSizeKeyword::MinContent),
            2 => Some(IntrinsicSizeKeyword::MaxContent),
            3 => Some(IntrinsicSizeKeyword::FitContent),
            _ => None,
        }
    }
    fn set(&mut self, shift: u8, value: Option<IntrinsicSizeKeyword>) {
        self.0 = (self.0 & !(3 << shift)) | (value.map_or(0, |k| k as u8) << shift);
    }
    pub fn preferred(self, axis: usize) -> Option<IntrinsicSizeKeyword> {
        self.get([0, 2][axis])
    }
    pub fn set_preferred(&mut self, axis: usize, value: Option<IntrinsicSizeKeyword>) {
        self.set([0, 2][axis], value);
    }
    pub fn basis(self) -> Option<IntrinsicSizeKeyword> {
        self.get(4)
    }
    pub fn set_basis(&mut self, value: Option<IntrinsicSizeKeyword>) {
        self.set(4, value);
    }
}

/// Clearance outside an item's place in the flex line (LLP 1263.001 D2).
#[derive(Clone, Debug, PartialEq)]
pub struct FlexOutset {
    /// Physical edges by which the border box reaches beyond that place.
    pub by: [LayoutUnit; 4],
    /// Added main-axis length outside the original flexible content.
    pub fixed: LayoutUnit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoxStyle {
    pub display: Display,
    pub writing: Writing,
    pub text_orientation: TextOrientation,
    pub box_sizing: BoxSizing,
    pub leaf_sizing: crate::LeafSizing,
    pub position: Position,
    /// An absolutely positioned box whose display before blockification
    /// (CSS Display 3 §2.7) was inline-level: its hypothetical static box is
    /// inline content, placed in a line (CSS 2.2 §10.3.7). False for every
    /// other box.
    pub hypothetical_inline: bool,
    /// The first in-flow block of a fieldset, placed over its block-start
    /// border. The caller supplies a blockified legend with zero block margins.
    pub rendered_legend: bool,
    pub size: [LengthValue; 2],
    pub min_size: [LengthValue; 2],
    pub max_size: [LengthValue; 2],
    pub margin: [LengthValue; 4],
    /// Physical sides trimmed by a block container (CSS Box 4 §3.3.1).
    /// The computed margins remain available for CSSOM.
    pub trimmed_margins: [bool; 4],
    pub padding: [LengthValue; 4],
    pub border: LayoutSides,
    pub inset: [LengthValue; 4],
    pub float: FloatSide,
    pub clear: ClearSide,
    pub overflow: [Overflow; 2],
    /// Physical gutter thickness posted by the host. Overlay bars reserve zero.
    pub scrollbar_gutter: LayoutSides,
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: LengthValue,
    pub flex_outset: Option<Box<FlexOutset>>,
    pub flex_item_keywords: FlexItemKeywords,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub align_self: AlignSelf,
    pub align_content: AlignContent,
    pub gap: [LengthValue; 2],
    /// Multi-column and break properties: none for a box that declares
    /// none, so a tree without columns holds one empty pointer a box.
    pub columns: Option<Box<ColumnStyle>>,
    pub order: i32,
    pub aspect_ratio: Option<AspectRatio>,
    /// The authored ratio with `auto` relates content-box dimensions.
    pub aspect_ratio_content_box: bool,
    pub grid: GridStyle,
    pub grid_container: GridContainerStyle,
    pub grid_item: GridItemStyle,
    /// Physical native-chrome clearance inside the padding box for out-of-flow
    /// positioned children (LLP 1123 D3). Zero unless set by a host cover.
    pub absolute_clearance: LayoutSides,
    /// Bitmask (top=1, right=2, bottom=4, left=8) of positioned insets that
    /// already reference the cleared safe area and should credit clearance once.
    pub inset_credit: u8,
    /// Reads discovered when resolving keywords, transferred sizes and viewport units.
    pub resolved_deps: SubtreeDeps,
}
impl Default for BoxStyle {
    #[inline]
    fn default() -> Self {
        Self {
            display: Display::default(),
            writing: Writing::default(),
            text_orientation: TextOrientation::default(),
            box_sizing: BoxSizing::default(),
            leaf_sizing: Default::default(),
            position: Position::default(),
            hypothetical_inline: false,
            rendered_legend: false,
            size: [LengthValue::Auto; 2],
            min_size: [LengthValue::Auto; 2],
            max_size: [LengthValue::Auto; 2],
            margin: [LengthValue::Px(0.); 4],
            trimmed_margins: [false; 4],
            padding: [LengthValue::Px(0.); 4],
            border: LayoutSides::default(),
            inset: [LengthValue::Auto; 4],
            float: FloatSide::None,
            clear: ClearSide::None,
            overflow: [Overflow::Visible; 2],
            scrollbar_gutter: LayoutSides::default(),
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Nowrap,
            flex_grow: 0.,
            flex_shrink: 1.,
            flex_basis: LengthValue::Auto,
            flex_outset: None,
            flex_item_keywords: FlexItemKeywords::default(),
            justify_content: JustifyContent::Normal,
            align_items: AlignItems::Normal,
            align_self: AlignSelf::Auto,
            align_content: AlignContent::Normal,
            gap: [LengthValue::Px(0.); 2],
            columns: None,
            order: 0,
            aspect_ratio: None,
            aspect_ratio_content_box: false,
            grid: GridStyle::default(),
            grid_container: GridContainerStyle::default(),
            grid_item: GridItemStyle::default(),
            absolute_clearance: LayoutSides::default(),
            inset_credit: 0,
            resolved_deps: SubtreeDeps::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColumnFill {
    Auto,
    #[default]
    Balance,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnStyle {
    pub count: Option<core::num::NonZeroU16>,
    pub width: Option<LayoutUnit>,
    pub gap: LengthValue,
    pub fill: ColumnFill,
    pub spans_all: bool,
    pub avoid_inside: bool,
    /// In-flow column boundaries in block-start, block-end order.
    pub breaks: [ColumnBreak; 2],
    /// `box-decoration-break: clone`: each piece of the box draws its own
    /// decorations. The cutter implements `slice` only and refuses a
    /// cloned box it cuts.
    pub clone_decorations: bool,
}

impl ColumnStyle {
    pub const INITIAL: Self = Self {
        count: None,
        width: None,
        gap: LengthValue::Auto,
        fill: ColumnFill::Balance,
        spans_all: false,
        avoid_inside: false,
        breaks: [ColumnBreak::Auto; 2],
        clone_decorations: false,
    };
}

impl Default for ColumnStyle {
    fn default() -> Self {
        Self::INITIAL
    }
}

impl BoxStyle {
    /// The box's column and break properties, initial where it declares none.
    pub fn column_style(&self) -> &ColumnStyle {
        self.columns.as_deref().unwrap_or(&ColumnStyle::INITIAL)
    }
    /// The box's column and break properties to write.
    pub fn column_style_mut(&mut self) -> &mut ColumnStyle {
        self.columns.get_or_insert_with(Default::default)
    }
    pub fn establishes_columns(&self) -> bool {
        self.columns
            .as_deref()
            .is_some_and(|c| c.count.is_some() || c.width.is_some())
            && matches!(
                self.display,
                Display::Block | Display::FlowRoot | Display::InlineBlock
            )
            && !self.leaf_sizing.is_replaced()
    }
}
impl BoxStyle {
    pub fn ratio_box_sizing(&self) -> BoxSizing {
        if self.aspect_ratio_content_box {
            BoxSizing::ContentBox
        } else {
            self.box_sizing
        }
    }

    pub fn dependencies(&self, calc: &CalcTable) -> SubtreeDeps {
        #[cfg(test)]
        calc.box_scans.set(calc.box_scans.get() + 1);
        let mut deps = self.resolved_deps;
        let mut read = |axis, length| read_length_deps(&mut deps, calc, axis, length);
        for axis in 0..2 {
            for pair in [self.size, self.min_size, self.max_size, self.gap] {
                read(axis, pair[axis]);
            }
        }
        // Insets are physical top, right, bottom, left. Percentage keys are logical.
        for (i, inset) in self.inset.into_iter().enumerate() {
            let physical_y = i % 2 == 0;
            let block = if self.writing.mode == WritingMode::HorizontalTb {
                physical_y
            } else {
                !physical_y
            };
            read(usize::from(block), inset);
        }
        for side in self.margin.into_iter().chain(self.padding) {
            read(0, side)
        }
        read(
            usize::from(matches!(
                self.flex_direction,
                FlexDirection::Column | FlexDirection::ColumnReverse
            )),
            self.flex_basis,
        );
        for (axis, tracks) in [&self.grid.columns, &self.grid.rows]
            .into_iter()
            .enumerate()
        {
            let mut stack: Vec<_> = tracks
                .iter()
                .chain(&self.grid_container.auto_tracks[axis])
                .chain(
                    self.grid_container.auto_repeat[axis]
                        .iter()
                        .flat_map(|r| &r.tracks),
                )
                .collect();
            while let Some(track) = stack.pop() {
                match track {
                    GridTrackSize::Length(l) | GridTrackSize::FitContent(l) => read(axis, *l),
                    GridTrackSize::MinLength(values) => {
                        for &value in values {
                            read(axis, value);
                        }
                    }
                    GridTrackSize::MinMax(pair) => {
                        stack.push(&pair.0);
                        stack.push(&pair.1)
                    }
                    _ => {}
                }
            }
        }
        if let GridFlowTolerance::Length(l) = self.grid_container.flow_tolerance {
            let row_lanes = self.grid.columns.is_empty()
                && self.grid_container.auto_repeat[0].is_none()
                && (!self.grid.rows.is_empty() || self.grid_container.auto_repeat[1].is_some());
            read(usize::from(!row_lanes), l);
        }
        deps.available_block += u32::from(deps.percentage[1] + deps.calc[1] > 0);
        deps.clearance += u32::from(self.clear != ClearSide::None);
        deps
    }
}
// A style checks the same length forms in every field and grid track.
#[inline(never)]
fn read_length_deps(deps: &mut SubtreeDeps, calc: &CalcTable, axis: usize, length: LengthValue) {
    deps.nan_lengths += u32::from(length.has_nan(calc));
    match length {
        value if value.is_percentage() || value.is_stretch() => deps.percentage[axis] += 1,
        LengthValue::Calc(id) if calc.get(id).reads_basis() => deps.calc[axis] += 1,
        _ => (),
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct FontStyle {
    pub font: FontId,
    pub size: f32,
    pub weight: u16,
    pub features: FeatureSetId,
}
impl Default for FontStyle {
    fn default() -> Self {
        Self {
            font: FontId(0),
            size: 16.,
            weight: 400,
            features: FeatureSetId(0),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub font: FontStyle,
    pub lang: Lang,
    pub white_space: WhiteSpace,
    pub line_break: LineBreak,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
    pub text_wrap: TextWrap,
    pub text_align: TextAlign,
    pub vertical_align: VerticalAlign,
    pub unicode_bidi: UnicodeBidi,
    pub letter_spacing: LayoutUnit,
    pub word_spacing: LayoutUnit,
    pub line_height: Option<LayoutUnit>,
    pub properties: Option<crate::SharedTextProperties>,
    /// The fewest lines a paragraph's fragment keeps before and after a
    /// break (CSS Fragmentation 3 §3.3); inherited, initially two.
    pub orphans: LineCount,
    pub widows: LineCount,
}
impl TextStyle {
    fn dependencies(&self, calc: &CalcTable) -> SubtreeDeps {
        let mut deps = SubtreeDeps {
            nan_lengths: u32::from(
                matches!(self.vertical_align, VerticalAlign::Length(l) if l.has_nan(calc)),
            ),
            ..Default::default()
        };
        if let Some(options) = &self.properties {
            match options.indent.amount {
                LengthValue::Calc(id) => {
                    if let Some(expr) = calc.expressions.get(id.0 as usize) {
                        deps.nan_lengths += u32::from(expr.has_nan());
                        deps.calc[0] = u32::from(expr.reads_basis());
                    } else {
                        deps.nan_lengths += 1;
                    }
                }
                value => {
                    deps.nan_lengths += u32::from(value.has_nan(calc));
                    deps.percentage[0] = u32::from(value.is_percentage());
                }
            }
        }
        deps
    }
}
/// A count of line boxes, at least one; the initial value is two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineCount(pub core::num::NonZeroU8);
impl Default for LineCount {
    fn default() -> Self {
        Self(core::num::NonZeroU8::new(2).unwrap())
    }
}
/// Per-node metadata fetched in a single tree lookup on hot layout paths.
#[derive(Clone, Copy)]
pub struct NodeInfo<'a> {
    pub style: &'a BoxStyle,
    pub children: &'a [NodeKey],
    pub deps: &'a SubtreeDeps,
    pub hints: SubtreeHints,
    pub epoch: Epoch,
    pub style_epoch: Epoch,
    pub has_text: bool,
    pub has_leaf: bool,
}

pub trait LayoutTree {
    /// Release one owned tree slot after the last question. Borrowed stores have none.
    fn retire_slot(&mut self) -> bool;
    fn has_unread_keywords(&self, root: NodeKey) -> bool;
    fn contains(&self, node: NodeKey) -> bool;
    /// The scheduler checks this before answering a question, including a cache hit.
    /// A store with a maintained subtree summary can answer in constant time.
    fn check_subtree(&self, root: NodeKey) -> Result<(), LayoutRefusal>
    where
        Self: Sized;
    fn has_leaf_storage(&self) -> bool
    where
        Self: Sized;
    /// Missing, awaiting a host post, or ready with a measurement.
    fn leaf_source(&self, node: NodeKey) -> Option<Option<&alloc::rc::Rc<dyn crate::MeasureLeaf>>>;
    fn mutations(&mut self) -> Option<&mut dyn crate::TreeMutations>
    where
        Self: Sized;
    fn children(&self, node: NodeKey) -> &[NodeKey];
    fn parent(&self, node: NodeKey) -> Option<NodeKey>;
    fn style(&self, node: NodeKey) -> &BoxStyle;
    fn has_measured_leaf(&self, node: NodeKey) -> bool;
    fn text_style(&self, node: NodeKey) -> &TextStyle;
    fn text(&self, node: NodeKey) -> &str;
    /// The same slice as `text`, with its source identity and revision. A store
    /// supplies a distinct identity and returns no revision only for immutable text.
    fn text_source(&self, node: NodeKey) -> (&str, Option<TextVersion>, &TextSourceId);
    fn paragraph_limit(&self, node: NodeKey) -> Option<core::num::NonZeroU32>;
    fn epoch(&self, node: NodeKey) -> Epoch;
    /// Epoch of `node`'s own style (advances only when `node`'s own `BoxStyle`
    /// changes, not when a child triggers a parent layout re-run).
    #[inline]
    fn style_epoch(&self, node: NodeKey) -> Epoch {
        self.epoch(node)
    }
    /// Generation bumped on any style, structure, text, or leaf-contract change.
    /// Returns `None` when the tree does not track a subtree-validity generation.
    fn natural_gen(&self) -> Option<u64> {
        None
    }
    fn deps(&self, node: NodeKey) -> &SubtreeDeps;
    #[inline]
    fn hints(&self, _node: NodeKey) -> SubtreeHints {
        SubtreeHints::UNPROVEN
    }
    fn calc_table(&self) -> &CalcTable;
    /// Combined hot-path node lookup; defaults to individual trait methods.
    #[inline]
    fn node_info(&self, node: NodeKey) -> NodeInfo<'_> {
        NodeInfo {
            style: self.style(node),
            children: self.children(node),
            deps: self.deps(node),
            hints: self.hints(node),
            epoch: self.epoch(node),
            style_epoch: self.style_epoch(node),
            has_text: !self.text(node).is_empty(),
            has_leaf: self.has_measured_leaf(node),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TextVersion(pub u64);

#[derive(Clone, Default)]
pub struct TextSourceId(alloc::rc::Rc<core::cell::Cell<u64>>);

impl TextSourceId {
    fn next_version(&self) -> TextVersion {
        let revision = self
            .0
            .get()
            .checked_add(1)
            .expect("text revision exhausted");
        self.0.set(revision);
        TextVersion(revision)
    }
}

impl PartialEq for TextSourceId {
    fn eq(&self, other: &Self) -> bool {
        alloc::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

mod children;
pub use children::BoxChildren;

/// Whether a node's own text generates a box: text that is not only white
/// space the node's `white-space` collapses away (CSS Text 3 §4.1.1).
pub fn rendered_text(tree: &dyn LayoutTree, node: NodeKey) -> bool {
    renders_text(tree.text(node), tree.text_style(node).white_space)
}
fn renders_text(text: &str, white_space: WhiteSpace) -> bool {
    let mut scan = TextScan::default();
    loop {
        if let Some(renders) = scan.part(text, white_space) {
            return renders;
        }
    }
}

/// One charged part of deciding whether an anonymous text box participates.
/// The caller keeps this cursor with the frame and leaves the child in place
/// until it answers. A completed scan resets the cursor for the next child.
#[derive(Default)]
pub struct TextScan {
    offset: usize,
    checkpoint: Option<(
        TextSourceId,
        (NodeKey, usize, usize, Option<TextVersion>, WhiteSpace),
    )>,
}

impl TextScan {
    #[inline(never)]
    pub fn step(&mut self, tree: &dyn LayoutTree, node: NodeKey) -> Option<bool> {
        let (text, version, identity) = tree.text_source(node);
        if text.is_empty() {
            *self = Self::default();
            return Some(false);
        }
        let white_space = tree.text_style(node).white_space;
        let source = (node, text.as_ptr().addr(), text.len(), version, white_space);
        if !self
            .checkpoint
            .as_ref()
            .is_some_and(|(id, key)| id == identity && *key == source)
            || self.offset > text.len()
        {
            self.offset = 0;
        }
        let result = self.part(text, white_space);
        self.checkpoint = result.is_none().then(|| (identity.clone(), source));
        result
    }

    fn part(&mut self, text: &str, white_space: WhiteSpace) -> Option<bool> {
        let newline = match white_space {
            WhiteSpace::Normal | WhiteSpace::Nowrap => true,
            WhiteSpace::PreLine => false,
            _ => {
                self.offset = 0;
                return Some(!text.is_empty());
            }
        };
        let end = (self.offset + TEXT_PART_BYTES).min(text.len());
        let bytes = &text.as_bytes()[self.offset..end];
        let blank = blank_text(bytes, newline);
        if blank && end < text.len() {
            self.offset = end;
            return None;
        }
        self.offset = 0;
        Some(!blank)
    }
}

const TEXT_PART_BYTES: usize = 128 * 128;

fn collapsible_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\x0c')
}

#[inline(never)]
fn blank_text(text: &[u8], newline: bool) -> bool {
    // CSS collapses these ASCII characters only. Non-ASCII UTF-8 bytes render.
    text.iter()
        .all(|&byte| collapsible_space(byte) || newline && byte == b'\n')
}

struct TreeNode {
    parent: Option<NodeKey>,
    children: Vec<NodeKey>,
    ordinal: order::Ordinal,
    /// Shared by every node handed the same style: the rows of a list hold one.
    style: alloc::rc::Rc<BoxStyle>,
    /// Shared with every node that never set one: the tree's default.
    text_style: alloc::rc::Rc<TextStyle>,
    text: Option<alloc::rc::Rc<StoredText>>,
    paragraph_limit: Option<core::num::NonZeroU32>,
    epoch: Epoch,
    style_epoch: Epoch,
    deps: SubtreeDeps,
    hints: SubtreeHints,
    has_leaf: bool,
    unsupported_boxes: u32,
    refusal: Option<Box<LayoutRefusal>>,
    refusing_children: RefusingChildren,
    keyword_children: KeywordUses,
    /// The style of the node's anonymous text box, made when first read: a tree whose
    /// texts are all measured leaves never reads one.
    anonymous: core::cell::OnceCell<Box<BoxStyle>>,
}
impl TreeNode {
    fn text(&self) -> &str {
        self.text.as_deref().map_or("", |text| text.bytes.as_str())
    }
}

/// A style with its two overflow axes computed together. One already so stays shared.
fn computed(style: impl Into<alloc::rc::Rc<BoxStyle>>) -> alloc::rc::Rc<BoxStyle> {
    let mut style: alloc::rc::Rc<BoxStyle> = style.into();
    let overflow = Overflow::computed_pair(style.overflow);
    if overflow != style.overflow {
        alloc::rc::Rc::make_mut(&mut style).overflow = overflow;
    }
    style
}
mod admission;
pub(crate) use admission::RefusalWalk;
use admission::{KeywordUses, RefusingChildren, StoredText};
fn anonymous_style(style: &BoxStyle) -> Box<BoxStyle> {
    Box::new(BoxStyle {
        display: Display::Block,
        writing: style.writing,
        text_orientation: style.text_orientation,
        ..BoxStyle::default()
    })
}
#[derive(Default)]
pub struct SimpleTree {
    #[cfg(test)]
    pub(crate) vertical_visits: usize,
    #[cfg(test)]
    refusal_flag_writes: usize,
    #[cfg(test)]
    pub(crate) dependency_visits: usize,
    #[cfg(test)]
    pub(crate) keyword_visits: usize,
    #[cfg(test)]
    pub(crate) ordinal_writes: usize,
    /// The dependencies of every anonymous text box: none.
    anonymous_deps: SubtreeDeps,
    pub(crate) leaves: Option<Box<dyn crate::leaf::LeafTable>>,
    /// A node is held apart from the table, whose spare room is then a pointer wide.
    slots: Vec<(u32, Option<Box<TreeNode>>)>,
    free: Vec<u32>,
    pub(crate) removed: Option<Vec<NodeKey>>,
    turn: Epoch,
    natural_gen: u64,
    text_identity: core::cell::OnceCell<TextSourceId>,
    pub calc: CalcTable,
    /// The text style of a node that sets none.
    plain_text: alloc::rc::Rc<TextStyle>,
}
#[derive(Default)]
struct DependencyWalk {
    next: Option<NodeKey>,
    old: SubtreeDeps,
    new: SubtreeDeps,
    old_h: SubtreeHints,
    new_h: SubtreeHints,
}

impl DependencyWalk {
    fn new(
        next: Option<NodeKey>,
        old: SubtreeDeps,
        new: SubtreeDeps,
        old_h: SubtreeHints,
        new_h: SubtreeHints,
    ) -> Self {
        Self {
            next: next.filter(|_| old != new || !old_h.counts_equal(new_h)),
            old,
            new,
            old_h,
            new_h,
        }
    }
}

#[derive(Default)]
struct KeywordWalk {
    next: Option<NodeKey>,
    old: KeywordUses,
    new: KeywordUses,
}

impl KeywordWalk {
    fn new(next: Option<NodeKey>, old: KeywordUses, new: KeywordUses) -> Self {
        Self {
            next: next.filter(|_| old != new),
            old,
            new,
        }
    }
}

impl SimpleTree {
    pub(crate) fn retire_slot(&mut self) -> bool {
        if let Some((generation, node)) = self.slots.pop() {
            if node.is_some() {
                if let Some(leaves) = &mut self.leaves {
                    let key = NodeKey {
                        index: self.slots.len() as u32,
                        generation,
                    };
                    leaves.set(key, None);
                }
            }
            return true;
        }
        self.leaves
            .as_mut()
            .is_some_and(|leaves| leaves.retire_saved())
    }

    pub fn turn(&self) -> Epoch {
        self.turn
    }
    pub fn begin_turn(&mut self) -> Epoch {
        self.turn = Epoch(self.turn.0.checked_add(1).expect("turn counter exhausted"));
        self.turn
    }
    pub fn touch_local(&mut self, key: NodeKey) {
        self.node_mut(key).epoch = self.turn;
    }
    #[inline]
    pub(crate) fn bump_natural_gen(&mut self) {
        self.natural_gen = self.natural_gen.wrapping_add(1);
    }
    #[inline]
    pub(crate) fn set_node_has_leaf(&mut self, key: NodeKey, has_leaf: bool) {
        self.node_mut(key).has_leaf = has_leaf;
    }
    fn replace_text(&mut self, key: NodeKey, bytes: String) {
        let text = (!bytes.is_empty()).then(|| {
            let source = self.text_identity.get_or_init(TextSourceId::default);
            alloc::rc::Rc::new(StoredText::new(bytes, source.next_version()))
        });
        self.node_mut(key).text = text;
    }
    pub fn set_epoch(&mut self, key: NodeKey, epoch: Epoch) {
        self.node_mut(key).epoch = epoch;
    }
    #[cold]
    #[inline(never)]
    fn invalid_node() -> ! {
        panic!("removed node")
    }
    #[inline]
    fn node(&self, key: NodeKey) -> &TreeNode {
        let (generation, n) = &self.slots[key.index as usize];
        if *generation != key.owner().generation {
            Self::invalid_node();
        }
        match n.as_deref() {
            Some(node) => node,
            None => Self::invalid_node(),
        }
    }
    #[inline]
    fn node_mut(&mut self, key: NodeKey) -> &mut TreeNode {
        let (generation, n) = &mut self.slots[key.index as usize];
        if *generation != key.generation {
            Self::invalid_node();
        }
        match n.as_deref_mut() {
            Some(node) => node,
            None => Self::invalid_node(),
        }
    }
    /// Whether the node is in the tree; an anonymous text key is while its
    /// owner is.
    pub fn contains(&self, key: NodeKey) -> bool {
        self.slots
            .get(key.index as usize)
            .is_some_and(|(g, n)| *g == key.owner().generation && n.is_some())
    }
    pub fn touch(&mut self, key: NodeKey) {
        let mut next = Some(key);
        let turn = self.turn;
        while let Some(k) = next {
            let n = self.node_mut(k);
            if n.epoch == turn {
                break;
            }
            n.epoch = turn;
            next = n.parent;
        }
    }
    pub(crate) fn adjust(
        &mut self,
        next: Option<NodeKey>,
        old: SubtreeDeps,
        new: SubtreeDeps,
        old_h: SubtreeHints,
        new_h: SubtreeHints,
    ) {
        let mut left = usize::MAX;
        self.advance_deps(
            &mut DependencyWalk::new(next, old, new, old_h, new_h),
            &mut left,
        );
    }

    fn advance_deps(&mut self, walk: &mut DependencyWalk, left: &mut usize) -> bool {
        while let Some(key) = walk.next {
            if *left == 0 {
                return false;
            }
            *left -= 1;
            #[cfg(test)]
            {
                self.dependency_visits += 1;
            }
            let n = self.node_mut(key);
            n.deps.replace(walk.old, walk.new);
            n.hints.replace(walk.old_h, walk.new_h);
            walk.next = n.parent;
        }
        true
    }

    #[inline(never)]
    fn adjust_keywords(&mut self, parent: Option<NodeKey>, old: KeywordUses, new: KeywordUses) {
        let mut left = usize::MAX;
        self.advance_keywords(&mut KeywordWalk::new(parent, old, new), &mut left);
    }

    fn advance_keywords(&mut self, walk: &mut KeywordWalk, left: &mut usize) -> bool {
        while let Some(key) = walk.next {
            if *left == 0 {
                return false;
            }
            *left -= 1;
            #[cfg(test)]
            {
                self.keyword_visits += 1;
            }
            let node = self.node_mut(key);
            let old = node.keyword_uses();
            node.keyword_children.items =
                node.keyword_children.items - walk.old.items + walk.new.items;
            node.keyword_children.unread =
                node.keyword_children.unread - walk.old.unread + walk.new.unread;
            *walk = KeywordWalk::new(node.parent, old, node.keyword_uses());
        }
        true
    }
}

impl SimpleTree {
    pub fn insert(&mut self, parent: Option<NodeKey>, style: BoxStyle) -> NodeKey {
        if let Some(p) = parent {
            self.node(p);
        }
        let style = computed(style);
        let deps = style.dependencies(&self.calc);
        let mut hints = Self::style_hints(&style, &self.calc, &deps);
        hints.node_flags = Self::compute_node_flags(&style, &self.plain_text, &self.calc, &deps);
        let refusal = style.admission(&self.plain_text, None);
        let unsupported_boxes = u32::from(refusal.is_some());
        let n = TreeNode {
            unsupported_boxes,
            refusal: refusal.map(Box::new),
            refusing_children: Default::default(),
            keyword_children: KeywordUses::default(),
            parent,
            children: vec![],
            ordinal: Default::default(),
            anonymous: core::cell::OnceCell::new(),
            style,
            text_style: self.plain_text.clone(),
            text: None,
            paragraph_limit: None,
            epoch: self.turn,
            style_epoch: self.turn,
            deps,
            hints,
            has_leaf: false,
        };
        let index = self.free.pop().unwrap_or_else(|| {
            let i = self.slots.len().try_into().expect("node table exhausted");
            self.slots.push((0, None));
            i
        });
        let slot = &mut self.slots[index as usize];
        slot.1 = Some(Box::new(n));
        let key = NodeKey {
            index,
            generation: slot.0,
        };
        if let Some(p) = parent {
            self.append_child(p, key);
            self.adjust_unsupported(Some(p), 0, unsupported_boxes);
            self.adjust_keywords(
                Some(p),
                KeywordUses::default(),
                self.node(key).keyword_uses(),
            );
            self.adjust(
                Some(p),
                SubtreeDeps::default(),
                deps,
                SubtreeHints::default(),
                hints,
            );
            self.touch(p);
        }
        self.bump_natural_gen();
        key
    }
    pub fn set_style(&mut self, k: NodeKey, style: BoxStyle) {
        let style = computed(style);
        let old = self.previous_box_deps(k);
        let new = style.dependencies(&self.calc);
        if old == new {
            if let Some(p) = self.parent(k) {
                let old_s = self.style(k);
                let ps = self.style(p);
                let placement_only = !self.has_measured_leaf(k)
                    && old_s.leaf_sizing != crate::LeafSizing::Button
                    && matches!(
                        old_s.display,
                        Display::Block | Display::Flex | Display::Grid | Display::GridLanes
                    )
                    && old_s.position == style.position
                    && matches!(
                        ps.display,
                        Display::Block | Display::Flex | Display::Grid | Display::GridLanes
                    )
                    && match old_s.position {
                        Position::Relative => true,
                        Position::Absolute => {
                            ps.position != Position::Static
                                && old_s.aspect_ratio.is_none()
                                && old_s.size[0].is_nonneg_finite_px()
                                && old_s.size[1].is_nonneg_finite_px()
                        }
                        _ => false,
                    }
                    && {
                        let mut probe = old_s.clone();
                        probe.inset = style.inset;
                        probe == *style
                    };
                if placement_only {
                    let turn = self.turn;
                    let node = self.node_mut(k);
                    node.style = style;
                    node.style_epoch = turn;
                    self.touch(p);
                    self.bump_natural_gen();
                    return;
                }
            }
        }
        let old_h = Self::style_hints(self.style(k), &self.calc, &old);
        let new_h = Self::style_hints(&style, &self.calc, &new);
        let visible = self.unsupported_boxes(k);
        let keywords = self.node(k).keyword_uses();
        let turn = self.turn;
        let node = self.node_mut(k);
        let refusal = style.admission(&node.text_style, node.text_class());
        let (before, after) = node.replace_refusal(refusal);
        node.unsupported_boxes = node.unsupported_boxes - before + after;
        node.anonymous = core::cell::OnceCell::new();
        node.style = style;
        node.style_epoch = turn;
        let new_visible = self.unsupported_boxes(k);
        self.adjust_child_refusal(k, visible, new_visible);
        self.adjust_keywords(self.parent(k), keywords, self.node(k).keyword_uses());
        self.adjust(Some(k), old, new, old_h, new_h);
        self.refresh_node_flags(k, Some(new));
        self.touch(k);
        self.bump_natural_gen();
    }
    /// Limit this node's paragraph to its first lines. Descendants do not inherit it.
    pub fn set_paragraph_limit(&mut self, key: NodeKey, limit: Option<core::num::NonZeroU32>) {
        let node = self.node_mut(key);
        if node.paragraph_limit != limit {
            node.paragraph_limit = limit;
            self.touch(key);
            self.bump_natural_gen();
        }
    }
    pub fn set_text(&mut self, k: NodeKey, text: String) {
        let was_nonempty = !self.text(k).is_empty();
        let now_nonempty = !text.is_empty();
        self.replace_text(k, text);
        if was_nonempty != now_nonempty {
            let th = |on: bool| SubtreeHints {
                unproven_natural_height: u32::from(on),
                ..Default::default()
            };
            self.adjust(
                Some(k),
                SubtreeDeps::default(),
                SubtreeDeps::default(),
                th(was_nonempty),
                th(now_nonempty),
            );
        }
        let n = self.node_mut(k);
        let (old, new) = n.replace_refusal(n.style.admission(&n.text_style, n.text_class()));
        self.adjust_unsupported(Some(k), old, new);
        self.touch(k);
        self.bump_natural_gen();
    }
    pub fn set_text_style(&mut self, k: NodeKey, mut style: TextStyle) {
        style.font.font = style.font.font.at_size(style.font.size);
        let old = self.text_style(k).dependencies(&self.calc);
        let old_h = self.own_hints(k);
        let new = style.dependencies(&self.calc);
        // A measurement taken against the old text style describes nothing now:
        // the leaf awaits a post for the new one.
        let restyled = *self.text_style(k) != style;
        if let Some(table) = self.leaves.as_mut().filter(|_| restyled) {
            if matches!(table.get(k), Some(Some(_))) {
                table.set(k, Some(None));
            }
        }
        let visible = self.unsupported_boxes(k);
        let n = self.node_mut(k);
        let (before, after) = n.replace_refusal(n.style.admission(&style, n.text_class()));
        n.unsupported_boxes = n.unsupported_boxes - before + after;
        n.text_style = alloc::rc::Rc::new(style);
        let new_visible = self.unsupported_boxes(k);
        self.adjust_child_refusal(k, visible, new_visible);
        let new_h = self.own_hints(k);
        self.adjust(Some(k), old, new, old_h, new_h);
        self.refresh_node_flags(k, None);
        self.touch(k);
        self.bump_natural_gen();
    }
    fn detach(&mut self, k: NodeKey) {
        if let Some(p) = self.parent(k) {
            self.detach_at(p, k, None);
            self.adjust_unsupported(Some(p), self.unsupported_boxes(k), 0);
            self.adjust_keywords(Some(p), self.node(k).keyword_uses(), KeywordUses::default());
            self.adjust(
                Some(p),
                *self.deps(k),
                SubtreeDeps::default(),
                self.node(k).hints,
                SubtreeHints::default(),
            );
            self.touch(p);
            self.node_mut(k).parent = None;
        }
    }
    /// Index in the destination after removing the child from its old parent.
    pub fn reparent(&mut self, k: NodeKey, p: NodeKey, index: usize) {
        let mut ancestor = Some(p);
        while let Some(a) = ancestor {
            assert_ne!(a, k, "cycle in layout tree");
            ancestor = self.parent(a)
        }
        let same_parent = self.parent(k) == Some(p);
        assert!(index <= self.children(p).len() - usize::from(same_parent));
        if same_parent {
            self.move_at(p, k, index, None);
            self.touch(p);
            self.bump_natural_gen();
            return;
        }
        self.detach(k);
        self.node_mut(k).parent = Some(p);
        self.insert_at(p, index, k, None);
        self.adjust_unsupported(Some(p), 0, self.unsupported_boxes(k));
        self.adjust_keywords(Some(p), KeywordUses::default(), self.node(k).keyword_uses());
        self.adjust(
            Some(p),
            SubtreeDeps::default(),
            *self.deps(k),
            SubtreeHints::default(),
            self.node(k).hints,
        );
        self.touch(p);
        self.bump_natural_gen();
    }
    pub fn remove(&mut self, k: NodeKey) {
        self.detach(k);
        let mut pending = vec![k];
        while let Some(key) = pending.pop() {
            if let Some(table) = &mut self.leaves {
                table.set(key, None);
            }
            let slot = &mut self.slots[key.index as usize];
            pending.extend(slot.1.take().unwrap().children);
            slot.0 += 1;
            assert!(
                slot.0 < NodeKey::ANONYMOUS_TEXT,
                "node generation exhausted"
            );
            self.free.push(key.index);
            if let Some(removed) = &mut self.removed {
                removed.push(key)
            }
        }
        self.bump_natural_gen();
    }
}
fn check_lengths(deps: &SubtreeDeps) -> Result<(), LayoutRefusal> {
    if deps.nan_lengths != 0 {
        return Err(LayoutRefusal::InvalidLength(UnitDiagnostic::NanInput));
    }
    Ok(())
}

impl BoxStyle {
    #[inline]
    pub(crate) fn same_flex_factors(&self, other: &Self) -> bool {
        self.flex_grow.to_bits() == other.flex_grow.to_bits()
            && self.flex_shrink.to_bits() == other.flex_shrink.to_bits()
    }

    /// The box's alignment as an item of the flex container `parent`.
    pub fn alignment_in(&self, parent: &BoxStyle) -> AlignItems {
        match self.align_self {
            AlignSelf::Auto => parent.align_items,
            AlignSelf::Normal => AlignItems::Normal,
            AlignSelf::Stretch => AlignItems::Stretch,
            AlignSelf::Start => AlignItems::Start,
            AlignSelf::End => AlignItems::End,
            AlignSelf::FlexStart => AlignItems::FlexStart,
            AlignSelf::FlexEnd => AlignItems::FlexEnd,
            AlignSelf::Center => AlignItems::Center,
            AlignSelf::Baseline => AlignItems::Baseline,
            AlignSelf::LastBaseline => AlignItems::LastBaseline,
        }
    }

    /// Resolve cross-axis alignment in the flex container `parent`, including whether the
    /// line stretches the box. An automatic cross margin takes precedence over stretching.
    /// It is here rather than in the flex solver because the core layout driver asks it in
    /// products that link no solver.
    pub fn cross_alignment(&self, parent: &BoxStyle, cross: usize) -> (AlignItems, bool) {
        let alignment = self.alignment_in(parent);
        let stretches = matches!(alignment, AlignItems::Stretch | AlignItems::Normal)
            && self.size[cross] == LengthValue::Auto
            && self.flex_item_keywords.preferred(cross).is_none()
            && self
                .writing
                .axis_sides(cross)
                .iter()
                .all(|&i| self.margin[i] != LengthValue::Auto);
        // Explicit stretch fills the flex line regardless of self-alignment.
        (alignment, stretches || self.size[cross].is_stretch())
    }
}

#[cfg(test)]
mod tests;
