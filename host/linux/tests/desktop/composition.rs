use super::*;

fn note() -> Host<(), impl Http> {
    let plan = contract::compile(
        r#"component Note:
  state draft = "draft"
  action edit(next: string):
    draft = next
  view:
    column:
      input value=draft input=edit testId="title" aria-label="Title"
      textarea value=draft input=edit aria-label="Body" height=80
"#,
    )
    .unwrap();
    Host::boot(plan, "/", (), (), (300, 220)).unwrap()
}

#[test]
fn seeded_composition_refresh_reads_the_current_visit_without_an_edit() {
    let host = note();
    let field = target(&host, "title");
    let frames = replies(
        host,
        [
            Action::Presented(1),
            Action::RefreshField(Target { visit: 0, ..field }),
            Action::RefreshField(field),
            Action::Presented(2),
            Action::End,
        ],
    );
    assert_eq!(frames.len(), 2);
    let frame = &frames[1];
    assert_eq!(frame.edit, 0);
    assert!(!frame.activation);
    let title = frame.controls.iter().find(|c| c.target == field).unwrap();
    assert_eq!(title.title, "draft");
}

#[test]
fn seeded_composition_refused_edit_releases_the_serial() {
    let plan = contract::compile(
        r#"component Locked:
  view:
    input value="locked" aria-label="Title" disabled=true testId="title"
"#,
    )
    .unwrap();
    let host = Host::boot(plan, "/", (), (), (300, 220)).unwrap();
    let field = target(&host, "title");
    let frames = replies(
        host,
        [
            Action::Presented(1),
            Action::Edit(field, 1, "refused".into()),
            Action::End,
        ],
    );
    assert_eq!(frames.len(), 2);
    let frame = &frames[1];
    assert_eq!(frame.edit, 1);
    let title = frame.controls.iter().find(|c| c.target == field).unwrap();
    assert_eq!(title.title, "locked");
}

fn settle_composition() {
    let context = glib::MainContext::default();
    while context.iteration(false) {}
}

pub(super) fn wait_for_editor_frame(window: &Window) {
    let clock = window.frame_clock().unwrap();
    let frame = clock.frame_counter();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let wake = glib::timeout_add_local_once(Duration::from_secs(5), || {});
    window.queue_draw();
    while clock.frame_counter() == frame {
        assert!(std::time::Instant::now() < deadline, "no frame after focus");
        glib::MainContext::default().iteration(true);
    }
    wake.remove();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_stationary_pointer_can_pick_the_replacement_at_unmap() {
    use gtk4::StateFlags as Flags;
    let fixed = Fixed::new();
    let window = Window::builder().child(&fixed).build();
    let overlay = gtk4::Overlay::new();
    let editors = native::Editors::default();
    for flags in [
        Flags::NORMAL,
        Flags::PRELIGHT | Flags::ACTIVE,
        Flags::PRELIGHT,
    ] {
        let old = Button::with_label("Open");
        old.set_size_request(180, 60);
        fixed.put(&old, 12., 16.);
        window.present();
        wait_for_editor_frame(&window);
        old.unset_state_flags(Flags::PRELIGHT | Flags::ACTIVE);
        old.set_state_flags(flags, false);

        let field = gtk4::TextView::new();
        field.set_size_request(180, 60);
        fixed.put(&field, 12., 16.);
        let picked = Rc::new(Cell::new(None));
        let at_unmap = picked.clone();
        let parent = fixed.clone();
        let editor = field.clone();
        old.connect_unmap(move |_| {
            let target = parent.pick(30., 40., gtk4::PickFlags::DEFAULT);
            at_unmap.set(Some(target.as_ref() == Some(editor.upcast_ref())));
        });
        native::restack(
            semantics::siblings(&fixed, vec![field.clone().upcast()]),
            [old.upcast_ref()],
            &overlay,
            &editors,
        );
        assert!(old.parent().is_none());
        assert_eq!(picked.get(), Some(flags == Flags::PRELIGHT), "{flags:?}");
        fixed.remove(&field);
    }
    window.close();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_composition_protects_the_native_editor_across_app_writes() {
    let host = note();
    let mut frames = replies(host, [Action::End]);
    let mut fields = 0;
    for c in frames[0]
        .controls
        .iter_mut()
        .filter(|c| c.kind == Kind::Field)
    {
        fields += 1;
        let (tx, rx) = mpsc::channel();
        let mut native = Native::create(
            c,
            tx,
            Rc::new(Cell::new(0)),
            &Default::default(),
            #[cfg(feature = "providers")]
            &views::Registry::default(),
        )
        .unwrap();
        let mut sources = Default::default();
        native.apply(c, 0, &mut sources);
        let editor = if c.multiline {
            native::editor(&native.widget).unwrap().upcast::<Widget>()
        } else {
            native.widget.first_child().unwrap()
        };
        let value = || {
            if let Some(text) = editor.downcast_ref::<gtk4::Text>() {
                text.text()
            } else {
                let buffer = editor.downcast_ref::<gtk4::TextView>().unwrap().buffer();
                let (a, b) = buffer.bounds();
                buffer.text(&a, &b, true)
            }
        };
        let editors = native::Editors::default();
        editors.register(&native);
        let window = Window::new();
        window.set_child(Some(&native.widget));
        gtk4::prelude::GtkWindowExt::set_focus(&window, Some(&editor));
        assert_eq!(value(), "draft");
        editor.emit_by_name::<()>("preedit-changed", &[&"日"]);
        assert!(editors.composing(&window));
        for update in ["one", "two"] {
            c.title = update.into();
            native.apply(c, 0, &mut sources);
            assert_eq!(value(), "draft");
        }
        assert!(rx.try_recv().is_err());
        editor.emit_by_name::<()>("preedit-changed", &[&""]);
        native.apply(c, 0, &mut sources);
        assert_eq!(value(), "draft");
        editor.emit_by_name::<()>("preedit-changed", &[&"月"]);
        settle_composition();
        assert!(editors.composing(&window));
        assert!(rx.try_recv().is_err());
        editor.emit_by_name::<()>("preedit-changed", &[&""]);
        settle_composition();
        assert!(!editors.composing(&window));
        assert!(matches!(rx.try_recv(), Ok(Action::RefreshField(t)) if t == c.target));
        native.apply(c, 0, &mut sources);
        assert_eq!(value(), "two");
        assert!(rx.try_recv().is_err());

        editor.emit_by_name::<()>("preedit-changed", &[&"日"]);
        c.title = "stale".into();
        native.apply(c, 0, &mut sources);
        editor.emit_by_name::<()>("preedit-changed", &[&""]);
        if let Some(text) = editor.downcast_ref::<gtk4::Text>() {
            text.insert_text("日", &mut 3);
        } else {
            let buffer = editor.downcast_ref::<gtk4::TextView>().unwrap().buffer();
            buffer.insert(&mut buffer.end_iter(), "日");
        }
        settle_composition();
        assert!(
            matches!(rx.try_recv(), Ok(Action::Edit(t, 1, s)) if t == c.target && s == "two日")
        );
        assert!(rx.try_recv().is_err());
        native.apply(c, 0, &mut sources);
        assert_eq!(value(), "two日");
        c.title = "current".into();
        native.apply(c, 1, &mut sources);
        assert_eq!(value(), "current");

        let lost = Rc::new(Cell::new(false));
        let watch = lost.clone();
        if let Some(text) = editor.downcast_ref::<gtk4::Text>() {
            text.select_region(6, 1);
            text.connect_notify_local(Some("cursor-position"), move |text, _| {
                if text.selection_bounds().is_none() {
                    watch.set(true);
                }
            });
        } else {
            let buffer = editor.downcast_ref::<gtk4::TextView>().unwrap().buffer();
            buffer.select_range(&buffer.iter_at_offset(1), &buffer.iter_at_offset(6));
            buffer.connect_has_selection_notify(move |b| {
                if !b.has_selection() {
                    watch.set(true);
                }
            });
        }
        c.title = "a日🍏".into();
        native.apply(c, 1, &mut sources);
        assert!(
            !lost.get(),
            "clearing the primary selection can lose it on X11"
        );
        assert_eq!(value(), "a日🍏");
        if let Some(text) = editor.downcast_ref::<gtk4::Text>() {
            assert_eq!(text.selection_bounds(), Some((1, 3)));
            assert_eq!(text.position(), 1);
        } else {
            let buffer = editor.downcast_ref::<gtk4::TextView>().unwrap().buffer();
            assert_eq!(buffer.cursor_position(), 1);
            assert_eq!(buffer.iter_at_mark(&buffer.selection_bound()).offset(), 3);
        }

        editor.emit_by_name::<()>("preedit-changed", &[&"木"]);
        c.title = "retired".into();
        native.apply(c, 1, &mut sources);
        editor.emit_by_name::<()>("preedit-changed", &[&""]);
        drop(native);
        settle_composition();
        assert!(rx.try_recv().is_err());
        if !c.multiline {
            let entry = window.child().and_downcast::<gtk4::Entry>().unwrap();
            entry.emit_by_name::<()>("activate", &[]);
            assert!(rx.try_recv().is_err());
        }
        window.close();
    }
    assert_eq!(fields, 2);
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_composition_close_keeps_the_editor_until_surface_unmap() {
    for drain_on_close in [false, true] {
        let released = Rc::new(Cell::new(false));
        let observed = released.clone();
        glib::idle_add_local_once(move || {
            for widget in Window::list_toplevels() {
                let Some(window) = widget.downcast_ref::<Window>() else {
                    continue;
                };
                if window.title().as_deref() != Some("Close editor") {
                    continue;
                }
                let entry = Entry::new();
                window.set_child(Some(&entry));
                entry.grab_focus();
                if let Some(surface) = window.surface() {
                    let ready = surface.is_mapped()
                        && entry.is_realized()
                        && gtk4::prelude::GtkWindowExt::focus(window).is_some();
                    surface.connect_mapped_notify(move |s| {
                        if !s.is_mapped() && entry.is_realized() {
                            observed
                                .set(ready && entry.root().is_some_and(|r| r.focus().is_none()));
                        }
                    });
                }
                window.close();
                break;
            }
        });
        let options = Options {
            drain_on_close,
            ..Default::default()
        };
        window("Close editor".into(), options, |_, channels| {
            while let Ok(action) = channels.events.recv_timeout(Duration::from_secs(5)) {
                if matches!(action, Action::End) {
                    return Ok(());
                }
            }
            Err("missing window close".into())
        })
        .unwrap();
        assert!(released.get(), "drain_on_close={drain_on_close}");
    }
}

fn mounted_field(c: &Control, tx: mpsc::Sender<Action>) -> (Native, Widget) {
    let mut native = Native::create(
        c,
        tx,
        Rc::new(Cell::new(0)),
        &Default::default(),
        #[cfg(feature = "providers")]
        &views::Registry::default(),
    )
    .unwrap();
    native.apply(c, 0, &mut Default::default());
    let editor = if c.multiline {
        native::editor(&native.widget).unwrap().upcast::<Widget>()
    } else {
        native.widget.first_child().unwrap()
    };
    (native, editor)
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_composition_submit_follows_the_current_hint() {
    let mut frames = replies(note(), [Action::End]);
    let field = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.kind == Kind::Field && !c.multiline)
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let (mut native, editor) = mounted_field(field, tx);
    let entry = native.widget.downcast_ref::<gtk4::Entry>().unwrap().clone();
    let next = Button::new();
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    column.append(&entry);
    column.append(&next);
    let window = Window::new();
    window.set_child(Some(&column));
    window.present();
    for advance in [false, true, false] {
        field.meta.preferences = advance.then(|| {
            Box::new(exact_core_engine::FieldPreferences {
                enter_key: Some("next".into()),
                ..Default::default()
            })
        });
        field.title.push('a');
        native.apply(field, 0, &mut Default::default());
        gtk4::prelude::GtkWindowExt::set_focus(&window, Some(&editor));
        entry.emit_by_name::<()>("activate", &[]);
        assert!(matches!(rx.try_recv(), Ok(Action::Submit(t, _)) if t == field.target));
        assert!(rx.try_recv().is_err());
        let focus = gtk4::prelude::GtkWindowExt::focus(&window).unwrap();
        assert_eq!(
            focus,
            if advance {
                next.clone().upcast()
            } else {
                editor.clone()
            }
        );
    }
    window.close();
}

fn caret_window(
    port: &gtk4::ScrolledWindow,
    editor: &impl IsA<Widget>,
    width: i32,
    height: i32,
) -> Window {
    // A tiling compositor can size the window to show the whole document.
    port.set_size_request(width, height);
    let fixed = Fixed::new();
    fixed.put(port, 0., 0.);
    let window = Window::builder().child(&fixed).build();
    window.present();
    editor.grab_focus();
    // Initial focus schedules its own reveal. Finish it before manual scrolling.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !editor.has_focus() {
        assert!(
            std::time::Instant::now() < deadline,
            "editor did not receive focus"
        );
        wait_for_editor_frame(&window);
    }
    wait_for_editor_frame(&window);
    settle_composition();
    assert_eq!(port.vadjustment().page_size(), f64::from(height));
    window
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_sticky_caret_reveals_the_active_line_on_input_only() {
    let frames = replies(note(), [Action::End]);
    for c in frames[0].controls.iter().filter(|c| c.kind == Kind::Field) {
        let (tx, _) = mpsc::channel();
        let (native, editor) = mounted_field(c, tx.clone());
        let scroll = scroll::Scroll::new(c.target, tx);
        scroll.apply(&Port {
            extent: (320, 600),
            hide_bars: true,
            quiet: None,
            rows: None,
            snap: Default::default(),
        });
        let heading = Button::new();
        heading.set_size_request(320, 64);
        scroll.content.put(&native.widget, 0., 220.);
        scroll.content.put(&heading, 0., 0.);
        scroll.pin(
            heading.upcast_ref(),
            Rect {
                x: 0,
                y: 0,
                w: 320,
                h: 64,
            },
            scroll::Sticky {
                owner: c.target,
                top: 0.,
                travel: 220.,
            },
        );
        let window = caret_window(&scroll.window, &editor, 320, 160);
        let axis = scroll.window.vadjustment();
        let cover = |offset| {
            axis.set_value(offset);
            wait_for_editor_frame(&window);
            assert_eq!(axis.value(), offset);
        };
        let move_cursor = |offset| {
            if let Some(text) = editor.downcast_ref::<gtk4::Text>() {
                text.set_position(offset);
            } else {
                let buffer = editor.downcast_ref::<gtk4::TextView>().unwrap().buffer();
                buffer.place_cursor(&buffer.iter_at_offset(offset));
            }
        };
        let check = |step: &str| {
            // The entry frame or the first text line with its margin clears
            // the 64-pixel heading at document position 220.
            assert!(
                (155.0..=159.0).contains(&axis.value()),
                "{step} at {}",
                axis.value()
            );
        };
        cover(215.);
        editor.emit_by_name::<()>("preedit-changed", &[&"日"]);
        settle_composition();
        check("input");
        editor.emit_by_name::<()>("preedit-changed", &[&""]);
        settle_composition();

        cover(215.);
        move_cursor(2);
        settle_composition();
        check("cursor");
        cover(215.);
        move_cursor(1);
        heading.grab_focus();
        settle_composition();
        assert_eq!(axis.value(), 215.);
        editor.grab_focus();
        settle_composition();
        check("focus");
        // GTK's focus animation can restore the old offset on its next tick.
        wait_for_editor_frame(&window);
        check("focus after paint");

        heading.set_visible(false);
        cover(215.);
        move_cursor(3);
        settle_composition();
        assert_eq!(axis.value(), 215.);

        heading.set_visible(true);
        scroll.content.move_(&native.widget, 0., 320.);
        cover(315.);
        move_cursor(2);
        settle_composition();
        assert_eq!(axis.value(), 315.);
        window.close();
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_windowed_caret_tracks_the_displayed_rows_and_ignores_app_writes() {
    let mut frames = replies(note(), [Action::End]);
    let c = frames[0]
        .controls
        .iter_mut()
        .find(|c| c.kind == Kind::Field && !c.multiline)
        .unwrap();
    let (tx, _) = mpsc::channel();
    let (mut native, editor) = mounted_field(c, tx.clone());
    native.widget.set_size_request(150, 44);
    let editor = editor.downcast::<gtk4::Text>().unwrap();
    let port = |rows| Port {
        extent: (960, 1200),
        hide_bars: true,
        quiet: None,
        rows,
        snap: Default::default(),
    };
    let outer = scroll::Scroll::new(c.target, tx.clone());
    outer.apply(&port(None));
    let list = scroll::Scroll::new(c.target, tx);
    list.apply(&port(Some((400, 800))));
    list.window.set_size_request(240, 140);
    list.content.put(&native.widget, 420., 550.);
    outer.content.put(&list.window, 320., 300.);
    let window = caret_window(&outer.window, &editor, 300, 180);
    let layout = || {
        settle_composition();
        wait_for_editor_frame(&window);
    };
    let axis = list.window.vadjustment();
    let page = outer.window.vadjustment();
    let cover = |requested| {
        page.set_value(0.);
        outer.window.hadjustment().set_value(0.);
        list.window.hadjustment().set_value(0.);
        axis.set_value(requested);
        layout();
        assert_eq!(axis.value(), requested);
        assert_eq!(page.value(), 0.);
    };
    let check = || {
        let (caret, _) = editor.compute_cursor_extents(editor.position() as usize);
        for viewport in [&list.window, &outer.window] {
            let p = editor
                .compute_point(viewport, &graphene::Point::new(caret.x(), caret.y()))
                .unwrap();
            assert!(
                p.y() >= 0. && p.y() + caret.height() <= viewport.height() as f32,
                "caret outside viewport at {p:?}, requested {}, page {}",
                axis.value(),
                page.value()
            );
            assert!(
                p.x() >= 6. && p.x() < viewport.width() as f32 - 6.,
                "horizontal caret at {p:?}"
            );
        }
    };
    // A pending jump displays the end of the mounted rows. Moving the
    // insertion point must reveal the same row in both enclosing ports.
    cover(970.);
    editor.set_position(2);
    layout();
    check();
    assert!((549.0..=551.0).contains(&axis.value()));
    assert!((163.0..=166.0).contains(&page.value()));

    cover(0.);
    c.title = "a".into();
    native.apply(c, 0, &mut Default::default());
    layout();
    assert_eq!(editor.text(), "a");
    assert_eq!(axis.value(), 0.);
    assert_eq!(page.value(), 0.);
    editor.emit_by_name::<()>("preedit-changed", &[&"日"]);
    layout();
    check();
    editor.emit_by_name::<()>("preedit-changed", &[&""]);

    native.widget.set_size_request(540, 44);
    cover(970.);
    assert!(editor.width() > list.window.width());
    editor.set_position(0);
    layout();
    check();

    // Focusing a wide entry can animate the viewport towards its far
    // edge while Home places the cursor in the part already on screen.
    let x = list.window.hadjustment();
    x.set_value(396.);
    layout();
    let viewport = list
        .window
        .child()
        .and_downcast::<gtk4::Viewport>()
        .unwrap();
    viewport.scroll_to(&native.widget, None);
    editor.set_position(1);
    layout();
    check();
    let before = x.value();
    wait_for_editor_frame(&window);
    wait_for_editor_frame(&window);
    assert_eq!(x.value(), before, "focus animation hid a visible cursor");
    check();

    // With animations disabled the offset changes before GTK lays
    // out the new position of the entry inside its parent.
    x.set_value(x.upper());
    editor.set_position(0);
    layout();
    check();
    window.close();
}

// A provider can discard duplicate cursor rectangles before it converts
// widget coordinates to surface coordinates.
#[derive(Default)]
pub struct CandidateData {
    last: Cell<Option<gdk::Rectangle>>,
    sent: Cell<u32>,
    moved: Cell<u32>,
}

#[glib::object_subclass]
impl ObjectSubclass for CandidateData {
    const NAME: &'static str = "ExactTestCandidateContext";
    type Type = CandidateContext;
    type ParentType = gtk4::IMContext;
}
impl ObjectImpl for CandidateData {}
impl IMContextImpl for CandidateData {
    fn preedit_string(&self) -> (glib::GString, gtk4::pango::AttrList, i32) {
        ("draft".into(), gtk4::pango::AttrList::new(), 0)
    }

    fn set_cursor_location(&self, area: &gdk::Rectangle) {
        self.sent.set(self.sent.get() + 1);
        if self.last.replace(Some(*area)) != Some(*area) {
            self.moved.set(self.moved.get() + 1);
        }
    }
}

glib::wrapper! {
    pub struct CandidateContext(ObjectSubclass<CandidateData>) @extends gtk4::IMContext;
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_candidate_location_follows_composing_fields_through_scroll() {
    let frames = replies(note(), [Action::End]);
    for c in frames[0].controls.iter().filter(|c| c.kind == Kind::Field) {
        let (tx, _) = mpsc::channel();
        let (native, field) = mounted_field(c, tx.clone());
        native.widget.set_size_request(240, 76);
        let scroll = scroll::Scroll::new(c.target, tx);
        scroll.apply(&Port {
            extent: (640, 720),
            hide_bars: true,
            quiet: None,
            rows: None,
            snap: Default::default(),
        });
        let other = Button::new();
        scroll.content.put(&native.widget, 84., 112.);
        scroll.content.put(&other, 0., 140.);
        // A tiling compositor can make the window wider than the document.
        scroll.window.set_size_request(360, 228);
        let fixed = Fixed::new();
        fixed.put(&scroll.window, 0., 0.);
        let window = Window::builder().child(&fixed).build();
        window.present();
        field.grab_focus();
        settle_composition();
        let key = field
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|c| c.downcast::<gtk4::EventControllerKey>().ok())
            .find(|k| k.im_context().is_some())
            .unwrap();
        let original = key.im_context().unwrap();
        let probe = glib::Object::new::<CandidateContext>();
        key.set_im_context(Some(&probe));
        let log = probe.imp();
        wait_for_editor_frame(&window);
        let place = |x, y| {
            scroll.window.hadjustment().set_value(x);
            scroll.window.vadjustment().set_value(y);
            wait_for_editor_frame(&window);
        };
        let composing = |text: &str| {
            field.emit_by_name::<()>("preedit-changed", &[&text]);
            settle_composition();
        };
        place(0., 0.);
        let initial = log.sent.get();
        place(0., 32.);
        assert_eq!(log.sent.get(), initial);
        composing("字");
        place(0., 32.);
        let first = log
            .last
            .get()
            .expect("composition needs a cursor rectangle");
        assert!(first.height() > 0);
        let sent = log.sent.get();
        place(0., 32.);
        assert_eq!(log.sent.get(), sent, "unchanged paint");
        for (x, y) in [(0., 68.), (40., 68.), (40., 92.)] {
            let before = log.moved.get();
            place(x, y);
            assert!(log.moved.get() > before, "duplicate dropped at {x} {y}");
            let current = log.last.get().unwrap();
            assert_eq!(
                (current.x(), current.y(), current.height()),
                (first.x(), first.y(), first.height())
            );
        }
        composing("");
        let sent = log.sent.get();
        place(40., 56.);
        assert_eq!(log.sent.get(), sent);
        composing("月");
        place(40., 56.);
        assert!(log.sent.get() > sent);
        other.grab_focus();
        let sent = log.sent.get();
        place(40., 85.);
        assert_eq!(log.sent.get(), sent);
        if let Some(text) = field.downcast_ref::<gtk4::Text>() {
            // The provider marks the whole word with its cursor at the start.
            native.widget.set_size_request(530, 44);
            scroll.content.move_(&native.widget, 332., 96.);
            text.grab_focus();
            text.set_position(0);
            settle_composition();
            place(0., 0.);
            composing("draft");
            wait_for_editor_frame(&window);
            let (end, _) = text.compute_cursor_extents(5);
            let point = text
                .compute_point(&scroll.window, &graphene::Point::new(end.x(), 0.))
                .unwrap();
            assert!(point.x() < 360., "clipped marked text at {point:?}");
            composing("");
        }
        key.set_im_context(Some(&original));
        window.close();
    }
}

#[cfg(feature = "commands")]
#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_collection_markdown_projects_only_acknowledged_source() {
    let mut frames = replies(note(), [Action::End]);
    let c = frames[0].controls.iter_mut().find(|c| c.multiline).unwrap();
    let source = "# 🌻 Cafe\u{301}\n**שלום**";
    c.title = source.into();
    let (tx, rx) = mpsc::channel();
    let (mut native, editor) = mounted_field(c, tx);
    let view = editor.downcast::<gtk4::TextView>().unwrap();
    let buffer = view.buffer();
    let value = || buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
    let mut sources = Default::default();
    view.emit_by_name::<()>("preedit-changed", &[&"月"]);
    c.meta.markup_markdown = true;
    native.apply(c, 0, &mut sources);
    view.emit_by_name::<()>("preedit-changed", &[&""]);
    buffer.insert(&mut buffer.end_iter(), "月");
    settle_composition();
    let edited = format!("{source}月");
    assert!(matches!(rx.try_recv(), Ok(Action::Edit(t, 1, s)) if t == c.target && s == edited));
    assert!(rx.try_recv().is_err());
    native.apply(c, 0, &mut sources);
    assert_eq!(value(), edited);
    c.title = edited.clone();
    native.apply(c, 1, &mut sources);
    settle_composition();
    assert_eq!(value(), edited);
    assert!(buffer.can_undo());
    buffer.undo();
    assert!(matches!(rx.try_recv(), Ok(Action::Edit(t, 2, s)) if t == c.target && s == source));
    c.title = source.into();
    c.meta
        .preferences
        .get_or_insert_with(Default::default)
        .read_only = true;
    native.apply(c, 2, &mut sources);
    assert!(!view.is_editable());
    let preview = exact_markdown::spoken(&exact_markdown::pieces(source));
    assert_ne!(preview, source);
    assert_eq!(value(), preview);
    assert_eq!(buffer.char_count() as usize, value().chars().count());
    assert!(!buffer.can_undo());
    c.meta.preferences.as_mut().unwrap().read_only = false;
    native.apply(c, 2, &mut sources);
    assert_eq!(value(), source);
    assert!(!buffer.can_undo());
    assert!(rx.try_recv().is_err());
}

#[cfg(feature = "commands")]
#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_text_commands_follow_the_live_selection_once() {
    use native::aim::{bind, mount, run};
    for field in ["input", "textarea", r#"textarea markup="markdown""#] {
        let source = format!(
            r#"component Note:
  state draft = "a😀b"
  action update(next: string):
    draft = next
  action apply:
    focus("note")
    setSelectionRange("note", 1, 3, "backward")
    focus("note")
    setRangeText("note", "é")
    setRangeText("note", "x")
    setRangeText("note", "x", 1, 2, "select")
    setRangeText("missing", "no")
  view:
    column:
      button "Apply" testId="apply" press=apply
      {field} id="note" aria-label="Note" value=draft input=update height=80
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut host: Host =
            Host::boot_product(plan, "/", (), (), (320, 240), api::desktop_links()).unwrap();
        host.take_native_aim();
        let press = target(&host, "apply");
        let frames = replies(
            host,
            [
                Action::Presented(1),
                Action::Press(press),
                Action::Presented(2),
                Action::Press(press),
                Action::Presented(3),
                Action::End,
            ],
        );
        let mut commands = frames.into_iter().filter(|f| !f.aim.is_empty());
        let mut first = commands.next().expect("command-only frame");
        let mut second = commands.next().expect("repeated action");
        assert!(commands.next().is_none());
        assert_eq!(first.aim.len(), 6);
        let c = first
            .controls
            .iter()
            .find(|c| c.kind == Kind::Field)
            .unwrap();
        let (tx, rx) = mpsc::channel();
        let serial = Rc::new(Cell::new(0));
        let mut native = Native::create(
            c,
            tx.clone(),
            serial.clone(),
            &Default::default(),
            #[cfg(feature = "providers")]
            &views::Registry::default(),
        )
        .unwrap();
        native.apply(c, 0, &mut Default::default());
        let window = Window::new();
        window.set_child(Some(&native.widget));
        let editors = native::Editors::watch(&window, tx);
        editors.register(&native);
        window.present();
        wait_for_editor_frame(&window);
        let body = native::editor(&native.widget);
        let line = native
            .widget
            .downcast_ref::<Entry>()
            .and_then(|e| e.delegate())
            .and_downcast::<gtk4::Text>();
        let selection = || {
            if let Some(line) = &line {
                (line.selection_bound(), line.position())
            } else {
                let b = body.as_ref().unwrap().buffer();
                (
                    b.iter_at_mark(&b.selection_bound()).offset(),
                    b.cursor_position(),
                )
            }
        };
        let field_target = c.target;
        let widgets = HashMap::from([(c.target, native)]);
        let requests = |frame: &mut Frame| {
            mount(
                &widgets,
                &editors,
                bind(std::mem::take(&mut frame.aim), &frame.controls, false),
                frame.edit,
            )
        };
        use crate::host::Aimed;
        use exact_core_engine::EditorCommand;
        let select = || Aimed::Edit(EditorCommand::Select);
        let requested = || vec![(field_target.node, select())];
        assert!(bind(requested(), &first.controls, true).is_empty());
        for stale in [
            Target {
                visit: field_target.visit + 1,
                ..field_target
            },
            Target {
                generation: field_target.generation + 1,
                ..field_target
            },
        ] {
            assert!(mount(&widgets, &editors, vec![(stale, select())], 0).is_empty());
        }
        let mut batch = requests(&mut first);
        let overdue = requests(&mut second);
        let rest = batch.split_off(3);
        run(batch);
        assert_eq!(selection(), (2, 1), "{field}");
        assert_eq!(serial.get(), 0);
        let editor: Widget = match &line {
            Some(text) => text.clone().upcast(),
            None => body.as_ref().unwrap().clone().upcast(),
        };
        let rejected = |command| {
            run(mount(
                &widgets,
                &editors,
                vec![(field_target, Aimed::Edit(command))],
                0,
            ));
            assert_eq!(selection(), (2, 1));
            assert_eq!(serial.get(), 0);
        };
        rejected(EditorCommand::Range {
            offsets: [2, 3],
            backward: false,
        });
        editor.emit_by_name::<()>("preedit-changed", &[&"木"]);
        rejected(EditorCommand::Select);
        editor.emit_by_name::<()>("preedit-changed", &[&""]);
        rejected(EditorCommand::Select);
        settle_composition();
        run(rest);
        wait_for_editor_frame(&window);
        assert_eq!(selection(), (1, 2));
        assert_eq!(serial.get(), 2);
        assert!(editor.is_focus(), "after command batch on {field}");
        run(overdue);
        assert!(editor.is_focus(), "after repeated focus on {field}");
        assert_eq!(selection(), (1, 2));
        let edits = || {
            rx.try_iter()
                .filter_map(|a| match a {
                    Action::Edit(t, n, value) => {
                        assert_eq!(t, field_target);
                        Some((n, value))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(edits(), [(1, "aéb".into()), (2, "axb".into())]);

        use gtk4::gdk::{Key, ModifierType as M};
        let history = |key: Key, mods: M, expected: &str| {
            let keys = editor
                .observe_controllers()
                .iter::<glib::Object>()
                .flatten()
                .filter_map(|c| c.downcast::<gtk4::EventControllerKey>().ok())
                .find(|k| {
                    k.propagation_phase() == gtk4::PropagationPhase::Capture
                        && k.im_context().is_none()
                })
                .expect("history controller");
            keys.emit_by_name::<bool>("key-pressed", &[&key, &0u32, &(mods | M::CONTROL_MASK)]);
            wait_for_editor_frame(&window);
            if let Some(text) = &line {
                assert_eq!(text.text(), expected);
            } else {
                let b = body.as_ref().unwrap().buffer();
                let (a, z) = b.bounds();
                assert_eq!(b.text(&a, &z, true), expected);
            }
        };
        let undo = |expected| history(Key::z, M::empty(), expected);
        undo("aéb");
        undo("a😀b");
        if line.is_some() {
            let (a, z) = selection();
            assert_eq!((a.min(z), a.max(z)), (1, 2));
        }
        assert_eq!(edits(), [(3, "aéb".into()), (4, "a😀b".into())]);
        history(Key::z, M::SHIFT_MASK, "aéb");
        history(Key::y, M::empty(), "axb");
        assert_eq!(edits(), [(5, "aéb".into()), (6, "axb".into())]);

        let mut widgets = widgets;
        let native = widgets.get_mut(&field_target).unwrap();
        let mut control = first
            .controls
            .into_iter()
            .find(|c| c.kind == Kind::Field)
            .unwrap();
        control.title = "axb".into();
        native.apply(&control, serial.get(), &mut Default::default());
        undo("aéb");
        assert_eq!(edits(), [(7, "aéb".into())]);
        if let Some(text) = &line {
            text.select_region(2, 1);
        }
        control.title = "fresh".into();
        native.apply(&control, serial.get(), &mut Default::default());
        undo("fresh");
        history(Key::y, M::empty(), "fresh");
        if let Some(text) = &line {
            use exact_core_engine::{ReplacementSelection, TextReplacement};
            let replace = |value: &str, range| {
                let command = EditorCommand::Replace(Box::new(TextReplacement {
                    text: value.into(),
                    range: Some(range),
                    selection: ReplacementSelection::End,
                }));
                run(mount(
                    &widgets,
                    &editors,
                    vec![(field_target, Aimed::Edit(command))],
                    serial.get(),
                ));
            };
            text.set_max_length(6);
            text.set_overwrite_mode(true);
            replace("xy", [1, 1]);
            assert_eq!(text.text(), "fresh");
            assert!(edits().is_empty());
            replace("é", [1, 1]);
            assert!(text.is_overwrite_mode());
            assert_eq!(text.text(), "féresh");
            replace("", [3, 5]);
            assert_eq!(text.text(), "férh");
            assert_eq!(edits(), [(8, "féresh".into()), (9, "férh".into())]);
            undo("féresh");
            undo("fresh");
            assert_eq!(edits(), [(10, "féresh".into()), (11, "fresh".into())]);
            text.set_visibility(false);
            replace("a", [2, 3]);
            assert_eq!(edits(), [(12, "frash".into())]);
            text.set_visibility(true);
            undo("frash");
        }
        assert!(edits().is_empty());
        window.close();
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_textarea_hint_stays_out_of_the_document() {
    use gtk4::cairo::{Context, Format, ImageSurface};
    let plan = contract::compile(
        r##"component Draft:
  state note = ""
  action edit(next: string):
    note = next
  view:
    column:
      textarea value=note input=edit aria-label="Body" placeholder="Start here" height=88:
        ::placeholder:
          color="#ff0000"
"##,
    )
    .unwrap();
    let host: Host = Host::boot(plan, "/", (), (), (260, 160)).unwrap();
    let mut frames = replies(host, [Action::End]);
    let c = frames[0].controls.iter_mut().find(|c| c.multiline).unwrap();
    let (tx, rx) = mpsc::channel();
    let (mut native, widget) = mounted_field(c, tx);
    let view = widget.downcast::<gtk4::TextView>().unwrap();
    let buffer = view.buffer();
    let window = Window::builder().child(&native.widget).build();
    window.present();
    view.grab_focus();
    let hint = || {
        wait_for_editor_frame(&window);
        let (w, h) = (view.width(), view.height());
        let frame = gtk4::Snapshot::new();
        gtk4::WidgetPaintable::new(Some(&view)).snapshot(&frame, w.into(), h.into());
        let image = ImageSurface::create(Format::ARgb32, w, h).unwrap();
        frame
            .to_node()
            .unwrap()
            .draw(&Context::new(&image).unwrap());
        let mut ink = [false; 2];
        image
            .with_data(|pixels| {
                for pixel in pixels.chunks_exact(4) {
                    let [_, r, g, b] = u32::from_ne_bytes(pixel.try_into().unwrap()).to_be_bytes();
                    ink[0] |= r > 165 && g < 100 && b < 100;
                    ink[1] |= g > 165 && r < 100 && b < 100;
                }
            })
            .unwrap();
        ink
    };
    let accessible =
        || gtk4::test_accessible_has_property(&view, gtk4::AccessibleProperty::Placeholder);
    assert_eq!(
        hint(),
        [true, false],
        "show the hint on a focused empty field"
    );
    assert!(accessible());
    assert_eq!(buffer.char_count(), 0);
    assert!(!buffer.can_undo());
    let extent = || {
        (
            view.width(),
            view.height(),
            view.vadjustment().unwrap().upper(),
        )
    };
    let empty = extent();
    view.emit_by_name::<()>("preedit-changed", &[&"字"]);
    assert_eq!(hint(), [false, false]);
    view.emit_by_name::<()>("preedit-changed", &[&""]);
    settle_composition();
    assert_eq!(hint(), [true, false]);
    let prefs = c.meta.preferences.as_mut().unwrap();
    prefs.placeholder_colour = Some([0xff0000ff, 0x00ff00ff]);
    prefs.read_only = true;
    c.palette.dark = true;
    native.apply(c, 0, &mut Default::default());
    assert!(!view.is_editable());
    assert_eq!(hint(), [false, true], "the same hint follows the palette");
    c.meta.preferences.as_mut().unwrap().read_only = false;
    c.meta.placeholder = Some("Another line\n".repeat(40));
    native.apply(c, 0, &mut Default::default());
    assert_eq!(hint(), [false, true]);
    assert_eq!(extent(), empty);
    assert!(rx.try_iter().all(|a| !matches!(a, Action::Edit(..))));
    buffer.begin_user_action();
    buffer.insert_at_cursor("draft");
    buffer.end_user_action();
    native.apply(c, 0, &mut Default::default());
    assert_eq!(
        hint(),
        [false, false],
        "use live text before the acknowledgment"
    );
    assert!(accessible());
    buffer.undo();
    assert_eq!(hint(), [false, true]);
    c.meta.placeholder = None;
    native.apply(c, 2, &mut Default::default());
    assert_eq!(hint(), [false, false]);
    assert!(!accessible());
    assert_eq!(extent(), empty);
    assert!(buffer.can_redo());
    let edits: Vec<_> = rx
        .try_iter()
        .filter_map(|a| match a {
            Action::Edit(_, _, text) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(edits, ["draft", ""]);
    window.close();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_held_row_keeps_wheel_travel_when_focus_leaves() {
    let host = note();
    let (tx, _) = mpsc::channel();
    let list = scroll::Scroll::new(target(&host, "title"), tx);
    let window = Window::builder()
        .child(&list.window)
        .default_width(320)
        .default_height(180)
        .build();
    list.apply(&Port {
        extent: (320, 1600),
        hide_bars: true,
        quiet: None,
        rows: Some((0, 1200)),
        snap: Default::default(),
    });
    let axis = list.window.vadjustment();
    let first = Button::with_label("First mounted");
    list.content.put(&first, 0., 320.);
    window.present();
    wait_for_editor_frame(&window);
    for child_first in [true, false] {
        let row = Fixed::new();
        let held = Button::with_label("Leaving");
        row.put(&held, 0., 0.);
        list.content.put(&row, 0., 48.);
        axis.set_value(0.);
        wait_for_editor_frame(&window);
        window.set_focus_visible(false);
        assert!(held.grab_focus());
        held.set_state_flags(gtk4::StateFlags::ACTIVE, false);
        axis.set_value(640.);
        let mut retiring: [&Widget; 2] = [held.upcast_ref(), row.upcast_ref()];
        if !child_first {
            retiring.reverse();
        }
        native::restack(
            semantics::siblings(&list.content, vec![first.clone().upcast()]),
            retiring,
            &gtk4::Overlay::new(),
            &Default::default(),
        );
        wait_for_editor_frame(&window);
        wait_for_editor_frame(&window);
        assert!(list.window.is_focus(), "focus moved to an overscan row");
        assert_eq!(axis.value(), 640.);
        assert!(held.parent().is_none() && row.parent().is_none());
    }
    window.close();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_stationary_pointer_survives_a_retiring_row_in_either_order() {
    use gtk4::StateFlags as Flags;
    let list = Fixed::new();
    let window = Window::builder().child(&list).build();
    let overlay = gtk4::Overlay::new();
    let editors = native::Editors::default();
    for child_first in [true, false] {
        for pressed in [false, true] {
            let row = Fixed::new();
            let old = Button::with_label("Open");
            old.set_size_request(180, 60);
            row.put(&old, 0., 0.);
            list.put(&row, 12., 16.);
            window.present();
            wait_for_editor_frame(&window);
            row.unset_state_flags(Flags::PRELIGHT | Flags::ACTIVE);
            old.unset_state_flags(Flags::PRELIGHT | Flags::ACTIVE);
            old.set_state_flags(Flags::PRELIGHT, false);
            if pressed {
                row.set_state_flags(Flags::PRELIGHT, false);
                old.set_state_flags(Flags::ACTIVE, false);
            }

            let new = Button::with_label("Details");
            new.set_size_request(180, 60);
            list.put(&new, 12., 16.);
            let picked = Rc::new(Cell::new(None));
            let result = picked.clone();
            let parent = list.clone();
            let expected = new.clone();
            old.connect_unmap(move |_| {
                let hit = parent.pick(30., 40., gtk4::PickFlags::DEFAULT);
                result.set(Some(
                    hit.is_some_and(|w| w == expected || w.is_ancestor(&expected)),
                ));
            });

            let mut retiring: [&Widget; 2] = [old.upcast_ref(), row.upcast_ref()];
            if !child_first {
                retiring.reverse();
            }
            native::restack(
                semantics::siblings(&list, vec![new.clone().upcast()]),
                retiring,
                &overlay,
                &editors,
            );
            assert_eq!(
                picked.get(),
                Some(!pressed),
                "child first {child_first}, pressed {pressed}"
            );
            assert!(row.parent().is_none() && old.parent().is_none());
            list.remove(&new);
        }
    }
    window.close();
}
