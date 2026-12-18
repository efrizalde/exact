use super::*;

#[test]
fn offset_edits_keep_the_solver_style_and_rollback() {
    use exact_core::{
        layout_seam::{Constraints, LayoutDriver, TextSource},
        SlotId,
    };

    let mut driver = crate::inspectable_driver();
    let id = |slot| SlotId {
        slot,
        generation: 1,
    };
    let (parent, child) = (id(1), id(2));
    let mut root = ComputedStyle::default();
    root.position = 1;
    let mut style = ComputedStyle::default();
    style.position = 2;
    style.width = StyleValue::Length(30 * 64);
    style.height = StyleValue::Length(10 * 64);
    style.insets[0] = StyleValue::Length(0);
    style.insets[3] = StyleValue::Length(0);
    let kind = LayoutKind::Container;
    let port = Constraints {
        width: 200 * 64,
        height: 100 * 64,
    };
    driver.begin();
    driver
        .mount(parent, None, kind, &root, "", Some(port))
        .unwrap();
    driver
        .mount(child, Some(parent), kind, &style, "", None)
        .unwrap();
    driver
        .flush_sync(&TextSource::default(), &mut |_| Ok(()))
        .unwrap();
    while !driver.commit() {}
    let before = driver.state_text();

    for mixed in [false, true] {
        let mut changed = style.clone();
        changed.insets[0] = StyleValue::Length(103);
        changed.insets[3] = StyleValue::Length(-129);
        if mixed {
            changed.width = StyleValue::Length(14 * 64);
        }
        let expected = crate::inspectable_driver()
            .box_style(kind, &changed)
            .unwrap();
        driver.begin();
        driver.set_style(child, &changed).unwrap();
        let (job, key) = driver.solver_box(child).unwrap();
        assert_eq!(job.tree().style(key), &expected);
        assert_eq!(driver.styled_before.is_some(), mixed);
        driver
            .flush_sync(&TextSource::default(), &mut |_| Ok(()))
            .unwrap();
        while driver.rollback().is_none() {}
        assert_eq!(driver.state_text(), before);
    }
}

#[test]
fn a_changed_box_keeps_one_computed_style_across_rollback() {
    use exact_core::{
        layout_seam::Constraints,
        style_ir::{StyleOperand, StyleSite},
        CoreFault, CoreSession, CoreVerdict, RefusalCause,
    };

    let mut session = CoreSession::new(1);
    session.set_layout_driver(Some(crate::driver_all_without_inline()));
    let length = |n| Some(StyleOperand::Value(StyleValue::Length(n * 64)));
    let id = session
        .turn(|turn| {
            let id = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                StyleSite::default(),
            )?;
            turn.set_style_value(id, StylePropId::HEIGHT, length(29))?;
            Ok(id)
        })
        .unwrap();
    let retained = |s: &CoreSession| {
        let any = s.layout_driver().unwrap() as &dyn core::any::Any;
        let driver = any.downcast_ref::<CoreLayoutDriver>().unwrap();
        let style = &driver.nodes.find(&crate::slot_key(id)).unwrap().style;
        assert!(core::ptr::eq(
            &*s.computed_style(id).unwrap(),
            style.as_ref()
        ));
        style.clone()
    };
    let original = retained(&session);
    session.limits().committed_effects = 0;
    let refused = session.turn(|turn| {
        turn.propose_effect(99)?;
        turn.set_style_value(id, StylePropId::HEIGHT, length(47))?;
        turn.into_view(|q| {
            assert_eq!(q.computed_style(id)?.height, StyleValue::Length(47 * 64));
            Ok(())
        })
    });
    assert_eq!(
        refused,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::AllocationRefused
        )))
    );
    assert!(Rc::ptr_eq(&original, &retained(&session)));
    session
        .turn(|turn| turn.set_style_value(id, StylePropId::HEIGHT, length(53)))
        .unwrap();
    assert_eq!(original.height, StyleValue::Length(29 * 64));
    assert_eq!(retained(&session).height, StyleValue::Length(53 * 64));
}

#[test]
fn a_zero_inset_caption_replaces_and_restores_the_default() {
    use exact_core::{
        layout_seam::Constraints,
        style_ir::{StyleOperand, StyleSite},
        CoreSession,
    };

    let mut session = CoreSession::new(1);
    session.set_native_button_sizing(true);
    session.set_layout_driver(Some(crate::driver_all_without_inline()));
    let button = session
        .turn(|turn| {
            let button = turn.layout_node(
                "",
                None,
                LayoutKind::Button,
                Constraints::new(500 * 64, 200 * 64),
                StyleSite::default(),
            )?;
            turn.layout_node(
                "Select",
                Some(button),
                LayoutKind::Text,
                Constraints::default(),
                StyleSite::default(),
            )?;
            Ok(button)
        })
        .unwrap();
    let initial = session.layout_output(button).unwrap().rect;
    let padding = StylePropId::PADDING;
    for authored in [true, false, true] {
        let value = authored.then_some(StyleOperand::Value(StyleValue::Length(0)));
        session
            .turn(|turn| turn.set_style_value(button, padding, value))
            .unwrap();
        let driver = session.layout_driver().unwrap() as &dyn core::any::Any;
        let driver = driver.downcast_ref::<CoreLayoutDriver>().unwrap();
        let held = &driver.nodes.find(&crate::slot_key(button)).unwrap().style;
        assert_eq!(held.written(padding), authored);
        if !cfg!(target_os = "ios") || !authored {
            assert_eq!(session.layout_output(button).unwrap().rect, initial);
        }
    }
}

#[test]
fn repeated_rows_share_computed_and_solver_styles() {
    use exact_core::{layout_seam::LayoutDriver, SlotId};

    let mut driver = crate::inspectable_driver();
    let slot = SlotId::initial;
    let kind = LayoutKind::Container;
    let style = ComputedStyle::default();
    driver.begin();
    assert!(driver.mount(slot(0), None, kind, &style, "", None).unwrap());
    while !driver.commit() {}
    let before = driver.state_text();

    let mount_rows = |driver: &mut CoreLayoutDriver| {
        driver.begin();
        for i in 1..=24 {
            let mut style = ComputedStyle::default();
            style.padding[0] = StyleValue::Length((i as i32 - 1) % 12 * 64);
            assert!(driver
                .mount(slot(i), Some(slot(0)), kind, &style, "", None)
                .unwrap());
        }
    };
    mount_rows(&mut driver);
    while driver.rollback().is_none() {}
    assert_eq!(driver.state_text(), before);

    mount_rows(&mut driver);
    while !driver.commit() {}
    assert_eq!(driver.styled.len(), 8);
    let computed = |i| &driver.nodes.find(&crate::slot_key(slot(i))).unwrap().style;
    let solved = |i| {
        let (job, key) = driver.solver_box(slot(i)).unwrap();
        job.tree().style(key)
    };
    for i in 1..=12 {
        assert_eq!(
            computed(i).padding[0],
            StyleValue::Length((i as i32 - 1) * 64)
        );
        assert!(Rc::ptr_eq(computed(i), computed(i + 12)));
        assert!(core::ptr::eq(solved(i), solved(i + 12)));
    }
}
