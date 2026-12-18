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
