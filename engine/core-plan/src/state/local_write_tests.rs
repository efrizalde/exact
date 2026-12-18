use super::*;

const SOURCE: &str = r#"component App:
  view:
    column:
      if true:
        view height=1
      for group in [1] key=group:
        Panel()
component Panel:
  state value = 0
  state answer = 0
  action write:
    value = value + 1
  action read:
    answer = value
  view:
    column:
      button "Write" press=write testId="write"
      button "Read" press=read testId="read"
      text `${answer}` testId="answer"
      view height=1
      list testId="list" virtualized=true listStyle="none" estimated-item-height=24 height=96 width=160:
        for i in range(100) key=i:
          button "Read" height=24 testId=`row-${i}` press=read
"#;

fn boot(source: &str) -> Session {
    let plan = contract::compile(source).unwrap();
    assert!(plan.slots.iter().any(|s| s.owner.is_some()));
    let s = crate::boot(&plan, 1, Constraints::new(240 * 64, 480 * 64)).unwrap();
    let region = s.state.as_ref().unwrap().region.as_ref().unwrap();
    assert!(region.rows.is_none() && region.windows().is_some());
    s
}

fn scene(s: &mut Session) -> Option<Vec<u8>> {
    let frame = s.take_revision()?;
    s.acknowledge(frame.epoch).unwrap();
    Some(frame.delta.encode().unwrap())
}

fn press(s: &mut Session, id: &str) -> usize {
    let target = s.target(id).unwrap();
    let before = s.state.as_ref().unwrap().evaluations;
    s.dispatch(target, EventKind::Press, None).unwrap();
    s.state.as_ref().unwrap().evaluations - before
}

// Make the reference render even when no visible row reads the local.
pub(super) fn mark_local_read(s: &Session, button: &str) {
    let id = s.target(button).unwrap();
    let (action, _, context) = s.invocation(id, EventKind::Press, None).unwrap();
    let slot = s.plan.action(action).writes.iter().next().unwrap();
    assert!(context.render_slot(s.plan.write(slot).slot.0).is_some());
}

#[test]
fn action_only_writes_reach_retained_handlers_and_roll_back_on_refusal() {
    let mut fast = boot(SOURCE);
    let mut full = boot(SOURCE);
    assert_eq!(scene(&mut fast), scene(&mut full));
    for i in 1..=8 {
        mark_local_read(&full, "write");
        assert!(press(&mut full, "write") > 0);
        assert_eq!(press(&mut fast, "write"), 0);
        assert_eq!(scene(&mut fast), scene(&mut full));
        let id = fast.target("write").unwrap();
        let (action, args, context) = fast.invocation(id, EventKind::Press, None).unwrap();
        assert!(fast
            .invoke(action, &args, context, |_, _| Err(CoreFault::InvalidPlan))
            .is_err());
        for s in [&mut fast, &mut full] {
            assert!(press(s, if i % 2 == 0 { "read" } else { "row-0" }) > 0);
            assert_eq!(
                s.reader().get(s.target("answer").unwrap()).unwrap().text,
                i.to_string().as_str()
            );
        }
        assert_eq!(scene(&mut fast), scene(&mut full));
    }
}

#[test]
fn mounted_local_readers_match_whole_render_bytes() {
    let binding = r#"text `${value}` testId="result""#;
    let arm = "if value > 0:\n        text \"Present\"";
    let nested = SOURCE.replace(
        "      view height=1\n      list",
        "      Label(n=value)\n      list",
    ) + "component Label(n: number):\n  view:\n    text `${n}`\n";
    let row = SOURCE.replace("button \"Read\" height=24", "button `${value}` height=24");
    for src in [
        SOURCE.replace(
            "      view height=1\n      list",
            &format!("      {binding}\n      list"),
        ),
        SOURCE.replace(
            "      view height=1\n      list",
            &format!("      {arm}\n      list"),
        ),
        nested,
        row,
    ] {
        let mut fast = boot(&src);
        let mut full = boot(&src);
        assert_eq!(scene(&mut fast), scene(&mut full));
        mark_local_read(&full, "write");
        assert!(press(&mut full, "write") > 0);
        assert!(press(&mut fast, "write") > 0, "{src}");
        let delta = scene(&mut fast).expect("visible local change");
        assert_eq!(Some(delta), scene(&mut full));
    }
}

#[test]
fn a_row_first_mounted_after_an_unread_write_sees_it_and_subscribes() {
    let src = SOURCE.replace(
        "button \"Read\" height=24",
        "button (i > 50 ? `${value}` : \"Read\") height=24",
    );
    let mut fast = boot(&src);
    let mut full = boot(&src);
    assert_eq!(scene(&mut fast), scene(&mut full));
    mark_local_read(&full, "write");
    assert!(press(&mut full, "write") > 0);
    assert_eq!(press(&mut fast, "write"), 0);
    assert_eq!(scene(&mut fast), scene(&mut full));
    for s in [&mut fast, &mut full] {
        let list = s.target("list").unwrap();
        s.report_window(list, 2160.).unwrap();
        assert!(s.target("row-90").is_some());
    }
    assert_eq!(scene(&mut fast), scene(&mut full));
    mark_local_read(&full, "write");
    assert!(press(&mut full, "write") > 0);
    assert!(press(&mut fast, "write") > 0);
    let delta = scene(&mut fast).expect("visible row change");
    assert_eq!(Some(delta), scene(&mut full));
}
