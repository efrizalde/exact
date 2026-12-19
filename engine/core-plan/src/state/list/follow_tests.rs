use super::*;
use crate::AdmissionHost as Host;

const CHAT: &str = r#"component App:
  state count = 8
  state pane = 1
  state finding = false
  state folded = false
  action append:
    count = count + 1
  action searchAndAppend:
    finding = !finding
    count = count + 1
  action fold:
    folded = !folded
  action select(next: number):
    pane = next
  view:
    list listStyle="none" virtualized=true scrollFollowEnd=(pane == 1 && !finding && !folded) estimated-item-height=20 height=100 width=120 testId="chat":
      for i in range(count) key=i:
        view height=20
"#;

fn plan(source: &str) -> Plan {
    Plan::decode(&contract::compile(source).unwrap().encode()).unwrap()
}

fn chat(source: &str) -> (Session, SlotId) {
    let mut s = crate::boot(&plan(source), 1, Constraints::new(120 * 64, 100 * 64)).unwrap();
    let id = s.target("chat").unwrap();
    settle(&mut s, id, 60.);
    (s, id)
}

fn settle(s: &mut Session, id: SlotId, mut at: f64) {
    for _ in 0..10 {
        let feedback = s.report_window(id, at).unwrap();
        if feedback.measured && feedback.offset == at {
            return;
        }
        at = feedback.offset;
    }
    panic!("fixed rows did not settle");
}

#[test]
fn policy_precedes_the_append_and_leaves_a_reader_away_from_the_end_alone() {
    let (mut s, id) = chat(CHAT);
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.window_position(id), Some((80., 80.)));
    s.action(ActionsId(1), &[]).unwrap();
    assert_eq!(s.window_position(id), Some((80., 100.)));
    assert_eq!(s.list_rows(id).unwrap().end_slack, 0.);
    settle(&mut s, id, 100.);
    s.action(ActionsId(1), &[]).unwrap();
    assert_eq!(s.window_position(id), Some((120., 120.)));
    settle(&mut s, id, 25.);
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.window_position(id), Some((25., 140.)));
    settle(&mut s, id, 140.);
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.window_position(id), Some((160., 160.)));
}

#[test]
fn seeded_non_boolean_follow_reader_is_refused() {
    let mut p = plan(CHAT);
    let follow = p
        .bindings
        .to_mut()
        .iter_mut()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == crate::vocab::PropId::ScrollFollowEnd as u16
        })
        .unwrap();
    follow.expr = p.regions[0].subject;
    let gaps = crate::tests::DYNAMIC.admit_appkit(&p).unwrap().missing;
    assert_eq!(gaps.get("list.follow-end"), Some(&1));
    let gaps = crate::tests::DYNAMIC
        .admit_linked::<true, { !crate::COMPONENTS }>(&p)
        .unwrap()
        .missing;
    assert_eq!(gaps.get("list.follow-end"), Some(&1));
}

const CONDITION: &str = "(pane == 1 && !finding && !folded)";

fn following(s: &Session, id: SlotId) -> bool {
    s.list_rows(id).unwrap().end_slack > 0.
}

#[test]
fn literals_have_no_reader_or_policy_subscription() {
    for enabled in [true, false] {
        let (mut s, id) = chat(&CHAT.replace(CONDITION, &enabled.to_string()));
        let list = s.list(id).unwrap();
        assert!(list.options.follow_reader.is_none());
        assert_eq!(list.subject.len(), 1);
        s.action(ActionsId(1), &[]).unwrap();
        assert_eq!(following(&s, id), enabled);
        assert_eq!(
            s.window_position(id),
            Some((if enabled { 80. } else { 60. }, 80.))
        );
    }
}

#[test]
fn pane_and_fold_changes_update_only_the_live_policy_reads() {
    let (mut s, id) = chat(CHAT);
    let work = |s: &Session| {
        let w = s.core().table_work().read();
        (
            w.rows_visited,
            w.keys_compared,
            w.rows_rendered,
            s.list(id).unwrap().whole_invalidations,
        )
    };
    let before = work(&s);
    s.action(ActionsId(3), &[Value::Number(2.)]).unwrap();
    assert!(!following(&s, id));
    assert_eq!(
        s.list(id)
            .unwrap()
            .options
            .follow_reader
            .as_ref()
            .unwrap()
            .reads
            .len(),
        1
    );
    s.action(ActionsId(2), &[]).unwrap();
    s.action(ActionsId(3), &[Value::Number(1.)]).unwrap();
    assert!(!following(&s, id));
    s.action(ActionsId(2), &[]).unwrap();
    assert!(following(&s, id));
    assert_eq!(work(&s), before);
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.window_position(id), Some((80., 80.)));
}

#[test]
fn each_mounted_pane_owns_its_derived_policy() {
    let source = r#"component App:
  state pane = 1
  state count = 8
  derive active = pane == 1
  action switchAndAppend:
    pane = 2
    count = count + 1
  view:
    column:
      for group in [1, 2] key=group:
        list listStyle="none" virtualized=true scrollFollowEnd=(group == 1 ? active : !active) estimated-item-height=20 height=100 width=120 testId=`pane-${group}`:
          for i in range(count) key=i:
            view height=20
"#;
    let p = plan(source);
    check_panes(&p);
    let paged = with_paged_code(p);
    check_panes(&paged);
    assert!(!paged.is_code_materialized());
}

fn check_panes(p: &Plan) {
    let admission = crate::tests::DYNAMIC
        .admit_linked::<true, { !crate::COMPONENTS }>(p)
        .unwrap();
    assert!(admission.missing.is_empty(), "{:?}", admission.missing);
    let mut s = crate::boot(p, 1, Constraints::new(120 * 64, 200 * 64)).unwrap();
    let a = s.target("pane-1").unwrap();
    let b = s.target("pane-2").unwrap();
    let reader = |id| {
        s.list(id)
            .unwrap()
            .options
            .follow_reader
            .as_deref()
            .unwrap()
    };
    assert!(Rc::ptr_eq(&reader(a).body, &reader(b).body));
    for id in [a, b] {
        settle(&mut s, id, 60.);
    }
    assert!(following(&s, a) && !following(&s, b));
    s.action(ActionsId(0), &[]).unwrap();
    assert!(!following(&s, a) && following(&s, b));
    assert_eq!(s.window_position(a), Some((60., 80.)));
    assert_eq!(s.window_position(b), Some((80., 80.)));
}

#[test]
fn host_admission_keeps_unrelated_window_refusals() {
    for expr in [CONDITION, "folded", "true"] {
        let p = plan(&CHAT.replace(CONDITION, expr));
        for host in [
            Host::AppKit,
            Host::Portable,
            Host::UIKit,
            Host::AndroidCanvas,
            Host::Gtk,
        ] {
            let gaps = crate::tests::DYNAMIC
                .admit_on(host, &p, |_, _| {})
                .unwrap()
                .missing;
            if expr == "true" || matches!(host, Host::AppKit | Host::Portable) {
                assert!(gaps.is_empty(), "{gaps:?}");
            } else {
                assert_eq!(gaps.get("list.follow-end"), Some(&1), "{gaps:?}");
            }
        }
    }
    for (option, reason) in [
        ("keep-mounted=[2]", "list.window-policy"),
        ("padding-left=3", "list.window-insets"),
    ] {
        let p = plan(&CHAT.replace("virtualized=true", &format!("virtualized=true {option}")));
        let gaps = crate::tests::DYNAMIC.admit_appkit(&p).unwrap().missing;
        assert_eq!(gaps.get(reason), Some(&1), "{gaps:?}");
        assert!(!gaps.contains_key("list.follow-end"));
    }
}

#[test]
fn a_refused_pause_and_append_restores_the_policy_and_subscriptions() {
    let (mut s, id) = chat(CHAT);
    let mut staged = false;
    s.action_with(ActionsId(1), &[], |_, _| {
        staged = true;
        Err(CoreFault::BudgetExceeded)
    })
    .unwrap_err();
    assert!(staged);
    assert!(following(&s, id));
    assert_eq!(s.window_position(id), Some((60., 60.)));
    s.action(ActionsId(2), &[]).unwrap();
    assert!(!following(&s, id));
    s.action(ActionsId(2), &[]).unwrap();
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.window_position(id), Some((80., 80.)));
}

#[test]
fn follow_and_padding_change_in_the_same_turn() {
    let source = CHAT.replace(
        "width=120",
        r#"width=120 box-sizing="border-box" padding-top=(finding ? 10 : 0) padding-bottom=(finding ? 12 : 0)"#,
    );
    let mut s = crate::boot_selected(
        &plan(&source),
        1,
        Constraints::new(120 * 64, 100 * 64),
        "/",
        0.,
        crate::tests::DYNAMIC.in_column(crate::StyleColumn::Ios),
    )
    .unwrap();
    let id = s.target("chat").unwrap();
    settle(&mut s, id, 60.);
    s.action(ActionsId(1), &[]).unwrap();
    settle(&mut s, id, 60.);
    assert_eq!(s.window_position(id), Some((70., 102.)));
    settle(&mut s, id, 102.);
    s.action(ActionsId(1), &[]).unwrap();
    let at = s.window_position(id).unwrap().0;
    settle(&mut s, id, at);
    assert_eq!(s.window_position(id), Some((100., 100.)));
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas, target_family = "wasm")))]
#[test]
fn pausing_preserves_the_issued_sequence_and_late_answers_cannot_retire_a_newer_end() {
    use exact_scroll_placement::{Ack, Payload};
    let (mut s, id) = chat(CHAT);
    let place = |s: &mut Session, changed: bool| {
        settle(s, id, s.window_position(id).unwrap().0);
        assert_eq!(s.publish_list(id, PLACEMENT_PIXEL, false), changed);
        assert!(!s.placements_moved(false));
        s.list_request(id).unwrap()
    };
    assert!(!s.publish_list(id, PLACEMENT_PIXEL, false));
    s.report_list(id, 60., 60., true, PLACEMENT_PIXEL);
    s.report_list(id, 60., 60., false, PLACEMENT_PIXEL);
    s.action(ActionsId(0), &[]).unwrap();
    let first = place(&mut s, true);
    assert_eq!(first.payload, Payload::End);
    s.action(ActionsId(1), &[]).unwrap();
    assert_eq!(place(&mut s, false), first);
    assert_eq!(s.list_end_pending(id), None);
    assert_eq!(s.window_position(id), Some((80., 100.)));
    settle(&mut s, id, 100.);
    s.action(ActionsId(1), &[]).unwrap();
    let second = place(&mut s, true);
    assert_eq!(second.payload, Payload::End);
    assert!(second.sequence > first.sequence);
    let answer = |sequence, offset| Ack {
        sequence,
        epoch: 0,
        run: 0,
        applied: 0.,
        offset,
        cancelled: false,
    };
    assert!(!s.acknowledge_list(id, answer(first.sequence, 80.)));
    assert_eq!(s.list_request(id), Some(second));
    assert!(!s.placements_moved(false));
    assert!(s.acknowledge_list(id, answer(second.sequence, 120.)));
    assert!(!s.acknowledge_list(id, answer(first.sequence, 80.)));
    assert_eq!(s.list_request(id), None);
    assert!(s.placements_moved(false));
    assert!(s.publish_list(id, PLACEMENT_PIXEL, false));
    assert!(!s.placements_moved(false));
}

fn with_paged_code(mut p: Plan) -> Plan {
    p.code_mut().resize(64 * 1024, 0);
    let paged = Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&p.encode()).unwrap();
    assert!(paged.is_code_paged());
    paged
}

#[test]
fn a_follow_reader_keeps_bytecode_paged_through_admission_and_mount() {
    let paged = with_paged_code(plan(CHAT));
    let mut s = crate::boot(&paged, 1, Constraints::new(120 * 64, 100 * 64)).unwrap();
    let id = s.target("chat").unwrap();
    settle(&mut s, id, 60.);
    assert!(following(&s, id));
    s.action(ActionsId(1), &[]).unwrap();
    assert!(!following(&s, id));
    assert!(!s.plan.is_code_materialized());
}

#[test]
fn a_follow_reader_uses_the_selected_body() {
    let p = plan(&CHAT.replace(CONDITION, "finding"));
    let mut links = crate::DYNAMIC;
    links.body.lower = |_| Err("unlinked".into());
    let gaps = links.admit_appkit(&p).unwrap().missing;
    assert_eq!(gaps.get("list.follow-end"), Some(&1));

    links.body.lower = |wire| {
        let mut steps = exact_core_eval::lower(wire)?;
        if wire.first() == Some(&(exact_plan::Opcode::LoadSlot as u8)) && steps.len() == 2 {
            steps[0].run = exact_core_eval::op::boolean;
            steps[0].operand = 1;
        }
        Ok(steps)
    };
    let mut s =
        crate::boot_selected(&p, 1, Constraints::new(120 * 64, 100 * 64), "/", 0., links).unwrap();
    let id = s.target("chat").unwrap();
    settle(&mut s, id, 60.);
    assert!(following(&s, id));
}
