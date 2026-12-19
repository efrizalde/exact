use exact_android::{FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, DEFAULT_VIEWPORT};

#[cfg(any(exact_list_reveals, exact_field_commands))]
mod wire;

const CHAPTERS: &str = r#"component App:
  state selected = "none"
  action jump:
    selected = "five"
    scrollIntoView("chapters", "five", behavior="smooth")
  action instant:
    scrollIntoView("chapters", "four", block="start", behavior="instant")
  action restore:
    scrollIntoView("chapters", "four", offset=-7)
  action missing:
    scrollIntoView("chapters", "absent")
  view:
    column width=320 height="100%":
      button "Jump" press=jump testId="jump"
      button "Instant" press=instant testId="instant"
      button "Restore" press=restore testId="restore"
      button "Missing" press=missing testId="missing"
      text selected testId="target"
      list id="chapters" virtualized=true estimated-item-height=250 listStyle="none" height=350 testId="chapters":
        for chapter in ["one", "two", "three", "four", "five", "six"] key=chapter:
          column height=250:
            text chapter testId=chapter
"#;

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn only_a_keyed_seek_selects_the_android_list_presenter() {
    for (app, reveals, fields) in [
        (CHAPTERS, true, false),
        (SEARCH, false, true),
        (
            r#"component App:
  view:
    input id="query" aria-label="Search"
"#,
            false,
            false,
        ),
        (
            r#"component App:
  view:
    list virtualized=true estimated-item-height=250 height=350:
      for i in range(6) key=i:
        text i.toString()
"#,
            false,
            false,
        ),
        (
            "component App:\n  view:\n    text \"Hello\"\n",
            false,
            false,
        ),
    ] {
        let plan = contract::compile(app).unwrap();
        assert_eq!(exact_core_plan::list_seek_required(&plan), reveals);
        assert_eq!(exact_core_link::plan_uses_field_commands(&plan), fields);
        let source = exact_core_link::emit(&plan).unwrap();
        let mask: u32 = source
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("property_mask: ")?
                    .strip_suffix(',')?
                    .parse()
                    .ok()
            })
            .unwrap();
        assert_eq!(
            mask & exact_core_plan::HOST_COMMANDS != 0,
            reveals || fields
        );
    }
}

fn boot() -> Result<Session, String> {
    boot_app(CHAPTERS)
}

fn boot_app(source: &str) -> Result<Session, String> {
    boot_plan(&contract::compile(source).unwrap())
}

fn boot_plan(plan: &exact_plan::Plan) -> Result<Session, String> {
    Session::boot(
        &plan.encode(),
        1,
        DEFAULT_VIEWPORT,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
}

#[test]
fn the_list_presenter_does_not_admit_element_reveals() {
    let mixed = CHAPTERS.replace(r#"selected = "five""#, "scrollIntoView(\"chapters\")");
    let elements = CHAPTERS
        .lines()
        .map(|line| {
            if line.contains(r#"scrollIntoView("chapters","#) {
                r#"    scrollIntoView("chapters")"#
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    for app in [&mixed, &elements] {
        let message = boot_app(app).err().expect("unsupported element reveal");
        assert!(message.contains("only keyed scrollIntoView"), "{message}");
        #[cfg(all(exact_native, exact_android_canvas))]
        {
            let plan = contract::compile(app).unwrap();
            let message = exact_core_link::emit(&plan)
                .err()
                .expect("unsupported product reveal");
            assert!(message.contains("only keyed scrollIntoView"), "{message}");
        }
    }
}

#[cfg(not(exact_list_reveals))]
#[test]
fn an_unlinked_host_refuses_a_seek_before_it_can_paint_a_spacer() {
    let message = boot().err().expect("unlinked list reveal");
    assert!(message.contains("exact_list_reveals"), "{message}");
}

#[cfg(any(exact_list_reveals, exact_field_commands))]
fn press(session: &mut Session, scene: &wire::Mirror, name: &str) {
    let id = scene.by_test_id(name).unwrap();
    assert!(session.press(scene.revision, id, scene.nodes[&id].generation, 1));
}

#[cfg(exact_list_reveals)]
#[test]
fn each_reveal_names_a_row_in_its_own_frame_even_without_a_scene_change() {
    let mut session = boot().unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(scene.reveals.is_empty());
    let list = scene.by_test_id("chapters").unwrap();
    for (action, key, top, mode) in [
        ("jump", "five", 1000., [1, 0, 3, 1, 0]),
        ("instant", "four", 750., [1, 0, 3, 0, 0]),
        ("restore", "four", 750., [2, (-7f32).to_bits(), 0, 0, 0]),
    ] {
        press(&mut session, &scene, action);
        let frame = scene.apply(
            session
                .take_delta()
                .expect("a reveal must reach the canvas"),
        );
        assert!(session.take_delta().is_none());
        let [[row, rest @ ..]] = scene.reveals.as_slice() else {
            panic!("expected one reveal, got {:?}", scene.reveals);
        };
        assert_eq!(*rest, mode);
        assert!(scene.texts_under(*row).iter().any(|text| text == key));
        assert_eq!(scene.absolute(*row)[1] - scene.absolute(list)[1], top);
        if action == "restore" {
            assert_eq!(frame.encoded, 0, "a mounted row needs only the command");
        }
        assert!(session.acknowledge_in_flight());
        assert!(session.take_delta().is_none());
    }
    press(&mut session, &scene, "missing");
    assert!(session.take_delta().is_none());
    assert!(session.set_dark(true));
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(
        scene.reveals.is_empty(),
        "a theme refresh cannot replay a seek"
    );
}

#[cfg(all(exact_android_canvas, exact_list_reveals))]
#[test]
fn the_canvas_receives_scroll_padding_only_for_aligned_reveals() {
    let source = CHAPTERS.replace("height=350", "height=350 scroll-padding-top=8");
    let plan = contract::compile(&source).unwrap();
    #[cfg(exact_native)]
    exact_core_link::emit(&plan).unwrap();
    let mut session = boot_plan(&plan).unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let list = scene.by_test_id("chapters").unwrap();
    press(&mut session, &scene, "instant");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let &[insets, [row, 1, 0, 3, 0, 0]] = scene.reveals.as_slice() else {
        panic!("expected padding before the reveal: {:?}", scene.reveals);
    };
    assert_eq!(insets, [list, 0, 8 * 64, 0, 0, 0]);
    press(&mut session, &scene, "restore");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(scene.reveals, [[row, 2, (-7f32).to_bits(), 0, 0, 0]]);
}

#[cfg(exact_list_reveals)]
#[test]
fn the_first_scroll_report_keeps_the_revealed_chapter_at_the_start() {
    for (estimate, chapter) in [
        (144, "five"),
        (120, "three"),
        (120, "five"),
        (120, "nine"),
        (20, "five"),
    ] {
        let source = format!(
            r#"component App:
  state seen = "ready"
  action report(x: number, y: number):
    seen = y.toString()
  action jump:
    scrollIntoView("chapters", "{chapter}", block="start", behavior="smooth")
  view:
    column width=320 height=640:
      button "Jump" press=jump testId="jump"
      text seen testId="seen"
      list id="chapters" virtualized=true initial-item-count=5 estimated-item-height={estimate} scroll=report listStyle="none" height=240 testId="chapters":
        for chapter in ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"] key=chapter:
          column height=120 padding=12:
            text chapter testId=chapter
"#
        );
        let mut session = boot_app(&source).unwrap();
        let mut scene = wire::Mirror::default();
        scene.apply(&session.take_and_acknowledge_delta().unwrap());
        // Placement measures two 240-point viewports before the first frame.
        // Without it the list opens with the five authored rows.
        let mounted = if cfg!(exact_android_placement) {
            chapter == "three"
        } else {
            chapter != "nine"
        };
        assert_eq!(scene.by_test_id(chapter).is_some(), mounted);
        let list = scene.by_test_id("chapters").unwrap();
        press(&mut session, &scene, "jump");
        scene.apply(&session.take_and_acknowledge_delta().unwrap());
        let [[row, 1, 0, 3, 1, 0]] = scene.reveals.as_slice() else {
            panic!("expected a smooth reveal at the start");
        };
        assert!(scene.texts_under(*row).iter().any(|text| text == chapter));
        let top = scene.absolute(*row)[1] - scene.absolute(list)[1];
        let label = |scene: &wire::Mirror| {
            scene.absolute(scene.by_test_id(chapter).unwrap())[1] - scene.absolute(list)[1]
        };
        assert_eq!(label(&scene), top + 12.);
        assert!(session.scroll(list, f64::from(top), 2));
        while let Some(delta) = session.take_and_acknowledge_delta() {
            scene.apply(&delta);
        }
        assert_eq!(label(&scene), top + 12., "estimate {estimate}");
        assert_eq!(
            scene.nodes[&scene.by_test_id("seen").unwrap()].text,
            top.to_string()
        );
    }
}

#[cfg(exact_list_reveals)]
#[test]
fn a_refused_mounted_row_command_is_not_replayed_on_recovery() {
    let mut session = boot().unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    press(&mut session, &scene, "instant");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    press(&mut session, &scene, "restore");
    scene.apply(session.take_delta().unwrap());
    let exact_android::flight::FlightState::InFlight {
        flight_seq,
        revision,
        generation,
        ..
    } = session.flight_state()
    else {
        panic!("missing flight")
    };
    assert!(!session.refuse_delta(flight_seq + 1, revision, generation));
    assert!(session.refuse_delta(flight_seq, revision, generation));
    let frame = scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(frame.whole && scene.reveals.is_empty());
}

const SEARCH: &str = r#"component App:
  state query = ""
  state presses = 0
  action edit(value: string):
    query = value
  action search:
    presses = presses + 1
    focus("query")
  action reset:
    blur()
    focus("query")
  view:
    column:
      button "Search" press=search testId="search"
      button "Reset" press=reset testId="reset"
      input id="query" testId="field" value=query input=edit aria-label="Search" height=48
      text presses.toString() testId="count"
"#;

#[test]
fn unsupported_field_commands_cannot_target_a_different_editor() {
    for command in [r#"blur("query")"#, "focus()", r#"focus("query", true)"#] {
        let source = SEARCH.replace("blur()", command);
        let error = boot_app(&source).err().expect("unsupported field command");
        assert!(error.contains("blur()"), "{command}: {error}");
        #[cfg(all(exact_native, exact_android_canvas))]
        {
            let plan = contract::compile(&source).unwrap();
            let error = exact_core_link::emit(&plan).unwrap_err();
            assert!(error.contains("blur()"), "{command}: {error}");
        }
    }
}

#[cfg(not(exact_field_commands))]
#[test]
fn an_unlinked_host_refuses_field_commands() {
    let error = boot_app(SEARCH).err().expect("no field presenter");
    assert!(error.contains("exact_field_commands"), "{error}");
}

#[cfg(exact_field_commands)]
#[test]
fn focus_reaches_the_projected_editor_once_with_or_without_a_scene_change() {
    let mut session = boot_app(SEARCH).unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let editor = scene.by_test_id("field").unwrap();
    let focus = [editor, 3, 0, 0, 0, 0];
    press(&mut session, &scene, "search");
    scene.apply(session.take_delta().unwrap());
    assert_eq!(scene.nodes[&scene.by_test_id("count").unwrap()].text, "1");
    assert_eq!(scene.reveals, [focus]);
    assert!(session.take_delta().is_none());
    assert!(session.acknowledge_in_flight());
    assert!(session.take_delta().is_none());

    press(&mut session, &scene, "reset");
    let frame = scene.apply(session.take_delta().unwrap());
    assert_eq!(frame.encoded, 0);
    assert_eq!(scene.reveals, [[0, 4, 0, 0, 0, 0], focus]);
    let exact_android::flight::FlightState::InFlight {
        flight_seq,
        revision,
        generation,
        ..
    } = session.flight_state()
    else {
        panic!("missing editor command")
    };
    assert!(!session.acknowledge_delta(flight_seq + 1, revision, generation));
    assert!(session.refuse_delta(flight_seq, revision, generation));
    let frame = scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(frame.whole && scene.reveals.is_empty());
}

#[cfg(all(exact_list_reveals, exact_field_commands))]
#[test]
fn the_new_editor_and_keyed_reveal_share_one_ordered_frame() {
    let mut session = boot_app(
        r#"component App:
  state editing = false
  action jump:
    editing = true
    blur()
    scrollIntoView("chapters", "five", behavior="smooth")
    focus("query")
  view:
    column width=320 height="100%":
      button "Jump" press=jump testId="jump"
      if editing:
        input id="query" aria-label="Search" testId="field" height=48
      list id="chapters" virtualized=true estimated-item-height=250 listStyle="none" height=350:
        for chapter in ["one", "two", "three", "four", "five", "six"] key=chapter:
          column height=250:
            text chapter testId=chapter
"#,
    )
    .unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(scene.by_test_id("field").is_none());
    press(&mut session, &scene, "jump");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let editor = scene.by_test_id("field").unwrap();
    let [blur, reveal, focus] = scene.reveals.as_slice() else {
        panic!("lost command order: {:?}", scene.reveals)
    };
    assert_eq!(*blur, [0, 4, 0, 0, 0, 0]);
    assert_eq!(reveal[1..], [1, 0, 3, 1, 0]);
    assert!(scene
        .texts_under(reveal[0])
        .iter()
        .any(|text| text == "five"));
    assert_eq!(*focus, [editor, 3, 0, 0, 0, 0]);
    assert!(session.take_delta().is_none());
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
const EDITOR: &str = r#"component App:
  state edits = 0
  action edit:
    edits = edits + 1
    showModal("editor")
    focus("query")
  action done:
    close("editor")
    focus("search")
  view:
    column:
      input id="search" aria-label="Search" testId="search" height=48
      button "Edit" press=edit testId="edit"
      text edits.toString() testId="edits"
      dialog id="editor" closedby="any" testId="editor":
        column:
          input id="title" aria-label="Title" testId="title" height=48
          input id="query" aria-label="Query" testId="query" height=48
          button "Done" press=done testId="done"
"#;

/// Apply and acknowledge every frame. Return each focus command with the dialog on top of
/// the host's stack when it arrived: the host takes that dialog's fields, or the page's.
#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
fn focus_surfaces(session: &mut Session, scene: &mut wire::Mirror) -> Vec<(u32, Option<u32>)> {
    let mut out = Vec::new();
    for _ in 0..8 {
        let Some(delta) = session.take_delta() else {
            return out;
        };
        scene.apply(delta);
        let top = scene
            .dialogs
            .as_ref()
            .and_then(|t| t.open_stack.last().copied());
        out.extend(
            scene
                .reveals
                .iter()
                .filter(|r| r[1] == 3)
                .map(|r| (r[0], top)),
        );
        assert!(session.acknowledge_in_flight());
    }
    panic!("the session kept publishing");
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
#[test]
fn focus_after_show_modal_or_close_reaches_the_surface_the_action_left_on_top() {
    for source in [
        EDITOR.to_owned(),
        EDITOR.replace("    edits = edits + 1\n", ""),
    ] {
        let mut session = boot_app(&source).unwrap();
        let mut scene = wire::Mirror::default();
        assert!(focus_surfaces(&mut session, &mut scene).is_empty());
        let editor = scene.any_by_test_id("editor")[0];
        let query = scene.any_by_test_id("query")[0];
        let search = scene.by_test_id("search").unwrap();

        press(&mut session, &scene, "edit");
        assert_eq!(
            focus_surfaces(&mut session, &mut scene),
            [(query, Some(editor))],
            "the second field of the dialog opened by the same action"
        );

        let done = scene.any_by_test_id("done")[0];
        assert!(session.press(scene.revision, done, scene.nodes[&done].generation, 1));
        assert_eq!(
            focus_surfaces(&mut session, &mut scene),
            [(search, None)],
            "the page field once the same action closed the dialog"
        );
    }
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
#[test]
fn neither_a_refused_dialog_revision_nor_a_refused_command_tail_replays_focus() {
    for refuse_tail in [false, true] {
        let mut session = boot_app(EDITOR).unwrap();
        let mut scene = wire::Mirror::default();
        assert!(focus_surfaces(&mut session, &mut scene).is_empty());
        press(&mut session, &scene, "edit");
        scene.apply(session.take_delta().unwrap());
        assert!(scene.reveals.is_empty());
        if refuse_tail {
            assert!(session.acknowledge_in_flight());
            scene.apply(session.take_delta().unwrap());
            let query = scene.any_by_test_id("query")[0];
            assert_eq!(scene.reveals, [[query, 3, 0, 0, 0, 0]]);
        }
        let exact_android::flight::FlightState::InFlight {
            flight_seq,
            revision,
            generation,
            ..
        } = session.flight_state()
        else {
            panic!("missing flight")
        };
        assert!(!session.refuse_delta(flight_seq + 1, revision, generation));
        assert!(session.refuse_delta(flight_seq, revision, generation));
        assert!(focus_surfaces(&mut session, &mut scene).is_empty());
    }
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
#[test]
fn a_dialog_invoker_and_theme_refresh_focus_the_new_surface() {
    let source = EDITOR
        .replace("    edits = edits + 1\n", "")
        .replace("    showModal(\"editor\")\n", "")
        .replace(
            "press=edit",
            r#"commandfor="editor" command="show-modal" press=edit"#,
        );
    let mut session = boot_app(&source).unwrap();
    let mut scene = wire::Mirror::default();
    assert!(focus_surfaces(&mut session, &mut scene).is_empty());
    let editor = scene.any_by_test_id("editor")[0];
    let query = scene.any_by_test_id("query")[0];
    for refresh in [true, false] {
        press(&mut session, &scene, "edit");
        if refresh {
            assert!(session.set_dark(true));
        }
        assert_eq!(
            focus_surfaces(&mut session, &mut scene),
            [(query, Some(editor))],
            "a previous close must not suppress a new open"
        );
        let done = scene.any_by_test_id("done")[0];
        assert!(session.press(scene.revision, done, scene.nodes[&done].generation, 1));
        assert_eq!(
            focus_surfaces(&mut session, &mut scene),
            [(scene.by_test_id("search").unwrap(), None)]
        );
    }
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
#[test]
fn closing_focus_precedes_the_next_revision_from_the_close_handler() {
    let source = EDITOR
        .replace("  view:", "  action closed:\n    edits = edits + 1\n    focus(\"other\")\n  view:")
        .replace("      button \"Edit\"", "      input id=\"other\" aria-label=\"Other\" testId=\"other\" height=48\n      button \"Edit\"")
        .replace("closedby=", "close=closed closedby=");
    let mut session = boot_app(&source).unwrap();
    let mut scene = wire::Mirror::default();
    assert!(focus_surfaces(&mut session, &mut scene).is_empty());
    let search = scene.by_test_id("search").unwrap();
    let other = scene.by_test_id("other").unwrap();
    press(&mut session, &scene, "edit");
    focus_surfaces(&mut session, &mut scene);
    let done = scene.any_by_test_id("done")[0];
    assert!(session.press(scene.revision, done, scene.nodes[&done].generation, 1));
    scene.apply(session.take_delta().unwrap());
    assert!(scene.reveals.is_empty());
    let revision = scene.revision;
    assert!(session.take_delta().is_none());
    assert!(session.acknowledge_in_flight());
    scene.apply(session.take_delta().unwrap());
    assert_eq!(scene.revision, revision);
    assert!(scene.dialogs.as_ref().unwrap().open_stack.is_empty());
    assert_eq!(scene.reveals, [[search, 3, 0, 0, 0, 0]]);
    assert!(session.acknowledge_in_flight());
    assert_eq!(focus_surfaces(&mut session, &mut scene), [(other, None)]);
    assert!(scene.revision > revision);
}
