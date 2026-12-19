//! Apple timings are resolved once per plan and gated per mounted row. Rotation, scale,
//! opacity and dimensions come from the mounted row, including in keyed lists.
pub use crate::paint::rotates;

pub mod literals;
use crate::sites::{enclosing, literal_prop};
use crate::{AdmissionHost, Declaration, StyleLink};
use exact_motion::{Easing, Property, TimingFunction, Transition, TransitionProperty, Transitions};
use exact_plan::{
    BindingKind, BindingsId, BindingsRow, EventKind, NodesId, NodesRow, Opcode, Plan, StrId, Value,
};
pub use exact_scene::TransitionTiming;
use exact_schema::{PropId, StyleId};
use std::{borrow::Cow, collections::BTreeMap};

/// Distance in points from a UIKit grouped cell's edge to the default
/// content and the trailing end of its separator (LLP 1263 R14).
pub const UIKIT_GROUPED_ROW_INSET: i32 = 20;

/// Active policies, sorted by declaration, including drag handles and their targets.
pub type Policies = Box<[(u32, Presentation)]>;

#[derive(Debug, Default, Clone, Copy)]
pub struct Presentation {
    /// The declaration owns edge overrides. The mounted order decides adjacency.
    pub grouped_edges: u32,
    pub continuous: bool,
    /// Fixed control hit extensions in top, right, bottom, left order.
    pub slop: [f32; 4],
    /// A local selection boundary. Unspecified children inherit from their owner.
    pub selection: Option<bool>,
    /// Low two bits select auto, none, pan-x or pan-y. Bits 2 and 3
    /// request incremental pan deltas and the matching release velocity.
    pub touch: u32,
    /// Bits 0..3 select scale, opacity, translate and height respectively.
    /// Bit 5 binds translation to a scale pivot instead of a separate transition.
    pub transitions: u32,
    pub timing: [TransitionTiming; 4],
    /// Bit 4 governs the box independently of CSS property transitions.
    pub layout: TransitionTiming,
    /// Bit 6 animates the native layer that paints the background.
    pub background: TransitionTiming,
    /// Bit 7 animates the layer’s planar rotation.
    pub rotate: TransitionTiming,
    /// A handle carries the distance to its ancestor, never a global id.
    pub depth: u32,
    pub photo: bool,
    pub target: bool,
}

pub fn hears_pan(plan: &Plan) -> bool {
    plan.handlers.iter().any(|h| h.event == EventKind::Pan)
}

pub(crate) struct RotationChecks {
    pub binding: fn(&Plan, &BindingsRow, AdmissionHost) -> bool,
    pub node: fn(&Plan, &NodesRow, AdmissionHost, StyleLink) -> bool,
    pub photo: Option<fn(&Plan, NodesId) -> Option<(NodesId, BindingsId)>>,
}

impl crate::paint::PaintUnit {
    /// `CHOICES` links guard checks for computed rotations. `PHOTO` links the
    /// ancestor check for a plan with a `transformDragFor` handle.
    pub const fn with_rotation<const CHOICES: bool, const PHOTO: bool>(mut self) -> Self {
        self.rotation = Some(
            &const {
                RotationChecks {
                    binding: |p, b, host| {
                        rotation_choices::<CHOICES>(p, b, host == AdmissionHost::AppKit).is_some()
                    },
                    node: |p, node, host, parse| match host {
                        AdmissionHost::AppKit | AdmissionHost::AndroidCanvas => {
                            paired_rotations(p, node, |_, _| true)
                        }
                        _ => rotation_on_node_with::<CHOICES>(p, node, parse),
                    },
                    photo: if PHOTO {
                        Some(photo_rotation::<CHOICES>)
                    } else {
                        None
                    },
                }
            },
        );
        self
    }

    pub const fn with_scale_origin(mut self) -> Self {
        self.scale_origin = Some(scale_origin);
        self
    }
}

/// Repeated literals pair in declaration order, including on planar hosts.
fn paired_rotations(
    p: &Plan,
    node: &NodesRow,
    mut accepts: impl FnMut(usize, &BindingsRow) -> bool,
) -> bool {
    let fields = |style| {
        node.bindings
            .iter()
            .map(|id| p.binding(id))
            .filter(move |b| b.kind == BindingKind::Style && b.id == style as u16)
    };
    let mut axes = fields(StyleId::RotateAxis);
    fields(StyleId::Rotate).enumerate().all(|(index, angle)| {
        axes.next()
            .is_some_and(|axis| p.code_at(axis.expr) == p.code_at(angle.expr))
            && accepts(index, &angle)
    }) && axes.next().is_none()
}

/// Each UIKit mount has one choice index for rotation, so a computed
/// declaration must stand alone. The gesture presenter needs a planar pose.
pub fn rotation_on_node<const CHOICES: bool>(p: &Plan, node: &NodesRow) -> bool {
    rotation_on_node_with::<CHOICES>(p, node, css_declaration)
}

fn rotation_on_node_with<const CHOICES: bool>(p: &Plan, node: &NodesRow, parse: StyleLink) -> bool {
    let Some(gesture) = gesture_owner::<false>(p, node) else {
        return false;
    };
    let planar = gesture != Gesture::Absent
        || node.bindings.iter().any(|id| {
            let b = p.binding(id);
            if b.kind != BindingKind::Style || b.id != StyleId::Transition as u16 {
                return false;
            }
            let mut policy = Presentation::default();
            policy.css(p, &b, parse, true).is_some() && policy.transitions & 128 != 0
        });
    let mut computed = false;
    paired_rotations(p, node, |index, angle| {
        computed |= CHOICES && crate::literal_value(p, angle).is_none();
        (!computed || (index == 0 && crate::code::scalar_choice(p, node.arm, angle)))
            && (!planar || rotation_choices::<CHOICES>(p, angle, true).is_some())
    })
}

/// These declarations need a plan-wide presentation policy. Each mounted
/// row supplies its rotation directly from paint.
pub fn resolves_policy(b: &BindingsRow) -> bool {
    match b.kind {
        BindingKind::Prop => matches!(
            PropId::from_wire(b.id),
            Some(PropId::HeightDragFor | PropId::TransformDragFor)
        ),
        BindingKind::Style => matches!(
            StyleId::from_bit(b.id.into()),
            Some(
                StyleId::CornerShape
                    | StyleId::TouchAction
                    | StyleId::HitSlopTop
                    | StyleId::HitSlopRight
                    | StyleId::HitSlopBottom
                    | StyleId::HitSlopLeft
                    | StyleId::Transition
                    | StyleId::LayoutTransition
                    | StyleId::TransformOrigin
            )
        ),
    }
}

// Dynamic paint resolves token names before parsing. In a decoded plan, a
// token named "1turn" could move a container admitted for an identity pose.
fn rotation_value(plan: &Plan, value: &Value) -> Option<([f32; 3], f32)> {
    if value
        .as_str()
        .is_some_and(|s| crate::theme::any_token(plan, s).is_some())
    {
        return None;
    }
    crate::paint::rotation(value)
}

/// Signed degrees for a literal rotation on AppKit or the Android canvas.
pub fn planar_rotation(plan: &Plan, binding: &BindingsRow) -> Option<f32> {
    if !rotates(binding) {
        return None;
    }
    let value = crate::literal_value(plan, binding)?;
    planar_degrees(rotation_value(plan, &value)?)
}

/// Affine presenters turn a negative z axis into the opposite angle.
pub fn planar_degrees(([x, y, z], angle): ([f32; 3], f32)) -> Option<f32> {
    (x == 0. && y == 0.).then_some(if z < 0. { -angle } else { angle })
}

/// Sorted by property after applying the last declaration for each property.
#[derive(Clone, Debug, PartialEq)]
pub struct CssList(pub Cow<'static, [(u32, TransitionTiming)]>);

// The literal parser rejects non-finite timing components.
impl Eq for CssList {}

impl CssList {
    fn compatible(&self, other: &Self) -> bool {
        let delays = |&(bit, timing): &(u32, TransitionTiming)| (bit, timing.delay);
        self.0.iter().map(delays).eq(other.0.iter().map(delays))
    }

    pub fn apply(&self, policy: &mut Presentation) {
        for &(bit, timing) in self.0.iter() {
            match bit {
                64 => policy.background = timing,
                128 => policy.rotate = timing,
                _ => policy.timing[bit.trailing_zeros() as usize] = timing,
            }
            policy.transitions |= bit;
        }
    }
}

pub fn css_declaration(_: &Plan, _: &BindingsRow, value: &Value) -> Option<Declaration> {
    use TransitionProperty::Property as Named;
    let mut timings = BTreeMap::new();
    for row in Transitions::parse(transition_text(value)?).ok()?.0 {
        let bit = match row.property {
            Named(Property::Scale) => 1,
            Named(Property::Opacity) => 2,
            Named(Property::Translate) => 4,
            Named(Property::Height) => 8,
            Named(Property::BackgroundColor) => 64,
            Named(Property::Rotate) => 128,
            _ => return None,
        };
        timings.insert(bit, Presentation::timing(&row)?);
    }
    Some(Declaration::Transition(CssList(Cow::Owned(
        timings.into_iter().collect(),
    ))))
}

impl Presentation {
    pub fn styled(self) -> bool {
        self.continuous || self.touch != 0 || self.transitions != 0 || self.target
    }

    fn timing(row: &Transition) -> Option<TransitionTiming> {
        let mut t = TransitionTiming {
            duration: row.duration as f32,
            delay: row.delay as f32,
            ..Default::default()
        };
        if !t.delay.is_finite() || !t.duration.is_finite() {
            return None;
        }
        t.curve = match row.timing {
            TimingFunction::Easing(Easing::Linear) => 0,
            TimingFunction::Easing(Easing::Ease) => 1,
            TimingFunction::Easing(Easing::EaseIn) => 2,
            TimingFunction::Easing(Easing::EaseOut) => 3,
            TimingFunction::Easing(Easing::EaseInOut) => 4,
            TimingFunction::Easing(Easing::CubicBezier { x1, y1, x2, y2 }) => {
                [t.x1, t.y1, t.x2, t.y2] = [x1, y1, x2, y2].map(|n| n as f32);
                if !t.y1.is_finite() || !t.y2.is_finite() {
                    return None;
                }
                6
            }
            TimingFunction::Spring(spring) => {
                t.stiffness = spring.stiffness as f32;
                t.damping = spring.damping as f32;
                t.mass = spring.mass as f32;
                if !t.stiffness.is_finite()
                    || t.stiffness <= 0.0
                    || !t.damping.is_finite()
                    || !t.mass.is_finite()
                    || t.mass <= 0.0
                {
                    return None;
                }
                t.duration = spring.settle_time(1., 0.) as f32;
                5
            }
            _ => return None,
        };
        Some(t)
    }

    fn layout_transition(&mut self, text: &str) -> Option<()> {
        let rows = Transitions::parse(text).ok()?;
        self.transitions &= !16;
        if let Some(row) = rows.matching(Property::Layout) {
            self.layout = Self::timing(row)?;
            self.transitions |= 16;
        }
        Some(())
    }

    fn css(&mut self, plan: &Plan, b: &BindingsRow, parse: StyleLink, choices: bool) -> Option<()> {
        let mut first: Option<CssList> = None;
        crate::binding_closed_values(plan, b, |value| {
            if transition_text(&value)? == "none" {
                return Some(());
            }
            let Declaration::Transition(list) = parse(plan, b, &value)? else {
                return None;
            };
            match &first {
                Some(base) => (base.compatible(&list) && (choices || base == &list)).then_some(()),
                None => {
                    first = Some(list);
                    Some(())
                }
            }
        })?;
        self.transitions &= 16;
        if let Some(list) = first {
            list.apply(self);
        }
        Some(())
    }

    fn style(&mut self, plan: &Plan, b: &BindingsRow, parse: Option<StyleLink>) -> Option<()> {
        let id = StyleId::from_bit(b.id.into())?;
        if let Some(edge) = [
            StyleId::HitSlopTop,
            StyleId::HitSlopRight,
            StyleId::HitSlopBottom,
            StyleId::HitSlopLeft,
        ]
        .iter()
        .position(|side| *side == id)
        {
            let value = crate::literal_value(plan, b)?;
            let length = match value {
                Value::Number(n) => n as f32,
                _ => crate::computed::parse_pixel_length_open(value.as_str()?)?,
            };
            if !length.is_finite() {
                return None;
            }
            self.slop[edge] = length.max(0.);
            return Some(());
        }
        if id == StyleId::Transition {
            return self.css(plan, b, parse?, true);
        }
        let literal =
            crate::direct(&plan.code_at(b.expr), Opcode::Str).map(|id| plan.str(StrId(id)));
        if id == StyleId::LayoutTransition {
            if let Some(text) = literal {
                return self.layout_transition(text);
            }
            let mut first: Option<Presentation> = None;
            crate::code::closed_values(plan, b, |value| {
                let text = transition_text(&value)?;
                if text == "none" {
                    return Some(());
                }
                let mut arm = Presentation::default();
                arm.layout_transition(text)?;
                if let Some(base) = first {
                    arm.layout.duration = base.layout.duration;
                    if arm.transitions != base.transitions || arm.layout != base.layout {
                        return None;
                    }
                } else {
                    first = Some(arm);
                }
                Some(())
            })?;
            let base = first.unwrap_or_default();
            self.layout = base.layout;
            self.transitions = (self.transitions & !16) | base.transitions;
            return Some(());
        }
        let text = literal?;
        match id {
            StyleId::TouchAction => {
                self.touch = match text {
                    "auto" => 0,
                    "none" => 1,
                    "pan-x" => 2,
                    "pan-y" => 3,
                    _ => return None,
                }
            }
            StyleId::CornerShape => {
                self.continuous = match text {
                    "squircle" | "-exact-continuous" => true,
                    "round" => false,
                    _ => return None,
                }
            }
            _ => return None,
        }
        Some(())
    }
}

/// Check all choices and report whether any can move the box.
fn rotation_choices<const CHOICES: bool>(
    plan: &Plan,
    b: &BindingsRow,
    planar: bool,
) -> Option<bool> {
    let ty = crate::direct(&plan.code_at(b.expr), Opcode::LoadDerive)
        .map(|id| plan.derives[id as usize].ty);
    let mut moves = false;
    let mut check = |value: Value| {
        if ty.is_some_and(|ty| !value.conforms(plan, ty)) {
            return None;
        }
        let rotation = rotation_value(plan, &value)?;
        moves |= rotation.1 != 0.;
        (!planar || planar_degrees(rotation).is_some()).then_some(())
    };
    if let Some(value) = crate::literal_value(plan, b) {
        check(value)?;
    } else if CHOICES {
        // Persisted or host-supplied state can select an angle but cannot bound its values.
        let expr = crate::code::value_expr(plan, b)?;
        if crate::direct(&plan.code_at(expr), Opcode::LoadSlot).is_some() {
            return None;
        }
        crate::code::guarded_values::<0>(plan, b, check)?;
    } else {
        return None;
    }
    Some(moves)
}

pub fn carries(plan: &Plan, binding: &BindingsRow) -> bool {
    if rotates(binding) {
        return rotation_choices::<true>(plan, binding, false).is_some();
    }
    binding.kind == BindingKind::Style
        && (binding.id == StyleId::Scale as u16
            || (resolves_policy(binding)
                && Presentation::default()
                    .style(plan, binding, Some(css_declaration))
                    .is_some()))
}

/// A reduced-motion rule with no base transition selects an absent value
/// on the other branch (LLP 1223.001 D2).
pub fn transition_text(value: &Value) -> Option<&str> {
    match value {
        Value::Option(None) => Some("none"),
        _ => value.as_str().map(str::trim),
    }
}

/// The duration in seconds that a mount's layout timing text selects.
pub fn layout_duration(text: &str) -> Option<f32> {
    let mut policy = Presentation::default();
    policy.layout_transition(text)?;
    (policy.transitions & 16 != 0).then_some(policy.layout.duration)
}

fn layout_policy(plan: &Plan, binding: &BindingsRow) -> Option<Presentation> {
    if binding.kind != BindingKind::Style || binding.id != StyleId::LayoutTransition as u16 {
        return None;
    }
    let mut policy = Presentation::default();
    policy.style(plan, binding, None)?;
    Some(policy)
}

/// A layout declaration that can move a box selects the Android presenter.
pub fn uses_layout_motion(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|b| layout_policy(plan, &b).is_some_and(|p| p.transitions & 16 != 0))
}

pub(crate) fn android_motion_refusal(
    plan: &Plan,
    b: &BindingsRow,
    painted_leaf: bool,
) -> Option<&'static str> {
    if b.kind != BindingKind::Style {
        return None;
    }
    let style = StyleId::from_bit(b.id.into())?;
    match style {
        StyleId::LayoutTransition => layout_policy(plan, b)
            .is_none_or(|p| !painted_leaf && p.transitions & 16 != 0)
            .then_some("value.style.layout_transition"),
        StyleId::Rotate | StyleId::RotateAxis => {
            if planar_rotation(plan, b).is_some_and(|angle| angle % 360. == 0. || painted_leaf) {
                return None;
            }
            Some(if style == StyleId::Rotate {
                "value.style.rotate"
            } else {
                "value.style.rotate_axis"
            })
        }
        _ => None,
    }
}

/// AppKit plays layout, scale, opacity, translation and background color on native layers.
pub(crate) fn transition_supported(
    plan: &Plan,
    binding: &BindingsRow,
    host: AdmissionHost,
    parse: StyleLink,
) -> bool {
    let mut policy = Presentation::default();
    let valid = if binding.id == StyleId::Transition as u16 {
        policy.css(plan, binding, parse, host != AdmissionHost::AppKit)
    } else {
        policy.style(plan, binding, None)
    };
    valid.is_some()
        && (host != AdmissionHost::AppKit || policy.transitions & !(64 | 16 | 0b111) == 0)
}

fn drag(plan: &Plan, handle: NodesId, photo: bool) -> Option<(NodesId, u32)> {
    let node = plan.node(handle);
    let prop = if photo {
        PropId::TransformDragFor
    } else {
        PropId::HeightDragFor
    };
    let name = literal_prop(plan, &node, prop)?;
    let hears = |kind| node.handlers.iter().any(|h| plan.handler(h).event == kind);
    if !(if photo {
        hears(EventKind::Transformrelease) && hears(EventKind::Transformgeometry)
    } else {
        hears(EventKind::Heightrelease)
    }) {
        return None;
    }
    let mut parent = handle;
    let mut found = None;
    for depth in 1..=plan.nodes.len() as u32 {
        let Some(id) = enclosing(plan, parent) else {
            break;
        };
        parent = id;
        if literal_prop(plan, &plan.node(id), PropId::Id) == Some(name) {
            if found.is_some() || (photo && enclosing(plan, id).is_none()) {
                return None;
            }
            found = Some((id, depth));
        }
    }
    found
}

/// Photo drags use an unrotated coordinate system from the handle to the root.
/// The target receives translation and scale from the gesture presenter.
fn photo_rotation<const CHOICES: bool>(
    plan: &Plan,
    handle: NodesId,
) -> Option<(NodesId, BindingsId)> {
    crate::ancestor_nodes(plan, Some(handle), None)
        .into_iter()
        .find_map(|node| {
            let (id, angle) = plan
                .node(node)
                .bindings
                .iter()
                .filter_map(|id| {
                    let b = plan.binding(id);
                    (b.kind == BindingKind::Style && b.id == StyleId::Rotate as u16)
                        .then_some((id, b))
                })
                .last()?;
            (rotation_choices::<CHOICES>(plan, &angle, false) == Some(true)).then_some((node, id))
        })
}

/// A missing, ambiguous or computed target must not leave an inert handle.
pub fn invalid_handles(plan: &Plan) -> impl Iterator<Item = (u32, &'static str)> + '_ {
    plan.nodes.iter().enumerate().filter_map(|(i, node)| {
        let prop = |id: PropId| {
            node.bindings
                .iter()
                .map(|b| plan.binding(b))
                .any(|b| b.kind == BindingKind::Prop && b.id == id as u16)
        };
        let photo = prop(PropId::TransformDragFor);
        let sheet = prop(PropId::HeightDragFor);
        let geometry = node
            .handlers
            .iter()
            .any(|h| plan.handler(h).event == EventKind::Transformgeometry);
        if !photo && !sheet && !geometry {
            return None;
        }
        let handle = NodesId(i as u32);
        if photo == sheet || photo != geometry || drag(plan, handle, photo).is_none() {
            return Some((
                handle.0,
                if photo || geometry {
                    "transformDragFor"
                } else {
                    "heightDragFor"
                },
            ));
        }
        if photo {
            return photo_rotation::<true>(plan, handle).map(|(node, _)| (node.0, "rotate"));
        }
        None
    })
}

pub fn grouped_row(b: &BindingsRow) -> bool {
    b.kind == BindingKind::Prop && !b.written && b.id == PropId::GroupedRowSeparator as u16
}

// Only delete= generates a trailing action. An authored swipe can use the same id.
fn generated_delete(b: &BindingsRow) -> bool {
    b.kind == BindingKind::Prop && !b.written && b.id == PropId::SwipeTrailing as u16
}

pub fn has_grouped_delete(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        let bindings = || node.bindings.iter().map(|id| plan.binding(id));
        bindings().any(|b| generated_delete(&b)) && bindings().any(|b| grouped_row(&b))
    })
}

// A leading grouped symbol has a reserved slot. UIKit supplies the glyph
// size only while the author leaves its fitting and typography to the cell.
fn list_symbol(plan: &Plan, node: &NodesRow) -> bool {
    if node.node_type != exact_schema::NodeType::Image as u8 {
        return false;
    }
    let mut leading = false;
    for b in node.bindings.iter().map(|id| plan.binding(id)) {
        if b.kind != BindingKind::Style {
            continue;
        }
        use exact_schema::StyleId as S;
        match StyleId::from_bit(b.id.into()) {
            Some(S::Width | S::Height | S::FontSize | S::FontWeight | S::ObjectFit)
                if b.written =>
            {
                return false
            }
            Some(S::Width) => {
                leading = crate::literal_value(plan, &b)
                    .is_some_and(|v| v.as_str() == Some("-exact-grouped-symbol-width"))
            }
            _ => {}
        }
    }
    leading
}

fn grouped_edges(plan: &Plan, node: &NodesRow) -> u32 {
    let mut edges = 1;
    for b in node.bindings.iter().map(|id| plan.binding(id)) {
        if matches!(
            AdmissionHost::CURRENT,
            AdmissionHost::UIKit | AdmissionHost::Portable
        ) && generated_delete(&b)
        {
            edges |= 16;
        } else if b.written && b.kind == BindingKind::Style {
            edges |= match StyleId::from_bit(b.id.into()) {
                Some(StyleId::BorderWidthTop | StyleId::BorderStyleTop) => 2,
                Some(
                    StyleId::BorderWidthBottom
                    | StyleId::BorderStyleBottom
                    | StyleId::BackgroundImage,
                ) => 4,
                _ => 0,
            };
        }
    }
    edges
}

pub fn resolve(plan: &Plan) -> Policies {
    resolve_with(plan, Some(css_declaration))
}

pub(crate) fn resolve_with(plan: &Plan, parse: Option<StyleLink>) -> Policies {
    let mut rows = BTreeMap::<u32, Presentation>::new();
    let selection = crate::uses_selection_group(plan);
    for (i, node) in plan.nodes.iter().enumerate() {
        let mut row = Presentation::default();
        if matches!(
            AdmissionHost::CURRENT,
            AdmissionHost::UIKit | AdmissionHost::Portable
        ) && list_symbol(plan, &node)
        {
            row.grouped_edges = 8;
        }
        for b in node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(|b| resolves_policy(b) || grouped_row(b))
        {
            if b.kind == BindingKind::Style {
                row.style(plan, &b, parse);
            } else if grouped_row(&b) {
                row.grouped_edges = grouped_edges(plan, &node);
            } else {
                let photo = b.id == PropId::TransformDragFor as u16;
                if let Some((target, depth)) = drag(plan, NodesId(i as u32), photo) {
                    rows.entry(target.0).or_default().target = true;
                    row.depth = depth;
                    row.photo = photo;
                }
            }
        }
        let hears = |event| {
            node.handlers
                .iter()
                .any(|id| plan.handler(id).event == event)
        };
        if hears(EventKind::Pan) {
            row.touch |= 4;
            if hears(EventKind::Panrelease) {
                row.touch |= 8;
            }
            if hears(EventKind::Pancancel) {
                row.touch |= 16;
            }
        }
        if selection {
            row.selection = crate::style_selection::selection_boundary(plan, &node);
        }
        if row.styled()
            || row.slop != [0.; 4]
            || row.depth != 0
            || row.selection.is_some()
            || row.grouped_edges != 0
        {
            let entry = rows.entry(i as u32).or_default();
            row.target = entry.target;
            *entry = row;
        }
    }
    rows.into_iter().collect()
}

/// A scale uses the translation channel to keep its pivot still. A separately
/// authored translation or gesture must retain its own timing and position.
pub fn scale_origin(plan: &Plan, node: &NodesRow, b: &BindingsRow) -> bool {
    b.kind == BindingKind::Style
        && b.id == StyleId::TransformOrigin as u16
        && crate::direct(&plan.code_at(b.expr), Opcode::Str).is_some()
        && !may_have_gesture(plan, node)
        && !node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .any(|binding| {
                binding.kind == BindingKind::Style
                    && matches!(
                        StyleId::from_bit(binding.id.into()),
                        Some(
                            StyleId::Translate
                                | StyleId::TranslatePercent
                                | StyleId::TranslateZ
                                | StyleId::Rotate
                                | StyleId::RotateAxis
                                | StyleId::LayoutTransition
                        )
                    )
            })
}

pub fn has_gesture(plan: &Plan, node: &NodesRow) -> bool {
    matches!(
        gesture_owner::<false>(plan, node),
        Some(Gesture::Optional | Gesture::Present)
    )
}

/// An opaque dataset can still publish a gesture. Keep the bridge available
/// and leave its translation channel free.
pub fn may_have_gesture(plan: &Plan, node: &NodesRow) -> bool {
    gesture_owner::<false>(plan, node) != Some(Gesture::Absent)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Gesture {
    Absent,
    Optional,
    Present,
}

/// A gesture row takes the transform while its key is present. NativeProps
/// omits an absent optional value, so a changing gesture can need both presenters.
pub fn uses_box_transform(plan: &Plan, node: &NodesRow, vector: bool) -> bool {
    let (mut rotation, mut scale) = (None, None);
    for b in node.bindings.iter().map(|id| plan.binding(id)) {
        if resolves_policy(&b) {
            return true;
        }
        if b.kind == BindingKind::Style {
            match StyleId::from_bit(b.id.into()) {
                Some(StyleId::Rotate) => rotation = Some(b),
                Some(StyleId::Scale) if !vector => scale = Some(b),
                _ => {}
            }
        }
    }
    let moves = rotation.is_some_and(|b| rotation_choices::<true>(plan, &b, false) != Some(false))
        || scale.is_some_and(
            |b| !matches!(crate::literal_value(plan, &b), Some(Value::Number(n)) if n as f32 == 1.),
        );
    moves && gesture_owner::<true>(plan, node) != Some(Gesture::Present)
}

/// A decoded dataset can supply the serialized value directly. An open
/// string cannot establish which presenter owns the transform.
/// Only product selection needs to prove that a key is always present.
fn gesture_owner<const PRESENCE: bool>(plan: &Plan, node: &NodesRow) -> Option<Gesture> {
    let mut datasets = node
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::Dataset as u16);
    let Some(dataset) = datasets.next() else {
        return Some(Gesture::Absent);
    };
    if datasets.next().is_some() {
        return None;
    }
    if let Some(id) = crate::direct(&plan.code_at(dataset.expr), Opcode::Str) {
        return Some(if gesture_spec(plan.str(StrId(id))).is_some() {
            Gesture::Present
        } else {
            Gesture::Absent
        });
    }
    gesture_dataset::<PRESENCE>(plan, node.arm, dataset.expr)
}

pub fn pane_layout(dataset: &str) -> Option<String> {
    exact_core_eval::native_props::string_property(dataset, "pane-layout").filter(|mode| {
        matches!(
            mode.as_str(),
            "split" | "horizontal" | "vertical" | "overlay"
        )
    })
}

pub fn gesture_spec(dataset: &str) -> Option<String> {
    exact_core_eval::native_props::string_property(dataset, "exact-gesture")
}

pub fn markdown_links(dataset: &str) -> bool {
    exact_core_eval::native_props::string_property(dataset, "markdown-links").as_deref()
        == Some("true")
}

// Dataset keys are unconditional literals. A branch may compute a value,
// but a key written on just one path cannot establish gesture ownership.
fn gesture_dataset<const PRESENCE: bool>(
    plan: &Plan,
    arm: Option<exact_plan::ArmsId>,
    code: exact_plan::Code,
) -> Option<Gesture> {
    use exact_plan::{bytecode::instructions_of, Opcode as Op, Stdlib, TypeKind, TypesId};
    #[derive(Clone, Copy, PartialEq)]
    enum Input {
        Literal(bool),
        Present,
        Optional,
    }
    use Input::*;
    fn merge(stack: &mut [Input], other: &[Input]) -> Option<()> {
        if stack.len() != other.len() {
            return None;
        }
        for (a, b) in stack.iter_mut().zip(other) {
            if a != b {
                *a = if *a == Optional || *b == Optional {
                    Optional
                } else {
                    Present
                };
            }
        }
        Some(())
    }
    let scalar = |kind| matches!(kind, TypeKind::String | TypeKind::Bool | TypeKind::Number);
    let mut stack = Vec::new();
    let mut joins: BTreeMap<usize, Vec<Input>> = BTreeMap::new();
    let mut callback_end = 0;
    let mut falls_through = true;
    let mut ops = instructions_of(plan.code_at(code));
    while let Some(instruction) = ops.next() {
        let op = instruction.ok()?;
        if op.pc < callback_end {
            continue;
        }
        if let Some(incoming) = joins.remove(&op.pc) {
            if falls_through {
                merge(&mut stack, &incoming)?;
            } else {
                stack = incoming;
                falls_through = true;
            }
        } else if !falls_through {
            continue;
        }
        let id = op.args[0] as usize;
        let pop = match op.op {
            Op::NativeProps => {
                if !joins.is_empty()
                    || stack.len() != 2 * id
                    || ops.next()?.ok()?.op != Op::Return
                    || ops.next().is_some()
                {
                    return None;
                }
                let mut gesture = Gesture::Absent;
                for pair in stack.chunks_exact(2) {
                    let Literal(key) = pair[0] else { return None };
                    if key && gesture != Gesture::Present {
                        gesture = if pair[1] == Optional {
                            Gesture::Optional
                        } else {
                            Gesture::Present
                        };
                    }
                }
                return Some(gesture);
            }
            Op::Jump | Op::JumpIfFalse | Op::JumpIfNone => {
                if op.op == Op::JumpIfFalse {
                    stack.pop()?;
                }
                if let Some(incoming) = joins.get_mut(&id) {
                    merge(incoming, &stack)?;
                } else {
                    joins.insert(id, stack.clone());
                }
                falls_through = op.op != Op::Jump;
                continue;
            }
            Op::Map | Op::Filter => {
                callback_end = id;
                1
            }
            Op::DropLocal => continue,
            Op::Some | Op::Unwrap | Op::Field | Op::Neg | Op::Not => 1,
            Op::Pop | Op::BindLocal => {
                stack.pop()?;
                continue;
            }
            Op::Call => Stdlib::from_wire(id as u8)?.arity(),
            Op::List => id,
            Op::Record => plan.type_(TypesId(id as u32)).fields.len as usize,
            Op::Add
            | Op::Sub
            | Op::Mul
            | Op::Div
            | Op::Rem
            | Op::Eq
            | Op::Ne
            | Op::Lt
            | Op::Le
            | Op::Gt
            | Op::Ge
            | Op::Concat => 2,
            Op::Return
            | Op::Send
            | Op::Command
            | Op::StoreSlot
            | Op::Refresh
            | Op::MoreResource
            | Op::RetryResource => return None,
            Op::Number
            | Op::Bool
            | Op::Str
            | Op::None
            | Op::Unit
            | Op::LoadSlot
            | Op::LoadDerive
            | Op::LoadResource
            | Op::LoadParam
            | Op::LoadItem
            | Op::LoadIndex
            | Op::LoadBound
            | Op::LoadLocal
            | Op::PendingResource
            | Op::FailedResource
            | Op::CurrentResource
            | Op::FailureResource
            | Op::HasMoreResource
            | Op::CappedResource
            | Op::PendingMoreResource
            | Op::FailedMoreResource
            | Op::FailureMoreResource
            | Op::PendingMutation
            | Op::FailedMutation
            | Op::FailureMutation => 0,
        };
        let start = stack.len().checked_sub(pop)?;
        stack.truncate(start);
        stack.push(match op.op {
            Op::Str if joins.is_empty() => Literal(plan.str(StrId(id as u32)) == "exact-gesture"),
            Op::Str | Op::Bool | Op::Number | Op::Some | Op::Concat => Present,
            Op::LoadSlot if PRESENCE && scalar(plan.type_(plan.slots.get(id)?.ty).kind) => Present,
            Op::LoadItem | Op::LoadBound | Op::LoadIndex
                if PRESENCE
                    && crate::code::frame_kind(plan, arm, op.op, op.args[0])
                        .is_some_and(scalar) =>
            {
                Present
            }
            // At-read derives and component arguments can bypass settlement's type check.
            Op::LoadDerive
                if PRESENCE
                    && plan
                        .derives
                        .get(id)
                        .is_some_and(|d| !d.unsettled && scalar(plan.type_(d.ty).kind)) =>
            {
                Present
            }
            _ => Optional,
        });
    }
    None
}
