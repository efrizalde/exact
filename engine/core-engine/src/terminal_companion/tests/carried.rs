use super::*;

#[test]
fn a_busy_flag_change_preserves_live_region_and_tab_order_on_both_displays() {
    let plan = contract::compile(
        r#"component App:
  state busy = false
  action flip(k: string):
    busy = !busy
  view:
    column(keydown=flip, aria-busy=busy, testId="owner", aria-live="polite", tabindex=-1):
      text("Waiting")
"#,
    )
    .unwrap();
    for sparse in [true, false] {
        let mut engine: CoreEngine = CoreEngine::open_terminal(
            plan.clone(),
            1,
            Box::new(Cell),
            Viewport {
                width: 300.,
                height: 120.,
                font: 16.,
            },
            exact_core_link::terminal(),
        )
        .unwrap();
        engine.open("/").unwrap();
        let mut previous = None;
        for expected in [false, true, false] {
            if previous.is_some() {
                assert!(engine.dispatch_terminal_key(None, None, "b").unwrap());
            }
            let (rev, next) = if sparse {
                engine.take_revision_with_display(previous.as_ref())
            } else {
                engine.take_revision_with_terminal(previous.as_ref())
            }
            .unwrap()
            .expect("busy change must publish");
            assert_eq!(rev.header.revision, next.revision);
            let owner = next
                .nodes
                .values()
                .find(|m| m.test_id.as_deref() == Some("owner"))
                .unwrap();
            assert_eq!(owner.aria_busy, expected);
            assert_eq!(owner.live.as_deref(), Some("polite"));
            assert!(owner.negative_tab_index);
            assert_eq!(
                engine.acknowledge(Acknowledgement {
                    session: rev.header.session,
                    generation: rev.header.generation,
                    revision: rev.header.revision
                }),
                Verdict::Accepted
            );
            previous = Some(next);
        }
    }
}

#[test]
fn a_placeholder_colour_survives_with_or_without_authored_preferences() {
    let plan = contract::compile(
        r##"component App:
  view:
    column:
      input placeholder="Hint" aria-label="Name" testId="bare"
      input placeholder="Hint" aria-label="City" testId="tint":
        ::placeholder:
          color="#ff000080"
      input placeholder="Hint" aria-label="Email" testId="both" inputmode="email" maxlength=12:
        ::placeholder:
          color="#ff000080"
"##,
    )
    .unwrap();
    let column = exact_core_plan::StyleColumn::Neutral;
    let mut engine: CoreEngine = CoreEngine::product(
        plan,
        1,
        HostInputs {
            viewport: Viewport {
                width: 300.,
                height: 120.,
                font: 16.,
            },
            platform: Box::new(Cell),
            column,
        },
        exact_core_link::dynamic_images(column),
    )
    .unwrap();
    engine.open("/").unwrap();
    let (_, shown) = engine.take_revision_with_display(None).unwrap().unwrap();
    let prefs = |id| {
        shown
            .nodes
            .values()
            .find(|m| m.test_id.as_deref() == Some(id))
            .unwrap()
            .preferences
            .as_deref()
    };
    assert_eq!(prefs("bare"), None);
    let tint = prefs("tint").unwrap();
    assert_eq!(tint.placeholder_colour.unwrap()[0], 0xff000080);
    let both = prefs("both").unwrap();
    assert_eq!(both.placeholder_colour, tint.placeholder_colour);
    assert_eq!(both.input_mode.as_deref(), Some("email"));
    assert_eq!(both.max_length, Some(12));
}

#[cfg(target_os = "linux")]
#[test]
fn a_new_window_reads_each_repeated_declaration_once() {
    let plan = contract::compile(
        r#"component App:
  view:
    list(virtualized=true, estimated-item-height=48, width=320, height=144):
      for i in range(200) key=i:
        button(height=48, testId=`accept-${i}`):
          text(`Accept ${i}`)
"#,
    )
    .unwrap();
    let mut engine: CoreEngine = CoreEngine::open_terminal(
        plan,
        1,
        Box::new(Cell),
        Viewport {
            width: 320.,
            height: 144.,
            font: 16.,
        },
        exact_core_link::terminal(),
    )
    .unwrap();
    engine.open("/").unwrap();
    let (rev, first) = engine.take_revision_with_display(None).unwrap().unwrap();
    assert_eq!(engine.view.sites.repeated_reads.get(), 2);
    let list = engine
        .view
        .last
        .as_ref()
        .unwrap()
        .tables
        .items
        .iter()
        .find(|item| item.node.flags & exact_scene::flag::SCROLLS != 0)
        .unwrap()
        .node
        .node;
    let h = rev.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    assert_eq!(
        engine.post(Event::Scroll {
            node: list,
            motion: exact_engine_api::ScrollMotion::Offset(4800.),
            position: None
        }),
        Verdict::Queued
    );
    let _ = engine.run();
    let (_, next) = engine
        .take_revision_with_display(Some(&first))
        .unwrap()
        .unwrap();
    let has = |c: &TerminalCompanion, id: &str| {
        c.nodes.values().any(|m| m.test_id.as_deref() == Some(id))
    };
    assert!(has(&first, "accept-0") && !has(&next, "accept-0"));
    assert!(has(&next, "accept-100") && !has(&first, "accept-100"));
    #[cfg(debug_assertions)]
    {
        let core = engine.session.as_ref().unwrap().core();
        let before = core.counters().reader_row_reads;
        let replay = engine.extract_terminal_companion::<true>(next.revision);
        let reads = core.counters().reader_row_reads - before;
        assert_eq!(replay, next);
        let items = engine.view.last.as_ref().unwrap().tables.items.len();
        assert!(
            (next.nodes.len()..=items).contains(&(reads as usize)),
            "{reads} reads for {items} items"
        );
    }
    assert_eq!(engine.view.sites.repeated_reads.get(), 2);
}
