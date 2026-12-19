use super::*;
use exact_core_engine::CoreEngine;

#[test]
fn replayed_dialog_effects_do_not_reach_the_new_presenter() {
    use exact_engine_api::{DialogAction, DialogCommand, DialogCommands, Question};

    let make = || {
        let mut engine = CoreEngine::from_app(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../engine/api/tests/completions/dialogs.contract"),
            23,
        )?;
        assert!(engine.select_dialog_commands()?);
        Ok(engine)
    };
    for take_before_reopen in [false, true] {
        let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
        let opened = state.handle(Op::Open("/".into())).unwrap();
        assert!(matches!(opened, Answer::Opened(Ok(_))));
        let take = |state: &mut State<CoreEngine>| {
            let Answer::Revision(Ok(Some(revision))) = state.handle(Op::TakeRevision).unwrap()
            else {
                panic!("expected journal publication");
            };
            revision
        };
        let stamp = |revision: &exact_engine_api::Revision| {
            let h = revision.header;
            Acknowledgement::new(h.session, h.revision, h.generation)
        };
        let press = |state: &mut State<CoreEngine>, name: &str| {
            let find = Question::Find {
                test_id: name.into(),
            };
            let Ok(Answered::Node(Some(node))) = state.engine.sync(find) else {
                panic!("missing journal control {name}");
            };
            assert_eq!(
                wired_verdict(state, Op::Input(Event::Press { node })),
                Verdict::Accepted
            );
        };
        let mut host = exact_scene::Snapshot::default();
        for control in [None, Some("mount")] {
            if let Some(control) = control {
                press(&mut state, control);
            }
            let revision = take(&mut state);
            host.apply(&revision).unwrap();
            let ack = Op::Acknowledge(stamp(&revision));
            assert_eq!(wired_verdict(&mut state, ack), Verdict::Accepted);
        }
        press(&mut state, "show");
        let pending = take_before_reopen.then(|| take(&mut state));
        let checkpoint = state.checkpoint();
        let reopen = state.handle(Op::Reopen(checkpoint.clone())).unwrap();
        assert!(matches!(reopen, Answer::Url(_)));
        let replacement = take(&mut state);
        assert_eq!(replacement.header.whole, 1);
        if let Some(pending) = pending {
            assert_eq!(
                state.engine.acknowledge_dialogs(stamp(&pending)),
                Err(Verdict::StaleGeneration)
            );
        }
        let mut presenter = exact_scene::Snapshot::default();
        presenter.apply(&replacement).unwrap();
        assert_eq!(presenter.tables(), host.tables());
        let historical = state
            .engine
            .acknowledge_dialogs(stamp(&replacement))
            .unwrap();
        assert!(
            historical.is_empty(),
            "replayed dialog commands: {historical:?}"
        );
        press(&mut state, "show");
        let fresh = take(&mut state);
        presenter.apply(&fresh).unwrap();
        let commands = state.engine.acknowledge_dialogs(stamp(&fresh)).unwrap();
        assert!(matches!(
            commands.as_slice(),
            [DialogCommand {
                action: DialogAction::ShowModal,
                ..
            }]
        ));
        assert!(presenter
            .row::<exact_scene::Dialog>(commands[0].target)
            .is_some());

        // The wait must take the new scene even if replay froze the previous one.
        let reopen = state.handle(Op::Reopen(checkpoint)).unwrap();
        assert!(matches!(reopen, Answer::Url(_)));
        state.holds(&Until::Presented(None)).unwrap();
        assert_eq!(state.seen.presented, replacement.header.revision);
    }
}

#[test]
fn seeded_missing_presentation_reset_refuses_reopen_without_replacing_the_live_session() {
    use exact_engine_api::{Observation, Question};
    use exact_scene::{Observed, Phase};

    let app = EditApp(std::env::temp_dir().join(format!("dialog-replay-{}", std::process::id())));
    std::fs::create_dir(&app.0).unwrap();
    let source = app.0.join("app.contract");
    std::fs::write(
        &source,
        r#"component App
  state draft = ""
  action edit(value: string)
    draft = value
  action show
    showModal("confirm")
  view
    column
      input value=draft input=edit testId="field" aria-label="Draft"
      text draft
      button press=show
        text "Show"
      dialog id="confirm"
        text "Confirm"
"#,
    )
    .unwrap();
    let publish = |state: &mut State<CoreEngine>, shown: &mut exact_scene::Snapshot| {
        let Answer::Revision(Ok(Some(revision))) = state.handle(Op::TakeRevision).unwrap() else {
            panic!("expected a field publication");
        };
        shown.apply(&revision).unwrap();
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(
            wired_verdict(state, Op::Acknowledge(ack)),
            Verdict::Accepted
        );
    };
    for seed in [false, true] {
        let source = source.clone();
        let make = move || {
            let mut engine = CoreEngine::from_app(&source, 23)?;
            assert!(engine.select_dialog_commands()?);
            Ok(engine)
        };
        let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
        assert!(matches!(
            state.handle(Op::Open("/".into())),
            Ok(Answer::Opened(Ok(_)))
        ));
        let mut shown = exact_scene::Snapshot::default();
        publish(&mut state, &mut shown);
        for text in ["first", "second"] {
            let find = Question::Find {
                test_id: "field".into(),
            };
            let Ok(Answered::Node(Some(node))) = state.engine.sync(find) else {
                panic!("expected a field");
            };
            let value = text.as_bytes().to_vec();
            let h = shown.header;
            let record = Observation {
                value_count: value.len() as u32,
                ..Observation::new(
                    h.session,
                    h.revision,
                    h.generation,
                    node,
                    shown.item(node).unwrap().node.generation,
                    1,
                    Observed::Value as u32,
                    Phase::Completed as u32,
                )
            };
            assert_eq!(
                wired_verdict(&mut state, Op::Input(Event::Observed { record, value })),
                Verdict::Accepted
            );
            publish(&mut state, &mut shown);
            if text == "first" {
                assert!(matches!(
                    state.handle(Op::Reopen(state.checkpoint())),
                    Ok(Answer::Url(_))
                ));
                shown = exact_scene::Snapshot::default();
                publish(&mut state, &mut shown);
            }
        }

        let checkpoint = state.checkpoint();
        let turns = state.engine.turns(0);
        let document = state.engine.walk().unwrap();
        if seed {
            let records = state.between.len();
            state
                .between
                .retain(|(_, record)| !matches!(record, Between::ResetPresentation));
            assert_eq!(state.between.len() + 1, records);
            assert_eq!(state.checkpoint(), checkpoint);
        }
        let result = state.handle(Op::Reopen(checkpoint.clone()));
        if seed {
            let refusal = result.unwrap_err();
            assert_eq!(refusal.code, Code::NotReproduced);
            assert!(refusal.message.contains("turn 2 replays"));
            assert!(refusal.message.contains("verdict: Dropped"));
            println!("removed reset refused at the second field turn");
        } else {
            assert!(matches!(result, Ok(Answer::Url(_))));
        }
        assert_eq!(state.checkpoint(), checkpoint);
        assert_eq!(state.engine.turns(0), turns);
        assert_eq!(state.engine.walk().unwrap(), document);
    }
}
