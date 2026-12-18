//! Scrollport and scrollable overflow in physical coordinates (CSS Overflow 3 §§2–4).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

type U = LayoutUnit;
const Z: U = U::ZERO;

impl Overflow {
    /// A scrollable axis turns visible overflow on the other axis into
    /// automatic overflow. An explicitly clipped axis stays non-scrollable.
    pub fn computed_pair([inline, block]: [Self; 2]) -> [Self; 2] {
        let compute = |axis, other: Self| match axis {
            Self::Visible if other.is_scrollable() => Self::Auto,
            _ => axis,
        };
        [compute(inline, block), compute(block, inline)]
    }

    pub fn is_scrollable(self) -> bool {
        matches!(self, Self::Auto | Self::Scroll | Self::Hidden)
    }
}

impl BoxSizing {
    /// Resolve the authored box size before reserving any scrollbar space.
    pub fn border_size(self, length: U, padding_and_border: U) -> U {
        match self {
            Self::ContentBox => length.max(Z) + padding_and_border,
            Self::BorderBox => length,
        }
        .max(padding_and_border)
    }
}

impl BoxStyle {
    pub fn is_scroll_container(&self) -> bool {
        self.overflow.into_iter().any(Overflow::is_scrollable)
    }

    /// The physical inset to the padding edge. A gutter belongs outside padding.
    pub fn padding_edge_inset(&self) -> LayoutSides {
        let b = self.border;
        if !self.is_scroll_container() {
            return b;
        }
        let g = self.scrollbar_gutter;
        LayoutSides {
            top: b.top + g.top.max(Z),
            right: b.right + g.right.max(Z),
            bottom: b.bottom + g.bottom.max(Z),
            left: b.left + g.left.max(Z),
        }
    }

    pub fn gutter_extent(&self, axis: usize) -> U {
        if !self.is_scroll_container() {
            return Z;
        }
        let physical = axis ^ usize::from(self.writing.mode != WritingMode::HorizontalTb);
        let g = self.scrollbar_gutter;
        if physical == 0 {
            g.left.max(Z) + g.right.max(Z)
        } else {
            g.top.max(Z) + g.bottom.max(Z)
        }
    }

    /// A reserved gutter consumes space inside an explicitly sized box.
    pub fn specified_border_size(&self, length: U, axis: usize, edges: U) -> U {
        self.box_sizing
            .border_size(length, edges - self.gutter_extent(axis))
            .max(edges)
    }

    /// Transfers a `box-sizing` length on logical axis `from` through the
    /// ratio to the other axis, in the box the ratio relates (the content
    /// box for `auto && <ratio>`, CSS Sizing 4 §5.1), and returns it as a
    /// `box-sizing` length again. `edges` are each logical axis's padding,
    /// border and gutter.
    pub fn transfer_sized(&self, ratio: AspectRatio, length: U, from: usize, edges: [U; 2]) -> U {
        let to = 1 - from;
        let content_edges = |a: usize| edges[a] - self.gutter_extent(a);
        let border = self.specified_border_size(length, from, edges[from]);
        let related = match self.ratio_box_sizing() {
            BoxSizing::BorderBox => border,
            BoxSizing::ContentBox => (border - edges[from]).max(Z),
        };
        let horizontal = self.writing.mode == WritingMode::HorizontalTb;
        let transferred = ratio.transfer(related, (to == 0) == horizontal);
        let border = match self.ratio_box_sizing() {
            BoxSizing::BorderBox => transferred,
            BoxSizing::ContentBox => transferred + edges[to],
        };
        match self.box_sizing {
            BoxSizing::BorderBox => border,
            BoxSizing::ContentBox => (border - content_edges(to)).max(Z),
        }
    }

    pub fn scrollport(&self, size: LayoutSize) -> LayoutRect {
        let border = self.padding_edge_inset();
        LayoutRect {
            x: border
                .left
                .min((size.width - self.border.right).max(self.border.left)),
            y: border
                .top
                .min((size.height - self.border.bottom).max(self.border.top)),
            width: (size.width - border.left - border.right).max(Z),
            height: (size.height - border.top - border.bottom).max(Z),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ScrollGeometry {
    /// Scrollport relative to the fragment's border box.
    pub port: LayoutRect,
    /// Reachable overflow relative to the scrollport's physical padding edge.
    pub overflow: LayoutRect,
}

impl ScrollGeometry {
    /// The reachable bounds and the border box, in border-box coordinates.
    pub fn border_overflow(self, size: LayoutSize) -> LayoutRect {
        let left = raw(self.port.x) + raw(self.overflow.x);
        let top = raw(self.port.y) + raw(self.overflow.y);
        border_union(
            [
                left,
                top,
                left + raw(self.overflow.width),
                top + raw(self.overflow.height),
            ],
            size,
        )
    }
}

/// Accumulates visual and flow bounds before the scrollport size is known.
#[derive(Clone, Copy)]
pub struct ScrollContent {
    bounds: [i64; 4],
    #[cfg(debug_assertions)]
    visits: u32,
}

impl Default for ScrollContent {
    fn default() -> Self {
        let empty = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        Self {
            bounds: empty,
            #[cfg(debug_assertions)]
            visits: 0,
        }
    }
}

fn raw(u: U) -> i64 {
    i64::from(u.raw())
}

fn unit(n: i64) -> U {
    LayoutSum::from_raw(n).saturate_to_unit()
}

fn border_union([left, top, right, bottom]: [i64; 4], size: LayoutSize) -> LayoutRect {
    let x = left.min(0);
    let y = top.min(0);
    LayoutRect {
        x: unit(x),
        y: unit(y),
        width: unit(right.max(raw(size.width)) - x),
        height: unit(bottom.max(raw(size.height)) - y),
    }
}

/// Zero-area border boxes contribute only their visible descendant overflow.
pub fn has_scrollable_area(rect: LayoutRect) -> bool {
    rect.width > Z && rect.height > Z
}

impl ScrollContent {
    #[cfg(debug_assertions)]
    pub fn visits(self) -> u32 {
        self.visits
    }

    pub fn border_overflow(self, size: LayoutSize) -> LayoutRect {
        border_union(self.bounds, size)
    }

    pub fn include(&mut self, r: LayoutRect, p: LayoutPoint) {
        #[cfg(debug_assertions)]
        {
            self.visits += 1;
        }
        self.include_visual(r, p);
    }

    fn include_visual(&mut self, r: LayoutRect, p: LayoutPoint) {
        if !has_scrollable_area(r) {
            return;
        }
        let x = raw(r.x) + raw(p.x);
        let y = raw(r.y) + raw(p.y);
        include(
            &mut self.bounds,
            [x, y, x + raw(r.width), y + raw(r.height)],
        );
    }

    /// An in-flow box's visual contribution wholly in the unreachable region
    /// of either axis extends neither (CSS Overflow 3 §2.2). The region lies
    /// before the scrollport's start edge, the end edge of a reversed axis;
    /// content alignment opens no start side (the pinned browser's
    /// `scroll-content-alignment` controls). The box's flow contribution,
    /// which places end padding, is included separately.
    pub fn include_in_flow(
        &mut self,
        overflow: LayoutRect,
        offset: LayoutPoint,
        port: LayoutRect,
        reverse: [bool; 2],
    ) {
        #[cfg(debug_assertions)]
        {
            self.visits += 1;
        }
        let axes = [
            (port.x, port.width, offset.x + overflow.x, overflow.width),
            (port.y, port.height, offset.y + overflow.y, overflow.height),
        ];
        for (axis, (origin, extent, start, length)) in axes.into_iter().enumerate() {
            let (low, high) = (raw(origin), raw(origin) + raw(extent));
            if (reverse[axis] && raw(start) >= high)
                || (!reverse[axis] && raw(start) + raw(length) <= low)
            {
                return;
            }
        }
        self.include_visual(overflow, offset);
    }

    /// A positioned box past the unreachable side of either axis cannot
    /// extend overflow on the other axis (CSS Overflow 3 §2.2).
    pub fn include_positioned(
        &mut self,
        overflow: LayoutRect,
        offset: LayoutPoint,
        size: LayoutSize,
        port: LayoutRect,
        reverse: [bool; 2],
    ) {
        #[cfg(debug_assertions)]
        {
            self.visits += 1;
        }
        if !has_scrollable_area(overflow) {
            return;
        }
        // With no border area, reachability belongs to the overflow itself.
        let (offset_x, offset_y, width, height) = if size.width > Z && size.height > Z {
            (offset.x, offset.y, size.width, size.height)
        } else {
            (
                offset.x + overflow.x,
                offset.y + overflow.y,
                overflow.width,
                overflow.height,
            )
        };
        let axes = [
            (port.x, port.width, offset_x, width),
            (port.y, port.height, offset_y, height),
        ];
        for (axis, (origin, extent, start, length)) in axes.into_iter().enumerate() {
            let (low, high) = (raw(origin), raw(origin) + raw(extent));
            if (reverse[axis] && raw(start) >= high)
                || (!reverse[axis] && raw(start) + raw(length) <= low)
            {
                return;
            }
        }
        self.include_visual(overflow, offset);
    }

    pub fn include_flow(
        &mut self,
        offset: LayoutPoint,
        size: LayoutSize,
        margin: LayoutSides,
        padding: LayoutSides,
        reverse: [bool; 2],
    ) {
        #[cfg(debug_assertions)]
        {
            self.visits += 1;
        }
        let [x, y] = [raw(offset.x), raw(offset.y)];
        let end = |a, b, reverse| if reverse { raw(a) } else { raw(b) };
        let left = raw(margin.left) + end(padding.left, Z, reverse[0]);
        let top = raw(margin.top) + end(padding.top, Z, reverse[1]);
        let right = raw(margin.right) + end(Z, padding.right, reverse[0]);
        let bottom = raw(margin.bottom) + end(Z, padding.bottom, reverse[1]);
        let margin_box = [
            x - left,
            y - top,
            x + raw(size.width) + right,
            y + raw(size.height) + bottom,
        ];
        include(&mut self.bounds, margin_box);
    }

    pub fn include_block_flow_end(&mut self, bottom: LayoutSum) {
        #[cfg(debug_assertions)]
        {
            self.visits += 1;
        }
        self.bounds[3] = self.bounds[3].max(bottom.raw());
    }

    // Independent rows keep their overflow inside their margin boxes.
    // Each bottom edge includes both paddings. A saturated coordinate
    // cannot tell us where the row would land after a shift.
    pub(crate) fn adjust_vertical_padding(&mut self, top: U, bottom: U) -> Option<()> {
        let end = self.bounds[3];
        let next = end + raw(top) + raw(bottom);
        if !(0..raw(U::MAX)).contains(&end) || !(0..raw(U::MAX)).contains(&next) {
            return None;
        }
        self.bounds[3] = next;
        Some(())
    }

    pub fn shift_block(&mut self, shift: U) {
        let edges = &mut self.bounds;
        edges[1] = edges[1].saturating_add(raw(shift));
        edges[3] = edges[3].saturating_add(raw(shift));
    }

    pub fn finish(
        self,
        style: &BoxStyle,
        size: LayoutSize,
        reverse: [bool; 2],
    ) -> Option<alloc::boxed::Box<ScrollGeometry>> {
        if !style.is_scroll_container() {
            return None;
        }
        let port = style.scrollport(size);
        let axes = [0, 1].map(|axis| {
            let origin = [port.x, port.y][axis];
            let span = [port.width, port.height][axis];
            let (low, high) = (raw(origin), raw(origin) + raw(span));
            let (low, high) = if reverse[axis] {
                (low.min(self.bounds[axis]), high)
            } else {
                (low, high.max(self.bounds[axis + 2]))
            };
            (unit(low - raw(origin)), unit(high - low))
        });
        let overflow = LayoutRect {
            x: axes[0].0,
            y: axes[1].0,
            width: axes[0].1,
            height: axes[1].1,
        };
        // The scrollport united with every contribution is discarded when it
        // has no area: the scrollable area is then the scrollport alone (the
        // pinned browser's zero-area controls, both axes).
        let overflow = if has_scrollable_area(overflow) {
            overflow
        } else {
            LayoutRect {
                x: Z,
                y: Z,
                width: port.width,
                height: port.height,
            }
        };
        Some(alloc::boxed::Box::new(ScrollGeometry { port, overflow }))
    }
}

fn include(bounds: &mut [i64; 4], [left, top, right, bottom]: [i64; 4]) {
    let [x, y, r, b] = *bounds;
    *bounds = [x.min(left), y.min(top), r.max(right), b.max(bottom)];
}
