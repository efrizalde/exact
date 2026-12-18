//! Axis mapping and the conversion between CSS sizes and used border boxes.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(crate) type U = LayoutUnit;
pub(crate) const ZERO: U = U::ZERO;

pub(crate) fn unit(raw: i64) -> U {
    LayoutSum::from_raw(raw).saturate_to_unit()
}

pub(crate) fn vertical(w: Writing) -> bool {
    w.mode != WritingMode::HorizontalTb
}

pub(crate) fn physical(axis: usize, w: Writing) -> usize {
    axis ^ usize::from(vertical(w))
}

pub(crate) fn dimensions(size: LayoutSize, writing: Writing) -> [U; 2] {
    let a = [size.width, size.height];
    [a[physical(0, writing)], a[physical(1, writing)]]
}

pub(crate) fn physical_size(a: [U; 2], writing: Writing) -> LayoutSize {
    LayoutSize {
        width: a[physical(0, writing)],
        height: a[physical(1, writing)],
    }
}

pub(crate) fn side_array(s: LayoutSides) -> [U; 4] {
    [s.top, s.right, s.bottom, s.left]
}

pub(crate) fn outer(v: [U; 4]) -> LayoutSides {
    LayoutSides {
        top: v[0],
        right: v[1],
        bottom: v[2],
        left: v[3],
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BoxMetrics {
    pub padding: LayoutSides,
    pub border: LayoutSides,
    pub edges: [U; 2],
    pub size: [Option<U>; 2],
    pub min: [U; 2],
    pub max: [Option<U>; 2],
    ratio: Option<AspectRatio>,
    ratio_edges: [U; 2],
}

impl BoxMetrics {
    #[cold]
    #[inline(never)]
    fn resolve_ratio(
        s: &BoxStyle,
        authored_edges: [U; 2],
    ) -> Result<(Option<AspectRatio>, [U; 2]), UnitDiagnostic> {
        Ok((
            AspectRatio::preferred(s.aspect_ratio)?,
            match s.ratio_box_sizing() {
                BoxSizing::ContentBox => authored_edges,
                BoxSizing::BorderBox => [ZERO; 2],
            },
        ))
    }

    #[inline]
    fn border_axis(
        value: LengthValue,
        basis: Option<U>,
        box_sizing: BoxSizing,
        authored_edge: U,
        edge: U,
        calc: &CalcTable,
    ) -> Result<Option<U>, UnitDiagnostic> {
        Ok(resolve_length(value, basis, calc)?
            .map(|n| box_sizing.border_size(n, authored_edge).max(edge)))
    }

    #[inline(never)]
    pub fn new(
        s: &BoxStyle,
        basis: [Option<U>; 2],
        inline_basis: Option<U>,
        calc: &CalcTable,
        include_gutter: bool,
    ) -> Result<Self, UnitDiagnostic> {
        let padding = resolve_nonneg_edges(&s.padding, inline_basis, calc)?;
        let padding_edge = if include_gutter {
            s.padding_edge_inset()
        } else {
            s.border
        };
        let edges = if s.writing.mode == WritingMode::HorizontalTb {
            [
                padding[3] + padding[1] + padding_edge.left + padding_edge.right,
                padding[0] + padding[2] + padding_edge.top + padding_edge.bottom,
            ]
        } else {
            let border = side_array(padding_edge);
            [0, 1].map(|axis| {
                let [a, b] = s.writing.axis_sides(axis);
                padding[a] + padding[b] + border[a] + border[b]
            })
        };
        let gutters = if include_gutter {
            [0, 1].map(|axis| s.gutter_extent(axis))
        } else {
            [ZERO; 2]
        };
        let authored_edges = [edges[0] - gutters[0], edges[1] - gutters[1]];
        let mut min = edges;
        let mut size = [None; 2];
        let mut max = [None; 2];
        for a in 0..2 {
            if s.min_size[a].is_stretch() {
                if let Some(v) = resolve_stretch(s, a, basis[a], inline_basis, edges[a], calc)? {
                    min[a] = v;
                }
            } else if s.min_size[a] != LengthValue::Auto && !s.min_size[a].is_zero_px() {
                min[a] = Self::border_axis(
                    s.min_size[a],
                    basis[a],
                    s.box_sizing,
                    authored_edges[a],
                    edges[a],
                    calc,
                )?
                .unwrap_or(edges[a]);
            }
            if s.size[a].is_stretch() {
                size[a] = resolve_stretch(s, a, basis[a], inline_basis, edges[a], calc)?;
            } else if s.size[a] != LengthValue::Auto {
                size[a] = Self::border_axis(
                    s.size[a],
                    basis[a],
                    s.box_sizing,
                    authored_edges[a],
                    edges[a],
                    calc,
                )?;
            }
            if s.max_size[a].is_stretch() {
                max[a] = resolve_stretch(s, a, basis[a], inline_basis, edges[a], calc)?;
            } else if s.max_size[a] != LengthValue::Auto {
                max[a] = Self::border_axis(
                    s.max_size[a],
                    basis[a],
                    s.box_sizing,
                    authored_edges[a],
                    edges[a],
                    calc,
                )?;
            }
        }
        let (ratio, ratio_edges) = if s.aspect_ratio.is_some() {
            Self::resolve_ratio(s, authored_edges)?
        } else {
            (None, [ZERO; 2])
        };
        Ok(Self {
            padding: outer(padding),
            border: padding_edge,
            edges,
            ratio,
            ratio_edges,
            size,
            min,
            max,
        })
    }
    #[inline]
    pub fn clamp(&self, axis: usize, v: U) -> U {
        v.min(self.max[axis].unwrap_or(U::MAX)).max(self.min[axis])
    }
    pub fn ratio(&self, s: &BoxStyle, to: usize, from: U) -> Option<U> {
        let edges = self.ratio_edges;
        let width = physical(to, s.writing) == 0;
        Some(self.ratio?.transfer(from - edges[1 - to], width) + edges[to])
    }
    fn constrain_ratio_inline(&self, style: &BoxStyle, mut size: U) -> U {
        if self.min[1] > self.edges[1] {
            if let Some(min) = self.ratio(style, 0, self.min[1]) {
                size = size.max(min);
            }
        }
        if let Some(max) = self.max[1].and_then(|v| self.ratio(style, 0, v.max(self.min[1]))) {
            size = size.min(max);
        }
        size
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Container {
    pub metrics: BoxMetrics,
    pub inner: [Option<U>; 2],
    pub definite: [bool; 2],
    pub ratio_axis: Option<usize>,
    pub main: usize,
    pub reverse: [bool; 2], // physical reversal by logical axis
    pub flex_reverse: [bool; 2],
    pub gap: [U; 2],
    pub writing: Writing,
}

impl Container {
    #[inline(never)]
    pub fn new(
        s: &BoxStyle,
        space: &ConstraintSpace,
        calc: &CalcTable,
    ) -> Result<Self, UnitDiagnostic> {
        let mut metrics =
            BoxMetrics::new(s, space.percent_basis, space.percent_basis[0], calc, true)?;
        for a in 0..2 {
            if space.ignore_own_bounds[a] {
                metrics.min[a] = metrics.edges[a];
                metrics.max[a] = None;
            }
        }
        let inline_kw = !space.ignore_own_size[0] && s.size[0].is_intrinsic_keyword();
        let inline_bound_kw = !space.ignore_own_bounds[0]
            && (s.min_size[0].is_intrinsic_keyword() || s.max_size[0].is_intrinsic_keyword());
        let mut definite = [false; 2];
        let mut ratio_axis = None;
        let mut inner = [0, 1].map(|a| {
            if a == 0 && space.fixed[0].is_none() && (inline_kw || inline_bound_kw) {
                return None;
            }
            let specified = metrics.size[a].filter(|_| !space.ignore_own_size[a]);
            let used = space.fixed[a]
                .map(|p| p.0)
                .or_else(|| specified.map(|n| metrics.clamp(a, n)))?;
            definite[a] = space.fixed[a].is_none_or(|p| p.1 .0);
            Some((used - metrics.edges[a]).max(ZERO))
        });
        for a in 0..2 {
            if inner[a].is_none()
                && !space.ignore_own_size[a]
                && !(a == 0 && (inline_kw || inline_bound_kw))
            {
                if let Some(v) =
                    inner[1 - a].and_then(|v| metrics.ratio(s, a, v + metrics.edges[1 - a]))
                {
                    inner[a] = Some(metrics.clamp(a, v) - metrics.edges[a]);
                    definite[a] = definite[1 - a];
                    ratio_axis = Some(a);
                } else if a == 0 && s.display == Display::Flex {
                    if let Available::Definite(offer) = space.available[a] {
                        let inline = if space.ignore_own_size[1] {
                            offer
                        } else {
                            metrics.constrain_ratio_inline(s, offer)
                        };
                        inner[a] = Some(metrics.clamp(a, inline) - metrics.edges[a]);
                        definite[a] = true;
                    }
                }
            }
        }
        let main = usize::from(matches!(
            s.flex_direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        ));
        let mut flex_reverse = [false; 2];
        flex_reverse[main] = matches!(
            s.flex_direction,
            FlexDirection::RowReverse | FlexDirection::ColumnReverse
        );
        flex_reverse[1 - main] = s.flex_wrap == FlexWrap::WrapReverse;
        let reverse = [
            flex_reverse[0] ^ (s.writing.direction == Direction::Rtl),
            flex_reverse[1] ^ (s.writing.mode == WritingMode::VerticalRl),
        ];
        // The style table indexes gaps by the logical axis in which space is inserted.
        let gap = resolve_lengths(
            s.gap,
            [0, 1].map(|a| inner[a].filter(|_| definite[a])),
            calc,
        )?
        .map(|v| v.unwrap_or(ZERO).max(ZERO));
        Ok(Self {
            metrics,
            inner,
            definite,
            ratio_axis,
            main,
            reverse,
            flex_reverse,
            gap,
            writing: s.writing,
        })
    }
    pub fn used_inner(&self, axis: usize, content: U) -> U {
        self.inner[axis].unwrap_or_else(|| {
            self.metrics.clamp(axis, content + self.metrics.edges[axis]) - self.metrics.edges[axis]
        })
    }
    pub fn set_intrinsic_inline(
        &mut self,
        style: &BoxStyle,
        border: U,
        transfer_block: bool,
        calc: &CalcTable,
    ) -> Result<(), UnitDiagnostic> {
        let metrics = self.metrics;
        let mut inline = border;
        if transfer_block && self.inner[1].is_none() {
            inline = metrics.clamp(0, metrics.constrain_ratio_inline(style, inline));
            if let Some(block) = metrics.ratio(style, 1, inline) {
                let block = metrics.clamp(1, block) - metrics.edges[1];
                self.inner[1] = Some(block);
                self.definite[1] = true;
                self.ratio_axis = Some(1);
                self.gap[1] = resolve_length(style.gap[1], Some(block), calc)?
                    .unwrap_or(ZERO)
                    .max(ZERO);
            }
        }
        self.inner[0] = Some(metrics.clamp(0, inline) - metrics.edges[0]);
        Ok(())
    }
    pub fn basis(&self) -> [Option<U>; 2] {
        [0, 1].map(|a| self.inner[a].filter(|_| self.definite[a]))
    }
    pub fn item_basis(&self) -> [Option<U>; 2] {
        [self.inner[0], self.inner[1].filter(|_| self.definite[1])]
    }
    pub fn sides(&self, axis: usize) -> [usize; 2] {
        let mut sides = self.writing.axis_sides(axis);
        if self.reverse[axis] {
            sides.swap(0, 1);
        }
        sides
    }
    pub fn point(&self, pos: [i64; 2], child: [U; 2], inner: [U; 2]) -> LayoutPoint {
        let p = side_array(self.metrics.padding);
        let b = side_array(self.metrics.border);
        let coords = [0, 1].map(|a| {
            let start = self.writing.axis_sides(a)[0];
            let v = if self.reverse[a] {
                i64::from(inner[a].raw()) - pos[a] - i64::from(child[a].raw())
            } else {
                pos[a]
            };
            unit(v + i64::from(p[start].raw()) + i64::from(b[start].raw()))
        });
        LayoutPoint {
            x: coords[physical(0, self.writing)],
            y: coords[physical(1, self.writing)],
        }
    }
    pub fn physical_reverse(&self) -> [bool; 2] {
        [0, 1].map(|axis| self.reverse[physical(axis, self.writing)])
    }
}

pub(crate) fn solver(s: &BoxStyle) -> Solver {
    match s.display {
        Display::Flex | Display::InlineFlex => Solver::Flex,
        Display::Grid | Display::InlineGrid | Display::GridLanes | Display::InlineGridLanes => {
            Solver::Grid
        }
        Display::Table | Display::TableRow | Display::TableCell => Solver::Table,
        _ => Solver::Block,
    }
}

pub(crate) enum SourceOrder {
    Inline {
        items: [NodeKey; 4],
        len: u8,
        head: u8,
    },
    Heap {
        items: Vec<NodeKey>,
        head: usize,
    },
}

impl Default for SourceOrder {
    fn default() -> Self {
        Self::Inline {
            items: [NodeKey::default(); 4],
            len: 0,
            head: 0,
        }
    }
}

impl SourceOrder {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Inline { len, head, .. } => (*len - *head) as usize,
            Self::Heap { items, head } => items.len() - *head,
        }
    }
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }
    #[inline]
    pub(crate) fn push_back(&mut self, node: NodeKey, hint: usize) {
        match self {
            Self::Inline { items, len, head } => {
                if (*len as usize) < items.len() {
                    items[*len as usize] = node;
                    *len += 1;
                } else {
                    let mut vec = Vec::with_capacity(hint.max(8));
                    vec.extend_from_slice(&items[*head as usize..*len as usize]);
                    vec.push(node);
                    *self = Self::Heap {
                        items: vec,
                        head: 0,
                    };
                }
            }
            Self::Heap { items, .. } => items.push(node),
        }
    }
    #[inline]
    pub(crate) fn pop_front(&mut self) -> Option<NodeKey> {
        match self {
            Self::Inline { items, len, head } => {
                if *head < *len {
                    let node = items[*head as usize];
                    *head += 1;
                    Some(node)
                } else {
                    None
                }
            }
            Self::Heap { items, head } => {
                if *head < items.len() {
                    let node = items[*head];
                    *head += 1;
                    Some(node)
                } else {
                    None
                }
            }
        }
    }
}
