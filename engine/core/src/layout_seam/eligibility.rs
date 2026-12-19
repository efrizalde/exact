//! What admission reads of a plan's boxes before a session is built: declarations a
//! box cannot carry, parents that cannot hold children, borders without a colour and
//! the depth limit. Which geometry a box takes is the solvers' question, not admission's.
use crate::style_ir::{ComputedStyle, StyleOperand, StylePropId as P, StyleRule, StyleValue as V};

#[derive(Default)]
pub struct BoxStyle {
    style: ComputedStyle,
    pub text: bool,
    plain_text: bool,
    pub button: bool,
    leaf: bool,
    literal_colour: Option<bool>,
    /// Sides with a represented colour of their own.
    pub fixed_border_colours: u8,
    /// A button whose caption the host centres: a native button, or a button box
    /// that keeps a native face.
    captioned: bool,
    /// Declares a direction, or a text alignment.
    directed: bool,
    aligned: bool,
    computed_block_offset: bool,
    computed_limit: bool,
    /// A size, margin, padding or border that can change after mount: a root carrying
    /// one cannot be proven to keep the viewport's geometry.
    computed_root_edge: bool,
}

pub struct BindingUse<'a> {
    pub name: &'a str,
    pub style: Option<(P, Option<V>)>,
    /// Whether this box, text or paint declaration can change after mount.
    pub computed: Option<bool>,
    pub computed_block_offset: bool,
    pub text: bool,
    /// The declaration is authored, not a default the compiler wrote.
    pub written: bool,
}
pub struct BoxKind {
    pub text: bool,
    pub button: bool,
    pub button_box: bool,
    pub control: bool,
    pub field: bool,
    pub image: bool,
    pub metadata: bool,
}
impl BoxStyle {
    /// Check declarations in wire order, before constructing the retained layout.
    pub fn inspect<'a>(
        kind: BoxKind,
        direct_child: bool,
        bindings: impl Iterator<Item = BindingUse<'a>>,
        mut gap: impl FnMut(alloc::string::String),
    ) -> Self {
        let mut result = Self {
            // A Head carries metadata, not boxes: nothing is laid out or painted under it.
            leaf: kind.text || kind.image || kind.metadata,
            text: kind.text,
            plain_text: kind.text && !kind.field,
            button: kind.button,
            captioned: kind.button || kind.button_box,
            ..Self::default()
        };
        let initial = StyleRule::initial_content_box();
        if let StyleOperand::Implied(v) = initial.operand {
            result.apply(initial.property, v);
        }
        const INLINE_STYLES: usize = 32;
        let mut seen: [(&str, bool); INLINE_STYLES] = [("", false); INLINE_STYLES];
        let mut seen_len = 0usize;
        let mut bloom = 0u64;
        let mut overflow: Option<alloc::collections::BTreeMap<&str, bool>> = None;
        for b in bindings {
            result.computed_block_offset |= b.computed_block_offset;
            if let Some(computed) = b.computed {
                let duplicate = if let Some(map) = overflow.as_mut() {
                    map.insert(b.name, computed)
                        .is_some_and(|old| old || computed)
                } else {
                    let bytes = b.name.as_bytes();
                    let h = bytes.len().wrapping_mul(31)
                        ^ usize::from(*bytes.last().unwrap_or(&0))
                        ^ (usize::from(*bytes.get(6).unwrap_or(&0)) << 2)
                        ^ (usize::from(*bytes.get(bytes.len() >> 1).unwrap_or(&0)) << 4);
                    let bit = 1u64 << (h & 63);
                    let mut dup = false;
                    let mut found = false;
                    if bloom & bit != 0 {
                        for (name, old) in &mut seen[..seen_len] {
                            if (core::ptr::eq(name.as_ptr(), b.name.as_ptr())
                                && name.len() == b.name.len())
                                || *name == b.name
                            {
                                dup = *old || computed;
                                *old = computed;
                                found = true;
                                break;
                            }
                        }
                    }
                    if !found {
                        if seen_len < INLINE_STYLES {
                            bloom |= bit;
                            seen[seen_len] = (b.name, computed);
                            seen_len += 1;
                        } else {
                            let mut map = alloc::collections::BTreeMap::new();
                            for &(name, old) in &seen[..seen_len] {
                                map.insert(name, old);
                            }
                            map.insert(b.name, computed);
                            overflow = Some(map);
                        }
                    }
                    dup
                };
                if duplicate {
                    gap("style-binding.duplicate-computed".into());
                }
            }
            if let Some((p, v)) = b.style {
                result.computed_limit |= p.limit().is_some() && b.computed == Some(true);
                result.computed_root_edge |= b.computed == Some(true) && viewport_edge(p);
                if p == P::COLOR {
                    result.literal_colour = Some(matches!(v, Some(V::Color(_) | V::ColorPair(_))));
                }
                result.aligned |= p == P::TEXT_ALIGN && b.written;
                result.directed |= p == P::DIRECTION;
                // A button box with no native face is a plain box: its caption is its own.
                if p == P::APPEARANCE && kind.button_box && v == Some(V::Keyword(2)) {
                    result.captioned = false;
                }
                if let Some(v) = v {
                    result.apply(p, v);
                    if let Some(key) = p.admission_gap(v, kind.control && !kind.button) {
                        gap(key.into());
                    }
                }
            }
            if b.text && !kind.text {
                gap("prop.text.non-text-node".into());
            }
            if b.name == "prop.imageSource" {
                if !kind.image {
                    gap("prop.imageSource.non-image-node".into());
                }
                if !direct_child && kind.image {
                    gap("layout.image-paint-order".into());
                }
            }
        }
        if kind.metadata {
            result.style.display = crate::style_ir::Display::None;
        }
        // The driver rounds each side once. Paint keeps the authored width.
        if result
            .style
            .painted_border()
            .iter()
            .any(|&v| super::point_units(v).is_err())
        {
            gap("layout.border-width-grid".into());
        }
        result
    }

    pub fn apply(&mut self, property: P, value: V) {
        if matches!(property, P::TOP | P::RIGHT | P::BOTTOM | P::LEFT) {
            self.style.insets[usize::from(property.0 - P::TOP.0)] = value;
        }
        self.style.apply_box(property, value);
    }

    pub fn sized_image(&self) -> bool {
        matches!(self.style.width, V::Length(_)) && matches!(self.style.height, V::Length(_))
    }

    // Inlining keeps products without the zero-minimum rule at their existing size.
    #[inline(always)]
    fn fills_viewport(&self) -> bool {
        self.style.width == V::Percent(10_000)
            && self.style.height == V::Percent(10_000)
            && self.style.margin == [V::Length(0); 4]
            && self.style.padding == [V::Length(0); 4]
            && self.style.painted_border() == [0.; 4]
    }

    /// A zero minimum cannot enlarge a block that already fills the viewport.
    pub fn viewport_with_zero_minima(&self) -> bool {
        let [min, max] = self.style.limits;
        !self.computed_limit
            && !self.computed_root_edge
            && self.style.display == crate::style_ir::Display::Block
            && max == [V::Auto; 2]
            && min.iter().all(|v| matches!(v, V::Auto | V::Length(0)))
            && self.fills_viewport()
    }
}

/// The facts that later passes can read across nodes. Keep the computed
/// style local to inspection, even when a parent follows its children.
#[derive(Clone, Copy)]
pub struct BoxSummary {
    display: crate::style_ir::Display,
    position: u8,
    flags: u16,
}

const _: () = assert!(core::mem::size_of::<BoxSummary>() <= 4);

const TEXT: u16 = 1 << 0;
const PLAIN_TEXT: u16 = 1 << 1;
const BUTTON: u16 = 1 << 2;
const LEAF: u16 = 1 << 3;
const HAS_COLOUR: u16 = 1 << 4;
const LITERAL_COLOUR: u16 = 1 << 5;
const INHERITS_CAPTION: u16 = 1 << 6;
const DIRECTED: u16 = 1 << 7;
const BLOCK_OFFSET: u16 = 1 << 8;
const RELATIVE: u16 = 1 << 9;
const AUTO_HEIGHT: u16 = 1 << 10;
const SELF_ALIGNED: u16 = 1 << 11;
const CONSTRAINED: u16 = 1 << 12;
const FILLS_VIEWPORT: u16 = 1 << 13;
const ZERO_MINIMA: u16 = 1 << 14;
const CURRENT_BORDER: u16 = 1 << 15;

impl BoxStyle {
    #[inline]
    pub fn summary(&self, zero_minima: bool) -> BoxSummary {
        let s = &self.style;
        let current = s
            .painted_border()
            .iter()
            .zip(s.border_style)
            .enumerate()
            .any(|(side, (&width, kind))| {
                width > 0. && kind != 3 && self.fixed_border_colours & (1 << side) == 0
            });
        let constrained =
            self.computed_limit || self.computed_root_edge || s.limits != [[V::Auto; 2]; 2];
        let mut flags = 0;
        let mut set = |flag, enabled| {
            if enabled {
                flags |= flag;
            }
        };
        set(TEXT, self.text);
        set(PLAIN_TEXT, self.plain_text);
        set(BUTTON, self.button);
        set(LEAF, self.leaf);
        set(HAS_COLOUR, self.literal_colour.is_some());
        set(LITERAL_COLOUR, self.literal_colour == Some(true));
        set(
            INHERITS_CAPTION,
            self.captioned && !self.directed && !self.aligned,
        );
        set(DIRECTED, self.directed);
        set(BLOCK_OFFSET, self.computed_block_offset);
        set(RELATIVE, s.relative);
        set(AUTO_HEIGHT, s.height == V::Auto);
        set(SELF_ALIGNED, !matches!(s.align_self, 0 | 1 | 7));
        set(CONSTRAINED, constrained);
        set(FILLS_VIEWPORT, self.fills_viewport());
        set(ZERO_MINIMA, zero_minima && self.viewport_with_zero_minima());
        set(CURRENT_BORDER, current);
        BoxSummary {
            display: s.display,
            position: s.position,
            flags,
        }
    }
}

impl BoxSummary {
    fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }
    pub fn button(&self) -> bool {
        self.has(BUTTON)
    }
    pub fn viewport_with_zero_minima(&self) -> bool {
        self.has(ZERO_MINIMA)
    }
}

/// Report the button and its first text child when inherited direction could
/// resolve the caption to start instead of the host's default centre.
pub fn caption_gaps(
    boxes: &[BoxSummary],
    layout_parent: impl Fn(usize) -> Option<usize>,
    mut gap: impl FnMut(usize, usize),
) {
    if !boxes.iter().any(|b| b.has(DIRECTED)) {
        return;
    }
    let mut first_text = alloc::vec![u32::MAX; boxes.len()];
    for (t, b) in boxes.iter().enumerate() {
        if b.has(TEXT) {
            if let Some(p) = layout_parent(t) {
                if first_text[p] == u32::MAX {
                    first_text[p] = t as u32;
                }
            }
        }
    }
    for (id, b) in boxes.iter().enumerate() {
        if !b.has(INHERITS_CAPTION) {
            continue;
        }
        let text = first_text[id];
        if text == u32::MAX {
            continue;
        }
        let mut at = layout_parent(id);
        for _ in 0..=super::MAX_LAYOUT_DEPTH {
            let Some(j) = at else { break };
            if boxes[j].has(DIRECTED) {
                gap(id, text as usize);
                break;
            }
            at = layout_parent(j);
        }
    }
}

/// The positioned boxes the scene cannot order. A positioned box paints above the
/// unpositioned boxes of its stacking context, and the scene orders a box among its
/// siblings only: under a parent that is neither a root nor positioned, a later box
/// outside that parent would paint over it.
pub enum PositionedGap {
    PaintOrder,
    ViewportGeometry { constrained: bool },
}

pub fn paint_gaps(
    boxes: &[BoxSummary],
    layout_parent: impl Fn(usize) -> Option<usize>,
    mut gap: impl FnMut(usize, PositionedGap),
) {
    for (node, b) in boxes.iter().enumerate() {
        if !b.has(RELATIVE) {
            continue;
        }
        let geometry = viewport_containing_block(boxes, node, &layout_parent);
        if matches!(
            geometry,
            Some(PositionedGap::ViewportGeometry { constrained: true })
        ) || layout_parent(node)
            .is_some_and(|p| layout_parent(p).is_some() && !boxes[p].has(RELATIVE))
        {
            gap(node, geometry.unwrap_or(PositionedGap::PaintOrder));
        }
    }
}

/// The declarations the viewport geometry test reads of a root.
pub fn viewport_edge(p: P) -> bool {
    matches!(p, P::WIDTH | P::HEIGHT | P::PADDING | P::BORDER)
        || p.margin_side().is_some()
        || p.padding_side().is_some()
        || p.border_width_side().is_some()
        || p.border_style_side().is_some()
}

/// The solvers use the viewport for an absolute box with no positioned ancestor.
/// The current engine uses the document root. This gap is geometry, independent
/// of the ranks the scene can express for either layout.
fn viewport_containing_block(
    boxes: &[BoxSummary],
    node: usize,
    parent: impl Fn(usize) -> Option<usize>,
) -> Option<PositionedGap> {
    if boxes[node].position != 2 {
        return None;
    }
    let mut at = parent(node);
    for _ in 0..=super::MAX_LAYOUT_DEPTH {
        let id = at?;
        let root = &boxes[id];
        if root.has(RELATIVE) {
            return None;
        }
        at = parent(id);
        if at.is_none() {
            // An edge or limit that can change after mount cannot be proven to keep
            // the viewport's geometry, even along a chain of only children.
            let constrained = root.has(CONSTRAINED);
            let viewport = !constrained && root.has(FILLS_VIEWPORT);
            return (!viewport).then_some(PositionedGap::ViewportGeometry { constrained });
        }
    }
    None
}

/// The boxes a solver refuses, where the plan states them, under the key the
/// solver's refusal carries across the seam: a grid whose auto-placement exceeds an
/// axis's track limit, and an absolutely positioned box with its own
/// block-axis alignment in a block, which no block frame aligns. Children a region
/// repeats are counted when they are made, by the solver.
pub fn solver_gaps(
    boxes: &[BoxSummary],
    layout_parent: impl Fn(usize) -> Option<usize>,
    grid_columns: impl Fn(usize) -> Option<usize>,
    mut gap: impl FnMut(&'static str),
) {
    use super::driver::LayoutRefusalKey as Key;
    use crate::style_ir::Display;
    let mut in_flow = alloc::vec![0usize; boxes.len()];
    for (node, b) in boxes.iter().enumerate() {
        let parent = layout_parent(node);
        let absolute = b.position == 2;
        if b.position == 1
            && b.has(BLOCK_OFFSET)
            && parent.is_some_and(|p| boxes[p].has(AUTO_HEIGHT))
        {
            gap("layout.positioned-percent-block-offset");
        }
        if let Some(p) = parent.filter(|_| !absolute && b.display != Display::None) {
            in_flow[p] += 1;
        }
        // Automatic, normal and stretch ask for no alignment.
        let aligned = b.has(SELF_ALIGNED);
        let in_block = parent.is_none_or(|p| boxes[p].display == Display::Block);
        if absolute && aligned && in_block {
            gap(Key::PositionedBlockAlignment.key());
        }
    }
    for (node, b) in boxes.iter().enumerate() {
        if b.display == Display::Grid {
            // The admitted grid subset auto-flows in rows and can declare columns.
            let columns = grid_columns(node).unwrap_or(0);
            if grid_track_limit(in_flow[node], [columns, 0], 0) {
                gap(Key::GridTrackLimit.key());
            }
        }
    }
}

fn grid_track_limit(children: usize, mut tracks: [usize; 2], minor: usize) -> bool {
    if children != 0 {
        tracks[minor] = tracks[minor].max(1);
        tracks[1 - minor] = tracks[1 - minor].max(children.div_ceil(tracks[minor]));
    }
    tracks
        .into_iter()
        .any(|count| count > super::GRID_TRACK_LIMIT)
}

/// Check a validated acyclic tree, including parents with repeated children.
pub fn tree_gaps(
    boxes: &[BoxSummary],
    parent: impl Fn(usize) -> Option<usize>,
    repeated_parents: impl Iterator<Item = usize>,
    role_paint: bool,
    mut gap: impl FnMut(&str),
) {
    use super::MAX_LAYOUT_DEPTH;
    use alloc::{vec, vec::Vec};
    for id in repeated_parents {
        if boxes[id].has(LEAF) {
            gap("regions.container");
        }
    }
    for (node, b) in boxes.iter().enumerate() {
        if let Some(i) = parent(node) {
            if boxes[i].has(LEAF) && !(boxes[i].has(PLAIN_TEXT) && b.has(PLAIN_TEXT)) {
                gap("nodes.parent.non-container");
            }
        }
    }
    let mut depths = vec![0; boxes.len()];
    let mut colours = if role_paint {
        Vec::new()
    } else {
        vec![false; boxes.len()]
    };
    let mut path = Vec::new();
    for (i, style) in boxes.iter().enumerate() {
        let mut at = Some(i);
        while let Some(j) = at.filter(|&j| depths[j] == 0) {
            path.push(j);
            at = parent(j);
        }
        let mut depth = at.map_or(0, |j| depths[j]);
        while let Some(j) = path.pop() {
            depth += 1;
            depths[j] = depth;
            if !role_paint {
                colours[j] = if boxes[j].has(HAS_COLOUR) {
                    boxes[j].has(LITERAL_COLOUR)
                } else {
                    parent(j).is_some_and(|p| colours[p])
                };
            }
        }
        if !role_paint && !colours[i] && style.has(CURRENT_BORDER) {
            gap("paint.border-current-colour");
        }
        if depths[i] > MAX_LAYOUT_DEPTH {
            gap("layout.depth");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};

    fn one_box(admitted: &ComputedStyle) -> bool {
        let mut solved = ComputedStyle::default();
        let initial = StyleRule::initial_content_box();
        let StyleOperand::Implied(v) = initial.operand else {
            return false;
        };
        solved.apply(initial.property, v, 16.0).unwrap();
        admitted.border_box == solved.border_box && !solved.border_box
    }

    fn admitted() -> ComputedStyle {
        let kind = BoxKind {
            text: false,
            button: false,
            button_box: false,
            control: false,
            field: false,
            image: false,
            metadata: false,
        };
        BoxStyle::inspect(kind, true, core::iter::empty(), |_| {}).style
    }

    fn solver_keys(
        boxes: &[BoxSummary],
        parent: impl Fn(usize) -> Option<usize>,
    ) -> Vec<&'static str> {
        let mut keys = Vec::new();
        solver_gaps(boxes, parent, |_| None, |key| keys.push(key));
        keys
    }

    fn boxed(declared: &[(P, V)]) -> BoxSummary {
        let mut b = BoxStyle::default();
        declared.iter().for_each(|&(p, v)| b.apply(p, v));
        b.summary(true)
    }

    #[test]
    fn only_selected_products_check_zero_minima() {
        let mut root = BoxStyle::default();
        root.apply(P::WIDTH, V::Percent(10_000));
        root.apply(P::HEIGHT, V::Percent(10_000));
        assert!(root.summary(true).viewport_with_zero_minima());
        assert!(!root.summary(false).viewport_with_zero_minima());
    }

    #[test]
    fn a_grid_past_the_track_limit_is_refused_at_admission_by_the_solvers_key() {
        use crate::style_ir::Display;
        let limit = crate::layout_seam::GRID_TRACK_LIMIT;
        let grid = |children: usize| {
            let mut boxes = vec![boxed(&[(P::DISPLAY, V::Display(Display::Grid))])];
            boxes.extend((0..children).map(|_| boxed(&[])));
            solver_keys(&boxes, |node| (node != 0).then_some(0))
        };
        assert_eq!(grid(limit), Vec::<&str>::new());
        assert_eq!(grid(limit + 1), ["layout.grid-track-limit"]);
        // A block of as many children has no tracks to run out of.
        let mut block = vec![boxed(&[])];
        block.extend((0..=limit).map(|_| boxed(&[])));
        assert!(solver_keys(&block, |node| (node != 0).then_some(0)).is_empty());
    }

    #[test]
    fn auto_placement_wraps_on_the_explicit_tracks_of_the_minor_axis() {
        let limit = super::super::GRID_TRACK_LIMIT;
        for (tracks, minor) in [([2, 0], 0), ([0, 2], 1)] {
            assert!(!grid_track_limit(limit * 2, tracks, minor));
            assert!(grid_track_limit(limit * 2 + 1, tracks, minor));
        }
    }

    #[test]
    fn a_positioned_boxs_own_alignment_in_a_block_is_refused_at_admission() {
        use crate::style_ir::Display;
        let end = [(P::POSITION, V::Keyword(2)), (P::ALIGN_SELF, V::Keyword(3))];
        let within = |parent: &[(P, V)], child: &[(P, V)]| {
            let boxes = [boxed(parent), boxed(child)];
            solver_keys(&boxes, |node| (node != 0).then_some(0))
        };
        assert_eq!(within(&[], &end), ["layout.positioned-block-alignment"]);
        // A flex container aligns its positioned children itself.
        let flex = [(P::DISPLAY, V::Display(Display::Flex))];
        assert!(within(&flex, &end).is_empty());
        // In flow, or with no alignment of its own, a box asks a block for nothing.
        assert!(within(&[], &[(P::ALIGN_SELF, V::Keyword(3))]).is_empty());
        assert!(within(&[], &[(P::POSITION, V::Keyword(2))]).is_empty());
    }

    #[test]
    fn admission_and_translation_start_from_one_box() {
        assert!(one_box(&admitted()));
    }

    #[test]
    fn a_box_other_than_the_translated_one_is_refused() {
        assert!(!one_box(&ComputedStyle::default()));
    }

    #[test]
    fn duplicate_computed_style_reports_on_both_inline_and_overflow_paths() {
        let names: Vec<alloc::string::String> =
            (0..40).map(|i| alloc::format!("style.prop_{i}")).collect();
        let run = |uses: Vec<BindingUse<'_>>| {
            let kind = BoxKind {
                text: false,
                button: false,
                button_box: false,
                control: false,
                field: false,
                image: false,
                metadata: false,
            };
            let mut keys = Vec::new();
            BoxStyle::inspect(kind, true, uses.into_iter(), |k| keys.push(k));
            keys
        };
        fn mk(name: &str, computed: bool) -> BindingUse<'_> {
            BindingUse {
                name,
                computed: Some(computed),
                computed_block_offset: false,
                style: None,
                text: false,
                written: true,
            }
        }
        // Inline <=32 path: literal + literal is allowed; any computed duplicate is refused.
        assert!(run(vec![mk(&names[0], false), mk(&names[0], false)]).is_empty());
        assert_eq!(
            run(vec![mk(&names[0], false), mk(&names[0], true)]),
            ["style-binding.duplicate-computed"]
        );
        assert_eq!(
            run(vec![mk(&names[0], true), mk(&names[0], false)]),
            ["style-binding.duplicate-computed"]
        );
        assert_eq!(
            run(vec![mk(&names[0], true), mk(&names[0], true)]),
            ["style-binding.duplicate-computed"]
        );
        // Overflow >32 distinct styles path: still catches duplicate computed both before and after 32.
        let mut many: Vec<_> = names.iter().map(|n| mk(n, false)).collect();
        many.push(mk(&names[0], false));
        many.push(mk(&names[2], true));
        many.push(mk(&names[36], true));
        assert_eq!(
            run(many),
            [
                "style-binding.duplicate-computed",
                "style-binding.duplicate-computed"
            ]
        );
    }
}
