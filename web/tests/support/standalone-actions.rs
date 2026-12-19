use crate::{census::Census, prepare_checked, Build};
use exact_core_plan::{ActionError, ReadSite, Trap};
use exact_engine_api::Engine;
use exact_kernel_style::{Dimension, NodeType, PropId};
use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, SlotsId};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

#[path = "core_engine.rs"]
mod core_engine;
use core_engine::{TestEvent as Event, TestRunner as Runner};

#[path = "standalone-apps.rs"]
mod generated_apps;

struct Case<'a> {
    name: &'a str,
    source: &'a str,
    control: &'a str,
    event: Option<Event>,
    plan: Option<fn(&mut PlanBuilder) -> Asm>,
    browser_event: Value,
    reads: &'a [&'a str],
}

fn press<'a>(name: &'a str, source: &'a str, reads: &'a [&'a str]) -> Case<'a> {
    Case {
        name,
        source,
        control: "run",
        event: Some(Event::Press),
        plan: None,
        browser_event: json!({"kind":"press"}),
        reads,
    }
}

fn observe_text(text: &str) -> Value {
    if text.len() <= 256 {
        return json!(text);
    }
    json!({"bytes":text.len(), "sha256":format!("{:x}", Sha256::digest(text))})
}

fn observe(runner: &Runner<()>, ids: &[&str]) -> Value {
    json!(ids
        .iter()
        .map(|id| {
            let key = runner.kernel().find_first_by_test_id(id)?;
            let node = runner.kernel().node_by_key(key)?;
            node.props
                .str(PropId::Value)
                .or_else(|| node.props.str(PropId::Text))
                .or_else(|| (node.node_type == NodeType::TextInput).then_some(""))
                .map(observe_text)
        })
        .collect::<Vec<_>>())
}

fn view(runner: &Runner<()>, id: &str) -> u32 {
    let key = runner.kernel().find_first_by_test_id(id).unwrap();
    runner.kernel().node_by_key(key).unwrap().id
}

fn read_case(scratch: &Path, case: Case<'_>) -> Value {
    read_case_with(scratch, case, |plan| plan)
}

fn read_case_with(
    scratch: &Path,
    case: Case<'_>,
    specialize: impl Fn(exact_plan::Plan) -> exact_plan::Plan,
) -> Value {
    // The publisher compares canonical paths, and a temporary directory can sit behind a symbolic link.
    let app = scratch.canonicalize().unwrap().join(case.name);
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Standalone actions","app":{"id":"dev.exact.web.standalone-actions","name":"Standalone actions"}}"#,
    )
    .unwrap();
    fs::write(app.join("app.contract"), case.source).unwrap();
    let entry = app.join("app.contract");
    let checked = |development| {
        let (plan, map) =
            contract::compile_path_mapped_with_omissions(&entry, development).unwrap();
        let plan = specialize(plan);
        let Some(replace) = case.plan else {
            return (plan, map);
        };
        let action = exact_plan::ActionsId(0);
        let mut builder = PlanBuilder::from_plan(plan);
        let body = replace(&mut builder);
        let body = builder.code(body);
        builder.set_action_body(action, body);
        (builder.finish().unwrap(), map)
    };
    let (plan, _) = checked(true);
    let boot = || Runner::boot(plan.clone(), (), Default::default(), "/");
    let boot_result = boot();
    let boot_error = boot_result.as_ref().err().map(|e| {
        // A failed mount has no engine log. Its refusal detail names the reader.
        let mut reason = refusal(e);
        if let Some((name, _)) = e
            .split_once("derive ")
            .and_then(|(_, detail)| detail.split_once(": "))
        {
            reason["name"] = json!(name);
        }
        reason
    });
    let boot_diagnostic = boot_result
        .as_ref()
        .err()
        .map(|error| format!("Static settlement failed: {error}"));
    let mut runner = boot_result.ok();
    let before = runner.as_ref().map(|runner| observe(runner, case.reads));
    let width = |runner: &Runner<()>| {
        case.browser_event["width"].as_str().map(|id| {
            let kernel = runner.kernel();
            let child = kernel.node(view(runner, id)).unwrap();
            let parent = kernel.node(child.parent.unwrap()).unwrap();
            let Dimension::Points(points) = parent.style.width else {
                panic!("the runner did not apply a fixed width");
            };
            format!("{points}px")
        })
    };
    let before_width = runner.as_ref().and_then(width);
    let trusted = (case.browser_event["kind"] == "longEdit").then(|| {
        let mut runner = boot().unwrap();
        runner
            .dispatch(view(&runner, case.control), Event::Input("a".into()))
            .unwrap();
        let mut values = observe(&runner, case.reads);
        if !case.browser_event["native"].is_null() {
            let index = case
                .reads
                .iter()
                .position(|id| *id == case.control)
                .unwrap();
            values[index] = json!("a");
        }
        values
    });
    // A cancelled composition is two edits an `input` reader hears: the marked text, then
    // what the platform left (LLP 1172.011.000 D9). A timer turn falls between them.
    let heard = case.browser_event["heard"].as_array();
    let hear = |runner: &mut Option<Runner<()>>, index: usize| {
        if let Some(text) = heard.and_then(|heard| heard[index].as_str()) {
            let runner = runner.as_mut().unwrap();
            runner
                .dispatch(view(runner, case.control), Event::Input(text.into()))
                .unwrap();
        }
    };
    hear(&mut runner, 0);
    if let Some(at) = case.browser_event["timer"].as_f64() {
        runner.as_mut().unwrap().advance(at).unwrap();
    }
    hear(&mut runner, 1);
    let mut turn_refusal = Value::Null;
    let dispatch = case.event.zip(runner.as_mut()).map_or_else(
        || {
            if heard.is_some() {
                "heard the marked text and what the cancel left"
            } else {
                "no committed input"
            }
            .into()
        },
        |(event, runner)| match runner.dispatch(view(runner, case.control), event) {
            Ok(_) => "accepted".into(),
            Err(error) => {
                turn_refusal = refusal(&error);
                let engine = &runner.engine;
                if let Some(cause) = engine.action_refusal(engine.next_turn_index()) {
                    match &cause.error {
                        ActionError::NonFiniteValue { name }
                        | ActionError::NonFiniteDerive { name } => {
                            turn_refusal = json!({"reason": "NonFiniteValue", "name": name});
                        }
                        ActionError::StringTooLong { name } => turn_refusal["name"] = json!(name),
                        ActionError::Trap(Trap::Reader {
                            site: ReadSite::Derive(id),
                            ..
                        }) => {
                            turn_refusal["name"] =
                                json!(plan.str(plan.derives[id.0 as usize].name));
                        }
                        _ => {}
                    }
                }
                error
            }
        },
    );
    let after = runner
        .as_ref()
        .map(|runner| observe(runner, case.reads))
        .unwrap_or(Value::Null);
    let presentation = case.browser_event["checkPresentation"].as_bool().map(|_| {
        let runner = runner.as_ref().unwrap();
        let control = runner.kernel().node(view(runner, case.control)).unwrap();
        json!({
            "ariaInvalid":control.props.str(PropId::AccessibilityInvalid),
            "title":runner.head().title,
            "focused":true,
            "selection":case.browser_event["settledSelection"],
        })
    });
    let mut shown = after.clone();
    if !case.browser_event["native"].is_null() {
        let index = case
            .reads
            .iter()
            .position(|id| *id == case.control)
            .unwrap();
        shown[index] = case.browser_event["native"].clone();
    }
    let mut followup = None;
    let mut followup_turns = Vec::new();
    if let (Some(runner), Some(edits)) = (&mut runner, case.browser_event["edits"].as_array()) {
        for text in edits {
            runner
                .dispatch(
                    view(runner, case.control),
                    Event::Input(text.as_str().unwrap().into()),
                )
                .unwrap();
            let mut values = observe(runner, case.reads);
            followup = Some(values.clone());
            if !case.browser_event["native"].is_null() {
                let index = case
                    .reads
                    .iter()
                    .position(|id| *id == case.control)
                    .unwrap();
                values[index] = text.clone();
            }
            followup_turns.push(values);
        }
    }
    let width = before_width.map(|before| {
        json!({"child":case.browser_event["width"], "before":before, "after":runner.as_ref().and_then(width)})
    });
    let inputs = |rebuild| {
        [false, true].map(|development| {
            let (plan, map) = checked(development);
            let plan = if rebuild {
                let mut builder = PlanBuilder::from_plan(plan.clone());
                for (index, slot) in plan.slots.iter().enumerate() {
                    use exact_plan::Value as Data;
                    if plan.router == Some(SlotsId(index as u32)) {
                        continue;
                    }
                    let runner = runner.as_ref().unwrap();
                    let value = runner.slot(plan.str(slot.name)).cloned().or_else(|| {
                        local_scalar(runner, case.browser_event["localRead"].as_str()?, index)
                    });
                    let Some(value) = value else {
                        continue;
                    };
                    let mut init = Asm::new();
                    match value {
                        Data::Number(number) => init.number(number),
                        Data::Bool(flag) => init.bool(flag),
                        value => init.str(builder.str(value.as_str().expect("scalar fixture"))),
                    };
                    let init = builder.code(init);
                    builder.set_slot_init(SlotsId(index as u32), init);
                }
                builder.finish().unwrap()
            } else {
                plan
            };
            (plan, map)
        })
    };
    let publications = inputs(false);
    let rebuilt = before
        .as_ref()
        .is_some_and(|before| followup.as_ref().unwrap_or(&after) != before)
        .then(|| inputs(true));
    let mut checkbox_after = None;
    let mut checkbox_slots = None;
    if let Some(id) = case.browser_event["checkbox"].as_str() {
        let runner = runner.as_mut().unwrap();
        assert_eq!(after, json!(["false"]));
        runner
            .dispatch(
                view(runner, id),
                Event::Change(core_engine::ControlValue::Checked(true)),
            )
            .unwrap();
        checkbox_after = Some(true);
        checkbox_slots = Some(observe(runner, case.reads));
    }
    drop(runner);
    let publish = |inputs: [(exact_plan::Plan, _); 2]| {
        inputs.into_iter().enumerate().map(|(mode, input)| {
            let development = mode == 1;
            let out = app.join(if development {
                "development"
            } else {
                "release"
            });
            let mut census = Census::default();
            let result = prepare_checked(
                &Build {
                    app: app.clone(),
                    out,
                    development,
                    fragment: None,
                },
                &mut census,
                Some(&input),
            );
            match result {
                Ok(page) => {
                    json!({
                        "html": std::str::from_utf8(&page.files["index.html"]).unwrap(),
                        "writer": if census.emitted_live { "general" } else { "small" },
                    })
                }
                Err(errors) => {
                    let diagnostics = errors.iter().map(|d| d.message.as_str()).collect::<Vec<_>>();
                    if !case.browser_event["directBoot"].is_boolean() {
                        return json!({"refusal":diagnostics});
                    }
                    assert_eq!(diagnostics, [boot_diagnostic.as_ref().unwrap().as_str()]);
                    let mut plan = crate::plan::Plan::new(&input.0);
                    plan.facts.development = development;
                    let mut page = crate::projection::Page::default();
                    let mut census = Census::default();
                    census.development = development;
                    crate::mutation::script(&plan, &mut page, &mut census, development, None).unwrap();
                    assert!(census.refusals.is_empty());
                    let extra = if case.browser_event["extraBootButton"] == true { "<button>Set</button>" } else { "" };
                    json!({
                        "html":format!(r#"<!doctype html><div><main><button data-testid="run">Run</button><div data-testid="out">1</div>{extra}</main>{}</div>"#, page.activation),
                        "writer":"general"
                    })
                }
            }
        }).collect::<Vec<_>>()
    };
    let publications = publish(publications);
    let rebuilt = rebuilt.map(publish);
    let derives = plan
        .derives
        .iter()
        .map(|d| plan.str(d.name))
        .collect::<Vec<_>>();
    json!({
        "name":case.name, "control":case.control, "event":case.browser_event, "reads":case.reads,
        "before":before, "after":shown, "trusted":trusted, "runner":dispatch, "turnRefusal":turn_refusal, "bootRefusal":boot_error, "derives":derives, "publications":publications,
        "followup":followup_turns.last(), "followupTurns":followup_turns, "width":width,
        "presentation":presentation,
        "rebuilt":rebuilt, "rebuiltWant":followup.as_ref().unwrap_or(&after), "checkboxAfter":checkbox_after, "checkboxSlots":checkbox_slots,
    })
}

fn local_scalar(runner: &Runner<()>, id: &str, slot: usize) -> Option<exact_plan::Value> {
    let view = view(runner, id);
    let site = runner.snapshot().view_site(view)?;
    let plan = runner.plan();
    let binding = plan
        .node(site)
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .find(|binding| {
            binding.kind == exact_plan::BindingKind::Prop && binding.id == PropId::Text as u16
        })?;
    let reads = exact_plan::bytecode::instructions(plan.code(binding.expr))
        .map(Result::unwrap)
        .filter(|op| op.op == Opcode::LoadSlot)
        .map(|op| op.args[0] as usize)
        .collect::<Vec<_>>();
    assert_eq!(reads.len(), 1);
    (reads[0] == slot).then(|| {
        let text = runner
            .kernel()
            .node(view)
            .unwrap()
            .props
            .str(PropId::Text)
            .unwrap();
        exact_plan::Value::str(text)
    })
}

fn refusal(error: &str) -> Value {
    for reason in [
        "NonFiniteValue",
        "StringTooLong",
        "PathParameter",
        "RangeCount",
        "UnwrapNone",
        "IterationLimit",
        "ValueTooLarge",
        "ValueTooDeep",
    ] {
        if error.contains(reason) {
            return json!({"reason": reason});
        }
    }
    json!({"reason": error})
}

fn compare_in_browser(case: Case<'_>) {
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case(scratch.path(), case);
    compare_records(scratch.path(), &[record]);
}

fn compare_records(scratch: &Path, records: &[Value]) {
    drive_browser(scratch, &json!(records));
}

fn browser_command(scratch: &Path, records: &Value) -> Command {
    let input = scratch.join("cases.json");
    fs::write(&input, serde_json::to_vec(records).unwrap()).unwrap();
    let browser = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/standalone-actions.mjs");
    let mut command = Command::new("bun");
    command.arg(browser).arg(input);
    command
}

fn drive_browser(scratch: &Path, records: &Value) {
    let status = browser_command(scratch, records).status().unwrap();
    assert!(status.success(), "standalone action comparison failed");
}

const STRING_WRITES: &str = r#"component App
  state a = ""
  state b = ""
  action run
    a = "x"
    b = ""
  view
    main
      button press=run testId="run"
        text "Run"
      text b testId="b"
"#;

fn snapshot_read() -> Case<'static> {
    let authored = STRING_WRITES.replace(r#"    b = """#, "    b = a");
    let error = contract::compile(&authored).unwrap_err();
    assert_eq!(error.id, "analyze-read-after-assign");
    Case {
        plan: Some(|b| {
            let mut body = Asm::new();
            body.str(b.str("x"))
                .store_slot(SlotsId(0))
                .load_slot(SlotsId(0))
                .store_slot(SlotsId(1));
            body
        }),
        ..press("snapshot_read", STRING_WRITES, &["b"])
    }
}

fn identity_write() -> Case<'static> {
    press(
        "identity_write",
        r#"component App
  state a = 1
  state b = 0
  action run
    a = a
    b = a
  view
    main
      button press=run testId="run"
        text "Run"
      text a.toString() testId="a"
      text b.toString() testId="b"
"#,
        &["a", "b"],
    )
}

fn negative_argument() -> Case<'static> {
    Case {
        name: "negative_argument",
        source: r#"component App
  state n = 0
  action adjust(step: number)
    n = n >= 0 ? n - step : 0
  view
    main
      input submit=adjust("x".indexOf("!")) aria-label="Adjust" testId="run"
      text n.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out"],
    }
}

const NUMERIC_WRITE: &str = r#"component App
  state output = 0
  action run
    output = 3
  view
    main
      button press=run testId="run"
        text "Run"
      text output.toString() testId="out"
"#;

fn branch_operand() -> Case<'static> {
    Case {
        plan: Some(|_| {
            let mut body = Asm::new();
            let no = body.label();
            let end = body.label();
            body.number(2.0)
                .bool(false)
                .jump_if_false(no)
                .simple(Opcode::Neg)
                .number(0.0)
                .jump(end)
                .place(no)
                .number(0.0)
                .place(end)
                .simple(Opcode::Add)
                .store_slot(SlotsId(0));
            body
        }),
        ..press("branch_operand", NUMERIC_WRITE, &["out"])
    }
}

fn branch_local() -> Case<'static> {
    Case {
        plan: Some(|b| {
            let mut body = Asm::new();
            let no = body.label();
            let end = body.label();
            let empty = b.str("");
            body.bool(true)
                .jump_if_false(no)
                .str(b.str("yes"))
                .bind_local()
                .str(empty)
                .jump(end)
                .place(no)
                .str(b.str("no"))
                .bind_local()
                .str(empty)
                .place(end)
                .load_local(0)
                .simple(Opcode::Concat)
                .drop_local()
                .store_slot(SlotsId(0));
            body
        }),
        ..press("branch_local", STRING_BRANCH, &["out"])
    }
}

fn option_argument() -> Case<'static> {
    press(
        "option_argument",
        r#"component App
  state n = 0
  state flag = false
  action run(p: option<number>)
    flag = p != p
  view
    main
      button press=run(some(n / n)) testId="run"
        text "Run"
      text flag.toString() testId="out"
"#,
        &["out"],
    )
}

fn unused_local() -> Case<'static> {
    let huge = "a".repeat((1 << 25) + 1);
    Case {
        name: "unused_local",
        source: r#"component App
  state done = false
  action edit(value: string)
    let size = (value + value).length
    done = true
  view
    main
      input input=edit aria-label="Edit" testId="run"
      text done.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Input(huge.into())),
        plan: None,
        browser_event: json!({"kind":"longEdit","length":(1 << 25) + 1}),
        reads: &["out"],
    }
}

fn refused_edit() -> Case<'static> {
    Case {
        name: "refused_edit",
        source: r#"component App
  state word = ""
  state n = 1
  action edit(value: string)
    word = value
    n = 1 / value.indexOf("a")
  view
    main
      input value=word input=edit aria-label="Word" testId="draft"
      text word testId="out"
      text n.toString() testId="n"
"#,
        control: "draft",
        event: Some(Event::Input("a".into())),
        plan: None,
        browser_event: json!({"kind":"edit","value":"a"}),
        reads: &["draft", "out", "n"],
    }
}

fn option_derive() -> Case<'static> {
    Case {
        name: "option_derive",
        source: r#"component App
  state n = 1
  derive ratio = some(1 / n)
  action submit
    n = n == 1 ? 0 : 1
  view
    main
      input submit=submit aria-label="Submit" testId="run"
      text (ratio == some(1)).toString() testId="out"
      text n.toString() testId="n"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out", "n"],
    }
}

fn derive_guard() -> Case<'static> {
    press(
        "derive_guard",
        r#"component App
  state n = 0
  state word = "x"
  derive product = n * word.length
  action run
    n = 1
  view
    main
      button press=run testId="run"
        text "Run"
      text n.toString() testId="out"
"#,
        &["out"],
    )
}

fn hidden_handler() -> Case<'static> {
    Case {
        name: "hidden_handler",
        source: r#"component App:
  state flag = false
  action flip:
    flag = !flag
  view:
    main:
      input submit=flip aria-label="Toggle" testId="run"
      if false:
        button press=flip testId="hidden":
          text "Toggle"
      text flag.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["hidden", "out"],
    }
}

fn single_submit() -> Case<'static> {
    Case {
        name: "single_submit",
        source: r#"component App
  state name = ""
  action send
    name = "ok"
  view
    main
      input submit=send aria-label="Name" testId="run"
      text name testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out"],
    }
}

fn composition_cancel() -> Case<'static> {
    Case {
        name: "composition_cancel",
        source: r#"component App:
  state draft = ""
  state count = 0
  state sent = false
  action edit(value: string):
    draft = value
    count = count + 1
  action submit:
    sent = !sent
  view:
    main:
      input value=draft input=edit aria-label="Draft" testId="draft"
      input submit=submit aria-label="Submit" testId="run"
      text count.toString() testId="count"
      text sent.toString() testId="sent"
"#,
        control: "draft",
        event: None,
        plan: None,
        browser_event: json!({"kind":"cancel","heard":["候",""]}),
        reads: &["draft", "count", "sent"],
    }
}

fn scoped_submit() -> Case<'static> {
    Case {
        name: "scoped_submit",
        source: r#"fn twice(x: string) -> string = x + x
component App:
  state s = " a "
  action submit:
    let t = twice(s.trim())
    s = t
  view:
    main:
      input submit=submit aria-label="Submit" testId="run"
      text s testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out"],
    }
}

#[test]
#[ignore = "Chrome compares the scoped submit and a finite bound length in both publications."]
fn standalone_action_scopes_a_submit_local_with_a_bound_length() {
    let case = Case {
        name: "scoped_submit_with_bound_length",
        source: r#"fn length(x: string) -> string = (x + x) + "px"
component App:
  state s = " 1 "
  action submit:
    let t = length(s == " 1 " ? "2" : "3")
    s = t
  view:
    main:
      input submit=submit aria-label="Submit" testId="run"
      box width=length(s == " 1 " ? "2" : "3"):
        text s testId="out"
"#,
        browser_event: json!({"kind":"submit","width":"out"}),
        ..scoped_submit()
    };
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case(scratch.path(), case);
    assert_eq!(record["runner"], "accepted");
    assert_eq!(
        record["width"],
        json!({"child":"out","before":"22px","after":"33px"})
    );
    compare_records(scratch.path(), &[record]);
}

fn hidden_numeric_capture() -> Case<'static> {
    press(
        "hidden_numeric_capture",
        r#"component App
  state d = 0
  view
    main
      Capture(p=1 / d)
component Capture
  props
    p: number
  state output = ""
  action run
    output = p.toString()
  view
    column
      button press=run testId="run"
        text "Run"
      text output testId="out"
"#,
        &["out"],
    )
}

fn direct_concat_limit() -> Case<'static> {
    let length = (1 << 25) + 1;
    Case {
        name: "direct_concat_limit",
        source: r#"component App
  state n = 0
  action edit(v: string)
    n = (v + v).length
  view
    main
      input input=edit aria-label="Edit" testId="run"
      text n.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Input("a".repeat(length).into())),
        plan: None,
        browser_event: json!({"kind":"longEdit","length":length}),
        reads: &["out"],
    }
}

fn refused_derive_edit() -> Case<'static> {
    Case {
        name: "refused_derive_edit",
        source: r#"component App
  state word = ""
  derive inverse = 1 / word.indexOf("!")
  action edit(v: string)
    word = v
  action submit
    word = word.trim()
  view
    main
      input value=word input=edit aria-label="Word" testId="run"
      input submit=submit aria-label="Submit"
      text inverse.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Input("!".into())),
        plan: None,
        browser_event: json!({"kind":"edit","value":"!","edits":["ok"]}),
        reads: &["run", "out"],
    }
}

fn input_only_cancel() -> Case<'static> {
    Case {
        name: "input_only_cancel",
        source: r#"component App
  state draft = ""
  state count = 0
  action edit(v: string)
    draft = v
    count = count + (v == "" ? 1 : 0)
  view
    main
      input value=draft input=edit aria-label="Draft" testId="run"
      text count.toString() testId="out"
"#,
        control: "run",
        event: None,
        plan: None,
        browser_event: json!({"kind":"cancel","edits":["a",""],"heard":["候",""]}),
        reads: &["run", "out"],
    }
}

fn unbound_input_cancel() -> Case<'static> {
    Case {
        name: "unbound_input_cancel",
        source: r#"component App
  state count = 0
  action edit(v: string)
    count = count + (v == "" ? 1 : 0)
  view
    main
      input input=edit aria-label="Draft" testId="run"
      text count.toString() testId="out"
"#,
        browser_event: json!({"kind":"cancel","edits":["a",""],"native":"","heard":["候",""]}),
        ..input_only_cancel()
    }
}

fn unread_derive() -> Case<'static> {
    Case {
        name: "unread_derive",
        source: r#"component App
  state n = 1
  derive limit = floor(1 / n)
  action toggle
    n = n == 1 ? 0 : 1
  view
    main
      input submit=toggle aria-label="Toggle" testId="run"
      text n.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out"],
    }
}

#[test]
#[ignore = "Chrome compares the compact form when a baked arm owns an unread derive."]
fn standalone_action_ignores_an_unread_derive_in_an_unreachable_arm() {
    let case = Case {
        name: "unreachable_derive",
        source: r#"type GuardAnswer = {
  visible: bool,
}

component App:
  resource guard = visibility() as shape GuardAnswer
  state n = 1
  derive limit = floor(1 / n)
  action toggle:
    n = n == 1 ? 0 : 1
  view:
    main:
      input submit=toggle aria-label="Toggle" testId="run"
      if guard.visible:
        text "Unreachable" testId="hidden"
      text n.toString() testId="out"
"#,
        reads: &["hidden", "out"],
        ..unread_derive()
    };
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case_with(scratch.path(), case, |plan| {
        use exact_plan::{DerivesId, Value};
        let mut builder = PlanBuilder::from_plan(plan);
        let arm = builder.plan().regions[0].arms.iter().next().unwrap();
        builder.set_derive_unsettled(DerivesId(0), Some(arm));
        let plan = builder.finish().unwrap();
        let entry = crate::RustBakeEntry::new(&plan).unwrap();
        let baked = entry
            .evaluate(|_| {
                Ok(Value::record(vec![
                    Value::list(vec![Value::list(vec![Value::str("visible")])]),
                    Value::record(vec![Value::Bool(false)]),
                ]))
            })
            .unwrap();
        let mut folded = entry.fold(baked).unwrap();
        folded.sources.clear();
        let plan = crate::plan::Plan::new(&folded);
        assert!(!plan.baked_arm(arm));
        assert_eq!(plan.derives[0].owner, Some(arm));
        assert!(crate::active::form(&plan), "keep the compact form writer");
        assert!(!crate::resource::live(&plan, false));
        folded
    });
    assert_eq!(record["runner"], "accepted");
    assert_eq!(record["after"], json!([null, "0"]));
    compare_records(scratch.path(), &[record]);
}

fn repeated_fixed_width() -> Case<'static> {
    Case {
        name: "repeated_fixed_width",
        source: r#"component App:
  state w = "12px"
  state flag = false
  action toggle:
    flag = !flag
  view:
    main:
      for i in [0] key=i:
        box width=w:
          text "Box" testId="box"
      input submit=toggle aria-label="Toggle" testId="run"
      text flag.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit","width":"box"}),
        reads: &["box", "out"],
    }
}

fn old_numeric_argument() -> Case<'static> {
    press(
        "old_numeric_argument",
        r#"component App
  state n = 0
  action set(p: number)
    n = p
  view
    main
      button press=set(n + 1) testId="run"
        text "Set"
      text n.toString() testId="out"
"#,
        &["out"],
    )
}

const STRING_BRANCH: &str = r#"component App
  state output = ""
  action run
    output = "start"
  view
    main
      button press=run testId="run"
        text "Run"
      text output testId="out"
"#;

macro_rules! browser_case {
    ($test:ident, $case:ident, $reason:literal) => {
        #[test]
        #[ignore = $reason]
        fn $test() {
            compare_in_browser($case());
        }
    };
}

#[test]
#[ignore = "Chrome compares live decimal labels with the runner under a German browser locale."]
fn standalone_action_live_decimal_counter() {
    use crate::{expr_tests::days::BUILD_ROUTE, regressions_tests::DECIMAL_COUNTER};
    let path = crate::expr_tests::repository().join("engine/core-eval/tests/format_locales.json");
    let oracle: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let mut source = DECIMAL_COUNTER.to_owned();
    let mut ids = vec!["value".to_owned()];
    let mut expected = vec![json!("1,000")];
    let mut label = |expression: &str, result: Value| {
        let id = format!("case{}", ids.len());
        source.push_str(&format!(
            "      text formatNumber({expression}, \"decimal\") testId=\"{id}\"\n"
        ));
        ids.push(id);
        expected.push(result);
    };
    for row in oracle["rows"].as_array().unwrap() {
        let args = &row[2];
        if row[0] == "en" && row[1] == "formatNumber" && args[1] == "decimal" && args[2] == "" {
            let n = args[0]
                .as_f64()
                .map_or_else(|| args[0].as_str().unwrap().to_owned(), |n| n.to_string());
            label(&format!("{n} * (count - 999)"), row[3].clone());
        }
    }
    for n in ["1", "-1", "0"] {
        label(&format!("{n} / (1000 - count)"), json!(""));
    }
    assert_eq!(ids.len(), 1 + 19 + 3);
    let reads = ids.iter().map(String::as_str).collect::<Vec<_>>();
    let scratch = tempfile::tempdir().unwrap();
    let records = [("standalone", ""), ("routed", BUILD_ROUTE)].map(|(name, route)| {
        let source = format!("{route}{source}");
        let record = read_case(scratch.path(), press(name, &source, &reads));
        assert_eq!(record["before"][0], "999");
        assert_eq!(record["after"], json!(expected));
        record
    });
    drive_browser(
        scratch.path(),
        &json!({"locale":"de-DE", "records":records}),
    );
}

#[test]
#[ignore = "Chrome compares both timestamp labels before and after a press in both publications."]
fn standalone_action_updates_timestamp_bindings_with_and_without_a_route() {
    use crate::expr_tests::days::{BUILD_ROUTE, TIMESTAMP_BUTTON};
    let scratch = tempfile::tempdir().unwrap();
    let records = [("standalone", ""), ("routed", BUILD_ROUTE)].map(|(name, route)| {
        let source = format!("{route}{TIMESTAMP_BUTTON}");
        read_case(scratch.path(), press(name, &source, &["time", "date"]))
    });
    compare_records(scratch.path(), &records);
}

#[test]
#[ignore = "Chrome compares the button label before and after a press in both publications."]
fn standalone_action_updates_the_day_label() {
    compare_in_browser(press(
        "day_label",
        crate::regressions_tests::DAY_BUTTON,
        &["label"],
    ));
}

browser_case!(
    standalone_action_reads_the_turn_snapshot,
    snapshot_read,
    "Chrome applies the runner's turn snapshot in both publications."
);
browser_case!(
    standalone_action_self_assignment_preserves_value,
    identity_write,
    "Chrome retains the value of a self-assigned slot in both publications."
);
browser_case!(
    standalone_action_subtracts_folded_negative_argument,
    negative_argument,
    "Chrome executes subtraction of a folded negative argument in both publications."
);
browser_case!(
    standalone_action_keeps_each_arms_operand_stack,
    branch_operand,
    "Chrome applies the runner's operand-stack join in both publications."
);
browser_case!(
    standalone_action_keeps_each_arms_live_locals,
    branch_local,
    "Chrome applies the runner's local join in both publications."
);
browser_case!(
    standalone_action_validates_option_arguments,
    option_argument,
    "Chrome compares refusal of an invalid option argument with the runner."
);
browser_case!(standalone_action_validates_unused_local_evaluation, unused_local, "Chrome compares refusal of an oversized unused local with the runner, alongside trusted input.");
browser_case!(
    standalone_action_restores_refused_edit,
    refused_edit,
    "Chrome compares the settled value of a refused edit with the runner."
);
browser_case!(
    standalone_action_settles_option_derives_before_writing,
    option_derive,
    "Chrome compares rollback after an invalid option derive with the runner."
);
browser_case!(
    standalone_action_declares_guard_dependencies,
    derive_guard,
    "Chrome runs the derive guard with its declared dependencies."
);
browser_case!(
    standalone_action_omits_handlers_in_static_false_arms,
    hidden_handler,
    "Chrome compares live submission beside a statically absent handler with the runner."
);
browser_case!(
    standalone_action_submits_a_single_handler,
    single_submit,
    "Chrome Enter delivery through the native submit path requires a browser."
);
browser_case!(
    standalone_action_cancelling_composition_delivers_what_it_left,
    composition_cancel,
    "Chrome IME cancellation delivers the marked text and then what it left."
);
browser_case!(
    standalone_action_scopes_checks_in_a_submit_local,
    scoped_submit,
    "Chrome compares a checked function argument scoped inside a submit local."
);
browser_case!(
    standalone_action_accepts_a_nonfinite_hidden_capture,
    hidden_numeric_capture,
    "Chrome compares a compiler capture that retains the runner's infinity."
);
browser_case!(
    standalone_action_checks_concat_in_a_direct_assignment,
    direct_concat_limit,
    "Chrome compares the 64 MiB concatenation limit inside a direct assignment."
);
browser_case!(
    standalone_action_restores_the_field_after_a_derive_refuses,
    refused_derive_edit,
    "Chrome compares rollback of a field whose dependent derive refused."
);
browser_case!(
    standalone_action_input_only_cancel_delivers_what_it_left,
    unbound_input_cancel,
    "Chrome cancels IME on a page with only an input handler."
);
browser_case!(
    standalone_action_checks_an_unread_derive_before_commit,
    unread_derive,
    "Chrome compares an unread derive that refuses the turn."
);
browser_case!(
    standalone_action_accepts_a_fixed_width_in_a_repeated_row,
    repeated_fixed_width,
    "Chrome compares a repeated fixed width beside a live submit handler."
);
browser_case!(
    standalone_action_commits_an_authored_numeric_argument,
    old_numeric_argument,
    "Chrome compares the previously admitted numeric argument in both publications."
);

fn emitted_script(publication: &Value) -> &str {
    let html = publication["html"]
        .as_str()
        .unwrap_or_else(|| panic!("publication refused: {publication}"));
    let (_, tail) = html.rsplit_once("<script>").expect("inline action script");
    let (script, _) = tail.split_once("</script>").expect("closed action script");
    script
}

fn recorded_once(script: &str, fragment: &str) -> bool {
    script.matches(fragment).count() == 1
}

#[test]
#[ignore = "Chrome counts settlement writes on compact forms and input-only pages."]
fn standalone_action_settlement_work_follows_the_edited_field() {
    let scratch = tempfile::tempdir().unwrap();
    let mut records = vec![];
    // One attempted edit visits its own field. A refusal can restore that
    // field once. A cancelled composition is heard as two edits and leaves
    // the field as the platform left it, so release writes the field zero
    // times and the development row patcher at most once. Neither writes
    // another field, or a retained text that reads state the edit left alone.
    for count in [8, 64] {
        for (mut case, field_writes) in [(refused_derive_edit(), 1), (input_only_cancel(), 0)] {
            let name = format!("{}_{count}", case.name);
            let mut source = case.source.to_owned();
            let state = if field_writes == 1 { "word" } else { "still" };
            if field_writes == 0 {
                source = source
                    .replace(
                        "  state count = 0\n",
                        "  state count = 0\n  state still = \"\"\n",
                    )
                    .replace("    count = count + (v == \"\" ? 1 : 0)\n", "");
            }
            for index in 0..count {
                source.push_str(&format!("      text {state} testId=\"retained-{index}\"\n"));
            }
            if field_writes == 0 {
                source.push_str("      text \"node.value=node.model;\" testId=\"marker\"\n");
                case.reads = &["run", "out", "marker"];
            }
            case.name = &name;
            case.source = &source;
            case.browser_event["writes"] = json!([field_writes, 1]);
            let record = read_case(scratch.path(), case);
            if count == 64 && field_writes == 1 {
                let mut seeded = record.clone();
                seeded["name"] = json!("redundant_settlement_write");
                seeded["event"]["seed"] = json!(true);
                seeded["publications"].as_array_mut().unwrap().truncate(1);
                let publication = &mut seeded["publications"][0]["html"];
                let anchor = "writeTextarea(n,n.model);";
                *publication = json!(crate::events::replace_once(
                    publication.as_str().unwrap(),
                    anchor,
                    &format!("{anchor}n.value=n.model;"),
                )
                .unwrap());
                records.push(seeded);
            }
            records.push(record);
        }
    }
    compare_records(scratch.path(), &records);
}

#[test]
fn standalone_action_keeps_the_existing_numeric_argument_script() {
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case(scratch.path(), old_numeric_argument());
    assert_eq!(record["after"], json!(["1"]));
    assert_eq!(
        emitted_script(&record["publications"][0]),
        concat!(
            "(()=>{const r=document.currentScript.parentElement;let s0=0;",
            "const n1=r.querySelector('[data-x=\"1\"]');",
            "const n3=r.querySelector('[data-x=\"3\"]');",
            "n1.onclick=e=>{e.stopPropagation();const v0=(s0+1);",
            "if(!isFinite(v0))return;s0=v0;",
            "n3.firstChild.data=String(s0);};const log=r._log||[];",
            "r._log=r.onclick=null;for(const [t,e] of log)if(t===n1&&e instanceof Event&&e.isTrusted)n1.onclick(e);})();"
        )
    );
}

const FOLDED_NEGATIVE: &str = "((s0>=0)?(s0-(-1)):0)";
const OPERAND_JOIN: &str = "((false?(-2):2)+(false?0:0))";
const OPTION_CHECK: &str = r#"finite(p0,"p");"#;

#[test]
fn standalone_actions_match_recorded_turns() {
    let scratch = tempfile::tempdir().unwrap();
    let accepted = "accepted";
    for (fixture, verdict, before, after, release, development) in [
        (
            snapshot_read as fn() -> Case<'static>,
            accepted,
            json!([""]),
            json!([""]),
            r#"const v0="x";const v1=s0;s0=v0;s1=v1;"#,
            r#"turn(()=>{write(0,"x");write(1,s0);})"#,
        ),
        (
            identity_write,
            accepted,
            json!(["1", "0"]),
            json!(["1", "1"]),
            "s0=s0;s1=s0;",
            "turn(()=>{write(0,s0);write(1,s0);})",
        ),
        (
            negative_argument,
            accepted,
            json!(["0"]),
            json!(["1"]),
            FOLDED_NEGATIVE,
            r#"((p0)=>{write(0,finite(((s0>=0)?(s0-p0):0),"n"));})((-1));"#,
        ),
        (
            branch_operand,
            accepted,
            json!(["0"]),
            json!(["2"]),
            OPERAND_JOIN,
            OPERAND_JOIN,
        ),
        (
            branch_local,
            accepted,
            json!([""]),
            json!(["yes"]),
            r#"((true?"":"")+(true?"yes":"no"))"#,
            r#"$concat((true?"":""),(true?"yes":"no"),67108864)"#,
        ),
        (
            option_argument,
            r#"Action(ActionRefusal { action: Some(ActionsId(0)), error: NonFiniteValue { name: "p" }, retry: false, detail: None })"#,
            json!(["false"]),
            json!(["false"]),
            OPTION_CHECK,
            r#"write(1,(!equal(p0,p0)));"#,
        ),
        (
            unused_local,
            r#"Action(ActionRefusal { action: Some(ActionsId(0)), error: Trap(StringTooLong { pc: 6 }), retry: false, detail: None })"#,
            json!(["false"]),
            json!(["false"]),
            "var p0=e.target.value;var c6=$concat(p0,p0,67108864);var v0=true;s0=v0;",
            "var c6=$concat(p0,p0,67108864);write(0,true);",
        ),
        (
            refused_edit,
            r#"Action(ActionRefusal { action: Some(ActionsId(0)), error: NonFiniteValue { name: "n" }, retry: false, detail: None })"#,
            json!(["", "", "1"]),
            json!(["", "", "1"]),
            r#"finite(v1,"n");s0=v0;s1=v1;"#,
            "finally{n._reading=previous;controlRepair(n);}",
        ),
        (
            option_derive,
            r#"Action(ActionRefusal { action: Some(ActionsId(0)), error: NonFiniteDerive { name: "ratio" }, retry: false, detail: None })"#,
            json!(["true", "1"]),
            json!(["true", "1"]),
            "}d0();s0=v0;",
            r#"finite((1/s0),"ratio")"#,
        ),
        (
            derive_guard,
            accepted,
            json!(["0"]),
            json!(["1"]),
            "finite((v0*s1.length),",
            "derived(0,k,[s0,s1],",
        ),
        (
            hidden_handler,
            accepted,
            json!([null, "false"]),
            json!([null, "true"]),
            "...(false?[{tag:'button',key:'n2'+k",
            "...(false?[{tag:'button',key:'n2'+k",
        ),
        (
            single_submit,
            accepted,
            json!([""]),
            json!(["ok"]),
            r#"event:["submit","Form"]"#,
            r#"event:["submit","Form"]"#,
        ),
        (
            composition_cancel,
            "heard the marked text and what the cancel left",
            json!(["", "0", "false"]),
            json!(["", "2", "false"]),
            "const value=n.value;if(n._input&&n._heard!==value)controlRun(n,e,n._input,{value});",
            "const value=n.value;if(n._input&&n._heard!==value)controlRun(n,e,n._input,{value});",
        ),
    ] {
        let record = read_case(scratch.path(), fixture());
        let name = &record["name"];
        assert_eq!(record["runner"], verdict, "{name}");
        assert_eq!(record["before"], before, "{name} before the event");
        assert_eq!(record["after"], after, "{name} after the event");
        for (index, (mode, expected)) in [("release", release), ("development", development)]
            .into_iter()
            .enumerate()
        {
            let script = emitted_script(&record["publications"][index]);
            assert!(
                recorded_once(script, expected),
                "{name} {mode} must emit {expected:?} exactly once"
            );
        }
    }
}

#[test]
fn seeded_standalone_emission_regressions_break_the_recorded_text() {
    let scratch = tempfile::tempdir().unwrap();
    for (fixture, expected, anchor, regression) in [
        (
            negative_argument as fn() -> Case<'static>,
            FOLDED_NEGATIVE,
            "s0-(-1)",
            "s0--1",
        ),
        (
            branch_operand,
            OPERAND_JOIN,
            "false?(-2):2",
            "false?(-2):(-2)",
        ),
        (option_argument, OPTION_CHECK, r#"finite(p0,"p");"#, ""),
    ] {
        let record = read_case(scratch.path(), fixture());
        let script = emitted_script(&record["publications"][0]);
        assert!(recorded_once(script, expected));
        let seeded = crate::events::replace_once(script, anchor, regression).unwrap();
        assert!(!recorded_once(&seeded, expected), "{}", record["name"]);
        eprintln!("{}: refused a change to {expected:?}", record["name"]);
    }
}
