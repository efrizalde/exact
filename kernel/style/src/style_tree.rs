//! Layout-free style and property tree for SSR, development inspection, and
//! style tracing (`exact-kernel`-free, LLP 1230).
//!
//! Stores nodes created from `CreateView` / `SetProp` / `SetStyle` /
//! `SetChildren` / `AttachRoot`, resolves CSS relative lengths (`rem`, `em`,
//! viewport units, text styles, hairlines, length ramps), and answers CSS
//! inheritance (`computed`, `source_of`, `starts`, `says`, `color_scheme_dark`),
//! inline-run queries, and `<select>` choices without linking `exact-kernel`.

use crate::control::{control_kind, is_option_node, option_label, Choice, ControlKind};
use crate::generated::{
    Appearance, BorderStyle, ColorScheme, MetricValue, NodeType, PropId, StyleId, StyleMask,
    StyleProps, TextAlign, WhiteSpace, METRICS, TEXT_STYLES,
};
use crate::props::{PropList, PropValue};
use crate::style::metrics::{self, Column};
use crate::style::relative::{column_index, device_pixel, Unit, MEDIUM};
use crate::style::{ColorValue, Env, LineHeight, RowValue, StyleValue};
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

/// One operation building a [`StyleTree`].
#[derive(Debug, Clone)]
pub enum StyleOp {
    /// Allocate a view node of `node_type`.
    CreateView {
        /// Wire node id.
        id: u32,
        /// Node type.
        node_type: NodeType,
    },
    /// Set one property on `id`.
    SetProp {
        /// Wire node id.
        id: u32,
        /// Property id.
        prop: PropId,
        /// Property value.
        value: PropValue,
    },
    /// Remove an authored property that the committed presentation cleared.
    ClearProp {
        /// Wire node id.
        id: u32,
        /// Property to remove.
        prop: PropId,
    },
    /// Apply a style patch onto `id`.
    SetStyle {
        /// Wire node id.
        id: u32,
        /// Style patch.
        patch: Box<StyleProps>,
    },
    /// Set ordered children for `id`.
    SetChildren {
        /// Wire node id.
        id: u32,
        /// Ordered child wire ids.
        children: Vec<u32>,
    },
    /// Mark `id` as a document root.
    AttachRoot {
        /// Wire node id.
        id: u32,
    },
}

#[derive(Debug, Clone)]
struct StyleNode {
    id: u32,
    node_type: NodeType,
    parent: Option<u32>,
    children: Vec<u32>,
    props: PropList,
    style: StyleProps,
}

/// Layout-free CSS style, inheritance, and property tree.
#[derive(Debug, Clone)]
pub struct StyleTree {
    nodes: Vec<StyleNode>,
    by_id: HashMap<u32, usize>,
    roots: Vec<u32>,
    document_style: StyleProps,
    ios_starts: OnceLock<Vec<StyleProps>>,
    env: Env,
    display_scale: f32,
}

impl Default for StyleTree {
    fn default() -> Self {
        Self::new()
    }
}

static HEADER_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let role = |name| {
        let metric = metrics::named(name).expect("schema header metric");
        let MetricValue::Text(name) = metric.neutral else {
            panic!("schema header role");
        };
        ColorValue::Role(crate::style::roles::role(name).expect("schema header role"))
    };
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-header-ground"));
        rows.text_color = role("-exact-header-color");
    });
    style.border_color_bottom = Some(role("-exact-header-edge-color"));
    for id in [
        StyleId::BackgroundColor,
        StyleId::TextColor,
        StyleId::BorderColorBottom,
    ] {
        style.mask.set(id);
    }
    for (id, name) in [
        (StyleId::BorderWidthBottom, "-exact-header-edge-width"),
        (StyleId::BorderStyleBottom, "-exact-header-edge-style"),
        (StyleId::MinHeight, "-exact-header-min-height"),
        (StyleId::PaddingTop, "-exact-header-padding-block"),
        (StyleId::PaddingBottom, "-exact-header-padding-block"),
        (StyleId::PaddingLeft, "-exact-header-padding-inline"),
        (StyleId::PaddingRight, "-exact-header-padding-inline"),
        (StyleId::PositionType, "-exact-header-position"),
        (StyleId::Top, "-exact-header-top"),
    ] {
        let metric = metrics::named(name).expect("schema header metric");
        let value = metrics::as_written(id, metric.neutral).expect("neutral header row");
        style.set_dynamic(id, &value).expect("schema header value");
    }
    style
});

static TAB_BAR_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let role = |name| ColorValue::Role(crate::style::roles::role(name).expect("schema role"));
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-background"));
        rows.border_width_top = metrics::length_in(
            crate::generated::metric::CONTROL_LINE,
            Column::Neutral,
            1.0,
            1.0,
        )
        .expect("neutral separator width");
        rows.border_style_top = BorderStyle::Solid;
    });
    style.border_color_top = Some(role("-exact-separator"));
    for id in [
        StyleId::BackgroundColor,
        StyleId::BorderWidthTop,
        StyleId::BorderStyleTop,
        StyleId::BorderColorTop,
    ] {
        style.mask.set(id);
    }
    style
});

static SEGMENTED_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let role = |name| ColorValue::Role(crate::style::roles::role(name).expect("schema role"));
    let length = |index| {
        let px = metrics::length_in(index, Column::Neutral, 1.0, 1.0).expect("neutral row");
        StyleValue::Number(px as f64)
    };
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-tertiary-fill"));
    });
    style.mask.set(StyleId::BackgroundColor);
    let padding = length(crate::generated::metric::SEGMENTED_PADDING);
    let radius = length(crate::generated::metric::CONTROL_RADIUS);
    for (id, value) in [
        (StyleId::PaddingTop, &padding),
        (StyleId::PaddingRight, &padding),
        (StyleId::PaddingBottom, &padding),
        (StyleId::PaddingLeft, &padding),
        (StyleId::BorderRadiusTopLeft, &radius),
        (StyleId::BorderRadiusTopRight, &radius),
        (StyleId::BorderRadiusBottomRight, &radius),
        (StyleId::BorderRadiusBottomLeft, &radius),
    ] {
        style
            .set_dynamic(id, value)
            .expect("schema segmented value");
    }
    style
});

static TEXT_STYLE_STARTS: LazyLock<Vec<[StyleProps; 4]>> = LazyLock::new(|| {
    TEXT_STYLES
        .iter()
        .map(|style| {
            std::array::from_fn(|column| {
                let mut rows = StyleProps::default().with_rows(|rows| {
                    rows.font_weight = style.weights[column];
                    rows.line_height =
                        style.leadings[column].map_or(LineHeight::Normal, LineHeight::Number);
                });
                rows.mask.set(StyleId::FontWeight);
                rows.mask.set(StyleId::LineHeight);
                rows
            })
        })
        .collect()
});

static WEB_CONTROL_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut start = StyleProps::default();
    for row in [
        StyleId::TextAlign,
        StyleId::TextIndent,
        StyleId::TextShadow,
        StyleId::TextTransform,
    ] {
        start.mask.set(row);
    }
    start
});

static WEB_BUTTON_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut start = WEB_CONTROL_START.clone();
    start.text_align = TextAlign::Center;
    start.white_space = WhiteSpace::Normal;
    start.mask.set(StyleId::WhiteSpace);
    start
});

static WEB_PROJECTED_BUTTON_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut start = WEB_BUTTON_START.clone();
    start.mask = start.mask.minus(StyleMask::of(StyleId::TextTransform));
    start
});

static NEUTRAL_CONTROL_STARTS: LazyLock<[StyleProps; 3]> = LazyLock::new(|| {
    use crate::generated::metric;
    let number = |index: usize| match METRICS[index].neutral {
        MetricValue::Number(n) => n as f32,
        _ => unreachable!("the neutral look has this row"),
    };
    let mut field = WEB_CONTROL_START.clone();
    field.line_height = LineHeight::Number(number(metric::CONTROL_LINE_HEIGHT));
    field.mask.set(StyleId::LineHeight);
    field.text_color =
        ColorValue::Role(crate::style::roles::role("FieldText").expect("schema role"));
    field.mask.set(StyleId::TextColor);
    let titled = |start: &StyleProps| {
        let mut start = start.clone();
        start.line_height = LineHeight::Normal;
        start.mask.set(StyleId::LineHeight);
        start.mask.set(StyleId::FontVariantLigatures);
        start.mask.set(StyleId::FontVariantNumeric);
        start.font_weight = number(metric::CONTROL_WEIGHT) as u16;
        start.mask.set(StyleId::FontWeight);
        start
    };
    [
        field,
        titled(&WEB_BUTTON_START),
        titled(&WEB_PROJECTED_BUTTON_START),
    ]
});

impl StyleTree {
    /// Create an empty style tree at CSS's default 16 px root font size and 1× display scale.
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            by_id: HashMap::new(),
            roots: Vec::new(),
            document_style: StyleProps::default(),
            ios_starts: OnceLock::new(),
            env: Env::default(),
            display_scale: 1.0,
        }
    }

    /// Apply a batch of [`StyleOp`]s and resolve all relative lengths in parent-before-child order.
    pub fn apply(&mut self, ops: &[StyleOp]) -> Result<(), String> {
        for op in ops {
            match op {
                StyleOp::CreateView { id, node_type } => {
                    if let Some(&idx) = self.by_id.get(id) {
                        let node = &mut self.nodes[idx];
                        node.node_type = *node_type;
                        node.parent = None;
                        node.children.clear();
                        node.props = PropList::new();
                        node.style = StyleProps::default();
                    } else {
                        let idx = self.nodes.len();
                        self.nodes.push(StyleNode {
                            id: *id,
                            node_type: *node_type,
                            parent: None,
                            children: Vec::new(),
                            props: PropList::new(),
                            style: StyleProps::default(),
                        });
                        self.by_id.insert(*id, idx);
                    }
                }
                StyleOp::SetProp { id, prop, .. } | StyleOp::ClearProp { id, prop } => {
                    let idx = *self
                        .by_id
                        .get(id)
                        .ok_or_else(|| format!("unknown style node {id}"))?;
                    if let StyleOp::SetProp { value, .. } = op {
                        self.nodes[idx].props.set(*prop, value.clone());
                    } else {
                        self.nodes[idx].props.remove(*prop);
                    }
                }
                StyleOp::SetStyle { id, patch } => {
                    let idx = *self
                        .by_id
                        .get(id)
                        .ok_or_else(|| format!("unknown style node {id}"))?;
                    self.nodes[idx].style.apply_patch(patch);
                }
                StyleOp::SetChildren { id, children } => {
                    let idx = *self
                        .by_id
                        .get(id)
                        .ok_or_else(|| format!("unknown style node {id}"))?;
                    let old_children = std::mem::take(&mut self.nodes[idx].children);
                    for child in old_children {
                        if let Some(&cidx) = self.by_id.get(&child) {
                            if self.nodes[cidx].parent == Some(*id) {
                                self.nodes[cidx].parent = None;
                            }
                        }
                    }
                    for &child in children {
                        if let Some(&cidx) = self.by_id.get(&child) {
                            self.nodes[cidx].parent = Some(*id);
                        }
                    }
                    self.nodes[idx].children = children.clone();
                }
                StyleOp::AttachRoot { id } => {
                    if !self.by_id.contains_key(id) {
                        return Err(format!("unknown root style node {id}"));
                    }
                    if !self.roots.contains(id) {
                        self.roots.push(*id);
                    }
                }
            }
        }
        self.resolve_relative();
        Ok(())
    }

    /// Set the root font size (`rem` basis, default 16 px) and re-resolve relative rows.
    pub fn set_root_font_size(&mut self, px: f32) -> Result<(), String> {
        if !px.is_finite() || px <= 0.0 {
            return Err("invalid root font size".into());
        }
        self.document_style.font_size = px;
        self.ios_starts.take();
        if px == MEDIUM {
            self.document_style.mask = self
                .document_style
                .mask
                .minus(StyleMask::of(StyleId::FontSize));
        } else {
            self.document_style.mask.set(StyleId::FontSize);
        }
        self.env.root_font_size = px;
        self.resolve_relative();
        Ok(())
    }

    /// Set the display scale (hairline pixel density, default 1.0) and re-resolve relative rows.
    pub fn set_display_scale(&mut self, scale: f32) -> Result<(), String> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err("invalid display scale".into());
        }
        self.display_scale = scale;
        self.resolve_relative();
        Ok(())
    }

    /// Update viewport segment grid dimensions and rectangles.
    pub fn set_segments(
        &mut self,
        cols: u8,
        rows: u8,
        segments: Vec<crate::Rect>,
    ) -> Result<bool, String> {
        let changed =
            self.env.cols != cols || self.env.rows != rows || self.env.segments != segments;
        self.env.cols = cols;
        self.env.rows = rows;
        self.env.segments = segments;
        if changed {
            self.resolve_relative();
        }
        Ok(changed)
    }

    /// Preorder walk of all mounted node handles.
    pub fn preorder_nodes(&self) -> Vec<StyleNodeRef<'_>> {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<u32> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(&idx) = self.by_id.get(&id) else {
                continue;
            };
            if let Some(node) = self.node(id) {
                out.push(node);
            }
            stack.extend(self.nodes[idx].children.iter().rev().copied());
        }
        out
    }

    /// Root view ids in document order.
    pub fn roots(&self) -> Vec<u32> {
        self.roots.clone()
    }

    /// Borrow a node by wire id.
    pub fn node(&self, id: u32) -> Option<StyleNodeRef<'_>> {
        let idx = *self.by_id.get(&id)?;
        let node = &self.nodes[idx];
        Some(StyleNodeRef {
            tree: self,
            idx,
            id: node.id,
            node_type: node.node_type,
            parent: node.parent,
            is_root: self.roots.contains(&node.id),
            props: &node.props,
            style: &node.style,
        })
    }

    /// Alias for [`Self::node`] matching the `node_by_key` inspection signature.
    pub fn node_by_key(&self, id: u32) -> Option<StyleNodeRef<'_>> {
        self.node(id)
    }

    /// Current environment used for resolving relative units and insets.
    pub fn env(&self) -> Env {
        self.env.clone()
    }

    /// Environment populated with root local insets for resolving box lengths.
    pub fn env_with_root_insets(&self) -> Env {
        let base = self.env.clone();
        if base.local.is_some() {
            return base;
        }
        let insets = crate::Edge::ALL.map(|edge| base.root_inset(edge));
        Env {
            local: Some(insets),
            ..base
        }
    }

    /// Update the environment used for resolving relative units and insets.
    pub fn set_env(&mut self, env: Env) {
        self.env = env;
        self.resolve_relative();
    }

    /// Find all node ids with `id == elem_id` in preorder.
    pub fn find_by_id(&self, elem_id: &str) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack: Vec<u32> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(&idx) = self.by_id.get(&id) else {
                continue;
            };
            let n = &self.nodes[idx];
            if n.props.str(PropId::Id) == Some(elem_id) {
                out.push(id);
            }
            stack.extend(n.children.iter().rev().copied());
        }
        out
    }

    /// Find all node ids with `testId == test_id` in preorder.
    pub fn find_by_test_id(&self, test_id: &str) -> Vec<u32> {
        let mut out = Vec::new();
        let mut stack: Vec<u32> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(&idx) = self.by_id.get(&id) else {
                continue;
            };
            let n = &self.nodes[idx];
            if n.props.str(PropId::TestId) == Some(test_id) {
                out.push(id);
            }
            stack.extend(n.children.iter().rev().copied());
        }
        out
    }

    /// First node id with `testId == test_id` in preorder.
    pub fn find_first_by_test_id(&self, test_id: &str) -> Option<u32> {
        self.find_by_test_id(test_id).into_iter().next()
    }

    /// All `<option>` choices of a `<select>` node in tree order.
    pub fn select_choices(&self, view: u32) -> Vec<Choice> {
        let Some(&idx) = self.by_id.get(&view) else {
            return Vec::new();
        };
        let n = &self.nodes[idx];
        if control_kind(n.node_type, &n.props) != Some(ControlKind::Select) {
            return Vec::new();
        }
        let mut choices = Vec::new();
        for &child in &n.children {
            let Some(&cidx) = self.by_id.get(&child) else {
                continue;
            };
            let cn = &self.nodes[cidx];
            if !is_option_node(cn.node_type, &cn.props) {
                continue;
            }
            let raw_text = cn.props.str(PropId::Text).unwrap_or("");
            let label = option_label(raw_text);
            let value = cn
                .props
                .str(PropId::Value)
                .map(str::to_owned)
                .unwrap_or_else(|| label.clone());
            let disabled = cn.props.bool(PropId::Disabled).unwrap_or(false);
            choices.push(Choice {
                view: child,
                value,
                label,
                disabled,
            });
        }
        choices
    }

    /// The chosen `<option>` of a `<select>` node, matching HTML `<select>` selection rules.
    pub fn select_chosen(&self, view: u32) -> Option<Choice> {
        let idx = *self.by_id.get(&view)?;
        let n = &self.nodes[idx];
        let choices = self.select_choices(view);
        if choices.is_empty() {
            return None;
        }
        if let Some(val) = n.props.str(PropId::Value) {
            if let Some(found) = choices.iter().find(|c| c.value == val) {
                return Some(found.clone());
            }
        }
        choices
            .iter()
            .find(|c| !c.disabled)
            .cloned()
            .or_else(|| choices.into_iter().next())
    }

    fn resolve_relative(&mut self) {
        let device = device_pixel(self.display_scale);
        let root_font = self.document_style.font_size;
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<u32> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(&idx) = self.by_id.get(&id) else {
                continue;
            };
            order.push(idx);
            stack.extend(self.nodes[idx].children.iter().rev().copied());
        }
        for idx in order {
            if self.nodes[idx].style.relative.is_empty() {
                continue;
            }
            let parent_font = self.nodes[idx]
                .parent
                .and_then(|pid| self.by_id.get(&pid).copied())
                .map_or(root_font, |pidx| {
                    self.computed_source(pidx, StyleId::FontSize).font_size
                });
            let relative: Vec<_> = self.nodes[idx].style.relative.iter().collect();
            let mut next = self.nodes[idx].style.clone();
            let mut font = self.computed_source(idx, StyleId::FontSize).font_size;
            for (id, unit, n) in &relative {
                if *id == StyleId::FontSize {
                    let px = unit.px(*n, root_font, parent_font, device, &self.env);
                    next.set_resolved(*id, px);
                }
            }
            if next.mask.has(StyleId::FontSize) {
                font = next.font_size;
            }
            for (id, unit, n) in relative {
                if id != StyleId::FontSize {
                    let px = unit.px(n, root_font, font, device, &self.env);
                    next.set_resolved(id, px);
                }
            }
            self.nodes[idx].style = next;
        }
    }

    fn parent_idx(&self, idx: usize) -> Option<usize> {
        self.nodes[idx]
            .parent
            .and_then(|pid| self.by_id.get(&pid).copied())
    }

    fn is_neutral_header(&self, idx: usize) -> bool {
        metrics::column() == Column::Neutral
            && self.nodes[idx].props.str(PropId::SemanticTag) == Some("header")
            && self
                .parent_idx(idx)
                .is_some_and(|p| self.nodes[p].props.get(PropId::NavigationKey).is_some())
    }

    fn is_neutral_tab_bar(&self, idx: usize) -> bool {
        metrics::column() == Column::Neutral
            && self.nodes[idx].props.str(PropId::AccessibilityRole) == Some("tablist")
            && self.nodes[idx].children.iter().any(|child| {
                self.by_id.get(child).is_some_and(|&cidx| {
                    let props = &self.nodes[cidx].props;
                    props.str(PropId::AccessibilityRole) == Some("tab")
                        && props.get(PropId::AccessibilityControls).is_some()
                })
            })
    }

    fn is_neutral_segmented(&self, idx: usize) -> bool {
        if metrics::column() != Column::Neutral {
            return false;
        }
        let n = &self.nodes[idx];
        n.props.str(PropId::AccessibilityRole) == Some("radiogroup")
            && !n.children.is_empty()
            && n.children.iter().all(|child| {
                self.by_id.get(child).is_some_and(|&cidx| {
                    control_kind(self.nodes[cidx].node_type, &self.nodes[cidx].props)
                        == Some(ControlKind::Radio)
                })
            })
    }

    fn named_text_style(&self, idx: usize) -> Option<(u8, bool)> {
        let own = &self.nodes[idx].style;
        if !own.mask.has(StyleId::FontSize) {
            return None;
        }
        match own.relative.get(StyleId::FontSize) {
            Some((Unit::TextStyle(id), _)) => Some((
                id,
                self.nodes[idx].props.bool(PropId::FontShorthand) == Some(true),
            )),
            _ => None,
        }
    }

    fn text_style_start(&self, idx: usize, shorthand: bool) -> Option<&StyleProps> {
        let (id, own) = self.named_text_style(idx)?;
        if own != shorthand {
            return None;
        }
        self.text_style_rows(id, metrics::column())
    }

    fn text_style_rows(&self, id: u8, column: Column) -> Option<&StyleProps> {
        let k = column_index(column);
        if column != Column::Ios {
            return Some(&TEXT_STYLE_STARTS.get(usize::from(id))?[k]);
        }
        let starts = self.ios_starts.get_or_init(|| {
            TEXT_STYLE_STARTS
                .iter()
                .enumerate()
                .map(|(index, styles)| {
                    let mut style = styles[k].clone();
                    style.line_height = crate::style::relative::text_style_leading(
                        index as u8,
                        column,
                        self.document_style.font_size,
                    );
                    style
                })
                .collect()
        });
        starts.get(usize::from(id))
    }

    fn bare_text_style(&self, idx: usize, id: StyleId) -> Option<(usize, &StyleProps)> {
        let mut cur = Some(idx);
        while let Some(s) = cur {
            if let Some(rows) = self.text_style_start(s, false) {
                if rows.mask.has(id) && !self.nodes[s].style.written.has(id) {
                    return Some((s, rows));
                }
            }
            cur = self.parent_idx(s);
        }
        None
    }

    fn control_text_start(&self, idx: usize) -> Option<&'static StyleProps> {
        let n = &self.nodes[idx];
        let is_field = n.node_type == NodeType::TextInput && n.style.appearance != Appearance::None;
        let is_button = control_kind(n.node_type, &n.props) == Some(ControlKind::Button);
        if !is_field && !is_button {
            return None;
        }
        let kind = if is_button {
            if matches!(
                n.props.str(PropId::AccessibilityRole),
                Some("tab" | "menuitem" | "menuitemcheckbox" | "menuitemradio")
            ) {
                2
            } else {
                1
            }
        } else {
            0
        };
        Some(if metrics::column() == Column::Neutral {
            &NEUTRAL_CONTROL_STARTS[kind]
        } else {
            [
                &*WEB_CONTROL_START,
                &*WEB_BUTTON_START,
                &*WEB_PROJECTED_BUTTON_START,
            ][kind]
        })
    }

    fn style_starts(&self, idx: usize) -> impl Iterator<Item = &StyleProps> {
        [
            self.is_neutral_header(idx).then(|| &*HEADER_START),
            self.is_neutral_tab_bar(idx).then(|| &*TAB_BAR_START),
            self.is_neutral_segmented(idx).then(|| &*SEGMENTED_START),
            self.text_style_start(idx, true),
            self.control_text_start(idx),
        ]
        .into_iter()
        .flatten()
    }

    fn inherited_source(&self, idx: usize, id: StyleId) -> Option<usize> {
        let mut cur = Some(idx);
        while let Some(s) = cur {
            let own = &self.nodes[s].style;
            if own.mask.has(id) {
                return Some(s);
            }
            if self
                .style_starts(s)
                .any(|start| start.mask.has(id) && !own.written.has(id))
            {
                return None;
            }
            if !id.inherited() {
                return None;
            }
            cur = self.parent_idx(s);
        }
        None
    }

    fn computed_source(&self, idx: usize, id: StyleId) -> &StyleProps {
        let mut cur = Some(idx);
        while let Some(s) = cur {
            let own = &self.nodes[s].style;
            if own.mask.has(id) {
                return own;
            }
            if let Some(start) = self
                .style_starts(s)
                .find(|start| start.mask.has(id) && !own.written.has(id))
            {
                return start;
            }
            if !id.inherited() {
                return own;
            }
            cur = self.parent_idx(s);
        }
        if let Some((_, style)) = self.bare_text_style(idx, id) {
            return style;
        }
        if self.document_style.mask.has(id) {
            return &self.document_style;
        }
        &self.nodes[idx].style
    }

    fn says(&self, idx: usize, id: StyleId) -> bool {
        let mut cur = Some(idx);
        while let Some(s) = cur {
            let own = &self.nodes[s].style;
            if own.written.has(id) {
                return true;
            }
            if own.mask.has(id) || !id.inherited() || self.style_starts(s).any(|t| t.mask.has(id)) {
                return false;
            }
            cur = self.parent_idx(s);
        }
        false
    }
}

/// Borrowed read-only handle to a node inside a [`StyleTree`].
#[derive(Debug, Clone, Copy)]
pub struct StyleNodeRef<'a> {
    tree: &'a StyleTree,
    idx: usize,
    /// Wire node id.
    pub id: u32,
    /// Node type.
    pub node_type: NodeType,
    /// Parent wire node id, if attached under a parent.
    pub parent: Option<u32>,
    /// Whether this node is attached as a document root.
    pub is_root: bool,
    /// Authored properties.
    pub props: &'a PropList,
    /// Authored and resolved own style rows.
    pub style: &'a StyleProps,
}

impl<'a> StyleNodeRef<'a> {
    /// Ordered child wire ids.
    pub fn children(&self) -> Vec<u32> {
        self.tree.nodes[self.idx].children.clone()
    }

    /// Borrowed child node handles in document order.
    pub fn child_nodes(
        &self,
    ) -> impl ExactSizeIterator<Item = StyleNodeRef<'a>> + DoubleEndedIterator + 'a {
        let tree = self.tree;
        self.tree.nodes[self.idx]
            .children
            .iter()
            .map(move |&cid| tree.node(cid).expect("child node exists"))
    }

    /// The node id supplying computed style row `id`, or `None` for initial/platform defaults.
    pub fn source_of(&self, id: StyleId) -> Option<u32> {
        self.tree
            .inherited_source(self.idx, id)
            .map(|s| self.tree.nodes[s].id)
    }

    /// Whether a platform start stops inherited row `id` at this node.
    pub fn starts(&self, id: StyleId) -> bool {
        !self.style.written.has(id)
            && self
                .tree
                .style_starts(self.idx)
                .any(|start| start.mask.has(id))
    }

    /// Whether an author declaration chooses row `id` at or above this node.
    pub fn says(&self, id: StyleId) -> bool {
        self.tree.says(self.idx, id)
    }

    /// Computed value of style row `id` under CSS inheritance and platform starts.
    pub fn computed(&self, id: StyleId) -> RowValue<'a> {
        self.tree.computed_source(self.idx, id).get(id)
    }

    /// Read computed row `id` directly from its supplying [`StyleProps`].
    pub fn computed_row<T>(&self, id: StyleId, read: impl FnOnce(&StyleProps) -> T) -> T {
        read(self.tree.computed_source(self.idx, id))
    }

    /// Computed `color-scheme`: `None` for `normal`, `Some(false)` for `light`, `Some(true)` for `dark`.
    pub fn color_scheme_dark(&self) -> Option<bool> {
        match self.computed_row(StyleId::ColorScheme, |s| s.color_scheme) {
            ColorScheme::Normal => None,
            ColorScheme::Light => Some(false),
            ColorScheme::Dark => Some(true),
        }
    }

    /// Compute a full `StyleProps` for the rows requested in `rows` under CSS inheritance.
    pub fn computed_style(&self, rows: StyleMask) -> StyleProps {
        let mut out = self.style.clone();
        for id in StyleMask::INHERITED.iter() {
            if !rows.has(id) || out.mask.has(id) {
                continue;
            }
            let src = self.tree.computed_source(self.idx, id);
            if src.mask.has(id) {
                out.copy_rows(src, StyleMask::of(id));
            }
        }
        out
    }

    /// Computed `color` (`StyleId::TextColor`).
    pub fn text_color(&self) -> ColorValue {
        match self.computed(StyleId::TextColor) {
            RowValue::ColorValue(c) => c,
            _ => unreachable!("text_color is a colour row"),
        }
    }

    /// Whether this `Text` node is an inline run owned by a `Text` parent.
    pub fn is_inline_run(&self) -> bool {
        self.node_type == NodeType::Text
            && self
                .tree
                .parent_idx(self.idx)
                .is_some_and(|p| self.tree.nodes[p].node_type == NodeType::Text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uikit_text_style_rows_belong_to_the_tree_and_track_root_size() {
        let id = crate::style::relative::text_style("-exact-body").unwrap();
        let leading =
            |tree: &StyleTree, column| tree.text_style_rows(id, column).unwrap().line_height;
        let mut a = StyleTree::new();
        let mut b = StyleTree::new();
        a.set_root_font_size(17.).unwrap();
        b.set_root_font_size(23.).unwrap();
        assert_eq!(leading(&a, Column::Ios), LineHeight::Number(22. / 17.));
        assert_eq!(leading(&b, Column::Ios), LineHeight::Number(29. / 23.));
        a.set_root_font_size(28.).unwrap();
        assert_eq!(leading(&a, Column::Ios), LineHeight::Number(34. / 28.));
        assert_eq!(leading(&b, Column::Ios), LineHeight::Number(29. / 23.));
        assert_eq!(leading(&a, Column::Web), LineHeight::Normal);
        assert_eq!(leading(&a, Column::Mac), leading(&b, Column::Mac));
    }

    #[test]
    fn calculated_font_sizes_follow_the_viewport_root_and_parent() {
        let mut parent = StyleProps::default();
        parent
            .set_dynamic(
                StyleId::FontSize,
                &StyleValue::Text("min(1rem, clamp(12px, 3vw, 22px))".into()),
            )
            .unwrap();
        let mut child = StyleProps::default();
        child
            .set_dynamic(
                StyleId::FontSize,
                &StyleValue::Text("calc(50% - 7px)".into()),
            )
            .unwrap();
        let mut tree = StyleTree::new();
        tree.apply(&[
            StyleOp::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            StyleOp::CreateView {
                id: 2,
                node_type: NodeType::Text,
            },
            StyleOp::SetStyle {
                id: 1,
                patch: Box::new(parent),
            },
            StyleOp::SetStyle {
                id: 2,
                patch: Box::new(child),
            },
            StyleOp::SetChildren {
                id: 1,
                children: vec![2],
            },
            StyleOp::AttachRoot { id: 1 },
        ])
        .unwrap();
        for (root, width, parent, child) in [
            (16., 320., 12., 0.),
            (16., 500., 15., 0.5),
            (16., 1000., 16., 1.),
            (32., 1000., 22., 4.),
        ] {
            tree.set_root_font_size(root).unwrap();
            tree.set_env(Env {
                viewport_width: width,
                ..Default::default()
            });
            assert_eq!(tree.node(1).unwrap().style.font_size, parent);
            assert_eq!(tree.node(2).unwrap().style.font_size, child);
        }
    }

    #[test]
    fn style_tree_resolves_inheritance_rem_em_and_select_choices() {
        let mut root_style = StyleProps::default();
        root_style
            .set_dynamic(StyleId::FontSize, &StyleValue::Text("1.5rem".into()))
            .unwrap();
        root_style
            .set_dynamic(StyleId::TextColor, &StyleValue::Text("#112233".into()))
            .unwrap();
        let mut child_style = StyleProps::default();
        child_style
            .set_dynamic(StyleId::PaddingTop, &StyleValue::Text("2em".into()))
            .unwrap();

        let mut tree = StyleTree::new();
        tree.apply(&[
            StyleOp::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            StyleOp::SetStyle {
                id: 1,
                patch: Box::new(root_style),
            },
            StyleOp::CreateView {
                id: 2,
                node_type: NodeType::Text,
            },
            StyleOp::SetStyle {
                id: 2,
                patch: Box::new(child_style),
            },
            StyleOp::SetProp {
                id: 2,
                prop: PropId::TestId,
                value: "child".into(),
            },
            StyleOp::CreateView {
                id: 3,
                node_type: NodeType::Text,
            },
            StyleOp::SetChildren {
                id: 2,
                children: vec![3],
            },
            StyleOp::SetChildren {
                id: 1,
                children: vec![2],
            },
            StyleOp::AttachRoot { id: 1 },
        ])
        .unwrap();

        let root = tree.node(1).unwrap();
        assert_eq!(root.style.font_size, 24.0);
        let child = tree.node(2).unwrap();
        assert_eq!(child.source_of(StyleId::TextColor), Some(1));
        assert_eq!(child.style.padding_top, crate::Dimension::Points(48.0));
        assert!(!child.is_inline_run());
        assert!(tree.node(3).unwrap().is_inline_run());
        assert_eq!(tree.find_first_by_test_id("child"), Some(2));
    }
}
