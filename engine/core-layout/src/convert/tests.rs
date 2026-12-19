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

    const STYLES: u32 = 48;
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
        for i in 1..=2 * STYLES {
            let mut style = ComputedStyle::default();
            style.padding[0] = StyleValue::Length(((i - 1) % STYLES) as i32 * 64);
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
    for i in 1..=STYLES {
        assert_eq!(
            computed(i).padding[0],
            StyleValue::Length((i as i32 - 1) * 64)
        );
        assert!(Rc::ptr_eq(computed(i), computed(i + STYLES)));
        assert!(core::ptr::eq(solved(i), solved(i + STYLES)));
    }
}

#[test]
fn compact_driver_records_preserve_deltas_and_rollback_equivalence() {
    use exact_core::{
        layout_seam::{Constraints, LayoutDelta, LayoutDriver, TextSource},
        SlotId,
    };

    let mut driver = crate::inspectable_driver();
    let text = TextSource::default();
    driver.set_text_source(&text);
    let slot = SlotId::initial;
    let vp = Constraints {
        width: 400 * 64,
        height: 300 * 64,
    };
    let mut row_style = ComputedStyle::default();
    row_style.display = exact_core::style_ir::Display::Flex;
    let text_style = ComputedStyle::default();

    driver.begin();
    assert!(driver
        .mount(
            slot(0),
            None,
            LayoutKind::Container,
            &row_style,
            "",
            Some(vp)
        )
        .unwrap());
    for i in 0..8u32 {
        let box_slot = slot(1 + i * 2);
        let txt_slot = slot(2 + i * 2);
        assert!(driver
            .mount(
                box_slot,
                Some(slot(0)),
                LayoutKind::Container,
                &row_style,
                "",
                None
            )
            .unwrap());
        assert!(driver
            .mount(
                txt_slot,
                Some(box_slot),
                LayoutKind::Text,
                &text_style,
                &format!("Item {i}"),
                None,
            )
            .unwrap());
    }
    let mut initial: Vec<LayoutDelta> = Vec::new();
    driver
        .flush_sync(&text, &mut |d| {
            initial.push(d);
            Ok(())
        })
        .unwrap();
    while !driver.commit() {}
    assert_eq!(initial.len(), 17);
    let settled = driver.state_text();

    // Rolled-back text edit leaves compact NodeMeta, ObservedNode, and NodeCache bit-identical.
    driver.begin();
    assert!(driver.set_text(slot(2), "Updated Item 0").unwrap());
    driver.flush_sync(&text, &mut |_| Ok(())).unwrap();
    while driver.rollback().is_none() {}
    assert_eq!(driver.state_text(), settled);

    // No-op flush emits zero deltas after PublishedDelta deduplication.
    driver.begin();
    let mut reemitted = 0usize;
    driver
        .flush_sync(&text, &mut |_| {
            reemitted += 1;
            Ok(())
        })
        .unwrap();
    while !driver.commit() {}
    assert_eq!(reemitted, 0);
}

#[test]
fn absolute_offset_misses_reject_vertical_origins_first() {
    use exact_core::{layout_seam::LayoutDriver, SlotId};

    let mut style = ComputedStyle::default();
    style.position = 2;
    style.insets = [StyleValue::Length(0); 4];
    assert!(crate::style_candidate(&style, &style));
    for side in 0..4 {
        let mut moved = style.clone();
        moved.insets[side] = StyleValue::Length(-37);
        assert_eq!(crate::style_candidate(&style, &moved), side != 0);
    }
    let mut other = style.clone();
    other.width = StyleValue::Length(64);
    assert!(!crate::style_candidate(&style, &other));

    let mut driver = crate::inspectable_driver();
    let mut padded = style.clone();
    padded.padding[0] = StyleValue::Length(64);
    assert!(crate::style_candidate(&style, &padded));
    driver.begin();
    let mut shifted = style.clone();
    shifted.insets[3] = StyleValue::Length(128);
    for (i, value) in [&style, &padded, &style, &shifted].into_iter().enumerate() {
        driver
            .mount(
                SlotId::initial(i as u32),
                None,
                LayoutKind::Container,
                value,
                "",
                None,
            )
            .unwrap();
    }
    let computed = |i| {
        &driver
            .nodes
            .find(&crate::slot_key(SlotId::initial(i)))
            .unwrap()
            .style
    };
    assert!(Rc::ptr_eq(computed(0), computed(2)));
    assert_eq!(**computed(1), padded);
    assert_eq!(**computed(3), shifted);
    assert_ne!(computed(0), computed(1));
}
