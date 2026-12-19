//! Hostless integration & contract tests for native `<dialog>` / `role="alertdialog"`
//! closed-state hiding, declarative invokers (`commandfor` / `command`), imperative
//! `showModal(id)` / `close(id)`, `closedby` + `cancel` negotiation, stacked modal chains,
//! custom-sheet ordinary buttons & fields, native alert actions, P1 unchanged-edit zero-tail,
//! P9 zero-cost opt-in isolation + fail-closed unlinked refusal, and W1 wire-boundary seed.

mod wire;

#[cfg(all(exact_native, exact_dialogs))]
mod dialog_tests {
    use super::wire::{Mirror, DIALOG_ROOT};
    use exact_android::dialogs::DIALOG_TAIL_MAGIC;
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};

    fn viewport() -> Viewport {
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        }
    }

    fn compile_plan(source: &str) -> Vec<u8> {
        contract::compile(source)
            .expect("compile dialog contract")
            .encode()
    }

    fn pump_all(session: &mut Session, mirror: &mut Mirror) -> Vec<Vec<u8>> {
        let mut deltas = Vec::new();
        while let Some(delta) = session.take_and_acknowledge_delta() {
            mirror.apply(&delta);
            deltas.push(delta);
            assert!(deltas.len() <= 16, "unexpected infinite delta loop");
        }
        deltas
    }

    /// Two always-mounted `<dialog id="..." closedby="any">` elements alongside invoker buttons
    /// must remain hidden while closed (never painted inline at `(0, 0)` over page content),
    /// open modally on `command="show-modal"`, keep ordinary buttons inside custom sheets working
    /// without auto-closing, support stacked nested dialogs, emit 0 `EXDG` bytes on unrelated
    /// edits (P1), and close via declarative `command="close"` or generation-fenced dismiss.
    const TWO_DIALOGS_APP: &str = r##"
component App
  state closeCount = 0
  state sheetClicks = 0
  state pageClicks = 0
  action onClosed
    closeCount = closeCount + 1
  action incSheet
    sheetClicks = sheetClicks + 1
  action incPage
    pageClicks = pageClicks + 1
  view
    column width="100%" height="100%"
      text `Closed: ${closeCount}` testId="closed-count"
      text `Page: ${pageClicks}` testId="page-count"
      button press=incPage testId="inc-page"
        text "Page +1"
      button commandfor="sheet-a" command="show-modal" testId="open-a"
        text "Open A"
      button commandfor="sheet-b" command="show-modal" testId="open-b"
        text "Open B"
      dialog id="sheet-a" closedby="any" close=onClosed testId="dialog-a"
        column padding=16
          text `Sheet A: ${sheetClicks}` testId="dialog-a-text"
          button press=incSheet testId="sheet-a-inc"
            text "Increment"
          button commandfor="sheet-b" command="show-modal" testId="sheet-a-open-b"
            text "Open Nested B"
          button commandfor="sheet-a" command="close" testId="close-a"
            text "Done A"
      dialog id="sheet-b" closedby="any" close=onClosed testId="dialog-b"
        column padding=16
          text "Sheet B Body" testId="dialog-b-text"
          button commandfor="sheet-b" command="close" testId="close-b"
            text "Done B"
"##;

    #[test]
    fn closed_dialogs_stay_hidden_ordinary_sheet_buttons_and_stacking_work_and_unrelated_edits_omit_exdg(
    ) {
        let plan_bytes = compile_plan(TWO_DIALOGS_APP);
        let plan = exact_plan::Plan::decode(&plan_bytes).unwrap();
        assert!(exact_core_link::plan_uses_dialogs(&plan));

        let mut session = Session::boot(
            &plan_bytes,
            1,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        assert!(!pump_all(&mut session, &mut mirror).is_empty());

        let dlg_a = mirror.any_by_test_id("dialog-a")[0];
        let dlg_b = mirror.any_by_test_id("dialog-b")[0];
        let dlg_a_gen = mirror.nodes[&dlg_a].generation;
        let text_a = mirror.any_by_test_id("dialog-a-text")[0];
        let text_b = mirror.any_by_test_id("dialog-b-text")[0];
        assert_ne!(mirror.nodes[&dlg_a].flags & DIALOG_ROOT, 0);
        assert_ne!(mirror.nodes[&dlg_b].flags & DIALOG_ROOT, 0);

        // Neither closed dialog paints inline or enters main-canvas reachability.
        let painted = mirror.painted();
        let reachable = mirror.reachable();
        assert!(!painted.contains(&dlg_a));
        assert!(!painted.contains(&dlg_b));
        assert!(!painted.contains(&text_a));
        assert!(!painted.contains(&text_b));
        assert!(!reachable.contains(&dlg_a));
        assert!(!reachable.contains(&dlg_b));

        // Underlying page controls stay reachable and uncovered.
        let open_a = mirror.by_test_id("open-a").expect("open-a reachable");
        let inc_page = mirror.by_test_id("inc-page").expect("inc-page reachable");
        assert!(!mirror.covered(open_a));

        // Initial EXDG tail reports both dialogs closed.
        let tail = mirror.dialogs.as_ref().expect("initial EXDG tail");
        assert_eq!(tail.dialogs.len(), 2);
        assert!(tail.open_stack.is_empty());
        assert!(tail
            .dialogs
            .iter()
            .all(|d| !d.open && d.commanded && d.closedby == 2));

        // P1: An unrelated edit on the page emits zero EXDG bytes.
        assert!(session.press(
            mirror.revision,
            inc_page,
            mirror.nodes[&inc_page].generation,
            5
        ));
        let edit_deltas = pump_all(&mut session, &mut mirror);
        assert_eq!(edit_deltas.len(), 1);
        let magic = DIALOG_TAIL_MAGIC.to_le_bytes();
        assert!(
            !edit_deltas[0].windows(4).any(|w| w == magic),
            "P1: unrelated scene edit must emit zero EXDG tail bytes"
        );

        // Open dialog A via declarative invoker -> lightweight non-whole delta (not full rebuild).
        assert!(session.press(
            mirror.revision,
            open_a,
            mirror.nodes[&open_a].generation,
            10
        ));
        let open_deltas = pump_all(&mut session, &mut mirror);
        assert_eq!(open_deltas.len(), 1);
        assert_eq!(
            open_deltas[0][12], 0,
            "opening a dialog should emit an incremental tail-only delta"
        );
        let tail = mirror.dialogs.as_ref().expect("EXDG after open A");
        assert_eq!(tail.open_stack, vec![dlg_a]);
        assert!(!mirror.painted().contains(&dlg_a));

        // Pressing an ordinary button inside custom sheet A updates state WITHOUT closing A.
        let sheet_inc = mirror.any_by_test_id("sheet-a-inc")[0];
        assert!(session.press(
            mirror.revision,
            sheet_inc,
            mirror.nodes[&sheet_inc].generation,
            15
        ));
        pump_all(&mut session, &mut mirror);
        assert_eq!(
            mirror.dialogs.as_ref().unwrap().open_stack,
            vec![dlg_a],
            "ordinary button inside custom <dialog> sheet must not auto-close the sheet"
        );
        assert_eq!(mirror.nodes[&text_a].text, "Sheet A: 1");

        // Pressing an invoker inside sheet A opens stacked dialog B above A ([A, B]).
        let open_nested_b = mirror.any_by_test_id("sheet-a-open-b")[0];
        assert!(session.press(
            mirror.revision,
            open_nested_b,
            mirror.nodes[&open_nested_b].generation,
            20
        ));
        pump_all(&mut session, &mut mirror);
        assert_eq!(
            mirror.dialogs.as_ref().unwrap().open_stack,
            vec![dlg_a, dlg_b]
        );

        // Closing lower dialog A cascades B and delivers `close` to both B and A.
        let close_a = mirror.any_by_test_id("close-a")[0];
        assert!(session.press(
            mirror.revision,
            close_a,
            mirror.nodes[&close_a].generation,
            25
        ));
        pump_all(&mut session, &mut mirror);
        assert!(mirror.dialogs.as_ref().unwrap().open_stack.is_empty());
        let count_id = mirror.by_test_id("closed-count").unwrap();
        assert_eq!(mirror.nodes[&count_id].text, "Closed: 2");

        // Re-open A, verify stale generation dismiss is refused, then valid generation succeeds.
        assert!(session.press(
            mirror.revision,
            open_a,
            mirror.nodes[&open_a].generation,
            30
        ));
        pump_all(&mut session, &mut mirror);
        assert_eq!(mirror.dialogs.as_ref().unwrap().open_stack, vec![dlg_a]);

        assert!(
            !session.dismiss_dialog(dlg_a, dlg_a_gen.wrapping_add(99), true, 35),
            "stale generation dismiss must be rejected (P13)"
        );
        assert_eq!(mirror.dialogs.as_ref().unwrap().open_stack, vec![dlg_a]);

        assert!(session.dismiss_dialog(dlg_a, dlg_a_gen, true, 40));
        pump_all(&mut session, &mut mirror);
        assert!(mirror.dialogs.as_ref().unwrap().open_stack.is_empty());
        assert_eq!(mirror.nodes[&count_id].text, "Closed: 3");
    }

    /// W1 negative-control seed kept strictly at the test wire boundary (no production seed branch):
    /// stripping `FLAG_DIALOG_ROOT` from the decoded `Mirror` causes closed `<dialog>` nodes to
    /// leak inline onto the main canvas paint/reachable lists.
    #[test]
    fn wire_boundary_seed_omitting_dialog_root_flag_is_caught() {
        let plan_bytes = compile_plan(TWO_DIALOGS_APP);
        let mut session = Session::boot(
            &plan_bytes,
            2,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        pump_all(&mut session, &mut mirror);

        let dlg_a = mirror.any_by_test_id("dialog-a")[0];
        assert!(!mirror.painted().contains(&dlg_a));

        // Seeded mutation at the wire boundary: clear FLAG_DIALOG_ROOT on all nodes.
        let mut seeded = mirror.clone();
        for node in seeded.nodes.values_mut() {
            node.flags &= !DIALOG_ROOT;
        }
        assert!(
            seeded.painted().contains(&dlg_a),
            "W1 negative control: clearing FLAG_DIALOG_ROOT exposes closed dialog inline"
        );
    }

    const CANCEL_AND_CLOSEDBY_APP: &str = r##"
component App
  state cancels = 0
  state blockClose = true
  action onCancel
    cancels = cancels + 1
    if blockClose
      preventDefault()
  action allowClose
    blockClose = false
  view
    column width="100%" height="100%"
      text `Cancels: ${cancels}` testId="cancels"
      button press=allowClose testId="allow-close"
        text "Allow"
      button commandfor="locked" command="show-modal" testId="open-locked"
        text "Open Locked"
      button commandfor="guarded" command="show-modal" testId="open-guarded"
        text "Open Guarded"
      dialog id="locked" closedby="none" testId="dlg-locked"
        text "Locked"
      dialog id="guarded" closedby="any" cancel=onCancel testId="dlg-guarded"
        text "Guarded"
"##;

    #[test]
    fn closedby_none_and_cancel_prevent_default_keep_dialog_open() {
        let plan_bytes = compile_plan(CANCEL_AND_CLOSEDBY_APP);
        let mut session = Session::boot(
            &plan_bytes,
            3,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        pump_all(&mut session, &mut mirror);

        let dlg_locked = mirror.any_by_test_id("dlg-locked")[0];
        let dlg_guarded = mirror.any_by_test_id("dlg-guarded")[0];
        let locked_gen = mirror.nodes[&dlg_locked].generation;
        let guarded_gen = mirror.nodes[&dlg_guarded].generation;
        let open_locked = mirror.by_test_id("open-locked").unwrap();
        let open_guarded = mirror.by_test_id("open-guarded").unwrap();

        assert!(session.press(
            mirror.revision,
            open_locked,
            mirror.nodes[&open_locked].generation,
            10
        ));
        pump_all(&mut session, &mut mirror);
        assert_eq!(
            mirror.dialogs.as_ref().unwrap().open_stack,
            vec![dlg_locked]
        );
        assert!(!session.dismiss_dialog(dlg_locked, locked_gen, true, 20));
        pump_all(&mut session, &mut mirror);
        assert_eq!(
            mirror.dialogs.as_ref().unwrap().open_stack,
            vec![dlg_locked]
        );

        // Programmatic close closes closedby="none".
        assert!(session.dismiss_dialog(dlg_locked, locked_gen, false, 25));
        pump_all(&mut session, &mut mirror);
        assert!(mirror.dialogs.as_ref().unwrap().open_stack.is_empty());

        // cancel + preventDefault() keeps dialog open.
        assert!(session.press(
            mirror.revision,
            open_guarded,
            mirror.nodes[&open_guarded].generation,
            30
        ));
        pump_all(&mut session, &mut mirror);
        assert_eq!(
            mirror.dialogs.as_ref().unwrap().open_stack,
            vec![dlg_guarded]
        );

        assert!(!session.dismiss_dialog(dlg_guarded, guarded_gen, true, 40));
        pump_all(&mut session, &mut mirror);
        assert_eq!(
            mirror.dialogs.as_ref().unwrap().open_stack,
            vec![dlg_guarded]
        );
        let cancels_id = mirror.by_test_id("cancels").unwrap();
        assert_eq!(mirror.nodes[&cancels_id].text, "Cancels: 1");

        // Disable preventDefault() and retry light-dismiss -> closes cleanly.
        let allow_id = mirror.by_test_id("allow-close").unwrap();
        assert!(session.press(
            mirror.revision,
            allow_id,
            mirror.nodes[&allow_id].generation,
            50
        ));
        pump_all(&mut session, &mut mirror);
        assert!(session.dismiss_dialog(dlg_guarded, guarded_gen, true, 60));
        pump_all(&mut session, &mut mirror);
        assert!(mirror.dialogs.as_ref().unwrap().open_stack.is_empty());
        assert_eq!(mirror.nodes[&cancels_id].text, "Cancels: 2");
    }

    const IMPERATIVE_AND_ALERT_APP: &str = r##"
component App
  state confirmed = 0
  state impClosed = 0
  state showDialogs = true
  action openImperative
    showModal("imp")
  action closeImperative
    close("imp")
  action onImpClose
    impClosed = impClosed + 1
  action doConfirm
    confirmed = confirmed + 1
  action hideAll
    showDialogs = false
  view
    column width="100%" height="100%"
      text `Confirmed: ${confirmed}` testId="confirmed"
      text `ImpClosed: ${impClosed}` testId="imp-closed"
      button press=openImperative testId="btn-show-modal"
        text "Show Modal"
      button press=closeImperative testId="btn-close-modal"
        text "Close Modal"
      button press=hideAll testId="btn-unmount-dialogs"
        text "Unmount"
      if showDialogs
        button commandfor="confirm-alert" command="show-modal" testId="btn-open-alert"
          text "Delete Item"
        dialog id="imp" closedby="any" close=onImpClose testId="dlg-imp"
          text "Imperative Modal"
        dialog id="confirm-alert" role="alertdialog" aria-label="Delete item?" testId="dlg-alert"
          text "This cannot be undone."
          button press=doConfirm commandfor="confirm-alert" command="close" testId="act-delete"
            text "Delete"
          button commandfor="confirm-alert" command="close" testId="act-cancel"
            text "Cancel"
"##;

    #[test]
    fn imperative_show_modal_close_delivers_close_event_and_unmounting_last_dialog_clears_exdg() {
        let plan_bytes = compile_plan(IMPERATIVE_AND_ALERT_APP);
        let mut session = Session::boot(
            &plan_bytes,
            4,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        pump_all(&mut session, &mut mirror);

        let dlg_imp = mirror.any_by_test_id("dlg-imp")[0];
        let dlg_alert = mirror.any_by_test_id("dlg-alert")[0];
        let btn_show = mirror.by_test_id("btn-show-modal").unwrap();
        let btn_close = mirror.by_test_id("btn-close-modal").unwrap();
        let btn_alert = mirror.by_test_id("btn-open-alert").unwrap();

        // Imperative showModal("imp") opens dlg_imp.
        assert!(session.press(
            mirror.revision,
            btn_show,
            mirror.nodes[&btn_show].generation,
            10
        ));
        pump_all(&mut session, &mut mirror);
        assert_eq!(mirror.dialogs.as_ref().unwrap().open_stack, vec![dlg_imp]);

        // Imperative close("imp") closes dlg_imp AND delivers its `close=` event.
        assert!(session.press(
            mirror.revision,
            btn_close,
            mirror.nodes[&btn_close].generation,
            20
        ));
        pump_all(&mut session, &mut mirror);
        assert!(mirror.dialogs.as_ref().unwrap().open_stack.is_empty());
        let imp_closed_id = mirror.by_test_id("imp-closed").unwrap();
        assert_eq!(
            mirror.nodes[&imp_closed_id].text, "ImpClosed: 1",
            "imperative close() must deliver NativeEvent::Close"
        );

        // Open alertdialog via invoker and verify title, message, actions, and testId in EXDG.
        assert!(session.press(
            mirror.revision,
            btn_alert,
            mirror.nodes[&btn_alert].generation,
            30
        ));
        pump_all(&mut session, &mut mirror);
        let tail = mirror.dialogs.as_ref().unwrap();
        assert_eq!(tail.open_stack, vec![dlg_alert]);
        let alert_row = tail.dialogs.iter().find(|d| d.node == dlg_alert).unwrap();
        assert_eq!(alert_row.kind, 0);
        assert_eq!(alert_row.title, "Delete item?");
        assert_eq!(alert_row.message, "This cannot be undone.");
        assert_eq!(alert_row.actions.len(), 2);
        let delete_act = &alert_row.actions[0];
        let cancel_act = &alert_row.actions[1];
        assert_eq!(delete_act.title, "Delete");
        assert_eq!(delete_act.test_id, "act-delete");
        assert_eq!(cancel_act.title, "Cancel");
        assert_eq!(cancel_act.test_id, "act-cancel");
        assert_eq!(cancel_act.style, 1);

        // Activating Delete action runs `doConfirm` and closes the alert.
        assert!(session.activate_dialog_action(
            mirror.revision,
            delete_act.node,
            delete_act.generation,
            40,
        ));
        // A duplicate queued tap after the alert already closed must be rejected (P12/P13).
        assert!(
            !session.activate_dialog_action(
                mirror.revision,
                delete_act.node,
                delete_act.generation,
                41,
            ),
            "duplicate action tap after alert closed must not fire a second time"
        );
        pump_all(&mut session, &mut mirror);
        assert!(mirror.dialogs.as_ref().unwrap().open_stack.is_empty());
        let confirmed_id = mirror.by_test_id("confirmed").unwrap();
        assert_eq!(mirror.nodes[&confirmed_id].text, "Confirmed: 1");

        // Re-open imp and verify refuse_delta recovery preserves EXDG open_stack & FLAG_DIALOG_ROOT.
        assert!(session.press(
            mirror.revision,
            btn_show,
            mirror.nodes[&btn_show].generation,
            45
        ));
        pump_all(&mut session, &mut mirror);
        assert_eq!(mirror.dialogs.as_ref().unwrap().open_stack, vec![dlg_imp]);
        let btn_unmount = mirror.by_test_id("btn-unmount-dialogs").unwrap();
        assert!(session.press(
            mirror.revision,
            btn_unmount,
            mirror.nodes[&btn_unmount].generation,
            50
        ));
        // Refuse first delta, then recover whole delta: clearing EXDG tail must leave open_stack empty.
        let refused_bytes = session.take_delta().expect("unmount delta").to_vec();
        let seq = session.in_flight_seq();
        let rev = u64::from_le_bytes(refused_bytes[0..8].try_into().unwrap());
        let gen = u32::from_le_bytes(refused_bytes[8..12].try_into().unwrap());
        assert!(session.refuse_delta(seq, rev, gen));
        pump_all(&mut session, &mut mirror);
        assert!(
            mirror
                .dialogs
                .as_ref()
                .map_or(true, |t| t.dialogs.is_empty() && t.open_stack.is_empty()),
            "unmounting the last dialog must clear EXDG rows and open_stack"
        );
    }

    #[test]
    fn non_dialog_app_emits_zero_exdg_bytes_and_has_plan_uses_dialogs_false() {
        let plain_bytes = compile_plan(
            r#"component App
  view
    column width="100%" height="100%"
      text "Hello"
"#,
        );
        let plan = exact_plan::Plan::decode(&plain_bytes).unwrap();
        assert!(!exact_core_link::plan_uses_dialogs(&plan));

        let mut session = Session::boot(
            &plain_bytes,
            5,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let delta = session.take_and_acknowledge_delta().expect("initial delta");
        let magic = DIALOG_TAIL_MAGIC.to_le_bytes();
        assert!(
            !delta.windows(4).any(|w| w == magic),
            "plain plan must emit zero EXDG tail bytes (P9)"
        );
        let mut mirror = Mirror::default();
        mirror.apply(&delta);
        assert!(mirror.dialogs.is_none());
    }

    #[test]
    fn uncommanded_role_alertdialog_stays_inline_and_alert_enabled_toggles_update_exdg() {
        let src = r##"
component App
  state disabled = true
  action enableIt
    disabled = false
  view
    column width="100%" height="100%"
      button press=enableIt testId="enable-btn"
        text "Enable"
      button commandfor="cmd-alert" command="show-modal" testId="open-cmd"
        text "Open Alert"
      column role="alertdialog" aria-label="Inline Notice" testId="inline-alert"
        text "Inline body" testId="inline-text"
      dialog id="cmd-alert" role="alertdialog" aria-label="Confirm" testId="cmd-alert"
        text "Proceed?"
        button commandfor="cmd-alert" command="close" disabled=disabled testId="ok-act"
          text "OK"
"##;
        let plan_bytes = compile_plan(src);
        let mut session = Session::boot(
            &plan_bytes,
            6,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        pump_all(&mut session, &mut mirror);

        // Uncommanded column role="alertdialog" is NOT marked FLAG_DIALOG_ROOT and stays painted inline.
        let inline_alert = mirror.any_by_test_id("inline-alert")[0];
        let inline_text = mirror.any_by_test_id("inline-text")[0];
        assert_eq!(mirror.nodes[&inline_alert].flags & DIALOG_ROOT, 0);
        assert!(mirror.painted().contains(&inline_alert));
        assert!(mirror.painted().contains(&inline_text));

        // Commanded dialog starts closed with disabled action.
        let cmd_alert = mirror.any_by_test_id("cmd-alert")[0];
        assert_ne!(mirror.nodes[&cmd_alert].flags & DIALOG_ROOT, 0);
        let row = mirror
            .dialogs
            .as_ref()
            .unwrap()
            .dialogs
            .iter()
            .find(|d| d.node == cmd_alert)
            .unwrap();
        assert!(!row.actions[0].enabled);

        // Toggling `disabled` updates EXDG action `enabled` to true.
        let enable_btn = mirror.by_test_id("enable-btn").unwrap();
        assert!(session.press(
            mirror.revision,
            enable_btn,
            mirror.nodes[&enable_btn].generation,
            10
        ));
        pump_all(&mut session, &mut mirror);
        let row = mirror
            .dialogs
            .as_ref()
            .unwrap()
            .dialogs
            .iter()
            .find(|d| d.node == cmd_alert)
            .unwrap();
        assert!(row.actions[0].enabled);
    }

    #[test]
    fn refused_dialog_events_and_stale_snapshots_do_not_mutate_open_stack() {
        // Case 1: Declarative `commandfor="sheet-a" command="show-modal" press=onOpen` where
        // `onOpen` unmounts `sheet-a` (with its invoker) or marks it `inert=true` must NOT push
        // it onto `open_stack` against the stale pre-turn snapshot.
        let src = r##"
component App
  state mounted = true
  state makeInert = false
  state clicks = 0
  state okDisabled = false
  action unmountSheet
    mounted = false
  action inertSheet
    makeInert = true
  action inc
    clicks = clicks + 1
  action disableOk
    okDisabled = true
  view
    column width="100%" height="100%"
      text `Clicks: ${clicks} M:${mounted} I:${makeInert}` testId="clicks"
      button press=inc testId="btn-inc"
        text "Inc"
      button press=disableOk testId="btn-disable-ok"
        text "Disable OK"
      if mounted
        button commandfor="sheet-unmount" command="show-modal" press=unmountSheet testId="open-unmount"
          text "Open & Unmount"
        dialog id="sheet-unmount" closedby="any" testId="dlg-unmount"
          text "Should stay closed when unmounted"
      button commandfor="sheet-inert" command="show-modal" press=inertSheet testId="open-inert"
        text "Open & Inert"
      column inert=makeInert
        dialog id="sheet-inert" closedby="any" testId="dlg-inert"
          text "Should stay closed when inert"
      button commandfor="alert-a" command="show-modal" testId="open-alert"
        text "Open Alert"
      dialog id="alert-a" role="alertdialog" aria-label="Confirm" testId="dlg-alert"
        text "Proceed?"
        button press=inc disabled=okDisabled commandfor="alert-a" command="close" testId="act-ok"
          text "OK"
"##;
        let plan_bytes = compile_plan(src);
        let mut session = Session::boot(
            &plan_bytes,
            7,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        pump_all(&mut session, &mut mirror);

        // Press handler unmounts sheet-unmount -> must NOT open it against the stale snapshot.
        let open_unmount = mirror.by_test_id("open-unmount").unwrap();
        let clicks_id = mirror.by_test_id("clicks").unwrap();
        assert!(session.press(
            mirror.revision,
            open_unmount,
            mirror.nodes[&open_unmount].generation,
            10
        ));
        let d_unmount = pump_all(&mut session, &mut mirror);
        assert!(!d_unmount.is_empty());
        assert_eq!(mirror.nodes[&clicks_id].text, "Clicks: 0 M:false I:false");
        assert!(mirror.any_by_test_id("dlg-unmount").is_empty());
        assert!(
            mirror.dialogs.as_ref().unwrap().open_stack.is_empty(),
            "declarative show-modal must not open a dialog unmounted by its press handler"
        );

        // Press handler makes sheet-inert inert=true -> must NOT open it against the stale snapshot.
        let open_inert = mirror.by_test_id("open-inert").unwrap();
        assert!(session.press(
            mirror.revision,
            open_inert,
            mirror.nodes[&open_inert].generation,
            20
        ));
        pump_all(&mut session, &mut mirror);
        let dlg_inert = mirror.any_by_test_id("dlg-inert")[0];
        assert!(
            session.snapshot().inert(dlg_inert),
            "sheet-inert must be inert in post-turn snapshot"
        );
        assert!(
            mirror.dialogs.as_ref().unwrap().open_stack.is_empty(),
            "declarative show-modal must not open a dialog made inert by its press handler"
        );

        // Refused press (stale revision/generation) must NOT open alert-a.
        let open_alert = mirror.by_test_id("open-alert").unwrap();
        let alert_gen = mirror.nodes[&open_alert].generation;
        assert!(!session.press(mirror.revision + 99, open_alert, alert_gen, 25));
        assert!(mirror.dialogs.as_ref().unwrap().open_stack.is_empty());

        // Open alert-a legitimately, then bump engine revision via an unrelated press while alert
        // stays open and send a stale-revision `activate_dialog_action` -> refused and alert stays open.
        assert!(session.press(mirror.revision, open_alert, alert_gen, 30));
        pump_all(&mut session, &mut mirror);
        let dlg_alert = mirror.any_by_test_id("dlg-alert")[0];
        let tail = mirror.dialogs.as_ref().unwrap();
        assert_eq!(tail.open_stack, vec![dlg_alert]);
        let ok_act = tail
            .dialogs
            .iter()
            .find(|d| d.node == dlg_alert)
            .unwrap()
            .actions[0]
            .clone();
        let stale_rev = mirror.revision;

        // Now disable the alert action in the engine BEFORE taking its delta: `self.snapshot` still
        // has `ok_act` enabled at `stale_rev`, so `snapshot.accepts_target` passes, while
        // `CoreEngine::live_native_slot` drops `NativeEvent::Activate` (`Verdict::Dropped`) because
        // the live button is now disabled. `activate_dialog_action` must return false and leave the
        // alert open instead of closing it on refusal!
        let btn_disable = mirror.by_test_id("btn-disable-ok").unwrap();
        assert!(session.press(
            mirror.revision,
            btn_disable,
            mirror.nodes[&btn_disable].generation,
            35
        ));
        assert!(
            !session.activate_dialog_action(stale_rev, ok_act.node, ok_act.generation, 40),
            "activate_dialog_action dropped by CoreEngine must return false"
        );
        // Pump and confirm alert-a remained open (not prematurely closed on refusal) and `clicks` stayed 0.
        pump_all(&mut session, &mut mirror);
        assert_eq!(
            mirror.dialogs.as_ref().unwrap().open_stack,
            vec![dlg_alert],
            "refused activate_dialog_action must leave the alert open"
        );
        assert_eq!(mirror.nodes[&clicks_id].text, "Clicks: 0 M:false I:true");
    }

    #[test]
    fn imperative_close_in_show_modal_press_handler_keeps_dialog_closed() {
        let src = r##"
component App
  state closedFlag = false
  action openThenClose
    closedFlag = true
    close("sheet-x")
  view
    column width="100%" height="100%"
      text `Flag: ${closedFlag}` testId="flag"
      button commandfor="sheet-x" command="show-modal" press=openThenClose testId="open-x"
        text "Open & Close"
      dialog id="sheet-x" closedby="any" testId="dlg-x"
        text "Sheet X"
"##;
        let plan_bytes = compile_plan(src);
        let mut session = Session::boot(
            &plan_bytes,
            8,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        pump_all(&mut session, &mut mirror);

        // First open via imperative or normal press so `close("sheet-x")` resolves when open;
        // also test when already open and `command="show-modal" press=openThenClose` closes it.
        let dlg_x = mirror.any_by_test_id("dlg-x")[0];
        let open_x = mirror.by_test_id("open-x").unwrap();
        // Open sheet-x, then press open_x which runs `close("sheet-x")` in the same turn.
        assert!(session.press(
            mirror.revision,
            open_x,
            mirror.nodes[&open_x].generation,
            10
        ));
        pump_all(&mut session, &mut mirror);
        // On first press sheet-x was not yet open so engine filters no-op close; now sheet-x is open.
        assert_eq!(mirror.dialogs.as_ref().unwrap().open_stack, vec![dlg_x]);
        // Pressing again while open runs imperative `close("sheet-x")` -> must end closed!
        assert!(session.press(
            mirror.revision,
            open_x,
            mirror.nodes[&open_x].generation,
            20
        ));
        pump_all(&mut session, &mut mirror);
        assert!(
            mirror.dialogs.as_ref().unwrap().open_stack.is_empty(),
            "imperative close() in press handler must keep dialog closed instead of re-opening via stale show-modal"
        );
    }

    #[cfg(exact_android_canvas)]
    #[test]
    fn sheet_detents_and_grabber_encode_in_exdg_and_update_dynamically_while_open() {
        const DETENT_SHEET_APP: &str = r##"
component App
  state mode = 0
  state pageClicks = 0
  action nextMode
    mode = (mode + 1) % 4
  action incPage
    pageClicks = pageClicks + 1
  view
    column width="100%" height="100%"
      text `Page: ${pageClicks}` testId="page-count"
      button press=incPage testId="inc-page"
        text "Page +1"
      button commandfor="sheet" command="show-modal" testId="open-sheet"
        text "Open Sheet"
      dialog id="sheet" closedby="any" testId="detent-sheet" navigationDetent=(mode == 0 ? "medium large" : (mode == 1 ? "240" : (mode == 2 ? "45% large" : ""))) navigationGrabber=(mode == 1 ? "visible" : (mode == 2 ? "hidden" : "auto"))
        column padding=16
          text `Mode: ${mode}` testId="sheet-mode"
          button press=nextMode testId="cycle-mode"
            text "Next Mode"
          button commandfor="sheet" command="close" testId="close-sheet"
            text "Done"
"##;
        let plan_bytes = compile_plan(DETENT_SHEET_APP);
        let plan = exact_plan::Plan::decode(&plan_bytes).unwrap();
        assert!(exact_core_link::plan_uses_dialogs(&plan));

        let mut session = Session::boot(
            &plan_bytes,
            9,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut mirror = Mirror::default();
        assert!(!pump_all(&mut session, &mut mirror).is_empty());

        let dlg_id = mirror.any_by_test_id("detent-sheet")[0];
        let row = mirror
            .dialogs
            .as_ref()
            .expect("initial EXDG tail")
            .dialogs
            .iter()
            .find(|r| r.node == dlg_id)
            .expect("detent sheet row");
        assert_eq!(row.kind, 1);
        assert!(!row.open);
        assert_eq!(row.grabber, 0);
        assert_eq!(row.detents, "medium large");
        assert_eq!(row.title, "");

        // Open sheet via declarative invoker.
        let open_btn = mirror.by_test_id("open-sheet").unwrap();
        assert!(session.press(
            mirror.revision,
            open_btn,
            mirror.nodes[&open_btn].generation,
            10
        ));
        pump_all(&mut session, &mut mirror);
        assert_eq!(mirror.dialogs.as_ref().unwrap().open_stack, vec![dlg_id]);

        // P1: An unrelated edit on the page emits zero EXDG bytes while the sheet is open.
        let inc_page = mirror.by_test_id("inc-page").unwrap();
        assert!(session.press(
            mirror.revision,
            inc_page,
            mirror.nodes[&inc_page].generation,
            15
        ));
        let quiet_deltas = pump_all(&mut session, &mut mirror);
        assert_eq!(quiet_deltas.len(), 1);
        let magic = DIALOG_TAIL_MAGIC.to_le_bytes();
        assert!(
            !quiet_deltas[0].windows(4).any(|w| w == magic),
            "P1: unrelated edit must emit zero EXDG tail bytes"
        );

        // Dynamically update navigationDetent and navigationGrabber while the sheet stays open.
        let cycle_btn = mirror.any_by_test_id("cycle-mode")[0];
        let mut last_exdg_delta = Vec::new();
        for (tick, want_detents, want_grabber, want_title) in [
            (20u64, "240", 1u8, ""),
            (30u64, "45% large", 2u8, ""),
            (40u64, "", 0u8, "Mode: 3"),
        ] {
            assert!(session.press(
                mirror.revision,
                cycle_btn,
                mirror.nodes[&cycle_btn].generation,
                tick
            ));
            let deltas = pump_all(&mut session, &mut mirror);
            assert!(!deltas.is_empty());
            last_exdg_delta = deltas.last().unwrap().clone();
            let tail = mirror.dialogs.as_ref().unwrap();
            assert_eq!(tail.open_stack, vec![dlg_id], "sheet stays open");
            let updated = tail
                .dialogs
                .iter()
                .find(|r| r.node == dlg_id)
                .expect("sheet row");
            assert!(updated.open);
            assert_eq!(updated.detents, want_detents);
            assert_eq!(updated.grabber, want_grabber);
            assert_eq!(updated.title, want_title);
        }

        // P13 negative control: corrupting the grabber byte to 3 is refused by EXDG decode.
        let pos = last_exdg_delta
            .windows(4)
            .position(|w| w == magic)
            .expect("EXDG tail in delta");
        let mut corrupt = last_exdg_delta[pos..].to_vec();
        // Header: magic (4) + count (4) + node (4) + gen (4) + kind (1) + commanded (1) + closedby (1) + open (1) = 20
        corrupt[20] = 3;
        assert!(
            exact_android::dialogs::decode_dialog_tail_prefix(&corrupt).is_none(),
            "EXDG decoder must fail closed on invalid grabber mode"
        );
    }
}

#[cfg(not(exact_dialogs))]
#[test]
fn unlinked_dialog_plan_fails_closed_without_exact_dialogs_cfg() {
    let plan = contract::compile(
        r#"component App
  view
    column width="100%" height="100%"
      button commandfor="d" command="show-modal"
        text "Open"
      dialog id="d" closedby="any"
        text "Sheet"
"#,
    )
    .unwrap();
    assert!(exact_core_link::plan_uses_dialogs(&plan));
    let err = exact_android::Session::boot(
        &plan.encode(),
        1,
        exact_engine_api::Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        exact_engine_api::SafeAreaInsets::default(),
        exact_android::FixedMeasure,
    )
    .err()
    .expect("dialog plan must fail closed without --cfg exact_dialogs (P13)");
    assert!(err.contains("exact_dialogs"), "{err}");
}

#[test]
fn android_dialog_source_contracts_p9_selection_and_line_caps_hold() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let kotlin = root.join("app/src/main/java/exact/android");
    let read = |name: &str| std::fs::read_to_string(kotlin.join(name)).unwrap();
    let stub = read("ExactDialogHostStub.kt");
    let real = read("dialogs/ExactDialogHost.kt");
    let detent_kt = read("dialogs/SheetDetentState.kt");
    let pb_kt = read("dialogs/SheetPredictiveBackState.kt");
    let build_sh = std::fs::read_to_string(root.join("build.sh")).unwrap();
    let canvas_kt = read("ExactCanvasView.kt");
    let ax_kt = read("CanvasAccessibility.kt");
    let field_kt = read("ExactFieldHost.kt");
    let scene_kt = read("Scene.kt");
    let activity_kt = read("ExactActivity.kt");
    let native_kt = read("Native.kt");
    let lib_rs = std::fs::read_to_string(root.join("src/lib.rs")).unwrap();

    // P9 zero-cost stub and core Native bridge have no dialog / AlertDialog / detent references.
    assert!(!stub.contains("AlertDialog"));
    assert!(!stub.contains("android.app.Dialog"));
    assert!(!stub.contains("DialogNative"));
    assert!(!stub.contains("SheetDetent"));
    assert!(!stub.contains("SheetCardLayout"));
    assert!(!stub.contains("parseSheetDetents"));
    assert!(!stub.contains("GRABBER_VISIBLE"));
    assert!(!native_kt.contains("activateDialogAction"));
    assert!(!native_kt.contains("dismissDialog"));
    for needle in [
        "object DialogNative",
        "AlertDialog",
        "DIALOG_TAIL_MAGIC",
        "renderRootOverride",
        "KEYCODE_BACK",
        "OnBackInvokedCallback",
        "AlertActionAdapter",
        "onCreateSheetFieldHost",
        "installOutsideTouchInterceptor",
        "hasEditableDescendant",
        "resolveSheetAvailableHeightPx",
        "addOnLayoutChangeListener",
        "cancelHeightAnimator",
    ] {
        assert!(
            real.contains(needle),
            "dialogs/ExactDialogHost.kt missing `{needle}`"
        );
    }
    assert!(build_sh.contains("--has-dialogs"));
    assert!(build_sh.contains("--cfg exact_dialogs"));
    assert!(build_sh.contains("Java_exact_android_DialogNative_*;"));
    assert!(build_sh.contains("jni-dialogs.map"));
    assert!(build_sh.contains("ExactDialogHostStub.kt"));
    assert!(build_sh.contains("dialogs/ExactDialogHost.kt"));
    assert!(build_sh.contains("dialogs/SheetDetentState.kt"));

    // AlertDialog fixes:
    // 1. No auto-dismissing Builder button lambdas; bind click listeners after dialog.show().
    assert!(real.contains("builder.setNegativeButton(cancelAction.title, null)"));
    assert!(real.contains("builder.setPositiveButton(act.title, null)"));
    assert!(real.contains("builder.setNeutralButton(act.title, null)"));
    assert!(real.contains("btn.setOnClickListener {"));
    // 2. Prompt AlertDialogs host only prompt fields via syncPromptDialogFields (no duplicate alert canvas).
    assert!(real.contains("syncPromptDialogFields"));
    assert!(field_kt.contains("fun syncPromptDialogFields("));
    // 3. Disabled destructive buttons use ColorStateList + alpha dimming.
    assert!(real.contains("destructiveButtonColorStateList()"));
    assert!(real.contains("btn.alpha = if (spec.enabled) 1f else 0.38f"));
    // Sheet callbacks can run before the next sync. Palette changes still rebuild alerts.
    let (_, theme) = real.split_once("fun onThemeChanged(").unwrap();
    let (before_redraw, _) = theme.split_once("for (").unwrap();
    assert!(before_redraw.contains("lastDarkMode = darkMode"));
    assert!(before_redraw.contains("pendingThemeRebuild = true"));
    // 4. presentSheet constructs PresentedDialog before attaching OnApplyWindowInsetsListener (no lateinit race).
    let sheet_fn = &real[real.find("private fun presentSheet(").unwrap()..];
    assert!(
        !sheet_fn.contains("lateinit var record: PresentedDialog"),
        "presentSheet must initialize record before installing window insets listener"
    );
    let rec_pos = sheet_fn.find("val record = PresentedDialog(").unwrap();
    let insets_pos = sheet_fn
        .find("backdrop.setOnApplyWindowInsetsListener")
        .unwrap();
    assert!(
        rec_pos < insets_pos,
        "presentSheet must initialize record before setOnApplyWindowInsetsListener"
    );
    assert!(scene_kt.contains("FLAG_DIALOG_ROOT"));
    assert!(scene_kt.contains("gesturesVersion"));
    assert!(canvas_kt.contains("renderRootOverride"));
    assert!(ax_kt.contains("renderRootOverride"));
    assert!(field_kt.contains("renderRootOverride"));

    // Sheet setup runs before the row command. Finishing the canvas there would
    // report an intermediate scrollTop and could unmount the requested row.
    let update_sheet = real.split_once("private fun updateSheet(").unwrap().1;
    let update_sheet = update_sheet.split_once("private fun ").unwrap().0;
    assert!(!update_sheet.contains(".onSceneUpdated()"));
    let after_reveal = activity_kt.split_once("canvas?.revealRows(").unwrap().1;
    assert!(after_reveal.contains("dialogHost.onSceneUpdated()"));

    // 1,500-line source cap invariant across touched files.
    for (name, src) in [
        ("src/lib.rs", &lib_rs),
        ("ExactActivity.kt", &activity_kt),
        ("ExactCanvasView.kt", &canvas_kt),
        ("dialogs/ExactDialogHost.kt", &real),
        ("dialogs/SheetDetentState.kt", &detent_kt),
        ("dialogs/SheetPredictiveBackState.kt", &pb_kt),
    ] {
        let lines = src.lines().count();
        assert!(lines <= 1500, "{name} has {lines} lines (cap 1500)");
    }
}
