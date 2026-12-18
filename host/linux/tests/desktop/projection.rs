use super::*;

#[cfg(feature = "commands")]
#[path = "pickers.rs"]
mod pickers;

#[path = "composition.rs"]
mod composition;
#[path = "semantics.rs"]
mod semantics;

#[test]
fn seeded_modal_suspend_keeps_the_page_and_retires_the_dialog() {
    let mut visits = Visits::default();
    visits.change(true, false);
    let page = visits.active;
    visits.change(false, true);
    let dialog = visits.active;
    assert_eq!(visits.page, page);
    assert_ne!(dialog, page);
    visits.change(false, false);
    assert_eq!(visits.active, page);
    visits.change(false, true);
    assert_ne!(visits.active, dialog);
    visits.change(true, true);
    assert_ne!(visits.page, page);
    assert_ne!(visits.page, visits.active);
}

#[test]
fn seeded_button_owns_its_swatch_and_leaves_the_canvas_clear() {
    let plan = contract::compile(
        r##"component App:
  state count = 0
  action copy:
    count = count + 1
  view:
    button(testId="copy", appearance="none", press=copy, display="flex", width=150, height=50, background-color="#222420"):
      view(testId="swatch", width=24, height=24, background-color="#FF4F27")
      text("Copy")
"##,
    )
    .unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (200, 64)).unwrap();
    host.frame().unwrap();
    let (base, controls, _) = project::<false>(
        &mut Vec::new(),
        &host.surface(),
        None,
        Visits::default(),
        false,
        &HashMap::new(),
        Pictures::default(),
        #[cfg(feature = "world-trial")]
        &mut Receipt::default(),
    )
    .unwrap();
    let button = host.find("copy").unwrap();
    let dot = host.find("swatch").unwrap();
    let swatch = controls.iter().find(|c| c.target.node == dot).unwrap();
    assert_eq!(swatch.parent.unwrap().node, button);
    assert_eq!(swatch.background.unwrap().background_light, 0xff4f27ff);
    assert_eq!(base.frame.pixel(10, 10), base.frame.pixel(190, 10));
    assert_eq!(base.frame.pixels.len(), 1);
}

#[test]
fn seeded_background_reuses_only_identical_presented_pixels() {
    let frame = crate::Frame::new(2, 3, 0x123456ff);
    let fresh = background_bytes(&frame, None).unwrap();
    assert_eq!(fresh.len(), 4);
    assert_eq!(&fresh[0..4], &0xff123456_u32.to_ne_bytes());
    assert!(background_bytes(&frame, Some(&frame)).is_none());
    let mut changed = frame.clone();
    changed.pixels[5] ^= 1;
    let bytes = background_bytes(&changed, Some(&frame)).unwrap();
    assert_eq!(bytes.len(), 24);
    assert_eq!(&bytes[20..24], &0xff123457_u32.to_ne_bytes());
    let resized = crate::Frame::new(3, 2, 0x123456ff);
    assert_eq!(background_bytes(&resized, Some(&frame)).unwrap(), fresh);
}

#[cfg(feature = "canvas-trial")]
#[test]
fn seeded_canvas_keeps_controls_in_their_local_coordinates() {
    let plan = contract::compile(
        r#"component App:
  state count = 0
  action add:
    count = count + 1
  view:
    column padding=20:
      canvas surface=plot(count) width=200 height=100 testId="plot":
        column padding=8:
          button "Add" press=add testId="add"
"#,
    )
    .unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (260, 160)).unwrap();
    host.frame().unwrap();
    let map = host.find("plot").unwrap();
    let button = host.find("add").unwrap();
    let pixels = std::sync::Arc::new(api::Raster {
        width: 300,
        height: 150,
        rgba: vec![0; 300 * 150 * 4],
    });
    for bitmap in [None, Some(pixels)] {
        let pictures = Pictures {
            photos: HashMap::from([(map, raster::Photo::canvas(bitmap))]),
            ..Default::default()
        };
        let (_, controls, _) = project::<false>(
            &mut Vec::new(),
            &host.surface(),
            None,
            Visits::default(),
            false,
            &HashMap::new(),
            pictures,
            #[cfg(feature = "world-trial")]
            &mut Receipt::default(),
        )
        .unwrap();
        let owner = controls.iter().find(|c| c.target.node == map).unwrap();
        let child = controls.iter().find(|c| c.target.node == button).unwrap();
        assert!(owner.group && !owner.hidden);
        assert_eq!(child.parent, Some(owner.target));
        assert_eq!((owner.rect.x, owner.rect.y), (20, 20));
        assert_eq!((child.rect.x, child.rect.y), (8, 8));
        assert!(child.enabled && !child.hidden);
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_departing_rows_leave_surviving_siblings_in_place() {
    let fixed = Fixed::new();
    let root = gtk4::Overlay::new();
    let editors = native::Editors::default();
    let [gone, first, next, last] = std::array::from_fn(|_| Button::new().upcast::<Widget>());
    for child in [&gone, &first, &next, &last] {
        fixed.put(child, 10., 20.);
    }
    let children = fixed.observe_children();
    let changes = Rc::new(RefCell::new(Vec::new()));
    let record = changes.clone();
    children.connect_items_changed(move |_, at, removed, added| {
        record.borrow_mut().push((at, removed, added));
    });
    let order = |widgets| HashMap::from([(fixed.clone(), widgets)]);
    native::restack(
        order(vec![first.clone(), next.clone(), last.clone()]),
        [&gone],
        &root,
        &editors,
    );
    assert_eq!(&*changes.borrow(), &[(0, 1, 0)], "extra sibling moves");
    assert!(gone.parent().is_none());

    native::restack(
        order(vec![next.clone(), last.clone(), first.clone()]),
        [],
        &root,
        &editors,
    );
    assert_eq!(fixed.first_child().as_ref(), Some(&next));
    assert_eq!(next.next_sibling().as_ref(), Some(&last));
    assert_eq!(last.next_sibling().as_ref(), Some(&first));
    assert_eq!(
        fixed.child_transform(&next).unwrap().to_translate(),
        (10., 20.)
    );
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
#[allow(deprecated)]
fn seeded_square_fill_skips_css_and_restores_shaped_faces() {
    let (host, target) = counter();
    let mut frames = replies(host, [Action::End]);
    let c = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.target == target)
        .unwrap();
    c.kind = Kind::Pressable;
    c.role = Role::Button;
    c.group = false;
    let (tx, _rx) = mpsc::channel();
    let mut button = Native::create(
        c,
        tx,
        Rc::new(Cell::new(0)),
        &Default::default(),
        #[cfg(feature = "providers")]
        &views::Registry::default(),
    )
    .unwrap();
    c.title.clear();
    let window = Window::builder().child(&button.widget).build();
    window.present();
    for (radius, edge, rgba, css) in [
        (0., 0., 0x1262bbff, false),
        (0., 0., 0xaa3366ff, false),
        (4., 0., 0x1262bbff, true),
        (0., 0., 0xaa3366ff, false),
        (0., 2., 0x1262bbff, true),
        (0., 0., 0, false),
        (0., 0., 0xaa3366ff, false),
        (0., 0., 0, false),
    ] {
        c.palette = appearance::resolve(
            0,
            appearance::System {
                dark: rgba == 0xaa3366ff,
                ..Default::default()
            },
        );
        c.background = (rgba != 0).then_some(exact_scene::Paint {
            background_light: rgba,
            top_left_x: radius,
            top: edge,
            top_light: 0xffffffff,
            ..Default::default()
        });
        button.apply(c, 0, &mut Default::default());
        let snapshot = gtk4::Snapshot::new();
        snapshot.render_background(&button.widget.style_context(), 0., 0., 96., 32.);
        assert_eq!(
            snapshot.to_node().is_some(),
            css,
            "corner {radius}, edge {edge}"
        );
        button.widget.allocate(96, 32, -1, None);
        let snapshot = gtk4::Snapshot::new();
        window.snapshot_child(&button.widget, &snapshot);
        let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 96, 32).unwrap();
        if let Some(node) = snapshot.to_node() {
            node.draw(&cairo::Context::new(&image).unwrap());
        }
        let i = (16 * 96 + 48) * 4;
        let pixel = u32::from_ne_bytes(image.data().unwrap()[i..i + 4].try_into().unwrap());
        assert_eq!(pixel, rgba.rotate_right(8), "corner {radius}, edge {edge}");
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
    let focus = std::cell::OnceCell::new();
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
            &focus,
            #[cfg(feature = "providers")]
            &views::Registry::default(),
        )
        .unwrap();
        control.apply(c, 0, &mut Default::default());
        let button = control.widget.downcast_ref::<Button>().unwrap();
        assert_eq!(button.css_name().as_str() == "button", themed);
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
            let provider = focus.get().expect("missing window focus style");
            button.style_context().remove_provider(provider);
            assert!(!ring(), "button has its own copy of the focus rule");
        } else {
            assert!(focus.get().is_none());
        }
        button.emit_clicked();
        assert!(matches!(rx.try_recv(), Ok(Action::Press(t)) if t == target));
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_bare_caption_changes_keep_one_button() {
    let (host, target) = counter();
    let mut frames = replies(host, [Action::End]);
    let c = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.target == target)
        .unwrap();
    c.kind = Kind::Pressable;
    c.role = Role::Button;
    c.group = false;
    c.runs.clear();
    c.name.clear();
    let (tx, rx) = mpsc::channel();
    let mut control = Native::create(
        c,
        tx,
        Rc::new(Cell::new(0)),
        &Default::default(),
        #[cfg(feature = "providers")]
        &views::Registry::default(),
    )
    .unwrap();
    for (title, icon, child) in [
        ("First", None, false),
        ("First\nSecond", None, true),
        ("שלום", None, false),
        ("", Some("edit-copy-symbolic"), true),
        ("Café", None, false),
    ] {
        c.title = title.into();
        c.symbol = icon;
        assert!(control.reusable(c));
        control.apply(c, 0, &mut Default::default());
        let button = control.widget.downcast_ref::<Button>().unwrap();
        assert_eq!(button.child().is_some(), child, "{title}");
        assert_eq!(button.accessible_role(), gtk4::AccessibleRole::Button);
        assert!(button.is_focusable());
        button.emit_clicked();
        assert!(matches!(rx.try_recv(), Ok(Action::Press(t)) if t == target));
    }
    c.title = "Open ticket".into();
    c.name = "Open     ticket".into();
    control.apply(c, 0, &mut Default::default());
    assert!(control
        .widget
        .downcast_ref::<Button>()
        .unwrap()
        .child()
        .is_none());
    c.title = "Café".into();
    c.name = "Advance".into();
    control.apply(c, 0, &mut Default::default());
    let button = control.widget.downcast_ref::<Button>().unwrap();
    let label = button.child().and_downcast::<Label>().unwrap();
    assert_eq!(label.text().as_str(), "Café");

    // An independent accessible name retains the GTK label. Compare its pixels
    // with the direct path on the same button, including an ellipsized line.
    let window = Window::builder().child(&control.widget).build();
    window.present();
    c.background = None;
    for (width, height, title) in [
        (260, 48, "Café"),
        (261, 41, "שלום"),
        (260, 48, "مرحبا"),
        (55, 29, "Text that must be shortened"),
    ] {
        c.title = title.into();
        c.rect.w = width;
        c.rect.h = height;
        let mut pixels = |name: &str| {
            c.name = name.into();
            control.apply(c, 0, &mut Default::default());
            control.widget.allocate(width, height, -1, None);
            let snapshot = gtk4::Snapshot::new();
            window.snapshot_child(&control.widget, &snapshot);
            let mut image =
                cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
            snapshot
                .to_node()
                .unwrap()
                .draw(&cairo::Context::new(&image).unwrap());
            let data = image.data().unwrap();
            assert!(data.iter().any(|&b| b != 0));
            data.to_vec()
        };
        let reference = pixels("Advance");
        assert!(reference == pixels(""), "caption changed for {title}");
    }
    window.close();
}

fn retained_label_and_position() {
    let (host, target) = counter();
    let mut frames = replies(host, [Action::End]);
    let c = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.target == target)
        .unwrap();
    let label = Label::new(Some(&c.title));
    let fixed = Fixed::new();
    fixed.put(&label, 0., 0.);
    let row = fixed.layout_manager().unwrap().layout_child(&label);
    let child = label.upcast_ref::<Widget>();
    c.rect.x = -8;
    c.rect.y = 24;
    place(&fixed, child, c.rect);
    text::apply(&label, c);
    let before = label.attributes().unwrap();
    let notifications = Rc::new(Cell::new(0));
    for (object, name) in [
        (label.upcast_ref::<glib::Object>(), "attributes"),
        (row.upcast_ref::<glib::Object>(), "transform"),
    ] {
        let signals = notifications.clone();
        object.connect_notify_local(Some(name), move |_, _| signals.set(signals.get() + 1));
    }
    place(&fixed, child, c.rect);
    text::apply(&label, c);
    let unchanged = notifications.replace(0);
    c.rect.y = 28;
    c.role = Role::Link;
    text::apply(&label, c);
    place(&fixed, child, c.rect);
    assert_ne!(before, label.attributes().unwrap());
    assert_eq!(
        fixed.child_transform(child).unwrap().to_translate(),
        (-8., 28.)
    );
    assert_eq!(notifications.get(), 2);
    fixed.set_child_transform(child, Some(&gsk::Transform::new().rotate(45.)));
    place(&fixed, child, c.rect);
    assert_eq!(
        fixed.child_transform(child).unwrap().to_translate(),
        (-8., 28.)
    );
    assert_eq!(
        unchanged, 0,
        "reapplying a label changed its style or position"
    );
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_button_drops_its_pressed_state_when_toggle_ends() {
    let (host, target) = counter();
    let mut frames = replies(host, [Action::End]);
    let c = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.target == target)
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let mut button = Native::create(
        c,
        tx,
        Rc::new(Cell::new(0)),
        &Default::default(),
        #[cfg(feature = "providers")]
        &Default::default(),
    )
    .unwrap();
    let has_pressed =
        |w: &Widget| gtk4::test_accessible_has_state(w, gtk4::AccessibleState::Pressed);
    c.meta.toggle = true;
    c.state = exact_scene::state::PRESSED;
    button.apply(c, 0, &mut Default::default());
    assert!(has_pressed(&button.widget));
    assert!(button.widget.has_css_class("suggested-action"));
    c.state = 0;
    button.apply(c, 0, &mut Default::default());
    assert!(has_pressed(&button.widget));
    assert!(!button.widget.has_css_class("suggested-action"));
    c.meta.toggle = false;
    button.apply(c, 0, &mut Default::default());
    assert!(
        !has_pressed(&button.widget),
        "ordinary button still exposes pressed"
    );
    c.state = exact_scene::state::PRESSED;
    button.apply(c, 0, &mut Default::default());
    assert!(has_pressed(&button.widget));
    c.state = 0;
    button.apply(c, 0, &mut Default::default());
    assert!(!has_pressed(&button.widget));
    button
        .widget
        .downcast_ref::<Button>()
        .unwrap()
        .emit_clicked();
    assert!(matches!(rx.try_recv(), Ok(Action::Press(t)) if t == target));
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_ground_keeps_the_snapshot_node_and_paints_only_its_viewport() {
    moving_shapes();
    retained_label_and_position();
    let ground: Ground = glib::Object::new();
    let data = ground.imp();
    let mut frame = crate::Frame::new(3, 2, 0x123456ff);
    for solid in [true, false, true] {
        frame.pixels[5] = if solid { 0xff123456 } else { 0xffef9721 };
        let bytes = background_bytes(&frame, None).unwrap();
        #[cfg(feature = "world-trial")]
        {
            let overlay = gtk4::Overlay::new();
            let memory = world::Output::new(&world::Transport::Memory, &overlay);
            memory.paint(&ground, bytes.clone(), (3, 2)).unwrap();
            let world::Output::Memory(picture) = memory else {
                panic!("missing game picture");
            };
            let image = picture.paintable().and_downcast::<gdk::Texture>().unwrap();
            let mut actual = vec![0; bytes.len()];
            image.download(&mut actual, if solid { 4 } else { 12 });
            assert_eq!(actual, bytes);

            let output = world::Output::new(&world::Transport::Cairo, &overlay);
            output.paint(&ground, bytes.clone(), (3, 2)).unwrap();
            let kind = if solid {
                gsk::RenderNodeType::ColorNode
            } else {
                gsk::RenderNodeType::CairoNode
            };
            assert_eq!(data.node.borrow().as_ref().unwrap().node_type(), kind);
        }
        let node = Ground::background(bytes, (3, 2));
        let kind = if solid {
            gsk::RenderNodeType::ColorNode
        } else {
            gsk::RenderNodeType::TextureNode
        };
        assert_eq!(node.node_type(), kind);
        data.node.replace(Some(node.clone()));
        for _ in 0..2 {
            data.drawn.set(false);
            let snapshot = gtk4::Snapshot::new();
            data.snapshot(&snapshot);
            assert!(data.drawn.get());
            let shown = snapshot.to_node().unwrap();
            assert_eq!(shown.as_ptr(), node.as_ptr());
            let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 4, 3).unwrap();
            shown.draw(&cairo::Context::new(&image).unwrap());
            let pixels = image.data().unwrap();
            for y in 0..3 {
                for x in 0..4 {
                    let i = 4 * (y * 4 + x);
                    let pixel = u32::from_ne_bytes(pixels[i..i + 4].try_into().unwrap());
                    assert_eq!(pixel, frame.pixel(x as i32, y as i32).unwrap_or(0));
                }
            }
        }
    }
}

fn counter() -> (Host<(), impl Http>, Target) {
    let plan = contract::compile(
        r#"component App:
  state n = 0
  action advance:
    n = n + 1
  view:
    column:
      button(testId="go", aria-label="Advance", press=advance):
        text(`Café     ${n}`)
      button(press=advance):
        text("Keep    gaps", white-space="pre")
"#,
    )
    .unwrap();
    #[cfg(feature = "reader-trial")]
    let provider = reader::Documents::default();
    #[cfg(not(feature = "reader-trial"))]
    let provider = ();
    let host = Host::boot(plan, "/", (), provider, (240, 96)).unwrap();
    let go = target(&host, "go");
    (host, go)
}

fn target(host: &Host<(), impl Http>, id: &str) -> Target {
    let node = host.find(id).unwrap();
    Target {
        visit: 1,
        node,
        generation: host
            .surface()
            .view
            .snapshot
            .item(node)
            .unwrap()
            .node
            .generation,
    }
}

#[cfg(all(feature = "local", feature = "commands"))]
#[test]
fn seeded_data_commands_save_before_close_with_a_paint_pending() {
    use crate::local::Local;
    use exact_engine_api::Reply;
    let notes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let folder = tempfile::tempdir().unwrap();
    let source = std::fs::read_to_string(notes.join("app.contract")).unwrap();
    let file = folder.path().join("app.contract");
    std::fs::copy(notes.join("app.forma"), folder.path().join("app.forma")).unwrap();
    std::fs::write(
        &file,
        source.replace("press=save", r#"press=save -exact-menu="file""#),
    )
    .unwrap();
    let plan = contract::compile_path(&file).unwrap();
    let app = api::describe(&notes, &plan, false).unwrap();
    let options = Options::single(&app, &plan, LaunchUrl::default(), false);
    let binding = app.binding.unwrap();
    let db = folder.path().join("data");
    let local = Local::open(&db, binding.clone()).unwrap();
    let host = Host::boot_product(
        plan,
        "/notes/1",
        (),
        local,
        (540, 480),
        api::desktop_links(),
    )
    .unwrap();
    let field = target(&host, "title");
    let save = target(&host, "save");
    replies_with::<false>(
        host,
        [
            Action::Presented(1),
            Action::Edit(field, 1, "Packing".into()),
            // The edit staged another frame. Close can cancel its paint forever.
            Action::Command(save, None),
            Action::End,
            // Releasing native focus can synchronously commit an input method candidate.
            Action::Edit(field, 2, "After close".into()),
            Action::Command(save, None),
        ],
        options,
    );
    let url = format!("{}/1", binding.url);
    let mut reopened = Local::open(&db, binding).unwrap();
    let Reply::Response { body, .. } = reopened.fetch("GET", &url, &[]) else {
        panic!("missing note")
    };
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["title"],
        "Packing"
    );
}

fn replies(host: Host<(), impl Http>, actions: impl IntoIterator<Item = Action>) -> Vec<Frame> {
    replies_with::<false>(host, actions, Options::default())
}

fn replies_with<const MOTION: bool>(
    host: Host<(), impl Http>,
    actions: impl IntoIterator<Item = Action>,
    options: Options,
) -> Vec<Frame> {
    worker_frames(options, actions, |channels| {
        drive::<MOTION, _>(
            host,
            Interactions::default(),
            HashMap::new(),
            api::Images::default(),
            16.,
            Instant::now(),
            channels,
            #[cfg(feature = "signed-live")]
            None,
        )
    })
    .unwrap()
}

fn worker_frames(
    options: Options,
    actions: impl IntoIterator<Item = Action>,
    run: impl FnOnce(Channels) -> Result<(), String>,
) -> Result<Vec<Frame>, String> {
    let (input, events) = mpsc::channel();
    let (frames, mut sent) = unbounded();
    for action in actions {
        input.send(action).unwrap();
    }
    run(Channels {
        scale: 1,
        drain_on_close: options.drain_on_close,
        system: Default::default(),
        entry: Default::default(),
        #[cfg(feature = "commands")]
        commands: options.commands.is_some(),
        #[cfg(feature = "commands")]
        port: None,
        input,
        events,
        frames,
    })?;
    let mut replies = Vec::new();
    while let Ok(frame) = sent.try_recv() {
        replies.push(frame?);
    }
    Ok(replies)
}

#[test]
fn seeded_activation_only_marks_the_reply_to_an_accepted_press() {
    let (host, target) = counter();
    let frames = replies(
        host,
        [
            Action::Presented(1),
            Action::Press(Target { visit: 0, ..target }),
            Action::Size(260, 96),
            Action::Press(target),
            // A reader wake requests another frame while the press waits for presentation.
            Action::Wake,
            Action::Presented(2),
            Action::Presented(3),
            Action::Size(280, 96),
            Action::End,
        ],
    );
    let turns: Vec<_> = frames
        .iter()
        .map(|frame| (frame.size.0, frame.activation))
        .collect();
    assert_eq!(
        turns,
        [(240, false), (260, false), (260, true), (280, false)]
    );
}

#[test]
fn seeded_caption_uses_the_text_that_its_styles_cover() {
    let (host, target) = counter();
    let frames = replies(host, [Action::End]);
    let button = frames[0]
        .controls
        .iter()
        .find(|c| c.target == target)
        .unwrap();
    assert_eq!(button.title, "Café 0");
    assert_eq!(button.name, "Advance");
    assert!(frames[0].controls.iter().any(|c| c.title == "Keep    gaps"));
}

#[test]
fn seeded_busy_frame_allows_a_waiting_resize() {
    let (mut host, target) = counter();
    // The wake publishes new content while the first frame is in flight.
    host.engine
        .post(exact_engine_api::Event::Press { node: target.node });
    let frames = replies(
        host,
        [
            Action::Size(260, 96),
            Action::Size(280, 96),
            Action::Wake,
            Action::Presented(1),
            Action::End,
        ],
    );
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[1].size, (280, 96));
    assert!(frames[1]
        .controls
        .iter()
        .any(|c| c.target == target && c.title == "Café 1"));
}

#[test]
fn seeded_desktop_paints_offsets_and_retires_them_on_fractional_motion() {
    use std::{cell::Cell, rc::Rc};
    let plan = contract::compile(
        r##"component App:
  state t = 0
  task animate mount:
    every(8, step)
  action step:
    t = t + 1
  derive data = [3, 7, 11]
  view:
    column(width=41, height=34, position="relative", overflow="hidden"):
      for i in data key=i:
        box(position="absolute", left=(t == 2 && i == 7 ? 1.5 : i + t * 13), top=i - t * 3, width=i, height=14, background-color="#aa2424")
"##,
    )
    .unwrap();
    let clock = Rc::new(Cell::new(0.0));
    let boot = || {
        let mut host: Host = Host::boot(plan.clone(), "/", (), (), (41, 34)).unwrap();
        let read = clock.clone();
        host.lend_clock(Box::new(move || read.get())).unwrap();
        host
    };
    let mut reference = boot();
    let mut host = boot();
    host.project_positions().unwrap();
    for i in 0..=3 {
        clock.set(i as f64 * 8.);
        reference.wake(clock.get()).unwrap();
        host.wake(clock.get()).unwrap();
        assert_eq!(host.presentation_offsets().is_some(), i < 2);
        // A synthetic native group makes a visit to the control builder observable.
        let mut surface = host.surface();
        let mut companion = surface.view.companion.clone();
        let root = surface.view.snapshot.roots()[0];
        let marker = companion.nodes.entry(root).or_default();
        marker.opacity = 1.;
        marker.id = Some("probe".into());
        surface.view.companion = &companion;
        let mut fills = Vec::new();
        let (staged, controls, _) = project::<false>(
            &mut fills,
            &surface,
            None,
            Visits::default(),
            false,
            &HashMap::new(),
            Pictures::default(),
            #[cfg(feature = "world-trial")]
            &mut Receipt::default(),
        )
        .unwrap();
        assert_eq!(controls.len(), usize::from(i >= 2));
        assert_eq!(!fills.is_empty(), i == 1);
        assert_eq!(staged.frame.pixels.is_empty(), i == 1);
        let mut actual = staged.frame.clone();
        if !fills.is_empty() {
            actual = crate::Frame::new(41, 34, paint::GROUND);
            for fill in fills {
                fill.rasterize(&mut actual);
            }
        }
        let expected = reference.frame().unwrap();
        for y in 0..34 {
            for x in 0..41 {
                assert_eq!(
                    actual.pixel(x, y),
                    expected.pixel(x, y),
                    "step {i} at {x},{y}"
                );
            }
        }
        host.present(staged).unwrap();
    }
}

fn rounded(x: i32, colour: u32) -> paint::Quad {
    let rect = Rect {
        x,
        y: 1,
        w: 6,
        h: 6,
    };
    paint::Quad {
        rect,
        clip: rect.intersect(Rect {
            x: 0,
            y: 0,
            w: 12,
            h: 8,
        }),
        radius: 3,
        rgba: colour,
        glyph: None,
    }
}

#[test]
fn seeded_fill_limits_replay_the_whole_batch() {
    let q = rounded(0, 0x123456ff);
    for (n, size, batched) in [(1024, 256, true), (1025, 256, false), (4, 8, false)] {
        let mut fills = vec![q; n];
        fills.last_mut().unwrap().rgba = 0xfe3456ff;
        let mut frame = crate::Frame {
            width: size,
            height: size,
            pixels: Vec::new(),
        };
        limit_fills(&mut frame, &mut fills);
        assert_eq!(!fills.is_empty(), batched);
        assert_eq!(frame.pixels.is_empty(), batched);
        if !batched {
            assert_eq!(frame.pixel(2, 2), Some(0xfffe3456));
            assert_eq!(frame.pixel(0, 0), Some(0xffffffff));
        }
    }
}

#[test]
fn seeded_texture_budget_counts_the_unclipped_image() {
    let mut fill = rounded(0, 0xfe1234ff);
    fill.rect.h = 1024;
    let mut frame = crate::Frame {
        width: 1024,
        height: 1024,
        pixels: Vec::new(),
    };
    for w in [1024, 1025] {
        fill.rect.w = w;
        let mut fills = vec![fill];
        limit_fills(&mut frame, &mut fills);
        assert_eq!(fills.is_empty(), w > 1024);
    }
    assert_eq!(frame.pixel(2, 3), Some(0xfffe1234));
    assert_eq!(frame.pixel(7, 3), Some(0xffffffff));
}

fn moving_shapes() {
    let ground: Ground = glib::Object::new();
    let mut retained = None;
    for x in [-2, 1, 4, 9] {
        let mut base = rounded(0, 0x112233ff);
        base.radius = 0;
        let fills = [base, rounded(x, 0xfe4c39ff), rounded(4, 0x039d45ff)];
        let mut expected = crate::Frame::new(12, 8, paint::GROUND);
        for q in fills {
            q.rasterize(&mut expected);
        }
        let node = ground.fills(&fills, (12, 8));
        let shapes = ground.imp().shapes.borrow();
        assert_eq!(shapes.len(), 2);
        let texture = &shapes[&(6, 6, 3, 0xfe4c39ff)];
        if let Some(old) = retained.replace(texture.clone()) {
            assert_eq!(&old, texture);
        }
        let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 13, 9).unwrap();
        node.draw(&cairo::Context::new(&image).unwrap());
        let pixels = image.data().unwrap();
        for (i, pixel) in pixels.chunks_exact(4).enumerate() {
            assert_eq!(
                u32::from_ne_bytes(pixel.try_into().unwrap()),
                expected.pixel(i as i32 % 13, i as i32 / 13).unwrap_or(0),
                "translation {x}, pixel {i}",
            );
        }
    }
    let _ = ground.fills(&[rounded(1, 0xff0011ff)], (12, 8));
    assert_eq!(ground.imp().shapes.borrow().len(), 1);
}

#[test]
fn seeded_first_font_is_prepared_only_for_text_and_fields() {
    let font = text::Font {
        row: 27.,
        round: true,
        description: "Sans 11".into(),
    };
    for (child, expected) in [
        ("view(width=10, height=10)", false),
        (r#"text("Ready")"#, true),
        (r#"input(aria-label="Title", bind=title)"#, true),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state title = \"\"\n  view:\n    column:\n      {child}\n"
        ))
        .unwrap();
        assert_eq!(font.prepare(&plan).is_some(), expected, "{child}");
    }
}

#[test]
fn seeded_parent_disconnect_targets_only_the_current_session() {
    use std::os::{fd::AsRawFd, unix::net::UnixStream};
    let context = glib::MainContext::new();
    let (parent, pipe) = UnixStream::pair().unwrap();
    let (old, mut retired) = futures_channel::mpsc::unbounded();
    let (new, mut active) = futures_channel::mpsc::unbounded();
    let first = watch_parent(pipe.as_raw_fd(), old);
    first.attach(Some(&context));
    first.destroy();
    let second = watch_parent(pipe.as_raw_fd(), new);
    second.attach(Some(&context));
    assert!(!context.iteration(false));
    drop(parent);
    assert!(context.iteration(false));
    assert!(retired.try_recv().is_err());
    assert_eq!(active.try_recv(), Ok(Ok(())));
    assert!(second.is_destroyed());
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_scroll_keeps_mounted_rows_over_the_viewport_until_refill() {
    let plan = contract::compile(include_str!("../../trials/gtk/scroll.contract")).unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    host.frame().unwrap();
    let list = host.find("list").unwrap();
    let project_list = |host: &Host| {
        let (_, controls, _) = project::<false>(
            &mut Vec::new(),
            &host.surface(),
            None,
            Visits::default(),
            false,
            &HashMap::new(),
            Pictures::default(),
            #[cfg(feature = "world-trial")]
            &mut Receipt::default(),
        )
        .unwrap();
        let mut rows = controls
            .iter()
            .filter(|c| c.title.starts_with("Volume "))
            .map(|button| {
                let row = controls
                    .iter()
                    .find(|row| Some(row.target) == button.parent)
                    .unwrap();
                assert_eq!(row.role, Role::Listitem);
                assert_eq!(row.parent.unwrap().node, list);
                let y = row.rect.y + button.rect.y;
                y..y + button.rect.h
            });
        let top = rows.next().unwrap().start;
        let bottom = rows.next_back().unwrap().end;
        let control = controls
            .into_iter()
            .find(|c| c.target.node == list)
            .unwrap();
        (control.target, control.port.unwrap(), top, bottom)
    };
    let (target, first, top, bottom) = project_list(&host);
    let (tx, rx) = mpsc::channel();
    let scroll = scroll::Scroll::new(target, tx);
    let axis = scroll.window.vadjustment();
    let shown = || {
        scroll.window.allocate(340, 108, -1, None);
        -scroll.content.compute_bounds(&scroll.window).unwrap().y() as i32
    };
    scroll.apply(&first);
    let row = Button::new();
    row.set_size_request(340, 44);
    scroll.content.put(&row, 0., f64::from(bottom - 44));
    assert_eq!(top, 0);
    assert_eq!(shown(), 0);
    axis.set_value(20.);
    assert_eq!(shown(), 20);
    axis.set_value(3412.);
    assert_eq!(axis.value(), 3412.);
    assert_eq!(shown(), bottom - 108);
    let bounds = row.compute_bounds(&scroll.window).unwrap();
    assert_eq!(bounds.y() + bounds.height(), 108.);
    scroll.content.remove(&row);
    let Some(Action::Scroll(id, position)) = rx.try_iter().last() else {
        panic!("missing scroll report")
    };
    assert_eq!(id, target);
    assert_eq!(position.offset, 3412.);
    host.report_scroll(list, position).unwrap();
    host.frame().unwrap();
    let (_, last, top, bottom) = project_list(&host);
    assert_eq!(bottom, 3520);
    scroll.apply(&last);
    assert_eq!(shown(), 3412);
    axis.set_value(0.);
    assert_eq!(shown(), top);
    let Some(Action::Scroll(id, position)) = rx.try_iter().last() else {
        panic!("missing reversal")
    };
    assert_eq!(id, target);
    assert_eq!(position.offset, 0.);
    scroll.apply(&first);
    assert_eq!(shown(), 0);
}

#[test]
fn seeded_scheme_command_alone_repaints_the_retained_controls() {
    let plan = contract::compile(
        r##"component App:
  action night:
    setScheme("dark")
  action day:
    setScheme("light")
  action auto:
    setScheme("system")
  view:
    column:
      button testId="night" appearance="none" background-color="light-dark(#ffffff, #223344)" press=night:
        text "Night" color="light-dark(#102030, #fedcba)"
      button "Day" testId="day" press=day
      button "System" testId="auto" press=auto
"##,
    ).unwrap();
    #[cfg(feature = "reader-trial")]
    let provider = reader::Documents::default();
    #[cfg(not(feature = "reader-trial"))]
    let provider = ();
    let host: Host<(), _> = Host::boot(plan, "/", (), provider, (240, 96)).unwrap();
    let target = |name| {
        let node = host.find(name).unwrap();
        Target {
            visit: 1,
            node,
            generation: host
                .surface()
                .view
                .snapshot
                .item(node)
                .unwrap()
                .node
                .generation,
        }
    };
    let night = target("night");
    let day = target("day");
    let auto = target("auto");
    let frames = replies(
        host,
        [
            Action::Presented(1),
            Action::Press(night),
            Action::Press(day),
            Action::Presented(1),
            Action::Presented(2),
            Action::Appearance(appearance::System {
                dark: true,
                ..Default::default()
            }),
            Action::Presented(3),
            Action::Press(auto),
            Action::Presented(4),
            Action::Appearance(Default::default()),
            Action::End,
        ],
    );
    let colors: Vec<_> = frames
        .iter()
        .map(|f| {
            let button = f.controls.iter().find(|c| c.target == night).unwrap();
            (button.background.unwrap().background_light, button.ink)
        })
        .collect();
    let light = (0xffffffff, Some(0x102030ff));
    let dark = (0x223344ff, Some(0xfedcbaff));
    assert_eq!(colors, [light, dark, light, dark, light]);
}

#[test]
fn seeded_local_scheme_repaints_a_passive_parent_and_resets_for_siblings() {
    let plan = contract::compile(
        r##"component App:
  state scheme = "dark"
  action toggle:
    scheme = (scheme == "dark" ? "light" : "dark")
  view:
    column:
      view color-scheme=scheme:
        button testId="local" appearance="none" background-color="light-dark(#fefefe, #123456)" press=toggle:
          text "Local" color="light-dark(#030405, #edcba9)"
        view color-scheme="light":
          button "Pinned" testId="pinned" appearance="none" background-color="light-dark(#fefefe, #123456)" press=toggle
      button "Outside" testId="outside" appearance="none" background-color="light-dark(#fefefe, #123456)" press=toggle
"##,
    ).unwrap();
    #[cfg(feature = "reader-trial")]
    let provider = reader::Documents::default();
    #[cfg(not(feature = "reader-trial"))]
    let provider = ();
    let host: Host<(), _> = Host::boot(plan, "/", (), provider, (300, 220)).unwrap();
    let local = host.find("local").unwrap();
    let pinned = host.find("pinned").unwrap();
    let outside = host.find("outside").unwrap();
    let target = Target {
        visit: 1,
        node: local,
        generation: host
            .surface()
            .view
            .snapshot
            .item(local)
            .unwrap()
            .node
            .generation,
    };
    let frames = replies(
        host,
        [
            Action::Presented(1),
            Action::Press(target),
            Action::Presented(2),
            Action::Appearance(appearance::System {
                dark: true,
                ..Default::default()
            }),
            Action::Presented(3),
            Action::Press(target),
            Action::End,
        ],
    );
    let colors: Vec<_> = frames
        .iter()
        .map(|frame| {
            let control = |node| {
                frame
                    .controls
                    .iter()
                    .find(|c| c.target.node == node)
                    .unwrap()
            };
            let bg = |node| control(node).background.unwrap().background_light;
            (bg(local), control(local).ink, bg(pinned), bg(outside))
        })
        .collect();
    let (light, dark) = (0xfefefeff, 0x123456ff);
    let (day, night) = (Some(0x030405ff), Some(0xedcba9ff));
    assert_eq!(
        colors,
        [
            (dark, night, light, light),
            (light, day, light, light),
            (light, day, light, dark),
            (dark, night, light, dark)
        ]
    );
}

#[test]
fn seeded_local_accent_resolves_in_the_readers_scheme_and_auto_stops_inheritance() {
    let plan = contract::compile(
        r##"component App:
  view:
    column accent-color="light-dark(#a92d21, #ff9b90)":
      text "Day" color="AccentColor" testId="day"
      view color-scheme="dark":
        text "Night" color="AccentColor" testId="night"
        view accent-color="auto":
          text "System" color="AccentColor" testId="system"
        text "Again" color="AccentColor" testId="again"
        text "Dark ink" color="AccentColorText" testId="contrast"
        view caret-color="light-dark(#123456, #6789ab)":
          input aria-label="Search stations" testId="editor"
"##,
    )
    .unwrap();
    let mut host: Host =
        Host::boot_product(plan, "/", (), (), (300, 200), api::desktop_links()).unwrap();
    host.frame().unwrap();
    let (_, controls, _) = project::<false>(
        &mut Vec::new(),
        &host.surface(),
        None,
        Visits::default(),
        false,
        &HashMap::new(),
        Pictures {
            palette: paint::Palette {
                system_accent: Some(0x5384d1ff),
                ..Default::default()
            },
            ..Default::default()
        },
        #[cfg(feature = "world-trial")]
        &mut Receipt::default(),
    )
    .unwrap();
    let ink = |id| {
        controls
            .iter()
            .find(|c| c.target.node == host.find(id).unwrap())
            .unwrap()
            .ink
            .unwrap()
    };
    assert_eq!(ink("day"), 0xa92d21ff);
    assert_eq!(ink("night"), 0xff9b90ff);
    assert_eq!(ink("system"), 0x5384d1ff);
    assert_eq!(ink("contrast"), 0x000000ff);
    let editor = controls
        .iter()
        .find(|c| c.target.node == host.find("editor").unwrap())
        .unwrap();
    assert_eq!(
        editor.palette.pick(editor.palette.caret.unwrap()),
        0x6789abff
    );
    assert_eq!(ink("again"), 0xff9b90ff);
}

#[test]
fn seeded_local_scheme_and_accent_survive_desktop_packaging() {
    let source = r##"component App:
  view:
    column color-scheme="dark" accent-color="light-dark(#a92d21, #ff9b90)":
      text "Tint" color="AccentColor"
      input aria-label="Search stations" caret-color="light-dark(#123456, #6789ab)"
"##;
    let plan = contract::compile(source).unwrap();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("app.json"),
        r#"{"app":{"id":"test.colors","name":"Colors"}}"#,
    )
    .unwrap();
    let app = api::describe(root.path(), &plan, false).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    api::decode(&bytes).unwrap();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
#[allow(deprecated)]
fn seeded_local_caret_repaints_the_retained_editor_and_resets() {
    let (host, target) = counter();
    let mut frames = replies(host, [Action::End]);
    let c = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.target == target)
        .unwrap();
    c.kind = Kind::Field;
    for multiline in [false, true] {
        c.multiline = multiline;
        let (tx, _rx) = mpsc::channel();
        let mut field = Native::create(
            c,
            tx,
            Rc::new(Cell::new(0)),
            &Default::default(),
            #[cfg(feature = "providers")]
            &views::Registry::default(),
        )
        .unwrap();
        let window = Window::builder().child(&field.widget).build();
        window.present();
        let editor = if multiline {
            native::editor(&field.widget).unwrap().upcast::<Widget>()
        } else {
            field.widget.first_child().unwrap()
        };
        let layout = editor.create_pango_layout(Some("a"));
        let pixels = || {
            let snapshot = gtk4::Snapshot::new();
            snapshot.render_insertion_cursor(
                &editor.style_context(),
                8.,
                4.,
                &layout,
                0,
                gtk4::pango::Direction::Ltr,
            );
            let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 32, 40).unwrap();
            snapshot
                .to_node()
                .unwrap()
                .draw(&cairo::Context::new(&image).unwrap());
            let data = image.data().unwrap();
            data.chunks_exact(4)
                .map(|p| u32::from_ne_bytes(p.try_into().unwrap()))
                .max()
                .unwrap()
        };
        field.apply(c, 0, &mut Default::default());
        let initial = pixels();
        c.palette.caret = Some([0xa92d21ff, 0xff9b90ff]);
        for (dark, expected) in [(false, 0xffa92d21), (true, 0xffff9b90)] {
            c.palette.dark = dark;
            field.apply(c, 0, &mut Default::default());
            assert_eq!(pixels(), expected, "multiline={multiline}, dark={dark}");
        }
        c.palette.caret = None;
        c.palette.dark = false;
        field.apply(c, 0, &mut Default::default());
        assert_eq!(pixels(), initial);
        window.close();
    }
}

#[test]
fn seeded_interactive_motion_rejects_the_row_replaced_before_paint() {
    use crate::HttpAnswer;
    use exact_engine_api::{Reply, Work};
    use exact_motion::gesture::GestureCommitKind::SwipeLeft;

    #[derive(Default, Clone)]
    struct Service(Rc<RefCell<Vec<HttpAnswer>>>);
    impl Http for Service {
        fn submit(&mut self, _: &Work<exact_core_engine::Capability>, reply: HttpAnswer) {
            self.0.borrow_mut().push(reply);
        }
    }
    let plan = contract::compile(
        r#"source load() -> number:
  url "https://example.org/selection"
source archive(id: number) -> number:
  url "https://example.org/archive"
  method "POST"
  body json
component Inbox:
  resource selected = load() as shape number
  mutation saved as shape number
  action remove:
    send saved = archive(selected)
  view:
    column testId="row" gesture="swipe(left, knee=56, commit=110, resistance=0.2)" swipeleft=remove:
      text `Row ${selected}`
"#,
    )
    .unwrap();
    for (frame, expected) in [(2, 1), (1, 0)] {
        let service = Service::default();
        let host = Host::boot(plan.clone(), "/", (), service.clone(), (320, 96)).unwrap();
        let row = target(&host, "row");
        service.0.borrow_mut().pop().unwrap().give(Reply::Response {
            status: 200,
            headers: vec![],
            body: b"42".to_vec(),
        });
        let mut actions = vec![Action::Wake];
        if frame == 2 {
            actions.extend([Action::Presented(1), Action::Presented(2)]);
        }
        actions.push(Action::Gesture(row, frame, SwipeLeft));
        if frame == 1 {
            actions.extend([Action::Presented(1), Action::Presented(2)]);
        }
        actions.push(Action::End);
        replies_with::<true>(host, actions, Options::default());
        assert_eq!(
            service.0.borrow().len(),
            expected,
            "release on frame {frame}"
        );
    }
}

#[cfg(feature = "commands")]
#[test]
fn seeded_interactive_motion_preserves_a_range_until_release() {
    use exact_core_engine::forms::ControlEdit::Adjust;
    let plan = contract::compile(
        r#"component Editor:
  state size = 25
  state changes = 0
  action resize(next: number):
    size = next
    changes = changes + 1
  view:
    column:
      input type="range" min=5 max=50 step=5 value=size change=resize aria-label="Size" testId="slider"
      text `Size ${size}, edits ${changes}`
"#,
    )
    .unwrap();
    let policy = commands::Policy::read(&plan);
    let host: Host = Host::boot(plan, "/", (), (), (320, 100)).unwrap();
    let slider = target(&host, "slider");
    let frames = replies_with::<true>(
        host,
        [
            Action::Presented(1),
            Action::Control(
                slider,
                Adjust {
                    value: 10.,
                    commit: false,
                },
            ),
            Action::Presented(2),
            Action::Control(
                slider,
                Adjust {
                    value: 10.,
                    commit: true,
                },
            ),
            Action::Presented(3),
            Action::End,
        ],
        Options {
            commands: Some(policy),
            ..Default::default()
        },
    );
    assert_eq!(
        frames.len(),
        2,
        "a change-only slider must not snap back during drag"
    );
    assert!(frames[1]
        .controls
        .iter()
        .any(|c| c.title == "Size 10, edits 1"));
}
