//! A compiled plan's `svg` subtrees to [`Record`]s, at build.
//!
//! Path data, points, lengths, colours and transforms are parsed here with
//! the kernel's own readers (one implementation, P11). Only bound paths
//! select the path reader for a static device product.

use std::collections::BTreeMap;

use exact_plan::{ArmsId, BindingKind, NodesId, NodesRow, Opcode, Plan, RegionKind, RegionsRow};
use exact_svg_parse::{
    self as svg, parse_color_value, NodeType, ParsedColor, PropId, Seg as KSeg, StyleId, SvgPaint as KPaint,
    TransformList,
};

use crate::record::*;

/// One `svg` lowered, with what the trial's checks need beside the record.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Lowered {
    /// The plan node of the `svg`.
    pub site: u32,
    pub test_id: Option<String>,
    /// The layout box the corpus gives it, when constant.
    pub size: Option<(f32, f32)>,
    /// The `testId` of each record node, for the checks only.
    pub node_ids: Vec<Option<String>>,
    pub record: Record,
}

/// What the build refuses, by name, with its fix.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Refusal {
    pub site: u32,
    /// Source operand in the compiled plan, never part of a drawing or fixture.
    #[serde(skip)]
    pub binding: Option<exact_plan::BindingsId>,
    pub what: String,
    pub fix: String,
}

/// A binding's value when its code is one constant.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value<'a> {
    Str(&'a str),
    Num(f64),
    Bool(bool),
    Bound,
}

fn value<'a>(plan: &'a Plan, code: exact_plan::Code) -> Value<'a> {
    let code = plan.read_code_at(code).0;
    let ret = Opcode::Return as u8;
    match &*code {
        [op, rest @ .., r] if *r == ret && *op == Opcode::Number as u8 && rest.len() == 8 => {
            Value::Num(f64::from_le_bytes(rest.try_into().unwrap()))
        }
        [op, b, r] if *r == ret && *op == Opcode::Bool as u8 => Value::Bool(*b != 0),
        [op, a, b, c, d, r] if *r == ret && *op == Opcode::Str as u8 => {
            Value::Str(plan.str(exact_plan::StrId(u32::from_le_bytes([*a, *b, *c, *d]))))
        }
        _ => Value::Bound,
    }
}

/// Name the unresolved read without evaluating the condition beside the compiler.
fn operand(plan: &Plan, code: exact_plan::Code) -> String {
    use exact_plan::{bytecode::instructions_of, Operand};
    for instruction in instructions_of(plan.read_code_at(code).0) {
        let exact_plan::bytecode::Instruction { op, args, .. } = instruction.unwrap();
        if matches!(op, Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound | Opcode::LoadParam) {
            return format!("not a constant: {op:?}");
        }
        for (field, arg) in op.operands().iter().zip(args) {
            let id = arg as u32;
            let name = match field {
                Operand::Idx("slots") => plan.slot(exact_plan::SlotsId(id)).name,
                Operand::Idx("derives") => plan.derive(exact_plan::DerivesId(id)).name,
                Operand::Idx("resources") => plan.resource(exact_plan::ResourcesId(id)).name,
                _ => continue,
            };
            return format!("not a constant: {op:?} `{}`", plan.str(name));
        }
    }
    "selection kept as a region (constancy unknown)".into()
}

const CONSTANT_CHILDREN: &str = "Choose SVG children with literal component arguments and constants.";
pub const SERIES_HINT: &str = r##"Overlay one absolutely positioned SVG per series, keyed by a stable series ID.
    column width=20 height=20 position="relative":
      for s in series key=s.id:
        svg position="absolute" inset=0 width=20 height=20 viewBox="0 0 20 20":
          path d=s.d stroke="#127654" fill="none""##;

fn independent_path(plan: &Plan, root: NodesRow, body: &[NodesRow]) -> bool {
    use StyleId::{Height, OverflowX, OverflowY, Width};
    let [path] = body else { return false };
    path.node_type == NodeType::SvgPath as u8
        && root.bindings.iter().chain(path.bindings.iter()).all(|id| {
            let b = plan.binding(id);
            b.kind != BindingKind::Style
                || StyleId::from_bit(b.id.into())
                    .is_some_and(|s| PAINT.contains(&s) || matches!(s, Width | Height | OverflowX | OverflowY))
        })
}

/// Every binding of a node, by kind and id.
struct Bindings<'a> {
    props: BTreeMap<u16, Value<'a>>,
    styles: BTreeMap<u16, Value<'a>>,
}

fn bindings<'a>(plan: &'a Plan, site: u32) -> Bindings<'a> {
    let mut b = Bindings { props: BTreeMap::new(), styles: BTreeMap::new() };
    for row in plan.node(NodesId(site)).bindings.iter() {
        let row = plan.binding(row);
        let v = value(plan, row.expr);
        match row.kind {
            BindingKind::Prop => b.props.insert(row.id, v),
            BindingKind::Style => b.styles.insert(row.id, v),
        };
    }
    b
}

/// A literal outline stays only in the shared catalogue.
pub fn has_bound_path(plan: &Plan, site: u32) -> bool {
    plan.node(NodesId(site)).bindings.iter().any(|id| {
        let b = plan.binding(id);
        b.kind == BindingKind::Prop && b.id == PropId::D as u16 && matches!(value(plan, b.expr), Value::Bound)
    })
}

/// Parse exactly one path with the catalogue parser. Invalid or over-budget
/// data clears this outline, leaving its siblings and paint bindings intact.
pub fn path_wire(d: &str) -> Option<Vec<u8>> {
    if d.len() > RUNTIME_MAX_WIRE_BYTES || d.contains(';') {
        return None;
    }
    let record = template("0 0 1 1", d, false).ok()?;
    let bytes = try_encode(&record).ok()?;
    validate_runtime_wire(&bytes).ok()?;
    Some(bytes)
}

/// The inherited paint state while walking down (SVG 2 §13 initial values).
#[derive(Clone)]
struct Inherited {
    fill: Paint,
    fill_opacity: f32,
    even_odd: bool,
    stroke: Paint,
    stroke_opacity: f32,
    width: f32,
    cap: Cap,
    join: Join,
    miter: f32,
    dashes: Vec<f32>,
    dash_offset: f32,
    /// What `currentColor` reads here.
    current: Paint,
}

impl Default for Inherited {
    fn default() -> Self {
        Inherited {
            fill: Paint::Color { light: 0x0000_00ff, dark: 0x0000_00ff },
            fill_opacity: 1.0,
            even_odd: false,
            stroke: Paint::None,
            stroke_opacity: 1.0,
            width: 1.0,
            cap: Cap::Butt,
            join: Join::Miter,
            miter: 4.0,
            dashes: vec![],
            dash_offset: 0.0,
            current: Paint::Current,
        }
    }
}

struct Lowering<'a> {
    plan: &'a Plan,
    children: &'a BTreeMap<u32, Vec<(u32, u32)>>,
    regions: &'a BTreeMap<u32, Vec<&'a RegionsRow>>,
    svg_loops: &'a BTreeMap<ArmsId, Vec<NodesRow>>,
    seed: Option<&'a dyn Fn(&str) -> String>,
    refusals: Vec<Refusal>,
    record: Record,
    node_ids: Vec<Option<String>>,
    /// Dedupes rows by (site, what).
    rows: BTreeMap<(u32, u8), u16>,
    uikit: bool,
    node_limit_refused: bool,
    row_limit_refused: bool,
}

/// Lower every `svg` in the plan for UIKit. A refused `svg` yields no record.
pub fn lower_plan<'a>(plan: &'a Plan, seed: Option<&'a dyn Fn(&str) -> String>) -> (Vec<Lowered>, Vec<Refusal>) {
    lower_catalogue(plan, seed, true)
}

/// Check the same catalogue as the packager, retaining each refusal’s source operand.
pub fn lower_catalogue<'a>(
    plan: &'a Plan,
    seed: Option<&'a dyn Fn(&str) -> String>,
    uikit: bool,
) -> (Vec<Lowered>, Vec<Refusal>) {
    let mut children = BTreeMap::<_, Vec<_>>::new();
    // The plan records the loop body under its arm, separately from the SVG's static children.
    let mut svg_loops = BTreeMap::<_, Vec<_>>::new();
    for (i, node) in plan.nodes.iter().enumerate() {
        if let Some(p) = node.parent {
            children.entry(p.0).or_default().push((node.order, i as u32));
        } else if let Some(arm) = node.arm.filter(|_| uikit) {
            let r = plan.region(plan.arm(arm).region);
            if r.kind == RegionKind::Each && r.parent.is_some_and(|p| plan.node(p).node_type == NodeType::Svg as u8) {
                svg_loops.entry(arm).or_default().push(node);
            }
        }
    }
    for sites in children.values_mut() {
        sites.sort();
    }
    let mut regions = BTreeMap::<_, Vec<_>>::new();
    for r in &plan.regions {
        if let Some(p) = r.parent {
            regions.entry(p.0).or_default().push(r);
        } else if let Some(arm) = r.arm {
            // A nested region can draw more than the direct path.
            svg_loops.remove(&arm);
        }
    }
    let (mut out, mut refusals) = (vec![], vec![]);
    for i in 0..plan.nodes.len() as u32 {
        if NodeType::from_wire(plan.node(NodesId(i)).node_type) != Some(NodeType::Svg) {
            continue;
        }
        let mut l = Lowering {
            plan,
            children: &children,
            regions: &regions,
            svg_loops: &svg_loops,
            seed,
            refusals: vec![],
            record: Record {
                view_box: None,
                align: Align::Fit(1, 1),
                slice: false,
                label: None,
                nodes: vec![],
                rows: vec![],
            },
            node_ids: vec![],
            rows: BTreeMap::new(),
            uikit,
            node_limit_refused: false,
            row_limit_refused: false,
        };
        let (test_id, size) = l.root(i);
        if l.refusals.is_empty() {
            out.push(Lowered { site: i, test_id, size, node_ids: l.node_ids, record: l.record });
        }
        refusals.extend(l.refusals);
    }
    (out, refusals)
}

/// Styles a node of the subtree may carry, drawn by this record.
const PAINT: &[StyleId] = &[
    StyleId::Fill,
    StyleId::Stroke,
    StyleId::StrokeWidth,
    StyleId::StrokeLinecap,
    StyleId::StrokeLinejoin,
    StyleId::StrokeMiterlimit,
    StyleId::StrokeDasharray,
    StyleId::StrokeDashoffset,
    StyleId::FillOpacity,
    StyleId::StrokeOpacity,
    StyleId::FillRule,
    StyleId::ClipRule,
    StyleId::TextColor,
];
const GEOMETRY: &[StyleId] = &[
    StyleId::Cx,
    StyleId::Cy,
    StyleId::R,
    StyleId::Rx,
    StyleId::Ry,
    StyleId::X,
    StyleId::Y,
    StyleId::Width,
    StyleId::Height,
];

impl Lowering<'_> {
    fn refuse(&mut self, site: u32, what: impl Into<String>, fix: impl Into<String>) {
        self.refusals.push(Refusal { site, binding: None, what: what.into(), fix: fix.into() });
    }

    fn refuse_regions(&mut self, site: u32) {
        let Some(regions) = self.regions.get(&site) else { return };
        let plan = self.plan;
        for r in regions {
            let what = match (r.kind, value(plan, r.key)) {
                (RegionKind::When, Value::Str(diagnostic)) => diagnostic.to_owned(),
                (RegionKind::Each, _) => "a `for` loop inside an SVG".to_owned(),
                _ => format!("{:?} condition: {}", r.kind, operand(plan, r.subject)),
            };
            let body = self.svg_loops.get(&ArmsId(r.arms.start));
            let series = r.kind == RegionKind::Each
                && regions.len() == 1
                && !self.children.contains_key(&site)
                && body.is_some_and(|nodes| independent_path(plan, plan.node(NodesId(site)), nodes));
            self.refuse(site, what, if series { SERIES_HINT } else { CONSTANT_CHILDREN });
        }
    }

    fn dynamic(&mut self, site: u32, kind: BindingKind, id: u16, name: &str, fix: &str) {
        // The last declaration wins, just as in bindings(). Resolve only on refusal.
        let bindings = self.plan.node(NodesId(site)).bindings;
        let matching = bindings.iter().filter(|&idx| {
            let row = self.plan.binding(idx);
            row.kind == kind && row.id == id
        });
        let binding = matching.last();
        self.refusals.push(Refusal { site, binding, what: format!("a dynamic {name}"), fix: fix.into() });
    }

    fn dynamic_style(&mut self, site: u32, style: StyleId, fix: &str) {
        self.dynamic(site, BindingKind::Style, style as u16, &attribute_name(style), fix);
    }

    fn root(&mut self, site: u32) -> (Option<String>, Option<(f32, f32)>) {
        let b = bindings(self.plan, site);
        let mut test_id = None;
        for (&id, &v) in &b.props {
            match PropId::from_wire(id) {
                Some(PropId::ViewBox) => match v {
                    Value::Str(s) => match svg::view_box_transform(view_box(s), None, 1.0, 1.0).and(view_box(s)) {
                        Some(vb) => self.record.view_box = Some([vb.x, vb.y, vb.width, vb.height]),
                        None => self.refuse(
                            site,
                            format!("viewBox {s:?} has no area or does not parse"),
                            "Write four numbers with a positive width and height",
                        ),
                    },
                    _ => self.refuse(site, "a viewBox bound to state", "Write the viewBox as a literal"),
                },
                Some(PropId::PreserveAspectRatio) => match v {
                    Value::Str(s) => match aspect(s) {
                        Some((align, slice)) => (self.record.align, self.record.slice) = (align, slice),
                        None => self.refuse(
                            site,
                            format!("preserveAspectRatio {s:?}"),
                            "Write none, or xMin|xMid|xMax with YMin|YMid|YMax, then meet or slice",
                        ),
                    },
                    _ => self.refuse(site, "a preserveAspectRatio bound to state", "Write it as a literal"),
                },
                Some(PropId::AccessibilityLabel) => match v {
                    Value::Str(s) if s.len() > u16::MAX as usize && !s.trim().is_empty() => self.refuse(
                        site,
                        format!("accessible label is {} bytes (limit {})", s.len(), u16::MAX),
                        "Shorten the svg aria-label to at most 65,535 UTF-8 bytes",
                    ),
                    Value::Str(s) => self.record.label = (!s.trim().is_empty()).then(|| s.to_owned()),
                    // The wrapper reads the current name from the scene's Label row.
                    Value::Bound if self.uikit => {}
                    _ => {
                        self.refuse(site, "an accessible name bound to state on an svg", "Write the label as a literal")
                    }
                },
                Some(PropId::AccessibilityElementsHidden) => {}
                Some(PropId::TestId) => test_id = str_of(v),
                Some(p) => self.refuse(
                    site,
                    format!("the {p:?} property on an svg"),
                    "Remove it; the vector catalogue reads viewBox, preserveAspectRatio, aria-label and aria-hidden",
                ),
                None => self.refuse(site, format!("property id {id}"), "Rebuild with this toolchain"),
            }
        }
        if matches!(
            b.props.get(&(PropId::AccessibilityElementsHidden as u16)),
            Some(Value::Bool(true)) | Some(Value::Str("true"))
        ) {
            self.record.label = None;
        }
        let mut size = (None, None);
        for (&id, &v) in &b.styles {
            match StyleId::from_bit(id as u32) {
                Some(StyleId::Width) => size.0 = num(v),
                Some(StyleId::Height) => size.1 = num(v),
                Some(StyleId::OverflowX | StyleId::OverflowY) => {
                    if !matches!(v, Value::Str("hidden") | Value::Str("clip")) {
                        self.refuse(
                            site,
                            "an svg whose overflow is not hidden",
                            "Remove overflow: the record clips to its box",
                        );
                    }
                }
                // Layout and the host own box styles, including opacity and transform.
                // paint() below reads the root's inherited drawing properties.
                Some(_) => {}
                None => self.refuse(site, format!("style id {id}"), "Rebuild with this toolchain"),
            }
        }
        self.refuse_regions(site);
        let inherited = self.paint(site, &b, &Inherited::default());
        for &(_, child) in self.children.get(&site).into_iter().flatten() {
            self.node(child, None, &inherited);
        }
        (test_id, size.0.zip(size.1))
    }

    fn node(&mut self, site: u32, parent: Option<u16>, inherited: &Inherited) {
        let plan = self.plan;
        let ty = NodeType::from_wire(plan.node(NodesId(site)).node_type);
        let Some(ty) = ty.filter(|t| t.is_svg_element()) else {
            return self.refuse(
                site,
                format!("{ty:?} inside an svg"),
                "Only g, path, circle, ellipse, rect, line, polyline and polygon draw inside an svg",
            );
        };
        let supported = matches!(
            ty,
            NodeType::SvgGroup
                | NodeType::SvgPath
                | NodeType::SvgPolyline
                | NodeType::SvgPolygon
                | NodeType::SvgCircle
                | NodeType::SvgLine
                | NodeType::SvgRect
                | NodeType::SvgEllipse
        );
        if !supported {
            let tag = ty.svg_tag().unwrap_or("?");
            return self.refuse(
                site,
                format!("<{tag}> is not drawn by the vector catalogue"),
                format!("Remove <{tag}>, or draw the icon as an image (refused: {})", REFUSED.join(", ")),
            );
        }
        self.refuse_regions(site);
        let mut b = bindings(plan, site);
        // Scalar updates target a retained shape. Inherited group metrics still
        // require literals because one group can feed many descendants.
        let metrics = self.uikit && ty != NodeType::SvgGroup;
        let mut take_metric = |style| {
            if metrics && b.styles.get(&(style as u16)) == Some(&Value::Bound) {
                b.styles.remove(&(style as u16));
                true
            } else {
                false
            }
        };
        let radius = ty == NodeType::SvgCircle && take_metric(StyleId::R);
        let width = take_metric(StyleId::StrokeWidth);
        let alpha = take_metric(StyleId::StrokeOpacity);
        let mut test_id = None;
        let mut live_path = false;
        let mut text = BTreeMap::new();
        for (&id, &v) in &b.props {
            match PropId::from_wire(id) {
                Some(PropId::TestId) => test_id = str_of(v),
                Some(p @ (PropId::D | PropId::Points | PropId::X1 | PropId::Y1 | PropId::X2 | PropId::Y2)) => match v {
                    Value::Bound if self.uikit && ty == NodeType::SvgPath && p == PropId::D => live_path = true,
                    Value::Bound => self.dynamic(
                        site,
                        BindingKind::Prop,
                        id,
                        &attribute_name(p),
                        "Use literal geometry. You can bind fill, stroke or color to state.",
                    ),
                    Value::Num(n) => {
                        text.insert(p, n.to_string());
                    }
                    Value::Str(s) => {
                        text.insert(p, s.to_string());
                    }
                    Value::Bool(_) => self.refuse(site, format!("a boolean {}", attribute_name(p)), "Write a number"),
                },
                Some(p) => {
                    self.refuse(site, format!("the {p:?} property on <{}>", ty.svg_tag().unwrap_or("?")), "Remove it")
                }
                None => self.refuse(site, format!("property id {id}"), "Rebuild with this toolchain"),
            }
        }
        let mut lengths = BTreeMap::new();
        let (mut opacity, mut transform) = (1.0f32, None);
        for (&id, &v) in &b.styles {
            let Some(s) = StyleId::from_bit(id as u32) else {
                self.refuse(site, format!("style id {id}"), "Rebuild with this toolchain");
                continue;
            };
            if PAINT.contains(&s) {
                continue;
            }
            match (s, v) {
                (StyleId::Opacity, Value::Num(n)) => opacity = (n as f32).clamp(0.0, 1.0),
                (StyleId::Transform, Value::Str(t)) => match TransformList::parse(t) {
                    Some(list) if list.is_finite() => {
                        let m = list.matrix();
                        transform = (m != svg::transform::IDENTITY).then_some(m);
                    }
                    _ => self.refuse(
                        site,
                        format!("transform {t:?}"),
                        "Write translate, scale, rotate, skewX, skewY or matrix",
                    ),
                },
                (g, v) if GEOMETRY.contains(&g) => match v {
                    Value::Bound => self.dynamic_style(site, g, "Write the shape's geometry as a literal"),
                    v => match length(v) {
                        Some(n) => {
                            lengths.insert(g, n);
                        }
                        None => self.refuse(
                            site,
                            format!("{} {v:?}", attribute_name(g)),
                            "Write a number of user units (px); percentages are not built",
                        ),
                    },
                },
                (StyleId::Opacity | StyleId::Transform, Value::Bound) => {
                    self.dynamic_style(site, s, "Write it as a literal")
                }
                (s, v) => self.refuse(
                    site,
                    format!("{} {v:?} on <{}>", attribute_name(s), ty.svg_tag().unwrap_or("?")),
                    format!("Remove it: the vector catalogue does not include it (refused: {})", REFUSED.join(", ")),
                ),
            }
        }
        if radius {
            // A unit circle preserves its centre even if the first radius is zero.
            lengths.insert(StyleId::R, 1.0);
        }
        let mut paint = self.paint(site, &b, inherited);
        if width {
            paint.width = 1.;
        }
        if alpha {
            paint.stroke_opacity = 1.;
        }
        if (width || radius) && !paint.dashes.is_empty() {
            return self.refuse(site, "dashes on a bound shape", "Use a solid stroke or literal geometry");
        }
        let geometry = if live_path {
            if !paint.dashes.is_empty() {
                return self.refuse(site, "dashes on a bound path", "Use a solid stroke or a literal path");
            }
            Some(Geometry::Path(Vec::new()))
        } else if ty == NodeType::SvgGroup {
            None
        } else {
            self.geometry(site, ty, &text, &lengths)
        };
        if ty != NodeType::SvgGroup && geometry.is_none() {
            // A shape with no area renders nothing (SVG 2 §10), as in a browser.
            return;
        }
        if let Some(ref geom) = geometry {
            if paint.width > 0.0 && paint.stroke != Paint::None {
                if let Err(msg) = crate::record::check_dash_budget(geom, &paint.dashes) {
                    self.refuse(
                        site,
                        msg.to_string(),
                        "Use a larger dash period or fewer dashes (at most 1,000 computed dashes)",
                    );
                    return;
                }
            }
        }
        let Some(index) = u16::try_from(self.record.nodes.len()).ok().filter(|&i| i < u16::MAX) else {
            if !self.node_limit_refused {
                self.node_limit_refused = true;
                self.refuse(
                    site,
                    format!("svg has more than {} nodes", u16::MAX),
                    "Simplify the svg to at most 65,535 groups and shapes",
                );
            }
            return;
        };
        if live_path {
            self.row(site, Dynamic::Path(index));
        }
        if radius {
            self.row(site, Dynamic::Radius(index));
        }
        if width {
            self.row(site, Dynamic::StrokeWidth(index));
        }
        if alpha {
            self.row(site, Dynamic::StrokeOpacity(index));
        }
        self.record.nodes.push(Node {
            parent,
            transform,
            opacity,
            shape: geometry.map(|geometry| Shape {
                geometry,
                fill: paint.fill,
                fill_opacity: paint.fill_opacity,
                even_odd: paint.even_odd,
                stroke: if paint.width > 0.0 { paint.stroke } else { Paint::None },
                stroke_opacity: paint.stroke_opacity,
                width: paint.width,
                cap: paint.cap,
                join: paint.join,
                miter: paint.miter,
                dashes: paint.dashes.clone(),
                dash_offset: paint.dash_offset,
            }),
        });
        self.node_ids.push(test_id);
        if ty == NodeType::SvgGroup {
            for &(_, child) in self.children.get(&site).into_iter().flatten() {
                self.node(child, Some(index), &paint);
            }
        }
    }

    fn row(&mut self, site: u32, what: Dynamic) -> Paint {
        if let Some(&i) = self.rows.get(&(site, what.tag())) {
            return Paint::Row(i);
        }
        let Some(next) = u16::try_from(self.record.rows.len()).ok().filter(|&i| i < u16::MAX) else {
            if !self.row_limit_refused {
                self.row_limit_refused = true;
                self.refuse(
                    site,
                    format!("svg has more than {} dynamic paint rows", u16::MAX),
                    "Reduce state-bound fill, stroke or color bindings to at most 65,535",
                );
            }
            return Paint::None;
        };
        self.rows.insert((site, what.tag()), next);
        self.record.rows.push(Row { site, what });
        Paint::Row(next)
    }

    fn color(&mut self, site: u32, what: Dynamic, v: Value, current: Paint) -> Option<Paint> {
        let s = match v {
            Value::Bound => return Some(self.row(site, what)),
            Value::Str(s) => s,
            v => {
                self.refuse(site, format!("{what:?} {v:?}"), "Write a colour");
                return None;
            }
        };
        let paint = KPaint::parse(s).filter(|p| what != Dynamic::Color || *p != KPaint::None);
        let plan = self.plan;
        let token = match paint {
            Some(_) => None,
            None => plan.theme.iter().find(|t| plan.str(t.name) == s).map(|t| plan.str(t.value)),
        };
        let paint = paint.or_else(|| token.and_then(parse_color_value).map(KPaint::Color));
        let is_role = |v: &str| svg::COLOR_ROLES.contains(&v.strip_prefix("-exact-").unwrap_or(v));
        match (paint, token) {
            (Some(KPaint::None), _) => return Some(Paint::None),
            (Some(KPaint::CurrentColor), _) => return Some(current),
            (Some(KPaint::Color(ParsedColor::Fixed(c))), _) => return Some(Paint::Color { light: c, dark: c }),
            (Some(KPaint::Color(ParsedColor::LightDark(a, b))), _) => return Some(Paint::Color { light: a, dark: b }),
            (Some(KPaint::Url(..)), _) => self.refuse(
                site,
                format!("the paint {s:?}: gradients and patterns"),
                "Use a colour, currentColor or none",
            ),
            (_, Some(value)) if is_role(value) => self.refuse(
                site,
                format!("the theme token {s:?} as SVG paint because its value is the system role {value:?}"),
                format!("Set {s} to an explicit pair such as light-dark(#FFFFFF, #1C1C1E)"),
            ),
            (Some(KPaint::Color(c)), _) => self.refuse(
                site,
                format!("the colour {s:?} ({c:?}): roles, platform colours and wide-gamut colours"),
                "Use a hex, rgb(), named or light-dark() colour, or a theme token",
            ),
            (None, _) => {
                self.refuse(site, format!("the paint {s:?}"), "Use a colour, currentColor, none or a theme token")
            }
        }
        None
    }

    fn paint(&mut self, site: u32, b: &Bindings, inherited: &Inherited) -> Inherited {
        let mut p = inherited.clone();
        let get = |s: StyleId| b.styles.get(&(s as u16)).copied();
        if let Some(v) = get(StyleId::TextColor) {
            if let Some(c) = self.color(site, Dynamic::Color, v, inherited.current) {
                p.current = c;
            }
        }
        // currentColor resolves where it is specified, to that node's color.
        if let Some(v) = get(StyleId::Fill) {
            if let Some(c) = self.color(site, Dynamic::Fill, v, p.current) {
                p.fill = c;
            }
        }
        if let Some(v) = get(StyleId::Stroke) {
            if let Some(c) = self.color(site, Dynamic::Stroke, v, p.current) {
                p.stroke = c;
            }
        }
        let number = |s: StyleId, slot: &mut f32, min: f32, this: &mut Self| match get(s) {
            None => {}
            Some(Value::Bound) => this.dynamic_style(site, s, "Write a literal number"),
            Some(v) => match length(v) {
                Some(n) if n >= min => *slot = n,
                _ => this.refuse(
                    site,
                    format!("{} {v:?}", attribute_name(s)),
                    format!("Write a literal number at least {min}"),
                ),
            },
        };
        number(StyleId::StrokeWidth, &mut p.width, 0.0, self);
        number(StyleId::StrokeMiterlimit, &mut p.miter, 1.0, self);
        number(StyleId::StrokeDashoffset, &mut p.dash_offset, f32::MIN, self);
        let unit = |s: StyleId, slot: &mut f32, this: &mut Self| match get(s) {
            None => {}
            Some(Value::Bound) => this.dynamic_style(site, s, "Write a literal number from 0 to 1"),
            Some(Value::Num(n)) => *slot = (n as f32).clamp(0.0, 1.0),
            Some(v) => this.refuse(site, format!("{} {v:?}", attribute_name(s)), "Write a literal number from 0 to 1"),
        };
        unit(StyleId::FillOpacity, &mut p.fill_opacity, self);
        unit(StyleId::StrokeOpacity, &mut p.stroke_opacity, self);
        match get(StyleId::FillRule) {
            None => {}
            Some(Value::Str("evenodd")) => p.even_odd = true,
            Some(Value::Str("nonzero")) => p.even_odd = false,
            Some(v) => self.refuse(site, format!("fill-rule {v:?}"), "Write nonzero or evenodd"),
        }
        // Only a clipPath uses clip-rule. A drawn shape keeps its fill-rule.
        match get(StyleId::ClipRule) {
            None | Some(Value::Str("nonzero" | "evenodd")) => {}
            Some(Value::Bound) => self.dynamic_style(site, StyleId::ClipRule, "Write nonzero or evenodd"),
            Some(v) => self.refuse(site, format!("clip-rule {v:?}"), "Write nonzero or evenodd"),
        }
        match get(StyleId::StrokeLinecap) {
            None => {}
            Some(Value::Str("butt")) => p.cap = Cap::Butt,
            Some(Value::Str("round")) => p.cap = Cap::Round,
            Some(Value::Str("square")) => p.cap = Cap::Square,
            Some(v) => self.refuse(site, format!("stroke-linecap {v:?}"), "Write butt, round or square"),
        }
        match get(StyleId::StrokeLinejoin) {
            None => {}
            Some(Value::Str("miter")) => p.join = Join::Miter,
            Some(Value::Str("round")) => p.join = Join::Round,
            Some(Value::Str("bevel")) => p.join = Join::Bevel,
            Some(v) => self.refuse(
                site,
                format!("stroke-linejoin {v:?} (miter-clip and arcs are not built)"),
                "Write miter, round or bevel",
            ),
        }
        match get(StyleId::StrokeDasharray) {
            None => {}
            Some(Value::Str(s)) => match dashes(s) {
                Some(d) => p.dashes = d,
                None => self.refuse(site, format!("stroke-dasharray {s:?}"), "Write none or non-negative numbers"),
            },
            Some(Value::Num(n)) if n > 0.0 => p.dashes = vec![n as f32, n as f32],
            Some(v) => self.refuse(site, format!("stroke-dasharray {v:?}"), "Write it as a literal"),
        }
        p
    }

    fn geometry(
        &mut self,
        site: u32,
        ty: NodeType,
        text: &BTreeMap<PropId, String>,
        lengths: &BTreeMap<StyleId, f32>,
    ) -> Option<Geometry> {
        let len = |s: StyleId| lengths.get(&s).copied();
        let at = |p: PropId| text.get(&p).and_then(|t| length(Value::Str(t))).unwrap_or(0.0);
        match ty {
            NodeType::SvgPath => {
                let d = text.get(&PropId::D)?;
                let d = match self.seed {
                    Some(seed) => seed(d),
                    None => d.clone(),
                };
                match svg::parse_d_whole(&d) {
                    Some(path) if path.0.len() > u16::MAX as usize => {
                        self.refuse(
                            site,
                            format!("path has {} segments (limit {})", path.0.len(), u16::MAX),
                            "Simplify or split the path to at most 65,535 segments",
                        );
                        None
                    }
                    Some(path) => Some(Geometry::Path(path.0.iter().map(seg).collect())),
                    None if d.trim().is_empty() || d.trim() == "none" => None,
                    None => {
                        let good = svg::parse_d(&d).0.len();
                        self.refuse(
                            site,
                            format!("path data {d:?} has an error after its first {good} segments"),
                            "Correct the path data (SVG 2 §9.3 grammar)",
                        );
                        None
                    }
                }
            }
            NodeType::SvgPolyline | NodeType::SvgPolygon => {
                let pts = svg::parse_points(text.get(&PropId::Points)?);
                let closed = ty == NodeType::SvgPolygon;
                if pts.len() < 2 {
                    return None;
                }
                let segs = svg::Path::polyline(&pts, closed).0;
                if segs.len() > u16::MAX as usize {
                    self.refuse(
                        site,
                        format!(
                            "{} has {} segments (limit {})",
                            ty.svg_tag().unwrap_or("polyline"),
                            segs.len(),
                            u16::MAX
                        ),
                        "Simplify or split the shape to at most 65,535 segments",
                    );
                    return None;
                }
                Some(Geometry::Path(segs.iter().map(seg).collect()))
            }
            NodeType::SvgLine => Some(Geometry::Path(vec![
                Seg::Move(at(PropId::X1), at(PropId::Y1)),
                Seg::Line(at(PropId::X2), at(PropId::Y2)),
            ])),
            NodeType::SvgCircle => {
                let r = len(StyleId::R).unwrap_or(0.0);
                (r > 0.0).then(|| Geometry::Ellipse {
                    cx: len(StyleId::Cx).unwrap_or(0.0),
                    cy: len(StyleId::Cy).unwrap_or(0.0),
                    rx: r,
                    ry: r,
                })
            }
            NodeType::SvgEllipse => {
                let (rx, ry) = match (len(StyleId::Rx), len(StyleId::Ry)) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) | (None, Some(a)) => (a, a),
                    (None, None) => return None,
                };
                (rx > 0.0 && ry > 0.0).then(|| Geometry::Ellipse {
                    cx: len(StyleId::Cx).unwrap_or(0.0),
                    cy: len(StyleId::Cy).unwrap_or(0.0),
                    rx,
                    ry,
                })
            }
            NodeType::SvgRect => {
                let (w, h) = (len(StyleId::Width).unwrap_or(0.0), len(StyleId::Height).unwrap_or(0.0));
                if !(w > 0.0 && h > 0.0) {
                    return None;
                }
                let (rx, ry) = match (len(StyleId::Rx).filter(|v| *v >= 0.0), len(StyleId::Ry).filter(|v| *v >= 0.0)) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) | (None, Some(a)) => (a, a),
                    (None, None) => (0.0, 0.0),
                };
                let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
                let (rx, ry) = if rx > 0.0 && ry > 0.0 { (rx, ry) } else { (0.0, 0.0) };
                Some(Geometry::Rect {
                    x: len(StyleId::X).unwrap_or(0.0),
                    y: len(StyleId::Y).unwrap_or(0.0),
                    w,
                    h,
                    rx,
                    ry,
                })
            }
            _ => None,
        }
    }
}

/// What of SVG this build refuses by name rather than draw wrong.
pub const REFUSED: &[&str] = &[
    "gradients",
    "patterns",
    "use",
    "symbol",
    "defs",
    "text",
    "filters",
    "masks",
    "clip paths",
    "markers",
    "nested svg",
    "foreignObject",
    "animations and transitions",
    "pathLength",
    "percentage lengths",
    "paint-order",
    "vector-effect",
    "transform-origin",
    "miter-clip and arcs joins",
    "mix-blend-mode",
    "visibility",
    "dynamic points, non-path geometry, transform or opacity",
];

/// The paths of a one-colour icon. Each path fills independently, including
/// overlapping shapes with an even-odd fill rule. No device parses path text.
pub fn template(bounds: &str, paths: &str, even_odd: bool) -> Result<Record, String> {
    let b = view_box(bounds).ok_or("invalid template viewBox")?;
    let mut nodes = Vec::new();
    for d in paths.split(';') {
        let path = svg::parse_d_whole(d).ok_or("invalid template path")?;
        if path.0.is_empty() || path.0.len() > u16::MAX as usize || nodes.len() == u16::MAX as usize {
            return Err("empty or oversized template path list".into());
        }
        nodes.push(Node {
            parent: None,
            transform: None,
            opacity: 1.0,
            shape: Some(Shape {
                geometry: Geometry::Path(path.0.iter().map(seg).collect()),
                fill: Paint::Current,
                fill_opacity: 1.0,
                even_odd,
                stroke: Paint::None,
                stroke_opacity: 1.0,
                width: 1.0,
                cap: Cap::Butt,
                join: Join::Miter,
                miter: 4.0,
                dashes: vec![],
                dash_offset: 0.0,
            }),
        });
    }
    Ok(Record {
        view_box: Some([b.x, b.y, b.width, b.height]),
        align: Align::Fit(1, 1),
        slice: false,
        label: None,
        nodes,
        rows: vec![],
    })
}

fn seg(s: &KSeg) -> Seg {
    match *s {
        KSeg::Move(x, y) => Seg::Move(x, y),
        KSeg::Line(x, y) => Seg::Line(x, y),
        KSeg::Cubic(a, b, c, d, e, f) => Seg::Cubic(a, b, c, d, e, f),
        KSeg::Close => Seg::Close,
    }
}

fn view_box(s: &str) -> Option<svg::ViewBox> {
    let n: Vec<f32> = s
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<f32>().ok().filter(|v| v.is_finite()))
        .collect::<Option<_>>()?;
    match n.as_slice() {
        [x, y, w, h] if *w > 0.0 && *h > 0.0 => Some(svg::ViewBox { x: *x, y: *y, width: *w, height: *h }),
        _ => None,
    }
}

fn aspect(s: &str) -> Option<(Align, bool)> {
    let mut w = s.split_whitespace();
    let align = w.next()?;
    let slice = match w.next() {
        None | Some("meet") => false,
        Some("slice") => true,
        _ => return None,
    };
    if w.next().is_some() {
        return None;
    }
    if align == "none" {
        return Some((Align::None, slice));
    }
    let pos = |t: &str| match t {
        "Min" => Some(0),
        "Mid" => Some(1),
        "Max" => Some(2),
        _ => None,
    };
    let x = pos(align.strip_prefix('x')?.get(..3)?)?;
    let y = pos(align.get(4..)?.strip_prefix('Y')?)?;
    Some((Align::Fit(x, y), slice))
}

fn num(v: Value) -> Option<f32> {
    match v {
        Value::Num(n) => Some(n as f32),
        _ => None,
    }
}

fn str_of(v: Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.into()),
        _ => None,
    }
}

/// A length in user units: a number, or a number with `px`.
fn length(v: Value) -> Option<f32> {
    let n = match v {
        Value::Num(n) => n as f32,
        Value::Str(s) => s.trim().strip_suffix("px").unwrap_or(s.trim()).parse::<f32>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// A dash list repeated to an even count (SVG 2 §13.5.4); `none` or all
/// zeros is solid.
fn dashes(s: &str) -> Option<Vec<f32>> {
    if s.trim() == "none" {
        return Some(vec![]);
    }
    let mut d: Vec<f32> = s
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .map(|p| length(Value::Str(p)).filter(|v| *v >= 0.0))
        .collect::<Option<_>>()?;
    if d.iter().all(|v| *v == 0.0) {
        return Some(vec![]);
    }
    if d.len() % 2 == 1 {
        d.extend(d.clone());
    }
    (d.len() <= 255).then_some(d)
}

fn attribute_name(s: impl std::fmt::Debug) -> String {
    format!("{s:?}").chars().fold(String::new(), |mut o, c| {
        if c.is_uppercase() && !o.is_empty() {
            o.push('-');
        }
        o.push(c.to_ascii_lowercase());
        o
    })
}
