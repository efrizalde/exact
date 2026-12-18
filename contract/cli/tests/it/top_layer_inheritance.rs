//! What an open top-layer box inherits for point reads from the tree it is
//! lifted out of: it escapes its ancestors' clips and transforms, not their
//! `inert` (HTML's inert subtrees, which only a modal `dialog` escapes) nor
//! their `pointer-events` and `visibility` (CSS inheritance follows the
//! tree, not the top layer).

use crate::exact_runner::{Kernel, Offer};
use exact_core_eval::{calls, lower_linked, run, Scope, Step, Trap};
use exact_kernel_style::{PointerEvents, PropId, StyleId, Visibility};
use exact_plan::{SlotsId, Stdlib, Value};
use exact_scene::{flag, Entry, Item, Kind, Node, Presentation, Producer, Tables};
use std::rc::Rc;

/// Present each open layer with its logical ancestors. Only the layer has
/// geometry. The scene uses the ancestor flags and sheet entry for inertness.
fn layer(kernel: &Kernel, name: &str) -> Producer {
    let root = kernel.find_by_id(name)[0];
    let mut path: Vec<_> =
        std::iter::successors(Some(root), |&id| kernel.node(id).unwrap().parent).collect();
    let mut tables = Tables::default();
    tables.roots.push(path.pop().unwrap());
    let mut pending = tables.roots.clone();
    while let Some(id) = pending.pop() {
        let n = kernel.node(id).unwrap();
        let mut node = Node {
            node: id,
            generation: 1,
            kind: Kind::Box as u32,
            ..Default::default()
        };
        if n.props.bool(PropId::Inert) == Some(true) {
            node.flags |= flag::AUTHOREDINERT;
        }
        if n.props.str(PropId::SemanticTag) == Some("dialog") && !n.props.contains(PropId::Popover)
        {
            let entry = Entry::new(1, id, 1, 0, Presentation::Sheet as u32, 0, 0, 0);
            tables.sides.entries.insert(1, (entry, String::new()));
        }
        let children = if let Some(next) = path.pop() {
            vec![next]
        } else {
            // A point read considers every visible pointer target, even without a handler.
            if n.computed_row(StyleId::PointerEvents, |s| s.pointer_events) != PointerEvents::None
                && n.computed_row(StyleId::Visibility, |s| s.visibility) == Visibility::Visible
            {
                node.flags |= flag::PRESSABLE;
            }
            node.x = n.frame.x;
            node.y = n.frame.y;
            node.width = n.frame.width;
            node.height = n.frame.height;
            if id != root {
                let parent = kernel.node(n.parent.unwrap()).unwrap().frame;
                node.x -= parent.x;
                node.y -= parent.y;
            }
            let mut children = n.children();
            children.retain(|&child| {
                let props = kernel.node(child).unwrap().props;
                !props.contains(PropId::Popover) && props.str(PropId::SemanticTag) != Some("dialog")
            });
            children
        };
        pending.extend(children.iter().rev().copied());
        tables.items.push(Item { node, children });
    }
    let mut scene = Producer::new(1, 1).unwrap();
    scene.walked(tables).unwrap();
    scene
}

struct PointHost<'a> {
    layers: Vec<Producer>,
    kernel: &'a Kernel,
    hit: SlotsId,
    value: Value,
}

impl Scope for PointHost<'_> {
    fn geometry(&mut self, op: Stdlib, args: &[Value], pc: usize) -> Result<Value, Trap> {
        let (Stdlib::ElementFromPoint, [Value::Number(x), Value::Number(y)]) = (op, args) else {
            return Err(Trap::Malformed { pc });
        };
        let id = self.layers.iter().rev().find_map(|layer| {
            let scene = layer.snapshot();
            let hit = scene.hit(*x as f32, *y as f32, &|_| (0., 0.));
            std::iter::successors(hit, |&node| scene.parent(node))
                .find_map(|node| self.kernel.node(node)?.props.str(PropId::Id))
        });
        Ok(id.map_or(Value::NONE, |id| Value::some(Value::str(id))))
    }
    fn slot(&mut self, slot: SlotsId, pc: usize) -> Result<Value, Trap> {
        (slot == self.hit)
            .then(|| self.value.clone())
            .ok_or(Trap::Malformed { pc })
    }
    fn store(&mut self, slot: SlotsId, value: Value, pc: usize) -> Result<(), Trap> {
        if slot != self.hit {
            return Err(Trap::WriteNotDeclared { pc, slot: slot.0 });
        }
        self.value = value;
        Ok(())
    }
    fn executable(&self, _: u32) -> Option<Rc<[Step]>> {
        None
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        region.is_none().then_some(0)
    }
}

/// `elementFromPoint` at (x, y) once the boxes named `open` are open in the
/// top layer, in an app whose view is `view`.
fn hit_with(view: &str, open: &[&str], (x, y): (u32, u32)) -> Option<String> {
    let source = format!(
        r#"component App
  state hit = "unset"
  action read
    hit = match elementFromPoint({x}, {y}) {{ case some(id) => id, case none => "none" }}
  view
    column
{view}
      button press=read testId="read" position="absolute" top=500
        text "read"
"#
    );
    let plan = contract::compile(&source).unwrap();
    let snapshot = exact_core_engine::project_static_snapshot(&plan, &[]).unwrap();
    let mut kernel = Kernel::from_tree(snapshot.tree().clone());
    kernel
        .compute_layout(kernel.roots()[0], Offer::definite(400., 800.))
        .unwrap();
    let mut host = PointHost {
        layers: open.iter().map(|name| layer(&kernel, name)).collect(),
        kernel: &kernel,
        hit: SlotsId(
            plan.slots
                .iter()
                .position(|s| plan.str(s.name) == "hit")
                .unwrap() as u32,
        ),
        value: snapshot.slot("hit").unwrap().clone(),
    };
    let read = plan
        .actions
        .iter()
        .find(|a| plan.str(a.name) == "read")
        .unwrap();
    let steps = lower_linked(plan.code(read.body), |op, call| match call {
        Some(Stdlib::ElementFromPoint) => Some(calls::element_from_point),
        Some(other) => calls::handler(other),
        None => exact_core_eval::handler(op),
    })
    .unwrap();
    run(&steps, &plan, &mut host).unwrap();
    host.value.as_str().map(str::to_owned)
}

/// A popover open under an `inert` ancestor is not reached, and its button
/// is once `inert` goes; it inherits `visibility` and `pointer-events` from
/// its ancestors, which its button can set again.
#[test]
fn an_open_popover_inherits_inert_visibility_and_pointer_events() {
    let hit = |page: &str, button: &str| {
        let view = format!(
            r#"      column id="page" height=400 {page}
        column id="pop" popover="auto" position="absolute" left=0 top=0 width=200 height=100
          button id="pop-button" width=100 height=40 {button}
            text "pop""#
        );
        hit_with(&view, &["pop"], (20, 20))
    };
    assert_eq!(hit("", "").as_deref(), Some("pop-button"));
    assert_eq!(
        hit("inert=true", "").as_deref(),
        Some("none"),
        "inert above it"
    );
    let hidden = r#"visibility="hidden""#;
    assert_eq!(hit(hidden, "").as_deref(), Some("none"), "hidden above it");
    assert_eq!(
        hit(hidden, r#"visibility="visible""#).as_deref(),
        Some("pop-button"),
        "visible again on the button"
    );
    let none = r#"pointer-events="none""#;
    assert_eq!(
        hit(none, "").as_deref(),
        Some("none"),
        "no pointer events above it"
    );
    assert_eq!(
        hit(none, r#"pointer-events="auto""#).as_deref(),
        Some("pop-button"),
        "auto again on the button"
    );
}

/// A modal `dialog` escapes the inertness of its ancestors (HTML's modal
/// dialogs), whether or not its host reports it open, and so does a popover
/// open inside it; `inert` on the dialog itself still holds, and a dialog
/// that is a popover is not modal.
#[test]
fn a_modal_dialog_escapes_an_inert_ancestor_but_not_its_own_inert() {
    let view = |dialog: &str| {
        format!(
            r#"      column id="page" height=400 inert=true
        dialog id="dialog" position="absolute" left=0 top=0 width=200 height=200 {dialog}
          button id="dialog-button" width=100 height=40
            text "dialog"
          column id="menu" popover="auto" position="absolute" left=0 top=100 width=100 height=40
            button id="menu-button" width=100 height=40
              text "menu""#
        )
    };
    let open = ["dialog", "menu"];
    assert_eq!(
        hit_with(&view(""), &open, (20, 20)).as_deref(),
        Some("dialog-button")
    );
    assert_eq!(
        hit_with(&view(""), &open, (20, 120)).as_deref(),
        Some("menu-button"),
        "a popover open in the dialog"
    );
    assert_eq!(
        hit_with(&view(""), &["menu"], (20, 120)).as_deref(),
        Some("menu-button"),
        "the dialog not in the host's top layer, as iOS's sheet is not"
    );
    assert_eq!(
        hit_with(&view(r#"popover="manual""#), &open, (20, 20)).as_deref(),
        Some("none"),
        "a dialog that is a popover is not modal"
    );
    assert_eq!(
        hit_with(&view("inert=true"), &open, (20, 20)).as_deref(),
        Some("none"),
        "inert itself"
    );
    assert_eq!(
        hit_with(&view("inert=true"), &open, (20, 120)).as_deref(),
        Some("none")
    );
}

#[test]
fn the_last_open_box_wins_only_inside_its_frame() {
    let view = r#"      column id="wide" popover="manual" position="absolute" left=0 top=0 width=200 height=100
      column id="small" popover="manual" position="absolute" left=10 top=10 width=40 height=40"#;
    let open = ["wide", "small"];
    assert_eq!(hit_with(view, &open, (20, 20)).as_deref(), Some("small"));
    assert_eq!(
        hit_with(view, &["small", "wide"], (20, 20)).as_deref(),
        Some("wide")
    );
    assert_eq!(hit_with(view, &open, (50, 20)).as_deref(), Some("wide"));
    assert_eq!(hit_with(view, &open, (200, 20)).as_deref(), Some("none"));
}
