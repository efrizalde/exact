mod margins;

use crate::{
    document::{js_space, Document, DomNode},
    model::{display_name, Case, LaidOut},
    mutations::{ElementRef, ScriptAction},
};
use exact_layout::*;
use regex::Regex;
use std::{collections::HashMap, rc::Rc, sync::LazyLock};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    OffsetSize(usize),
    Offset(usize),
    Client(usize),
    Scroll,
    Bounds(usize),
    Total(usize),
    Display,
    Padding(usize),
    Margin(usize),
}

const ATTRIBUTES: [(&str, Metric); 21] = {
    use Metric::*;
    [
        ("data-expected-width", OffsetSize(0)),
        ("data-expected-height", OffsetSize(1)),
        ("data-offset-x", Offset(0)),
        ("data-offset-y", Offset(1)),
        ("data-expected-client-width", Client(0)),
        ("data-expected-client-height", Client(1)),
        ("data-expected-scroll-width", Scroll),
        ("data-expected-scroll-height", Scroll),
        ("data-expected-bounding-client-rect-width", Bounds(0)),
        ("data-expected-bounding-client-rect-height", Bounds(1)),
        ("data-total-x", Total(0)),
        ("data-total-y", Total(1)),
        ("data-expected-display", Display),
        ("data-expected-padding-top", Padding(0)),
        ("data-expected-padding-bottom", Padding(2)),
        ("data-expected-padding-left", Padding(3)),
        ("data-expected-padding-right", Padding(1)),
        ("data-expected-margin-top", Margin(0)),
        ("data-expected-margin-bottom", Margin(2)),
        ("data-expected-margin-left", Margin(3)),
        ("data-expected-margin-right", Margin(1)),
    ]
};

enum Expected {
    Number(f64),
    Text(String),
}
struct Assertion {
    attribute: &'static str,
    metric: Metric,
    value: Expected,
}

pub struct Checks {
    by_element: Vec<(usize, Vec<Assertion>)>,
}

pub fn may_check_offset(doc: &Document<'_>, include: impl Fn(usize) -> bool) -> bool {
    // Scripts can change both the visited elements and their expectations.
    if !doc.actions.is_empty() {
        return (0..doc.elements.len()).any(include);
    }
    doc.checked.iter().flatten().any(|&i| {
        include(i)
            && ATTRIBUTES.iter().any(|&(name, metric)| {
                matches!(metric, Metric::Offset(_) | Metric::Total(_))
                    && doc.elements[i]
                        .attrs
                        .get(name)
                        .is_some_and(|v| !v.is_empty())
            })
    })
}

pub fn only_item_offsets(doc: &Document<'_>, accepts: impl Fn(usize, usize) -> bool) -> bool {
    doc.actions.is_empty()
        && doc.checked.iter().flatten().all(|&i| {
            let node = &doc.elements[i];
            ATTRIBUTES.iter().all(|&(name, metric)| {
                !node.attrs.contains_key(name)
                    || matches!(metric, Metric::Offset(axis) if node.parent.is_some_and(|p| accepts(p, axis)))
            })
        })
}

pub fn only_float_sizes(doc: &Document<'_>, body: usize, floated: impl Fn(usize) -> bool) -> bool {
    only_local_geometry(
        doc,
        |index| {
            std::iter::once(index)
                .chain(doc.ancestors(index))
                .any(|i| doc.elements[i].parent == Some(body) && floated(i))
        },
        |_| false,
    )
}

// The size predicate covers only the border box. CSSOM View §6 gives
// client sizes separate rules for inline boxes and scrollbars.
fn local_metric(metric: Metric, size: impl Fn(usize) -> bool, offset: impl Fn() -> bool) -> bool {
    match metric {
        Metric::OffsetSize(axis) | Metric::Bounds(axis) => size(axis),
        Metric::Offset(_) => offset(),
        _ => false,
    }
}

fn local_metrics(node: &DomNode, size: impl Fn(usize) -> bool, offset: impl Fn() -> bool) -> bool {
    ATTRIBUTES.iter().all(|&(name, metric)| {
        !node.attrs.contains_key(name) || local_metric(metric, &size, &offset)
    })
}

pub fn only_local_geometry(
    doc: &Document<'_>,
    local_size: impl Fn(usize) -> bool,
    local_parent: impl Fn(usize) -> bool,
) -> bool {
    let local = |i: usize| {
        let node = &doc.elements[i];
        local_metrics(
            node,
            |_| local_size(i),
            || node.parent.is_some_and(&local_parent),
        )
    };
    if doc.actions.is_empty() {
        doc.checked.iter().flatten().copied().all(local)
    } else {
        // Scripted visits are collected during replay. Check every possible
        // target up front and require the expectations to stay unchanged.
        !doc.actions.iter().any(|action| {
            matches!(
                action,
                ScriptAction::SetDataAttr { .. } | ScriptAction::SetViewportSize { .. }
            )
        }) && (0..doc.elements.len()).all(local)
    }
}

pub fn only_subtree_geometry(
    doc: &Document<'_>,
    local_size: impl Fn(usize, usize) -> bool,
    offset_parent: impl Fn(usize) -> bool,
) -> bool {
    let offset = |i| doc.ancestors(i).any(&offset_parent);
    doc.elements
        .iter()
        .enumerate()
        .all(|(i, node)| local_metrics(node, |axis| local_size(i, axis), || offset(i)))
        && doc.actions.iter().all(|action| match action {
            ScriptAction::SetDataAttr {
                target: ElementRef::Index(i),
                attr,
                ..
            } => ATTRIBUTES.iter().any(|&(name, metric)| {
                name == attr && local_metric(metric, |axis| local_size(*i, axis), || offset(*i))
            }),
            ScriptAction::SetDataAttr { .. } => false,
            ScriptAction::SetViewportSize { target, axis, .. } => {
                target.resolve(doc).is_some_and(|i| local_size(i, *axis))
            }
            _ => true,
        })
}

pub fn only_item_edges(doc: &Document<'_>, grid: usize) -> bool {
    doc.elements.iter().all(|node| {
        ATTRIBUTES.iter().all(|&(name, metric)| {
            !node.attrs.contains_key(name)
                || (node.parent == Some(grid)
                    && matches!(metric, Metric::Margin(_) | Metric::Padding(_)))
        })
    })
}

pub fn checked_size_axis(
    doc: &Document<'_>,
    body: usize,
    local_offset: impl Fn(usize) -> bool,
) -> Option<usize> {
    let mut axis = None;
    for (i, node) in doc.elements.iter().enumerate() {
        for &(name, metric) in &ATTRIBUTES {
            if !node.attrs.contains_key(name) {
                continue;
            }
            let current = match metric {
                Metric::OffsetSize(a) | Metric::Bounds(a) => a,
                Metric::Offset(0) if local_offset(i) => 0,
                Metric::Client(1) if node.parent == Some(body) => 1,
                _ => return None,
            };
            if i <= body || axis.is_some_and(|previous| previous != current) {
                return None;
            }
            axis = Some(current);
        }
    }
    axis
}

pub fn only_table_widths(doc: &Document<'_>) -> bool {
    doc.actions.is_empty()
        && doc.checked.iter().flatten().all(|&i| {
            let node = &doc.elements[i];
            ATTRIBUTES.iter().all(|&(name, metric)| {
                !node.attrs.contains_key(name)
                    || (matches!(node.name.as_str(), "table" | "tbody" | "tr" | "td")
                        && matches!(metric, Metric::OffsetSize(0) | Metric::Bounds(0)))
            })
        })
}

pub fn only_local_client_sizes(doc: &Document<'_>, body: usize) -> bool {
    doc.elements.iter().enumerate().all(|(i, node)| {
        ATTRIBUTES.iter().all(|&(name, metric)| {
            !node.attrs.contains_key(name)
                || (i > body && matches!(metric, Metric::Client(0)))
                || (i > body && node.parent != Some(body) && matches!(metric, Metric::Client(1)))
        })
    })
}

#[derive(Clone, Debug)]
pub struct Difference {
    pub element: String,
    pub attribute: &'static str,
    pub expected: String,
    pub got: String,
}

#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub harness_tests: usize,
    pub calls: usize,
    pub elements: usize,
    pub expectations: usize,
    pub difference: Option<Difference>,
}

fn raw_sides(sides: LayoutSides) -> [f64; 4] {
    [sides.top, sides.right, sides.bottom, sides.left].map(LayoutUnit::to_f64)
}

fn js_number(value: &str) -> f64 {
    static DECIMAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[+-]?(?:Infinity|(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)$").unwrap()
    });
    let value = value.trim_matches(js_space);
    if value.is_empty() {
        return 0.;
    }
    let radix = match value.as_bytes().get(..2) {
        Some(b"0x" | b"0X") => Some(16),
        Some(b"0o" | b"0O") => Some(8),
        Some(b"0b" | b"0B") => Some(2),
        _ => None,
    };
    if let Some(radix) = radix {
        let digits = &value[2..];
        if !digits.is_empty() {
            // Above the exact integer range every representable layout value fails.
            return digits
                .chars()
                .try_fold(0., |n, c| {
                    Some(n * f64::from(radix) + f64::from(c.to_digit(radix)?))
                })
                .unwrap_or(f64::NAN);
        }
        return f64::NAN;
    }
    if DECIMAL.is_match(value) {
        value.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

fn px_string(value: f32) -> String {
    if value == 0. {
        "0".into()
    } else {
        value.to_string()
    }
}

pub(crate) fn integer_px(value: LengthValue) -> bool {
    matches!(value, LengthValue::Px(value) if value.fract() == 0.)
}

impl Checks {
    pub fn new(doc: &Document<'_>, case: &Case) -> Result<Self, String> {
        let empty = std::collections::BTreeMap::new();
        Self::from_visits_with_overrides(
            doc,
            case.tree(),
            &case.nodes,
            &case.hidden,
            &doc.checked,
            &empty,
        )
    }

    pub fn from_visits_with_overrides(
        doc: &Document<'_>,
        tree: &SimpleTree,
        nodes: &[NodeKey],
        hidden: &[bool],
        visit_lists: &[Vec<usize>],
        attr_overrides: &std::collections::BTreeMap<
            usize,
            std::collections::BTreeMap<String, String>,
        >,
    ) -> Result<Self, String> {
        let mut by_element = Vec::new();
        for visits in visit_lists {
            let before = by_element.len();
            Self::visit(
                doc,
                tree,
                nodes,
                hidden,
                visits,
                attr_overrides,
                &mut by_element,
            )?;
            // The checker's subtest for this target asserts nothing.
            if by_element.len() == before {
                return Err("unchecked target".into());
            }
        }
        if by_element.is_empty() {
            return Err("no checked expectations".into());
        }
        Ok(Self { by_element })
    }

    fn visit(
        doc: &Document<'_>,
        tree: &SimpleTree,
        nodes: &[NodeKey],
        hidden: &[bool],
        visits: &[usize],
        attr_overrides: &std::collections::BTreeMap<
            usize,
            std::collections::BTreeMap<String, String>,
        >,
        by_element: &mut Vec<(usize, Vec<Assertion>)>,
    ) -> Result<(), String> {
        for &index in visits {
            let node = &doc.elements[index];
            let overrides = attr_overrides.get(&index);
            for name in node
                .attrs
                .keys()
                .chain(overrides.into_iter().flat_map(|m| m.keys()))
                .filter(|name| name.starts_with("data-"))
            {
                if !name.starts_with("data-test")
                    && name != "data-anchor-polyfill"
                    && !ATTRIBUTES.iter().any(|(key, _)| key == name)
                {
                    return Err(format!("expectation {name}"));
                }
            }
            let style = tree.style(nodes[index]);
            let mut assertions = Vec::new();
            let serializable_edge = |value: LengthValue| {
                integer_px(value)
                    || (value.is_percentage()
                        && !hidden[index]
                        && matches!(style.position, Position::Static | Position::Relative)
                        && node.parent.is_some_and(|p| {
                            matches!(
                                tree.style(nodes[p]).display,
                                Display::Grid | Display::InlineGrid
                            )
                        }))
            };
            for (attribute, metric) in ATTRIBUTES {
                let raw = overrides
                    .and_then(|m| m.get(attribute))
                    .or_else(|| node.attrs.get(attribute))
                    .filter(|value| !value.is_empty());
                let Some(value) = raw else {
                    continue;
                };
                let value = match metric {
                    Metric::Display | Metric::Padding(_) | Metric::Margin(_) => {
                        Expected::Text(value.clone())
                    }
                    _ => Expected::Number(js_number(value)),
                };
                if style.display == Display::Inline
                    && !style.leaf_sizing.is_replaced()
                    && !hidden[index]
                    && !matches!(metric, Metric::Display | Metric::Client(_))
                {
                    return Err("inline CSSOM geometry".into());
                }
                if let Metric::Margin(side) = metric {
                    let margin = style.margin[side];
                    let automatic = margin == LengthValue::Auto && !hidden[index];
                    if !automatic && !serializable_edge(margin) {
                        return Err("margin serialization".into());
                    }
                }
                if matches!(metric, Metric::Padding(side) if !serializable_edge(style.padding[side]))
                {
                    return Err("padding serialization".into());
                }
                if matches!(metric, Metric::Scroll) && (!hidden[index] || index == 0) {
                    return Err("scrolling area".into());
                }
                if matches!(metric, Metric::Offset(_) | Metric::Total(_))
                    && doc.ancestors(index).any(|parent| {
                        let s = tree.style(nodes[parent]);
                        s.display == Display::Inline && s.position != Position::Static
                    })
                {
                    return Err("inline offset parent".into());
                }
                assertions.push(Assertion {
                    attribute,
                    metric,
                    value,
                });
            }
            if !assertions.is_empty() {
                by_element.push((index, assertions));
            }
        }
        Ok(())
    }

    pub fn compare(
        &self,
        doc: &Document<'_>,
        nodes: &[NodeKey],
        hidden: &[bool],
        rtl: bool,
        laid: &LaidOut,
        select: impl Fn(&str) -> bool,
    ) -> Result<Reading, String> {
        let mut frames = frames(laid);
        // A baseline at least one em below the top clears the default
        // serif ascent. Its descent can still change the row's height
        // and the position of every later line.
        for &i in &laid.unverified_rows {
            let key = nodes[i];
            let em = crate::parity::unit(laid.job.tree().text_style(key).font.size);
            let lines = frames
                .get(&key)
                .and_then(|f| f.fragment.lines)
                .ok_or("font")?;
            if !local_metrics(&doc.elements[i], |axis| axis == 0, || true)
                || !laid
                    .job
                    .arena()
                    .with_lines(lines, |rows| matches!(rows, [row] if row.baseline >= em))
            {
                return Err("font".into());
            }
        }
        if unsupported_overflow(laid, &frames, rtl) {
            return Err("scrollbar geometry".into());
        }
        project_sticky(laid, &mut frames)?;
        let mut reading = Reading {
            harness_tests: doc.harness_tests,
            calls: doc.calls,
            ..Reading::default()
        };
        for (index, checks) in &self.by_element {
            let index = *index;
            let mut count_element = false;
            for check in checks.iter().filter(|check| select(check.attribute)) {
                let actual = observe(doc, nodes, hidden, laid, &frames, index, check.metric)?;
                count_element = true;
                reading.expectations += 1;
                let (equal, expected) = match &check.value {
                    Expected::Number(expected) => (
                        matches!(actual, Actual::Number(number) if number == *expected || (number - *expected).abs() < 1.),
                        expected.to_string(),
                    ),
                    Expected::Text(expected) => (
                        matches!(&actual, Actual::Text(text) if text == expected),
                        expected.clone(),
                    ),
                };
                if !equal && reading.difference.is_none() {
                    let node = &doc.elements[index];
                    let element = node
                        .attrs
                        .get("id")
                        .filter(|id| !id.is_empty())
                        .map_or_else(
                            || format!("{}[{index}]", node.name),
                            |id| format!("{}#{id}[{index}]", node.name),
                        );
                    reading.difference = Some(Difference {
                        element,
                        attribute: check.attribute,
                        expected,
                        got: actual.string(),
                    });
                }
            }
            reading.elements += usize::from(count_element);
        }
        Ok(reading)
    }
}

struct BoxGeometry {
    fragment: Rc<Fragment>,
    origin: [f64; 2],
    parent: Option<NodeKey>,
    offset_in_parent: [LayoutUnit; 2],
    inside_scrollport: bool,
    sticky: LayoutPoint,
}

fn frames(laid: &LaidOut) -> HashMap<NodeKey, BoxGeometry> {
    let mut frames = HashMap::new();
    let mut stack = vec![(laid.root, [0., 0.], None, [LayoutUnit::ZERO; 2], false)];
    while let Some((id, origin, parent, offset_in_parent, inside_scrollport)) = stack.pop() {
        let fragment = laid.job.arena().get(id);
        stack.extend(fragment.children.iter().map(|child| {
            (
                laid.job.published_child(child.fragment),
                [
                    origin[0] + child.offset.x.to_f64(),
                    origin[1] + child.offset.y.to_f64(),
                ],
                Some(fragment.node),
                [child.offset.x, child.offset.y],
                inside_scrollport || fragment.scroll.is_some(),
            )
        }));
        frames.insert(
            fragment.node,
            BoxGeometry {
                fragment,
                origin,
                parent,
                offset_in_parent,
                inside_scrollport,
                sticky: LayoutPoint::default(),
            },
        );
    }
    frames
}

fn project_sticky(
    laid: &LaidOut,
    frames: &mut HashMap<NodeKey, BoxGeometry>,
) -> Result<(), String> {
    let job = &laid.job;
    if !frames
        .keys()
        .any(|&key| job.tree().style(key).position == Position::Sticky)
    {
        return Ok(());
    }
    let [width, height] = crate::VIEWPORT.map(crate::parity::unit);
    let constraints = job
        .sticky_constraints(LayoutSize { width, height }, LayoutPoint::default())
        .map_err(|reason| match reason {
            LayoutRefusal::UnlinkedSolver(name) => name.to_owned(),
            other => format!("sticky projection {other:?}"),
        })?;
    for (key, constraint) in constraints {
        // Percentage margins use the containing block's inline size.
        // The projection reads the item's inline basis instead.
        let style = job.tree().style(key);
        if style.writing.mode.is_vertical() != constraint.writing.mode.is_vertical()
            && style
                .margin
                .iter()
                .any(|m| m.reads_basis(job.tree().calc_table()))
        {
            return Err("sticky orthogonal margin".into());
        }
        // The solver currently insets the sticky view rectangle by the
        // scroller's padding (LLP 1186.000 S8.3).
        if let Some(scroller) = constraint.scroller {
            let port = frames.get(&scroller).ok_or("sticky projection")?;
            if port.fragment.padding != LayoutSides::default() {
                return Err("sticky scroller padding".into());
            }
        }
        let frame = frames.get_mut(&key).ok_or("sticky projection")?;
        frame.sticky = constraint.offset(LayoutPoint::default());
    }
    Ok(())
}

enum Actual {
    Number(f64),
    Text(String),
    Missing,
}
impl Actual {
    fn string(self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Text(text) => text,
            Self::Missing => "no published box".into(),
        }
    }
}

// In the pinned browser, offset and client sizes round the length itself.
// Rounding the two edges separately can add a pixel to a scrollbar measurement.
fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The largest a margin can be: a percentage or `calc()` resolves against a
/// containing block no wider than the widest box or the viewport.
fn margin_bound(laid: &LaidOut, value: LengthValue, widest: f64) -> f64 {
    let (px, fraction) = match value {
        LengthValue::Px(px) => (f64::from(px), 0.),
        LengthValue::Percent(percent) => (0., f64::from(percent) / 100.),
        LengthValue::AuthoredPercent(percent) => (0., percent.fraction()),
        LengthValue::Calc(id) => {
            return laid.job.tree().calc.upper_bound(id, widest).max(0.);
        }
        LengthValue::Auto => (0., 0.),
        LengthValue::Keyword(k) => panic!("{} is not a margin length", k.name()),
    };
    (px + fraction.max(0.) * widest).max(0.)
}

// The replay checks that downward overflow leaves the client width intact.
// Horizontal scrollbars and reversed scroll origins remain outside that check.
fn unsupported_scrollbar(style: &BoxStyle, scroll: &ScrollGeometry) -> bool {
    let x = usize::from(style.writing.mode.is_vertical());
    (style.overflow[x] == Overflow::Auto
        && (scroll.overflow.x < LayoutUnit::ZERO || scroll.overflow.width > scroll.port.width))
        || (style.overflow[1 - x] == Overflow::Auto && scroll.overflow.y < LayoutUnit::ZERO)
}

fn unsupported_overflow(laid: &LaidOut, frames: &HashMap<NodeKey, BoxGeometry>, rtl: bool) -> bool {
    let widest = frames
        .values()
        .map(|frame| frame.fragment.size.width.to_f64())
        .fold(f64::from(crate::VIEWPORT[0]), f64::max);
    frames.values().any(|frame| {
        let f = &frame.fragment;
        let style = laid.job.tree().style(f.node);
        if f.scroll
            .as_deref()
            .is_some_and(|s| unsupported_scrollbar(style, s))
        {
            return true;
        }
        // A scroll container clips its descendants. Its own border box and
        // trailing margins still contribute to the viewport (CSS Overflow §2.2).
        if frame.inside_scrollport {
            return false;
        }
        let o = f.overflow_for_parent(style);
        let end = [
            f.size.width.to_f64().max(o.x.to_f64() + o.width.to_f64()),
            f.size.height.to_f64().max(o.y.to_f64() + o.height.to_f64()),
        ];
        let margin = style.margin;
        let past_end = [0, 1].into_iter().any(|axis| {
            let trailing = margin_bound(laid, margin[1 + axis], widest);
            frame.origin[axis] + end[axis] + trailing > f64::from(crate::VIEWPORT[axis])
        });
        let start = o.x.to_f64().min(0.) - margin_bound(laid, margin[3], widest);
        past_end || (rtl && frame.origin[0] + start < 0.)
    })
}

pub fn width_difference(
    doc: &Document<'_>,
    nodes: &[NodeKey],
    hidden: &[bool],
    laid: &LaidOut,
    id: &str,
) -> Result<f64, String> {
    let index = doc.unique_id(id).ok_or("script")?;
    let style = laid.job.tree().style(nodes[index]);
    if matches!(doc.elements[index].name.as_str(), "html" | "body")
        || hidden[index]
        || style.display != Display::Block
        || style.overflow != [Overflow::Scroll; 2]
    {
        return Err("script".into());
    }
    let frames = frames(laid);
    let read = |metric| observe(doc, nodes, hidden, laid, &frames, index, metric);
    match (read(Metric::OffsetSize(0))?, read(Metric::Client(0))?) {
        (Actual::Number(offset), Actual::Number(client)) => Ok(offset - client),
        _ => Err("script".into()),
    }
}

fn whole_pixels(value: f64, reason: &'static str) -> Result<Actual, &'static str> {
    if value.fract() != 0. {
        return Err(reason);
    }
    Ok(Actual::Text(value.to_string()))
}

fn observe(
    doc: &Document<'_>,
    nodes: &[NodeKey],
    hidden: &[bool],
    laid: &LaidOut,
    frames: &HashMap<NodeKey, BoxGeometry>,
    index: usize,
    metric: Metric,
) -> Result<Actual, &'static str> {
    let tree = laid.job.tree();
    let style = tree.style(nodes[index]);
    if metric == Metric::Display {
        return Ok(Actual::Text(
            display_name(&doc.elements[index].name, style.display).into(),
        ));
    }
    let frame = frames.get(&nodes[index]);
    if let Metric::Margin(side) = metric {
        if let LengthValue::Px(value) = style.margin[side] {
            return Ok(Actual::Text(px_string(value)));
        }
        if style.margin[side] == LengthValue::Auto {
            let parent = doc.elements[index].parent.ok_or("margin serialization")?;
            return margins::automatic(laid, frames, nodes[index], nodes[parent], side)
                .map(Actual::Text)
                .ok_or("margin serialization");
        }
        // A grid area is the item's containing block. Its inline size
        // survives in the published fragment's space, even for a zero-width item.
        let fragment = &frame.ok_or("margin serialization")?.fragment;
        let basis = laid.job.arena().space(fragment.key.0).padding_basis();
        let value = resolve_length(style.margin[side], basis, tree.calc_table())
            .ok()
            .flatten()
            .ok_or("margin serialization")?;
        return whole_pixels(value.to_f64(), "margin serialization");
    }
    if hidden[index] {
        if let Metric::Padding(side) = metric {
            let LengthValue::Px(value) = style.padding[side] else {
                return Err("padding serialization");
            };
            return Ok(Actual::Text(px_string(value)));
        }
        return Ok(Actual::Number(0.));
    }
    if let Metric::Client(axis) = metric {
        if index == 0 {
            return Ok(Actual::Number(f64::from(crate::VIEWPORT[axis])));
        }
    }
    if matches!(metric, Metric::Client(_) | Metric::Scroll)
        && style.display == Display::Inline
        && !style.leaf_sizing.is_replaced()
    {
        // A client box excludes inlines. Non-client inline geometry is refused at admission.
        return Ok(Actual::Number(0.));
    }
    let Some(frame) = frame else {
        return Ok(Actual::Missing);
    };
    let f = &frame.fragment;
    let size = [f.size.width.to_f64(), f.size.height.to_f64()];
    let border = raw_sides(f.border);
    let edge = [border[3], border[0]];
    let client = |axis: usize| (size[axis] - edge[axis] - border[1 + axis]).max(0.);
    let offset = |axis: usize| {
        if doc.elements[index].name == "body" {
            return Some(0.);
        }
        if style.position == Position::Fixed {
            return Some(round(frame.origin[axis]));
        }
        let parent = doc.ancestors(index).find(|&parent| {
            doc.elements[parent].name == "body"
                || tree.style(nodes[parent]).position != Position::Static
                || (style.position == Position::Static
                    && matches!(doc.elements[parent].name.as_str(), "table" | "td"))
        });
        let origin = match parent {
            Some(parent)
                if doc.elements[parent].name == "body"
                    && tree.style(nodes[parent]).position == Position::Static =>
            {
                0.
            }
            Some(parent) => {
                let geometry = frames.get(&nodes[parent])?;
                let edge = if doc.elements[parent].name == "body" {
                    0.
                } else {
                    raw_sides(geometry.fragment.border)[if axis == 0 { 3 } else { 0 }]
                };
                geometry.origin[axis] + edge
            }
            None => 0.,
        };
        // A sticky ancestor moves the offset parent and this box together.
        // Only the box's own shift survives the subtraction.
        let shift = [frame.sticky.x, frame.sticky.y][axis];
        Some(round(frame.origin[axis] - origin + shift.to_f64()))
    };
    let value = match metric {
        Metric::OffsetSize(axis) => round(size[axis]),
        Metric::Offset(axis) | Metric::Total(axis) => {
            let Some(offset) = offset(axis) else {
                return Ok(Actual::Missing);
            };
            offset
                + if matches!(metric, Metric::Total(_)) {
                    round(edge[axis])
                } else {
                    0.
                }
        }
        Metric::Client(axis) => round(client(axis)),
        Metric::Bounds(axis) => size[axis],
        Metric::Padding(side) => {
            return whole_pixels(raw_sides(f.padding)[side], "padding serialization")
        }
        Metric::Display | Metric::Margin(_) | Metric::Scroll => unreachable!(),
    };
    Ok(Actual::Number(value))
}
