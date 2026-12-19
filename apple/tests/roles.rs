//! The product screen's roles and states reach the Apple consumer, and change in place, in the
//! current engine's sessions: a core product has no registry to select them by.
#![cfg(not(exact_core_product))]
use exact_apple_session::*;
use exact_engine_api::{Acknowledgement, Engine, Event, Metrics, Platform, Verdict};
use exact_scene::{state, Authored, Revision, Role, Snapshot};
extern "C" {}
struct Measured;
impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let w = (text.chars().count() as f32 * size * 0.5).min(width);
        Metrics {
            width: w,
            height: size,
            baseline: size * 0.8,
        }
    }
}
/// The fixture, booted with the selection its generated registry makes.
fn boot(select: Option<unsafe extern "C" fn(*mut std::ffi::c_void)>) -> Session {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../apps/product-tabs/app.contract"
    );
    let plan = contract::compile_path(std::path::Path::new(path)).unwrap();
    let registry = unsafe {
        let raw = exact_apple_session::links::exact_links_create();
        if let Some(select) = select {
            select(raw);
        }
        exact_apple_session::links::Registry::take(raw)
    };
    assert!(registry.open_at_creation);
    Session::boot::<true>(&plan.encode(), 1, 390., 800., 17., Box::new(Measured)).unwrap()
}
/// The next revision, applied by the Apple consumer and acknowledged as presented.
fn presented(s: &mut Session, held: &mut Snapshot) -> Revision {
    let r = s
        .engine()
        .unwrap()
        .take_revision()
        .unwrap()
        .expect("a revision");
    unsafe {
        let raw = exact_snapshot_create();
        let ok = exact_snapshot_apply(raw, (&r as *const Revision).cast());
        let mut len = 0;
        let at = exact_snapshot_error(raw, &mut len);
        let error = String::from_utf8_lossy(std::slice::from_raw_parts(at, len)).into_owned();
        exact_snapshot_free(raw);
        // A change needs the consumer that holds its base; the scene's own consumer checks it.
        assert!(ok || r.header.whole == 0, "{error}");
    }
    held.apply(&r).unwrap();
    r.presentable(exact_scene::Host::Uikit).unwrap();
    let h = r.header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(s.engine().unwrap().acknowledge(ack), Verdict::Accepted);
    r
}
fn named(held: &Snapshot, name: &str) -> u32 {
    let found = held
        .reading_order()
        .into_iter()
        .filter(|&n| held.name(n).as_deref() == Some(name));
    let found: Vec<u32> = found
        .filter(|&n| held.role(n) != Some(Role::Text))
        .collect();
    assert_eq!(found.len(), 1, "one element named {name}: {found:?}");
    found[0]
}
fn row(held: &Snapshot, node: u32) -> (Authored, String) {
    held.row::<Authored>(node).cloned().unwrap_or_default()
}
fn press(s: &mut Session, held: &mut Snapshot, name: &str) -> Revision {
    let node = named(held, name);
    let generation = held.item(node).unwrap().node.generation;
    let revision = held.header.revision;
    let input = Box::new(Event::Press { node });
    assert_eq!(
        s.engine().unwrap().post(Event::Shown {
            revision,
            generation,
            input
        }),
        Verdict::Queued
    );
    assert_eq!(s.engine().unwrap().run(), Verdict::Accepted);
    presented(s, held)
}
#[test]
fn the_product_screen_presents_its_roles_and_states_and_changes_them_in_place() {
    screen(accessibility::exact_links_accessibility_walk);
}
#[test]
fn receipts_carry_the_same_states_and_changes() {
    screen(accessibility::exact_links_accessibility_receipts);
}
fn screen(selection: unsafe extern "C" fn(*mut std::ffi::c_void)) {
    let (mut s, mut held) = (boot(Some(selection)), Snapshot::default());
    presented(&mut s, &mut held);
    let role = |held: &Snapshot, name| held.role(named(held, name));
    assert_eq!(role(&held, "Sections"), Some(Role::Tablist));
    assert_eq!(role(&held, "Details"), Some(Role::Tab));
    assert_eq!(role(&held, "Filter"), Some(Role::Radiogroup));
    assert_eq!(role(&held, "All"), Some(Role::Radio));
    assert_eq!(role(&held, "Options"), Some(Role::Group));
    assert_eq!(role(&held, "Return policy"), Some(Role::Link));
    assert_eq!(role(&held, "Upload"), Some(Role::Progressbar));
    let state = |held: &Snapshot, name| row(held, named(held, name)).0.state;
    assert_eq!(state(&held, "Details"), state::SELECTED);
    assert_eq!(state(&held, "Reviews"), 0);
    assert_eq!(state(&held, "All"), state::CHECKED);
    assert_eq!(state(&held, "Sort by price"), 0);
    assert_eq!(state(&held, "Loading reviews"), state::BUSY);
    let upload = row(&held, named(&held, "Upload")).0;
    assert_eq!((upload.state, upload.value), (state::VALUED, 400_000));
    let panel = held
        .reading_order()
        .into_iter()
        .find(|&n| held.role(n) == Some(Role::Tabpanel));
    assert_eq!(row(&held, panel.unwrap()).0.state, state::BUSY);
    // Each state change is an upsert of the nodes' rows; no node is replaced.
    let changes: [(&str, &[(&str, u32)]); 4] = [
        ("Reviews", &[("Details", 0), ("Reviews", state::SELECTED)]),
        ("Open", &[("All", 0), ("Open", state::CHECKED)]),
        ("Sort by price", &[("Sort by price", state::PRESSED)]),
        ("Reload", &[]),
    ];
    for (target, expected) in changes {
        let generations: Vec<_> = held
            .all_reading_order()
            .iter()
            .map(|&n| held.item(n).unwrap().node)
            .collect();
        let r = press(&mut s, &mut held, target);
        assert_eq!(r.header.whole, 0, "{target}: a change");
        for n in &r.nodes {
            let old = generations.iter().find(|o| o.node == n.node);
            assert!(
                old.is_none_or(|o| o.generation == n.generation),
                "{target} replaced {}",
                n.node
            );
        }
        for (name, bits) in expected {
            assert_eq!(state(&held, name), *bits, "{name} after {target}");
        }
    }
    assert_eq!(row(&held, panel.unwrap()).0.state, 0, "busy off");
    press(&mut s, &mut held, "Upload more");
    assert_eq!(row(&held, named(&held, "Upload")).0.value, 800_000);
    press(&mut s, &mut held, "Hide promo");
    let promo = held.parent(
        held.reading_order()
            .into_iter()
            .find(|&n| held.name(n).as_deref() == Some("Free shipping this week"))
            .unwrap(),
    );
    assert_eq!(row(&held, promo.unwrap()).0.state, state::HIDDEN);
    press(&mut s, &mut held, "Delete item");
    assert_eq!(role(&held, "Delete item?"), Some(Role::Alertdialog));
}
/// CoreEngine automatically carries authored accessibility state from the plan.
#[test]
fn core_engine_carries_authored_accessibility_state_directly() {
    let (mut s, mut held) = (boot(None), Snapshot::default());
    presented(&mut s, &mut held);
    assert_eq!(row(&held, named(&held, "Details")).0.state, state::SELECTED);
    assert_eq!(held.role(named(&held, "Details")), Some(Role::Tab));
}

#[cfg(exact_vectors)]
#[test]
fn an_svg_changes_its_name_and_becomes_decorative_in_place() {
    let plan = contract::compile(
        r#"component App:
  state label = "Food"
  action change:
    label = (label == "Food" ? "Lunch" : (label == "Lunch" ? "" : "Food"))
  view:
    column:
      for food in ["First", "Second"] key=food:
        svg width=30 height=30 viewBox="0 0 30 30" aria-label=(food == "First" ? label : food):
          circle cx=15 cy=15 r=10 fill="red"
      button "Change" press=change
"#,
    )
    .unwrap();
    let mut s =
        Session::boot::<true>(&plan.encode(), 1, 390., 800., 17., Box::new(Measured)).unwrap();
    let mut held = Snapshot::default();
    presented(&mut s, &mut held);
    let chart = named(&held, "Food");
    let other = named(&held, "Second");
    let key = held.item(chart).unwrap().node.key();
    assert_eq!(held.role(chart), Some(Role::Image));
    for (name, role) in [
        ("Lunch", Role::Image),
        ("", Role::None),
        ("Food", Role::Image),
    ] {
        let delta = press(&mut s, &mut held, "Change");
        assert!(delta.vectors.is_empty());
        assert_eq!(held.item(chart).unwrap().node.key(), key);
        assert_eq!(held.name(chart).as_deref(), Some(name));
        assert_eq!(held.role(chart), Some(role));
        assert_eq!(held.name(other).as_deref(), Some("Second"));
        assert_eq!(held.role(other), Some(Role::Image));
    }
}

#[test]
fn labelled_artwork_has_one_authored_image_role_without_an_image_node() {
    let plan = contract::compile(
        r#"component App:
  view:
    column role="img" aria-label="Chart":
      text "Example"
"#,
    )
    .unwrap();
    let mut s =
        Session::boot::<true>(&plan.encode(), 1, 390., 800., 17., Box::new(Measured)).unwrap();
    let mut held = Snapshot::default();
    presented(&mut s, &mut held);
    let chart = named(&held, "Chart");
    assert_eq!(held.role(chart).unwrap().name(), "image");
    let item = held.item(chart).unwrap();
    assert_eq!(item.node.kind, exact_scene::Kind::Box as u32);
    assert_eq!(item.children.len(), 1);
    assert_eq!(held.name(item.children[0]).as_deref(), Some("Example"));
}

#[test]
fn checked_buttons_present_on_uikit_and_toggle_in_place() {
    for (name, role) in [("switch", Role::Switch), ("checkbox", Role::Checkbox)] {
        check_toggle(name, role);
    }
}

fn check_toggle(name: &str, role: Role) {
    let plan = contract::compile(&format!(
        "component App:\n  state on = false\n  action flip:\n    on = !on\n  view:\n    button \"Enabled\" role=\"{name}\" aria-checked=on press=flip\n",
    ))
    .unwrap();
    let mut s =
        Session::boot::<true>(&plan.encode(), 1, 390., 800., 17., Box::new(Measured)).unwrap();
    let mut held = Snapshot::default();
    presented(&mut s, &mut held);
    let button = named(&held, "Enabled");
    assert_eq!(
        held.item(button).unwrap().node.kind,
        exact_scene::Kind::Pressable as u32
    );
    assert_eq!(held.role(button), Some(role));
    assert_eq!(row(&held, button).0.state, 0);
    let generation = held.item(button).unwrap().node.generation;

    for expected in [state::CHECKED, 0] {
        let delta = press(&mut s, &mut held, "Enabled");
        assert_eq!(delta.header.whole, 0);
        assert_eq!(held.item(button).unwrap().node.generation, generation);
        assert_eq!(held.role(button), Some(role));
        assert_eq!(row(&held, button).0.state, expected);
    }
}

#[test]
fn radio_groups_keep_their_own_appearance_and_checked_buttons() {
    let plan =
        contract::compile(include_str!("../tool/tests/accessibility/radio.contract")).unwrap();
    let mut session =
        Session::boot::<true>(&plan.encode(), 1, 390., 800., 17., Box::new(Measured)).unwrap();
    let mut scene = Snapshot::default();
    presented(&mut session, &mut scene);
    let mode = named(&scene, "Mode");
    let custom = named(&scene, "Custom");
    assert_eq!(row(&scene, mode).0.state, 0);
    assert_eq!(row(&scene, custom).0.state, state::CUSTOMRADIOGROUP);
    let a = named(&scene, "A");
    let b = named(&scene, "B");
    assert_eq!(scene.item(mode).unwrap().children, [a, b]);
    for id in [mode, a, b] {
        assert!(scene.row::<exact_scene::Paint>(id).is_none());
        assert!(scene.row::<exact_scene::ClipRect>(id).is_none());
    }
    let button = |name| {
        let node = scene.item(named(&scene, name)).unwrap().node;
        assert_eq!(node.kind, exact_scene::Kind::Button as u32, "{name}");
        node
    };
    let reverse_b = button("Reverse B");
    assert!(button("Reverse A").x > reverse_b.x);
    assert_ne!(reverse_b.flags & exact_scene::flag::DISABLED, 0);
    assert_eq!(row(&scene, a).0.state, state::CHECKED);
    press(&mut session, &mut scene, "B");
    assert_eq!(row(&scene, a).0.state, 0);
    assert_eq!(row(&scene, b).0.state, state::CHECKED);
    assert_eq!(scene.name(b).as_deref(), Some("B"));
    let label = scene.item(a).unwrap().children[0];
    assert_eq!(scene.name(label).as_deref(), Some("Again"));
    assert_eq!(scene.name(a).as_deref(), Some("A"));
    let enabled = scene.item(named(&scene, "Reverse B")).unwrap().node;
    assert_eq!(enabled.flags & exact_scene::flag::DISABLED, 0);
    press(&mut session, &mut scene, "Toggle choices");
    assert!(scene.item(mode).is_none());
}
