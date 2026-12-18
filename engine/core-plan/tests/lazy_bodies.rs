//! Boot checks unused bodies. Each press evaluates the cached code against the current state.
use exact_plan::{EventKind, Plan, SlotsId, Value};

const SOURCE: &str = r#"component App
  state count = 0
  action add(n: number)
    count = count + n
  action never()
    count = 100
  view
    column
      button press=add(count + 2) testId="go"
        text "go"
"#;

fn boot(p: &Plan) -> Result<exact_core_plan::Session, String> {
    exact_core_link::boot(p, 1, Default::default(), exact_core_plan::StyleColumn::Web)
}

/// Replace one body with a backward jump that format admission must reject.
fn malformed(mut p: Plan, code: impl FnOnce(&mut Plan) -> &mut exact_plan::Code) -> Plan {
    let offset = p.code.len() as u32;
    use exact_plan::Opcode::{Jump, Return, Unit};
    p.code
        .to_mut()
        .extend([Unit as u8, Jump as u8, 0, 0, 0, 0, Return as u8]);
    *code(&mut p) = exact_plan::Code { offset, len: 7 };
    p
}

#[test]
fn a_malformed_action_or_argument_that_never_runs_still_refuses_boot() {
    let plan = contract::compile(SOURCE).unwrap();
    assert!(boot(&plan).is_ok());
    let never = plan
        .actions
        .iter()
        .position(|a| plan.str(a.name) == "never")
        .unwrap();
    let p = malformed(plan.clone(), |p| &mut p.actions[never].body);
    assert!(boot(&p).err().unwrap().contains("BadJump"));
    let p = malformed(plan, |p| &mut p.args[0].expr);
    assert!(boot(&p).err().unwrap().contains("BadJump"));
}

#[test]
fn a_cached_argument_reads_the_current_slot_on_every_press() {
    let plan = contract::compile(SOURCE).unwrap();
    let mut s = boot(&plan).unwrap();
    let go = s.target("go").unwrap();
    for expected in [2., 6., 14.] {
        s.dispatch(go, EventKind::Press, None).unwrap();
        assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(expected)));
    }
}
