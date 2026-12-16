use super::*;
use exact_core_engine::forms::Choices;

#[test]
fn seeded_select_matches_a_live_option_with_a_distinct_value() {
    let plan = contract::compile(include_str!(
        "../../../../host/macos/tests/select/app.contract"
    ))
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let update = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let ack = received(engine, scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    };
    update(&mut engine, &mut scene);
    let find = |name: &str| {
        scene
            .reading_order()
            .into_iter()
            .find(|&id| scene.name(id).as_deref() == Some(name))
            .unwrap()
    };
    let (popup, hours, lock) = (find("Pickup"), find("Hours"), find("Lock"));
    let first = Choices::read(&scene, popup).expect("choices for the displayed select");
    let rows = &first.options;
    assert_eq!(first.selected, Some(1));
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].title, rows[1].title);
    assert_eq!(rows[0].value, "west");
    assert_eq!(rows[1].value, "east");
    assert_eq!(rows[3].value, "");
    assert_eq!(rows[4].value, "Museum");
    assert!(!rows[2].enabled);
    assert!(!engine.choose(popup, &rows[2]).unwrap());
    assert!(!engine.choose(lock, &rows[0]).unwrap());
    let mut fake = rows[0].clone();
    fake.value = "east".into();
    assert!(!engine.choose(popup, &fake).unwrap());
    for &i in &[0, 3] {
        assert!(engine.choose(popup, &rows[i]).unwrap());
        update(&mut engine, &mut scene);
        assert_eq!(Choices::read(&scene, popup).unwrap().selected, Some(i));
    }
    let press = |node, engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        update(engine, scene);
    };
    press(hours, &mut engine, &mut scene);
    let now = Choices::read(&scene, popup).unwrap();
    assert_eq!(now.options[2].title, "Park open");
    assert!(!engine.choose(popup, &rows[2]).unwrap());
    assert!(engine.choose(popup, &now.options[2]).unwrap());
    update(&mut engine, &mut scene);
    press(hours, &mut engine, &mut scene);
    let closed = Choices::read(&scene, popup).unwrap();
    assert_eq!(closed.selected, Some(2));
    assert!(!closed.options[2].enabled);
    assert!(!engine.choose(popup, &now.options[2]).unwrap());
    press(lock, &mut engine, &mut scene);
    assert!(!engine.choose(popup, &rows[0]).unwrap());
}

#[test]
fn seeded_forms_keep_boolean_state_and_commit_a_stepped_range_once() {
    use exact_core_engine::forms::{ControlEdit, FormState};
    let plan = contract::compile(include_str!(
        "../../../../host/linux/trials/gtk/controls.contract"
    ))
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let update = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let ack = received(engine, scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    };
    update(&mut engine, &mut scene);
    let ids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let &[_, _, flag, _, include, _, amount, lock, summary, trail, steps] = ids.as_slice() else {
        panic!("unexpected Controls projection")
    };
    assert_eq!(
        engine.form_state(flag),
        Some(FormState::Toggle {
            checked: false,
            mixed: false
        })
    );
    assert_eq!(
        engine.form_state(include),
        Some(FormState::Toggle {
            checked: true,
            mixed: false
        })
    );
    assert_eq!(
        engine.form_state(amount),
        Some(FormState::Range {
            value: 10.,
            min: 5.,
            max: 50.,
            step: Some(5.)
        })
    );
    let toggle = ControlEdit::Toggle;
    assert!(!engine.edit_control(amount, toggle).unwrap());
    assert!(!engine
        .edit_control(
            amount,
            ControlEdit::Adjust {
                value: f64::NAN,
                commit: true
            }
        )
        .unwrap());
    for control in [flag, include] {
        assert!(engine.edit_control(control, toggle).unwrap());
        update(&mut engine, &mut scene);
    }
    assert_eq!(scene.row::<Text>(trail).unwrap().1, "Trail ICS");
    for (value, commit, expected) in [
        (16., false, "Status flagged unread 15"),
        (89., true, "Status flagged unread 50"),
    ] {
        assert!(engine
            .edit_control(amount, ControlEdit::Adjust { value, commit })
            .unwrap());
        update(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(summary).unwrap().1, expected);
    }
    assert_eq!(scene.row::<Text>(steps).unwrap().1, "Adjustments 2 / 1");
    assert_eq!(engine.post(Event::Press { node: lock }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    update(&mut engine, &mut scene);
    assert!(!engine.edit_control(flag, toggle).unwrap());
    assert!(!engine.edit_control(include, toggle).unwrap());
    assert!(!engine
        .edit_control(
            amount,
            ControlEdit::Adjust {
                value: 5.,
                commit: true
            }
        )
        .unwrap());
}
