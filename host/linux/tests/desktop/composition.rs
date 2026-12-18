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
