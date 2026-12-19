use super::*;
use exact_scene::state;
use gtk4::AccessibleRole as Ar;

fn directory() -> Vec<Control> {
    let plan = contract::compile(
        r#"component App:
  view:
    column role="main" aria-label="Directory" padding=12:
      column role="navigation" aria-label="Routes" padding=6:
        text "Home"
      column role="region" aria-label="Departures":
        column role="table" aria-label="Trains":
          row role="row" aria-label="Morning":
            text "Platform" role="columnheader" width=120
            text "Five" role="cell" width=100
      column role="tree" aria-label="Lines":
        box role="treeitem" aria-label="Express" aria-selected=true aria-expanded=false height=18
        box role="treeitem" aria-label="Local" aria-expanded=true height=18
        box role="treeitem" aria-label="Stop" height=18
      input role="searchbox" aria-label="Station" height=38
      progress role="meter" aria-label="Capacity" value="0.4" height=18
      box role="searchbox" aria-label="Search summary" height=18
      box role="meter" aria-label="Capacity summary" height=18
      column role="complementary" aria-label="Extras" aria-hidden=true:
        column role="article" aria-label="Details":
          text "Private"
"#,
    )
    .unwrap();
    exact_linux_api::describe(tempfile::tempdir().unwrap().path(), &plan, false).unwrap();
    let host = Host::boot(plan, "/", (), (), (360, 380)).unwrap();
    replies(host, [Action::End]).remove(0).controls
}

#[test]
fn seeded_desktop_roles_keep_unpainted_parents_and_hidden_ancestors() {
    let controls = directory();
    let find = |name: &str| {
        controls
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    for (parent, child) in [
        ("Directory", "Routes"),
        ("Routes", "Home"),
        ("Directory", "Departures"),
        ("Departures", "Trains"),
        ("Trains", "Morning"),
        ("Morning", "Platform"),
        ("Morning", "Five"),
        ("Extras", "Details"),
        ("Details", "Private"),
    ] {
        assert_eq!(find(child).parent, Some(find(parent).target), "{child}");
    }
    assert_eq!(find("Routes").rect.x, 12);
    assert_eq!(find("Home").rect.x, 6);
    assert_eq!(find("Five").rect.x, 120);
    assert!(!find("Five").hidden);
    assert!(find("Private").hidden);
    let mask = state::SELECTED | state::EXPANDED | state::COLLAPSED;
    assert_eq!(
        find("Express").state & mask,
        state::SELECTED | state::COLLAPSED
    );
    assert_eq!(find("Local").state & mask, state::EXPANDED);
    assert_eq!(find("Stop").state & mask, 0);
}

fn mount(c: &Control) -> Native {
    mount_with(&Default::default(), c)
}

fn mount_with(cache: &native::Mounts, c: &Control) -> Native {
    let mut native = Native::create(
        c,
        mpsc::channel().0,
        Rc::default(),
        cache,
        #[cfg(feature = "providers")]
        &Default::default(),
    )
    .unwrap();
    native.apply(c, 0, &mut Default::default());
    native
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_desktop_roles_keep_native_control_semantics() {
    let controls = directory();
    for (name, role) in [
        ("Directory", Ar::Main),
        ("Routes", Ar::Navigation),
        ("Trains", Ar::Table),
        ("Morning", Ar::Row),
        ("Platform", Ar::ColumnHeader),
        ("Five", Ar::Cell),
        ("Details", Ar::Article),
        ("Lines", Ar::Tree),
        ("Express", Ar::TreeItem),
        ("Station", Ar::SearchBox),
        ("Capacity", Ar::Meter),
        ("Search summary", Ar::Group),
        ("Capacity summary", Ar::Group),
    ] {
        let c = controls.iter().find(|c| c.name == name).unwrap();
        let widget = mount(c).widget;
        assert_eq!(widget.accessible_role(), role, "{name}");
        if c.kind == Kind::Box {
            assert!(!widget.is_focusable());
        }
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_desktop_roles_reuse_clears_stale_semantics() {
    let mut controls = directory();
    let region = controls
        .iter_mut()
        .find(|c| c.name == "Departures")
        .unwrap();
    let mut native = mount(region);
    let window = gtk4::Window::new();
    window.set_child(Some(&native.widget));
    window.present();
    native
        .widget
        .allocate(region.rect.w, region.rect.h, -1, None);
    assert!(!native.widget.contains(1., 1.));
    assert_eq!(native.widget.overflow(), gtk4::Overflow::Visible);
    region.passive = false;
    native.apply(region, 0, &mut Default::default());
    assert!(native.widget.contains(1., 1.));
    assert_eq!(native.widget.overflow(), gtk4::Overflow::Hidden);
    region.passive = true;
    let described = gtk4::AccessibleProperty::Description;
    assert!(gtk4::test_accessible_has_property(
        &native.widget,
        described
    ));
    region.name.clear();
    assert!(native.reusable(region));
    native.apply(region, 0, &mut Default::default());
    assert!(!gtk4::test_accessible_has_property(
        &native.widget,
        described
    ));
    assert!(!native.widget.contains(1., 1.));
    assert_eq!(native.widget.overflow(), gtk4::Overflow::Visible);
    window.destroy();

    let item = controls.iter_mut().find(|c| c.name == "Express").unwrap();
    let mut native = mount(item);
    let expanded = gtk4::AccessibleState::Expanded;
    assert!(gtk4::test_accessible_has_state(&native.widget, expanded));
    item.state = 0;
    native.apply(item, 0, &mut Default::default());
    assert!(!gtk4::test_accessible_has_state(&native.widget, expanded));
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_keyboard_focus_clears_pinned_controls_without_pulling_pointer_focus() {
    let owner = directory()[0].target;
    let (tx, _) = mpsc::channel();
    let scroll = scroll::Scroll::new(owner, tx.clone());
    scroll.apply(&Port {
        extent: (320, 640),
        hide_bars: true,
        quiet: None,
        rows: None,
        snap: Default::default(),
    });
    let reserve = Button::with_label("Reserve");
    reserve.set_size_request(148, 48);
    let next = Button::with_label("Later");
    let heading = Button::with_label("Agenda");
    heading.set_size_request(192, 68);
    scroll.content.put(&reserve, 48., 224.);
    scroll.content.put(&next, 48., 320.);
    scroll.content.put(&heading, 112., 0.);
    scroll.pin(
        heading.upcast_ref(),
        Rect {
            x: 112,
            y: 0,
            w: 192,
            h: 68,
        },
        scroll::Sticky {
            owner,
            top: 0.,
            travel: 420.,
        },
    );
    let window = Window::builder()
        .child(&scroll.window)
        .default_width(320)
        .default_height(174)
        .build();
    let _editors = native::Editors::watch(&window, tx);
    window.present();
    // Wayland can map the window before granting keyboard focus.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !window.is_active() {
        assert!(
            std::time::Instant::now() < deadline,
            "window did not activate"
        );
        composition::wait_for_editor_frame(&window);
    }
    let axis = scroll.window.vadjustment();
    let settle = || {
        while glib::MainContext::default().iteration(false) {}
        scroll.window.allocate(320, 174, -1, None);
    };
    let cover = || {
        axis.set_value(210.);
        settle();
        assert_eq!(axis.value(), 210.);
    };
    next.grab_focus();
    settle();
    cover();
    window.set_focus_visible(true);
    reserve.grab_focus();
    settle();
    let bounds = || reserve.compute_bounds(&scroll.window).unwrap();
    let bottom = || {
        let b = heading.compute_bounds(&scroll.window).unwrap();
        b.y() + b.height()
    };
    assert!(reserve.has_visible_focus());
    assert!(
        bounds().y() >= bottom() - 1.,
        "focused button at {:?}, heading ends at {}",
        bounds(),
        bottom()
    );
    assert!(bounds().y() < bottom() + 2., "moved farther than needed");

    // Scrolling away, changing focus again before idle, and clicking a
    // partially covered control must leave the user's scroll position alone.
    cover();
    next.grab_focus();
    reserve.grab_focus();
    next.grab_focus();
    settle();
    assert_eq!(axis.value(), 210.);
    window.set_focus_visible(false);
    reserve.grab_focus();
    settle();
    assert_eq!(axis.value(), 210.);
    // The first Tab after a click can show the focus ring on key release.
    window.set_focus_visible(true);
    settle();
    assert!(bounds().y() >= bottom() - 1., "late keyboard indication");
    cover();
    heading.grab_focus();
    settle();
    assert_eq!(axis.value(), 210.);
    window.close();
}

#[test]
fn seeded_worker_waits_to_open_services_and_propagates_refusal() {
    let plan = contract::compile("component App:\n  view:\n    text \"Welcome\"\n").unwrap();
    let (opened, calls) = mpsc::channel();
    let start = work::<false, (), ()>(plan, false, HashMap::new(), move |_| {
        opened.send(()).unwrap();
        Err("service refused".into())
    });
    assert_eq!(calls.try_recv(), Err(mpsc::TryRecvError::Empty));
    let font = text::Font {
        row: 22.,
        round: true,
        description: "Sans 11".into(),
    };
    let result = worker_frames(Options::default(), [Action::End], |channels| {
        start(font, channels)
    });
    assert_eq!(result.err().as_deref(), Some("service refused"));
    assert_eq!(calls.try_recv(), Ok(()));
}

#[test]
fn seeded_opening_size_stops_at_the_first_non_resize() {
    let open = |actions: Vec<Action>| {
        let plan = contract::compile("component App:\n  view:\n    text \"Welcome\"\n").unwrap();
        let start = work::<false, _, _>(plan, false, HashMap::new(), |_| {
            Ok((api::Images::default(), (), ()))
        });
        worker_frames(Options::default(), actions, |channels| {
            start(
                text::Font {
                    row: 22.,
                    round: true,
                    description: "Sans 11".into(),
                },
                channels,
            )
        })
    };
    let frames = open(vec![
        Action::Size(240, 120),
        Action::Size(240, 120),
        Action::Size(280, 140),
        Action::Presented(1),
        Action::Size(300, 160),
        Action::Presented(2),
        Action::End,
    ])
    .unwrap();
    let sizes: Vec<_> = frames.iter().map(|frame| frame.size).collect();
    assert_eq!(sizes, [(280, 140), (300, 160)]);

    // A stream of resizes cannot keep the window from its first paint.
    let mut burst: Vec<_> = (240..250).map(|w| Action::Size(w, 120)).collect();
    burst.push(Action::End);
    assert_eq!(open(burst).unwrap()[0].size, (248, 120));

    // A later valid size must not hide a refused allocation.
    assert!(open(vec![
        Action::Size(240, 120),
        Action::Size(5000, 5000),
        Action::Size(280, 140),
        Action::End,
    ])
    .is_err());
}

fn list_controls() -> Vec<Control> {
    let plan = contract::compile(
        r#"component App:
  state picked = -1
  action pick(n: number):
    picked = n
  view:
    list(virtualized=true, estimated-item-height=48, width=240, height=96):
      for i in range(8) key=i:
        button(display="flex", press=pick(i), width="100%", height=48, appearance="none"):
          text(`Item ${i}`)
"#,
    )
    .unwrap();
    let host: Host = Host::boot(plan, "/", (), (), (240, 96)).unwrap();
    replies(host, [Action::End]).remove(0).controls
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_list_item_recycles_only_an_empty_passive_container() {
    let mut controls = list_controls();
    let owner = controls
        .iter()
        .find(|c| c.role == Role::Listitem)
        .unwrap()
        .parent
        .unwrap();
    let parent = mount(controls.iter().find(|c| c.target == owner).unwrap());
    let mut rows = controls.iter_mut().filter(|c| c.role == Role::Listitem);
    let row = rows.next().unwrap();
    let next = rows.next().unwrap();
    let list = row.parent.unwrap();
    let live = Widgets::from([(list, parent)]);
    let mut cache = native::Mounts::default();
    let old = mount(row);
    let weak = old.widget.downgrade();
    let retired = Widgets::from([(row.target, old)]);
    cache.retire(&retired, &live);
    drop(retired);
    let reused = mount_with(&cache, next);
    assert_eq!(weak.upgrade().as_ref(), Some(&reused.widget));
    assert_eq!(reused.widget.accessible_role(), Ar::ListItem);
    assert!(reused.widget.first_child().is_none());
    let mut other = list;
    other.generation += 1;
    let retired = Widgets::from([(next.target, reused)]);
    cache.retire(&retired, &live);
    drop(retired);
    next.parent = Some(other);
    let foreign = mount_with(&cache, next);
    assert_ne!(weak.upgrade().as_ref(), Some(&foreign.widget));
    cache.retire(&Widgets::new(), &live);
    assert!(weak.upgrade().is_none(), "an idle frame kept a row");
    next.parent = Some(list);

    let target = row.target;
    let mut refuse = |old: Native, owners: &Widgets| {
        let weak = old.widget.downgrade();
        cache.retire(&Widgets::from([(target, old)]), owners);
        assert!(weak.upgrade().is_none(), "kept an ineligible row");
    };
    refuse(mount(row), &Widgets::new());
    let parent = mount(row);
    parent.container().put(&Button::new(), 0., 0.);
    refuse(parent, &live);
    let active = mount(row);
    active
        .widget
        .set_state_flags(gtk4::StateFlags::ACTIVE, false);
    refuse(active, &live);

    row.passive = false;
    row.meta.has_hover = true;
    let mut hover = mount(row);
    row.meta.has_hover = false;
    row.passive = true;
    hover.apply(row, 0, &mut Default::default());
    refuse(hover, &live);
    row.state = state::EXPANDED | state::PRESSED;
    refuse(mount(row), &live);
    row.state = 0;
    row.material = Some(0xff0000ff);
    refuse(mount(row), &live);
    row.material = None;

    let shared = mount(row);
    let weak = shared.widget.downgrade();
    let held = shared.widget.clone();
    cache.retire(&Widgets::from([(row.target, shared)]), &live);
    drop(held);
    assert!(weak.upgrade().is_none());
    let old = mount(row);
    let weak = old.widget.downgrade();
    cache.retire(&Widgets::from([(row.target, old)]), &live);
    let held = weak.upgrade().unwrap();
    assert_ne!(mount_with(&cache, next).widget, held);
    drop(held);

    let many: Widgets = (0..40)
        .map(|generation| {
            row.target.generation = generation;
            (row.target, mount(row))
        })
        .collect();
    let refs: Vec<_> = many.values().map(|n| n.widget.downgrade()).collect();
    cache.retire(&many, &live);
    drop(many);
    assert_eq!(refs.iter().filter(|w| w.upgrade().is_some()).count(), 32);
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_list_item_joins_with_its_pressable() {
    let mut controls = list_controls();
    let i = controls
        .iter()
        .position(|c| c.role == Role::Listitem)
        .unwrap();
    let (_, tail) = controls.split_at_mut(i);
    let (row, children) = tail.split_first_mut().unwrap();
    row.rect.y = 72;
    let child = &mut children[0];
    child.rect.x = 15;
    assert_eq!(child.parent, Some(row.target));
    let mut group = mount(row);
    let button = mount(child);
    let list = Fixed::new();
    let first = Rc::new(Cell::new(None));
    let observed = first.clone();
    group.widget.connect_parent_notify(move |w| {
        if w.parent().is_some() {
            observed.set(w.first_child().map(|v| {
                let at = w.downcast_ref::<Fixed>().unwrap().child_transform(&v);
                (v.accessible_role(), at.map(|t| t.to_translate()))
            }));
        }
    });
    let old = HashMap::new();
    let ready = scroll::NewRow::put(&list, &group.widget, row, Some(child), &old).unwrap();
    assert!(group.widget.parent().is_none());
    ready.show(group.container(), &button.widget, child.rect);
    assert_eq!(
        first.get(),
        Some((Ar::Button, Some((15., child.rect.y as f32))))
    );
    assert_eq!(group.widget.accessible_role(), Ar::ListItem);
    assert_eq!(group.widget.first_child().as_ref(), Some(&button.widget));
    assert_eq!(
        list.child_transform(&group.widget)
            .unwrap()
            .to_translate()
            .1,
        72.
    );
    let mut order = HashMap::new();
    native::record(&mut order, group.container(), &button.widget);
    assert!(order.is_empty(), "a lone button needs no order entry");
    group.apply(row, 0, &mut Default::default());
    native::record(&mut order, group.container(), &button.widget);
    assert!(order.is_empty(), "the next frame must start a fresh order");
    let extra = Label::new(Some("Later"));
    group.container().put(&extra, 16., 24.);
    native::record(&mut order, group.container(), extra.upcast_ref());
    button.widget.insert_after(group.container(), Some(&extra));
    native::restack(order, [], &gtk4::Overlay::new(), &Default::default());
    assert_eq!(
        button.widget.next_sibling().as_ref(),
        Some(extra.upcast_ref::<Widget>())
    );
    group.apply(row, 0, &mut Default::default());
    let mut order = HashMap::new();
    native::record(&mut order, group.container(), &button.widget);
    assert!(
        order.contains_key(group.container()),
        "a retiring sibling still needs the container"
    );
    native::restack(
        order,
        [extra.upcast_ref()],
        &gtk4::Overlay::new(),
        &Default::default(),
    );
    assert!(extra.parent().is_none());
    assert_eq!(button.widget.parent().as_ref(), Some(&group.widget));
    list.remove(&group.widget);
    assert!(scroll::NewRow::put(&list, &group.widget, row, None, &old).is_none());
    assert_eq!(list.first_child().as_ref(), Some(&group.widget));

    let list = Fixed::new();
    let group = mount(row);
    child.rect.x = 0;
    child.rect.y = 0;
    let button = mount(child);
    let ready = scroll::NewRow::put(&list, &group.widget, row, Some(child), &old).unwrap();
    ready.show(group.container(), &button.widget, child.rect);
    let window = gtk4::Window::builder().child(&list).build();
    window.present();
    composition::wait_for_editor_frame(&window);
    let hit = group.widget.pick(12., 12., gtk4::PickFlags::DEFAULT);
    assert_eq!(hit.as_ref(), Some(&button.widget));
    assert!(button.widget.grab_focus());
    child.rect.x = 9;
    place(group.container(), &button.widget, child.rect);
    assert_eq!(
        group
            .container()
            .child_transform(&button.widget)
            .unwrap()
            .to_translate(),
        (9., 0.)
    );
    assert_eq!(button.widget.parent().as_ref(), Some(&group.widget));
    window.close();

    let ordinary = |child: &Control, known: &HashMap<Target, Native>| {
        let list = Fixed::new();
        let group = mount(row);
        assert!(scroll::NewRow::put(&list, &group.widget, row, Some(child), known).is_none());
        assert_eq!(list.first_child().as_ref(), Some(&group.widget));
    };
    ordinary(child, &HashMap::from([(row.target, group)]));
    ordinary(child, &HashMap::from([(child.target, button)]));
    child.sticky = Some(scroll::Sticky {
        owner: row.target,
        top: 0.,
        travel: 3.,
    });
    ordinary(child, &old);
    child.sticky = None;
    child.meta.has_gesture = true;
    ordinary(child, &old);
    child.meta.has_gesture = false;
    child.meta.popover = Some(Box::new(exact_core_engine::terminal_menus::Popover {
        site: 1,
        target: None,
        hide: false,
        right: false,
    }));
    ordinary(child, &old);
    child.meta.popover = None;
    child.group = true;
    ordinary(child, &old);
    child.group = false;
    child.parent = None;
    ordinary(child, &old);
}

pub(super) fn siblings(parent: &Fixed, children: Vec<Widget>) -> native::Siblings {
    let mut order = native::Siblings::new();
    for child in children {
        native::record(&mut order, parent, &child);
    }
    order
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_single_child_keeps_sibling_storage_inline() {
    let row = Fixed::new();
    let button = Button::new();
    row.put(&button, 0., 0.);
    let mut order = siblings(&row, vec![button.clone().upcast()]);
    assert_eq!(order[&row].1.capacity(), 0);
    let label = Label::new(None);
    row.put(&label, 0., 0.);
    native::record(&mut order, &row, label.upcast_ref());
    assert_eq!(order[&row].1.as_slice(), [label.clone().upcast::<Widget>()]);
    button.insert_after(&row, Some(&label));
    native::restack(order, [], &gtk4::Overlay::new(), &Default::default());
    assert_eq!(
        row.first_child().as_ref(),
        Some(button.upcast_ref::<Widget>())
    );
    assert_eq!(
        button.next_sibling().as_ref(),
        Some(label.upcast_ref::<Widget>())
    );
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_desktop_roles_republish_a_retained_label() {
    let mut controls = directory();
    let item = controls.iter_mut().find(|c| c.name == "Express").unwrap();
    let mut native = mount(item);
    let label = gtk4::AccessibleProperty::Label;
    let has_label = |w: &Widget| gtk4::test_accessible_has_property(w, label);
    item.title.clear();
    for title in ["Express", "", "Décembre 🚆", "", "عودة"] {
        native.widget.reset_property(label);
        assert!(!has_label(&native.widget));
        item.name = title.to_owned();
        item.meta.destructive = title == "Express";
        item.state = if title == "عودة" {
            state::SELECTED
        } else {
            0
        };
        assert!(native.reusable(item));
        native.apply(item, 0, &mut Default::default());
        assert!(has_label(&native.widget));
        assert_eq!(native.widget.accessible_role(), Ar::TreeItem);
        assert_eq!(
            native.widget.has_css_class("destructive-action"),
            title == "Express"
        );
        assert_eq!(
            native.widget.has_css_class("suggested-action"),
            title == "عودة"
        );
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_bare_caption_repaints_the_same_title_for_new_runs() {
    let plan = contract::compile(
        r##"component App:
  state picked = 0
  action pick:
    picked = picked + 1
  view:
    column:
      button(appearance="none", display="flex", press=pick, width=240, height=40):
        text("Ready", color="#ab0000", font-size=16)
      button(appearance="none", display="flex", press=pick, width=240, height=40):
        text("Ready", color="#006400", font-size=16)
"##,
    )
    .unwrap();
    let host: Host = Host::boot(plan, "/", (), (), (260, 160)).unwrap();
    let mut controls = replies(host, [Action::End])
        .remove(0)
        .controls
        .into_iter()
        .filter(|c| c.kind == Kind::Pressable);
    let mut item = controls.next().unwrap();
    let green = controls.next().unwrap();
    assert_eq!((item.runs.len(), green.runs.len()), (1, 1));
    assert_eq!(item.title, "Ready");
    let mut native = mount(&item);
    let window = gtk4::Window::builder().child(&native.widget).build();
    window.present();
    let mut pixels = |item: &Control| {
        assert!(native.reusable(item));
        native.apply(item, 0, &mut Default::default());
        let button = native.widget.downcast_ref::<Button>().unwrap();
        assert!(button.child().is_none());
        button.allocate(240, 40, -1, None);
        let snapshot = gtk4::Snapshot::new();
        window.snapshot_child(button, &snapshot);
        let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 240, 40).unwrap();
        snapshot
            .to_node()
            .unwrap()
            .draw(&cairo::Context::new(&image).unwrap());
        let data = image.data().unwrap();
        data.to_vec()
    };
    let red = pixels(&item);
    assert!(pixels(&item) == red);
    let original = std::mem::replace(&mut item.runs, green.runs);
    let changed = pixels(&item);
    assert!(changed != red);
    assert!(pixels(&item) == changed);
    item.runs.insert(0, text::Run::default());
    assert!(pixels(&item) == changed);
    item.runs = original;
    item.runs.insert(0, text::Run::default());
    assert!(pixels(&item) == red);
    item.runs.remove(0);
    assert!(pixels(&item) == red);
    item.name = "Today".into();
    item.title = "Today".into();
    assert!(pixels(&item) != red);
    item.role = exact_scene::Role::Link;
    assert!(!native.reusable(&item));
    assert_eq!(mount(&item).widget.accessible_role(), Ar::Link);
    window.destroy();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_desktop_roles_restore_both_flags_before_naming_a_button() {
    use gtk4::{
        AccessibleProperty::Label,
        AccessibleState::{Busy, Hidden},
    };
    let mut controls = directory();
    let item = controls.iter_mut().find(|c| c.name == "Express").unwrap();
    item.kind = Kind::Pressable;
    item.role = exact_scene::Role::Button;
    item.group = false;
    item.state = state::BUSY;
    item.hidden = true;
    item.title = item.name.clone();
    item.runs.clear();
    let mut native = mount(item);
    let button = native.widget.clone().downcast::<Button>().unwrap();
    for (name, child) in [("Express", false), ("Fast train", true), ("Express", false)] {
        for key in [Hidden, Busy] {
            button.reset_state(key);
            assert!(!gtk4::test_accessible_has_state(&button, key));
        }
        button.reset_property(Label);
        item.name = name.into();
        assert!(native.reusable(item));
        native.apply(item, 0, &mut Default::default());
        assert_eq!(button.child().is_some(), child);
        assert!(gtk4::test_accessible_has_property(&button, Label));
        for key in [Hidden, Busy] {
            assert!(gtk4::test_accessible_has_state(&button, key), "{key:?}");
        }
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_departing_rows_bound_the_next_widget_map() {
    use std::hash::BuildHasher;
    let controls = directory();
    let mut widgets = HashMap::new();
    for c in &controls {
        widgets.insert(c.target, mount(c));
    }
    let count = widgets.len();
    assert!(count >= 8);
    let first = controls[0].target;
    let retained = widgets[&first].widget.clone();
    let previous = refill(&mut widgets, None, 4 * count);
    assert!(widgets.is_empty());
    assert_eq!(previous.len(), count);
    let reserved = widgets.capacity();
    assert!((count..4 * count).contains(&reserved));
    widgets.extend(previous);
    assert_eq!(widgets.capacity(), reserved);
    assert_eq!(widgets[&first].widget, retained);

    assert!(recycle(Widgets::with_capacity(count), count).is_none());
    let mut retiring = Widgets::with_capacity(count);
    retiring.insert(first, mount(&controls[0]));
    let gone = retiring[&first].widget.downgrade();
    let seed = retiring.hasher().hash_one(first);
    let slot = std::ptr::from_ref(&retiring[&first]);
    let spare = recycle(retiring, count).unwrap();
    assert!(gone.upgrade().is_none());
    assert!(spare.is_empty());
    let mut previous = refill(&mut widgets, Some(spare), count);
    assert!(widgets.is_empty());
    assert_eq!(widgets.hasher().hash_one(first), seed);
    widgets.insert(first, previous.remove(&first).unwrap());
    assert_eq!(std::ptr::from_ref(&widgets[&first]), slot);
    widgets.extend(previous);

    let spare = HashMap::with_capacity(count);
    let previous = refill(&mut widgets, Some(spare), 1);
    assert_eq!(previous[&first].widget, retained);
    assert!(recycle(previous, 1).is_none());
    assert!((1..count).contains(&widgets.capacity()));
    assert!(refill(&mut widgets, None, count).is_empty());
    assert_eq!(widgets.capacity(), 0);
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_stationary_pointer_over_a_direct_button() {
    use gtk4::StateFlags as Flags;
    let plan = contract::compile(
        r#"component App:
  state picked = -1
  action pick(n: number):
    picked = n
  view:
    list(virtualized=true, estimated-item-height=48, width=240, height=96):
      for i in range(8) key=i:
        button(display="flex", press=pick(i), width="100%", height=48, appearance="none"):
          text("Open")
"#,
    )
    .unwrap();
    let host: Host = Host::boot(plan, "/", (), (), (240, 96)).unwrap();
    let mut controls = replies(host, [Action::End]).remove(0).controls;
    let i = controls
        .iter()
        .position(|c| c.role == Role::Listitem)
        .unwrap();
    let (row, children) = controls[i..].split_first_mut().unwrap();
    row.rect.x = 12;
    row.rect.y = 16;
    let child = &mut children[0];
    child.rect.x = 0;
    child.rect.y = 0;
    let list = Fixed::new();
    let window = gtk4::Window::builder().child(&list).build();
    for parent_first in [false, true] {
        for pressed in [false, true] {
            let old_row = Fixed::new();
            let old = Button::with_label("Retiring");
            old.set_size_request(240, 48);
            old_row.put(&old, 0., 0.);
            list.put(&old_row, 12., 16.);
            window.present();
            composition::wait_for_editor_frame(&window);
            old_row.unset_state_flags(Flags::PRELIGHT | Flags::ACTIVE);
            old.unset_state_flags(Flags::PRELIGHT | Flags::ACTIVE);
            old.set_state_flags(Flags::PRELIGHT, false);
            if pressed {
                old_row.set_state_flags(Flags::PRELIGHT, false);
                old.set_state_flags(Flags::ACTIVE, false);
            }
            let next = mount(row);
            let new = mount(child);
            let pending =
                scroll::NewRow::put(&list, &next.widget, row, Some(child), &HashMap::new())
                    .unwrap();
            pending.show(next.container(), &new.widget, child.rect);
            let mut order = siblings(&list, vec![next.widget.clone()]);
            native::record(&mut order, next.container(), &new.widget);
            assert!(!order.contains_key(next.container()));
            assert_eq!(
                next.widget.prev_sibling().as_ref(),
                Some(old_row.upcast_ref::<Widget>())
            );
            let picked = Rc::new(Cell::new(None));
            let result = picked.clone();
            let parent = list.clone();
            let expected = new.widget.clone();
            old.connect_unmap(move |_| {
                let hit = parent.pick(30., 40., gtk4::PickFlags::DEFAULT);
                result.set(Some(
                    hit.is_some_and(|w| w == expected || w.is_ancestor(&expected)),
                ));
            });
            let mut retiring: [&Widget; 2] = [old.upcast_ref(), old_row.upcast_ref()];
            if parent_first {
                retiring.reverse();
            }
            native::restack(order, retiring, &gtk4::Overlay::new(), &Default::default());
            assert_eq!(picked.get(), Some(!pressed), "{parent_first} {pressed}");
            assert!(old.parent().is_none() && old_row.parent().is_none());
            assert_eq!(list.first_child().as_ref(), Some(&next.widget));
            list.remove(&next.widget);
        }
    }
    window.close();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
#[allow(deprecated)]
fn seeded_pressable_owns_its_face_and_keyboard_focus() {
    let (host, target) = counter();
    let mut frames = replies(host, [Action::End]);
    let c = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.target == target)
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let mounts = native::Mounts::default();
    for (kind, role, group, themed) in [
        (Kind::Button, Role::Button, false, true),
        (Kind::Pressable, Role::Link, false, true),
        (Kind::Pressable, Role::Button, true, true),
        (Kind::Pressable, Role::Button, false, false),
        (Kind::Pressable, Role::Button, false, false),
    ] {
        c.kind = kind;
        c.group = group;
        c.role = role;
        let mut control = Native::create(
            c,
            tx.clone(),
            Rc::new(Cell::new(0)),
            &mounts,
            #[cfg(feature = "providers")]
            &views::Registry::default(),
        )
        .unwrap();
        control.apply(c, 0, &mut Default::default());
        let button = control.widget.downcast_ref::<Button>().unwrap();
        assert_eq!(button.css_name().as_str() == "button", themed);
        let clicked = glib::subclass::SignalId::lookup("clicked", Button::static_type()).unwrap();
        assert_eq!(
            glib::signal::signal_has_handler_pending(button, clicked, None, true),
            themed,
            "bare buttons use the class handler"
        );
        assert_eq!(button.has_frame(), kind == Kind::Button);
        assert!(button.is_focusable() && button.can_target());
        if !themed {
            let ring = || {
                let snapshot = gtk4::Snapshot::new();
                snapshot.render_focus(&button.style_context(), 0., 0., 96., 32.);
                snapshot.to_node().is_some()
            };
            assert!(!ring());
            button.set_state_flags(
                gtk4::StateFlags::FOCUSED | gtk4::StateFlags::FOCUS_VISIBLE,
                false,
            );
            assert!(ring(), "missing keyboard focus indicator");
            let provider = mounts.focus.get().expect("missing window focus style");
            button.style_context().remove_provider(provider);
            assert!(!ring(), "button has its own copy of the focus rule");
        } else {
            assert!(mounts.focus.get().is_none());
        }
        button.emit_clicked();
        assert!(matches!(rx.try_recv(), Ok(Action::Press(t)) if t == target));
        assert!(rx.try_recv().is_err());
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_pressable_click_keeps_its_generation() {
    let (host, target) = counter();
    let mut frames = replies(host, [Action::End]);
    let c = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.target == target)
        .unwrap();
    c.kind = Kind::Pressable;
    c.group = false;
    c.role = Role::Button;
    let (tx, rx) = mpsc::channel();
    let mounts = native::Mounts::default();
    let bind = |c: &Control| {
        let mut native = Native::create(
            c,
            tx.clone(),
            Rc::default(),
            &mounts,
            #[cfg(feature = "providers")]
            &Default::default(),
        )
        .unwrap();
        native.apply(c, 0, &mut Default::default());
        native.widget.downcast::<Button>().unwrap()
    };
    let old = bind(c);
    c.target.generation += 1;
    let new = bind(c);
    for (button, expected) in [(&new, c.target), (&old, target), (&new, c.target)] {
        assert_eq!(button.css_name().as_str(), "exact-pressable");
        assert_eq!(button.accessible_role(), gtk4::AccessibleRole::Button);
        button.emit_clicked();
        assert!(matches!(rx.try_recv(), Ok(Action::Press(t)) if t == expected));
        assert!(rx.try_recv().is_err(), "duplicate activation");
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_bare_caption_shares_only_matching_runs_in_one_window() {
    let plan = contract::compile(
        r##"component App:
  state picked = 0
  action pick:
    picked = picked + 1
  view:
    column:
      button(appearance="none", display="flex", press=pick, width=240, height=40):
        text("First", color="#ab0000", font-size=16)
      button(appearance="none", display="flex", press=pick, width=240, height=40):
        text("Later", color="#ab0000", font-size=16)
      button(appearance="none", display="flex", press=pick, width=240, height=40):
        text("Café", color="#006400", font-size=16)
      button(appearance="none", display="flex", press=pick, width=240, height=40):
        text("Cafés", color="#006400", font-size=16)
"##,
    )
    .unwrap();
    let host: Host = Host::boot(plan, "/", (), (), (260, 200)).unwrap();
    let controls = replies(host, [Action::End]).remove(0).controls;
    let mut sources = raster::Sources::default();
    let bind = |c: &Control, sources: &mut raster::Sources| {
        let mut button = Native::create(
            c,
            mpsc::channel().0,
            Rc::default(),
            &Default::default(),
            #[cfg(feature = "providers")]
            &Default::default(),
        )
        .unwrap();
        button.apply(c, 0, sources);
        let attrs = button.caption_attributes();
        assert_eq!(attrs, text::attrs(c));
        attrs
    };
    let rows: Vec<_> = controls
        .iter()
        .filter(|c| c.kind == Kind::Pressable)
        .collect();
    let attrs: Vec<_> = rows.iter().map(|c| bind(c, &mut sources)).collect();
    assert_eq!(attrs.len(), 4);
    assert_eq!(attrs[0].as_ptr(), attrs[1].as_ptr(), "rebuilt the same run");
    assert_ne!(attrs[1], attrs[2]);
    assert_ne!(attrs[2], attrs[3]);
    assert_ne!(
        attrs[3].as_ptr(),
        bind(rows[3], &mut Default::default()).as_ptr()
    );
    for (attrs, row) in attrs.iter().zip(rows) {
        assert_eq!(*attrs, text::attrs(row));
    }
}
