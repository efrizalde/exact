use super::*;

fn window() -> (Window, gtk4::Overlay, Ground) {
    let window = Window::new();
    let root = gtk4::Overlay::new();
    let ground: Ground = glib::Object::new();
    root.set_child(Some(&ground));
    window.set_child(Some(&root));
    let clock = ground.imp();
    clock.start_collection(None, &window, &root);
    assert!(clock.opening.get().is_none());
    assert!(clock.can_present());

    (window, root, ground)
}

fn wait_for_status(status: &gtk4::Box) {
    let (tx, rx) = futures_channel::oneshot::channel();
    let shown = Cell::new(Some(tx));
    let signal = status.connect_visible_notify(move |label| {
        if label.get_visible() {
            shown.take().unwrap().send(()).unwrap();
        }
    });
    glib::MainContext::default().block_on(async {
        let timeout = glib::timeout_future(Duration::from_secs(5));
        assert!(matches!(
            select(rx, timeout).await,
            Either::Left((Ok(()), _))
        ));
    });
    status.disconnect(signal);
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_device_opening_waits_for_a_frame_across_retry() {
    let (window, root, ground) = window();
    let clock = ground.imp();
    clock.start_collection(Some(Collection::Device), &window, &root);
    let wait = clock.opening.get().unwrap();
    assert!(!clock.can_present());
    assert!(!wait.status.get_visible());
    window.present();
    wait_for_status(&wait.status);
    let label = wait.status.first_child().and_downcast::<Label>().unwrap();
    assert_eq!(label.label(), "Opening collection…");
    assert!(!clock.can_present());

    let context = glib::MainContext::default();
    assert!(context.block_on(clock.retry_opening(async {
        assert!(!wait.status.get_visible());
        assert!(!clock.can_present());
        true
    })));
    assert!(!wait.status.get_visible());
    wait_for_status(&wait.status);
    assert!(!clock.can_present());
    assert!(wait.mount(&Screen::Fixed));
    assert!(!wait.status.get_visible());
    assert!(clock.can_present());
    assert!(wait.delay.take().is_none());

    assert!(wait.mount(&Screen::Waiting));
    assert!(!context.block_on(clock.retry_opening(async { false })));
    assert!(wait.delay.take().is_none());
    assert!(!clock.can_present());
    window.close();
}

#[cfg(feature = "account")]
#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_account_wait_cannot_acknowledge_a_retired_screen() {
    let (window, root, ground) = window();
    let clock = ground.imp();
    clock.start_collection(Some(Collection::Account(Rc::default())), &window, &root);
    let wait = clock.opening.get().unwrap();
    assert!(!wait.status.get_visible());
    assert!(!clock.can_present());
    let first = std::sync::Arc::new(());
    let stale = Screen::Active(std::sync::Arc::downgrade(&first));
    assert!(wait.mount(&stale));
    assert!(clock.can_present());
    assert!(wait.delay.take().is_none());
    drop(first);
    assert!(!clock.can_present());

    assert!(wait.mount(&Screen::Waiting));
    window.present();
    wait_for_status(&wait.status);
    assert!(!wait.mount(&stale));
    assert!(wait.status.get_visible());
    assert_eq!(wait.status.accessible_role(), gtk4::AccessibleRole::Status);
    let text = wait.status.first_child().and_downcast::<Label>().unwrap();
    assert_eq!(text.accessible_role(), gtk4::AccessibleRole::Label);
    assert_eq!(text.label(), "Opening account…");
    assert!(!wait.status.is_focusable());
    assert!(!wait.status.can_target());
    assert!(!clock.can_present());

    let next = std::sync::Arc::new(());
    assert!(wait.mount(&Screen::Active(std::sync::Arc::downgrade(&next))));
    assert!(!wait.status.get_visible());
    assert!(clock.can_present());
    assert!(!wait.mount(&stale));
    assert!(clock.can_present());
    window.close();
}
