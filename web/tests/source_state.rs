const _: &str = include_str!("../ratchets/src3_items.toml");
const _: &str = include_str!("../ratchets/src3_members.toml");
const _: &str = include_str!("../ratchets/src3_constructors.toml");
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::{collections::BTreeMap, io::Write};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("apps/hello/app.json").is_file())
        .unwrap()
        .into()
}

fn publication(name: &str) -> (tempfile::TempDir, exact_op::Envelope) {
    publication_source(
        name,
        &std::fs::read_to_string(root().join(format!("apps/web-fixture/src3-{name}/app.contract")))
            .unwrap(),
        false,
    )
}
fn publication_source(
    name: &str,
    source: &str,
    development: bool,
) -> (tempfile::TempDir, exact_op::Envelope) {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("app.contract"), source).unwrap();
    std::fs::copy(
        root().join(format!("apps/web-fixture/src3-{name}/app.json")),
        temp.path().join("app.json"),
    )
    .unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app: temp.path().into(),
        out: temp.path().join("site"),
        development,
        fragment: None,
    });
    (temp, result)
}

struct Mono;
impl StyledPlatform for Mono {
    fn measure(&self, r: &Measurement<'_>) -> Metrics {
        let len: usize = r.runs.iter().map(|run| run.text.len()).sum();
        let size = r.runs[0].style.font_size;
        Metrics {
            width: len as f32 * size / 2.,
            height: size,
            baseline: size * 0.8,
        }
    }
}
fn boot(source: &str) -> CoreEngine {
    let mut engine = CoreEngine::new(
        contract::compile(source).unwrap(),
        1,
        HostInputs {
            viewport: Viewport {
                width: 390.,
                height: 844.,
                font: 17.,
            },
            platform: Box::new(Mono),
            column: exact_kernel_style::style::metrics::column(),
        },
    )
    .unwrap();
    engine.open("/").unwrap();
    engine
}
fn texts(engine: &mut CoreEngine, ids: &[&str]) -> Value {
    json!(ids
        .iter()
        .map(|id| {
            let text = match engine
                .sync(Question::Find {
                    test_id: (*id).into(),
                })
                .unwrap()
            {
                Answered::Node(Some(node)) => match engine.sync(Question::Text { node }).unwrap() {
                    Answered::Texts(t) => t.join(""),
                    _ => panic!("text"),
                },
                _ => "missing".into(),
            };
            ((*id).to_owned(), text)
        })
        .collect::<BTreeMap<_, _>>())
}
fn press(engine: &mut CoreEngine, id: &str) {
    let Answered::Node(Some(node)) = engine.sync(Question::Find { test_id: id.into() }).unwrap()
    else {
        panic!("button {id}")
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
}
const ITEM_IDS: &[&str] = &[
    "ids", "answers", "pending", "failed", "answer-0", "answer-1",
];
fn item_journey(source: &str, steps: &Value) -> Value {
    journey(source, steps, ITEM_IDS)
}
/// What CoreEngine shows of `ids` after each of `steps`, the requests it
/// issued and how many it let go.
fn journey(source: &str, steps: &Value, ids: &[&str]) -> Value {
    let mut engine = boot(source);
    let mut work = engine.take_work();
    let mut requests = work.iter().map(|w| w.url.clone()).collect::<Vec<_>>();
    let mut frames = vec![texts(&mut engine, ids)];
    let mut cancelled = vec![];
    for step in steps.as_array().unwrap() {
        if let Some(id) = step["press"].as_str() {
            press(&mut engine, id);
        } else {
            let index = step["reply"].as_u64().unwrap() as usize;
            let verdict = engine.deliver(
                &work[index].capability,
                Reply::Response {
                    status: step["status"].as_u64().unwrap_or(200) as u16,
                    headers: vec![],
                    body: serde_json::to_vec(&step["body"]).unwrap(),
                },
            );
            if step["late"] == true {
                assert_ne!(verdict, Verdict::Accepted);
            } else {
                assert_eq!(verdict, Verdict::Accepted);
            }
        }
        cancelled.extend(engine.take_cancelled());
        let next = engine.take_work();
        requests.extend(next.iter().map(|w| w.url.clone()));
        work.extend(next);
        frames.push(texts(&mut engine, ids));
    }
    json!({"frames":frames,"requests":requests,"cancellations":cancelled.len()})
}
fn steps() -> Value {
    json!([{"reply":1,"body":"B"},{"reply":0,"status":500,"body":"failure"},
      {"press":"remove"},{"press":"restore"},{"press":"remove"},{"press":"restore"},
      {"reply":2,"body":"late","late":true},{"reply":3,"body":"A"}])
}
fn hostless(input: &Value) -> Result<Value, String> {
    let mut child = std::process::Command::new("bun")
        .arg(root().join("web/tests/source-state-page.mjs"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}
#[test]
#[ignore = "hourly: item resources match runner"]
fn item_resources_match_runner() {
    let source = include_str!("../../apps/web-fixture/src3-items/app.contract");
    let steps = steps();
    let want = item_journey(source, &steps);
    assert_eq!(want["requests"].as_array().unwrap().len(), 4);
    assert_eq!(want["cancellations"], 1);
    let (temp, result) = publication("items");
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    let input = json!({"html":html,"steps":steps,"ids":ITEM_IDS});
    assert_eq!(hostless(&input).unwrap(), want);
    document_cost(&result, "src3_items");
    if let Some(path) = std::env::var_os("EXACT_ITEM_RESOURCES_JOURNEY") {
        std::fs::write(path, json!({"input":input,"want":want}).to_string()).unwrap();
    }
    println!(
        "SOURCE_STATE_ITEMS=4 requests (a=3, b=1), 9 frames, 1 cancellation; return starts fresh"
    );
}

fn document_cost(result: &exact_op::Envelope, name: &str) {
    let document = result.result["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["file"] == "index.html")
        .unwrap();
    println!("SOURCE_STATE_BYTES={name}: {document}");
    if name == "src3_items"
        && std::env::var("EXACT_RECORD_ITEM_RESOURCE_BYTES").as_deref() == Ok("1")
    {
        let path = root().join("web/ratchets/src3_items.toml");
        let row = std::fs::read_to_string(&path).unwrap();
        let (declaration, _) = row.split_once("\nraw = ").expect("src3_items raw byte row");
        std::fs::write(
            path,
            format!(
                "{declaration}\nraw = {}\nbrotli = {}\n",
                document["raw"].as_u64().unwrap(),
                document["brotli"].as_u64().unwrap()
            ),
        )
        .unwrap();
        return;
    }
    let limits: toml::Value = crate::recorded::ratchets();
    for key in ["raw", "brotli"] {
        assert!(
            document[key].as_u64().unwrap() <= limits[name][key].as_integer().unwrap() as u64,
            "{name}: {document}"
        );
    }
}
#[test]
fn item_resource_helper_bytes_stay_under_their_rows() {
    let helper = include_str!("../src/sources-keyed.js");
    let mut compressed = vec![];
    {
        let mut writer = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
        writer.write_all(helper.as_bytes()).unwrap();
    }
    let limits: toml::Value = crate::recorded::ratchets();
    for (key, seen) in [("raw", helper.len()), ("brotli", compressed.len())] {
        assert!(seen <= limits["src3_members"][key].as_integer().unwrap() as usize);
    }
    println!(
        "SOURCE_STATE_HELPER=members {} raw, {} Brotli",
        helper.len(),
        compressed.len()
    );
}

#[test]
#[ignore = "hourly: seeded item resources comparison refuses identity and lifetime defects"]
fn seeded_item_resource_comparison_refuses_identity_and_lifetime_defects() {
    let source = include_str!("../../apps/web-fixture/src3-items/app.contract");
    let steps = steps();
    let want = item_journey(source, &steps);
    let (temp, result) = publication("items");
    assert_eq!(result.exit_code, 0);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    for (name, from, to) in [
        (
            "late reply reaches returned row",
            "if(entry.status==='Pending'&&resources[entry.resource]?.active!==entry){book.delete(entry.capability);",
            "if(entry.status==='Pending'&&resources[entry.resource]?.active!==entry){",
        ),
        (
            "shared request",
            "const key=resourceKey(keyValue);",
            "const key='shared';",
        ),
        (
            "retry restarts other",
            "f.members=order;",
            "if(order.length!==old.length)for(const index of order)resources[index].signature=undefined;f.members=order;",
        ),
    ] {
        assert_eq!(html.matches(from).count(), 1, "{name}");
        let seen = hostless(&json!({"html":html.replace(from,to),"steps":steps,"ids":ITEM_IDS}));
        assert!(seen.as_ref() != Ok(&want), "seed {name}");
        println!("SOURCE_STATE_SEED_REFUSED={name}");
    }
}

#[test]
#[ignore = "hourly: item resources refresh duplicates and single key share the row mechanism"]
fn item_resources_refresh_duplicates_and_single_key_share_the_row_mechanism() {
    let original = include_str!("../../apps/web-fixture/src3-items/app.contract");
    let singleton = original.replace(
        "  resource answers",
        "  resource singleton = read(\"one\") as shape string\n  resource answers",
    );
    let mut accepted = 0;
    // The singleton, when present, starts before the two item requests.
    for (source, first) in [(original, 0), (singleton.as_str(), 1)] {
        for steps in [
            json!([{"reply":first,"body":"A"},{"reply":first+1,"body":"B"},{"press":"refresh"},{"reply":first+3,"body":"fresh B"},{"reply":first+2,"body":"fresh A"}]),
            json!([{"press":"restore"},{"reply":first,"body":"A"},{"reply":first+1,"body":"B"},{"press":"remove"},{"press":"restore"},{"reply":first+2,"body":"new A"}]),
        ] {
            compare_items(source, &steps);
            accepted += 1;
        }
    }
    assert_eq!(
        accepted, 4,
        "every generated schedule is admitted and compared"
    );
}

#[test]
#[ignore = "hourly: item resources generated scalar keys all reach the comparison"]
fn item_resources_generated_scalar_keys_all_reach_the_comparison() {
    let original = include_str!("../../apps/web-fixture/src3-items/app.contract");
    let mut accepted = 0;
    for kind in exact_plan::TypeKind::ALL {
        let (ty, a, b) = match kind {
            exact_plan::TypeKind::String => ("string", "\"a\"", "\"b\""),
            exact_plan::TypeKind::Number => ("number", "1", "2"),
            exact_plan::TypeKind::Bool => ("bool", "true", "false"),
            exact_plan::TypeKind::Unit
            | exact_plan::TypeKind::Option
            | exact_plan::TypeKind::List
            | exact_plan::TypeKind::Record => continue, // Only scalar values are item keys in the runner.
        };
        let source = original
            .replace("read(id: string)", &format!("read(id: {ty})"))
            .replace("\"a\"", a)
            .replace("\"b\"", b)
            .replace("ids.join(\",\")", "ids.map(id => `${id}`).join(\",\")");
        compare_items(&source, &steps());
        accepted += 1;
    }
    assert_eq!(
        accepted, 3,
        "all runner key kinds are admitted and compared"
    );
}

#[test]
#[ignore = "hourly: item resources keep keys while arguments and membership change"]
fn item_resources_keep_keys_while_arguments_and_membership_change() {
    let source = r#"type Item = {
  id: string,
  query: string,
  live: bool,
}
source read(id: string) as shape string
  url "https://items.example/read/{id}"
component App
  state ids = [Item(id="a", query="first", live=true), Item(id="b", query="other", live=true)]
  resource answers = read(id.query) for id in ids.filter(id => id.live) key=id.id as shape string
  action change
    ids = [Item(id="a", query="changed", live=true), Item(id="b", query="other", live=true)]
  action close
    ids = [Item(id="a", query="changed", live=false), Item(id="b", query="other", live=true)]
  action open
    ids = [Item(id="a", query="changed", live=true), Item(id="b", query="other", live=true)]
  view
    column
      text answers.join(",") testId="answers"
      text `${pending(answers)}` testId="pending"
      text `${failed(answers)}` testId="failed"
      button press=change testId="change"
        text "Change"
      button press=close testId="close"
        text "Close"
      button press=open testId="open"
        text "Open"
"#;
    let steps = json!([{"reply":1,"body":"B"},{"reply":0,"body":"A"},{"press":"change"},{"press":"close"},{"press":"open"},{"reply":2,"body":"late","late":true},{"reply":3,"body":"new A"}]);
    compare_items(source, &steps);
}

#[track_caller]
fn compare_items(source: &str, steps: &Value) {
    let want = item_journey(source, steps);
    let (temp, result) = publication_source("items", source, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    assert_eq!(
        hostless(&json!({"html":html,"steps":steps,"ids":ITEM_IDS})).unwrap(),
        want
    );
}

const CONSTRUCTOR_IDS: &[&str] = &["draft", "selected"];
fn constructor_case(source: &str) -> (Value, Value) {
    let mut engines = [boot(source), boot(source)];
    let mut frames = vec![json!(engines
        .iter_mut()
        .map(|e| texts(e, CONSTRUCTOR_IDS))
        .collect::<Vec<_>>())];
    let steps = json!([{"press":"change","copy":0},{"press":"change","copy":1}]);
    for step in steps.as_array().unwrap() {
        press(
            &mut engines[step["copy"].as_u64().unwrap() as usize],
            "change",
        );
        frames.push(json!(engines
            .iter_mut()
            .map(|e| texts(e, CONSTRUCTOR_IDS))
            .collect::<Vec<_>>()));
    }
    let (temp, result) = publication_source("constructors", source, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    document_cost(&result, "src3_constructors");
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    let anchor = "function applyWrite(";
    assert_eq!(html.matches(anchor).count(), 1);
    let html = html.replace(
        anchor,
        "(globalThis.states??=[]).push(read());function applyWrite(",
    );
    (
        json!({"html":html,"steps":steps,"copies":2,"inspect":true,"ids":CONSTRUCTOR_IDS}),
        json!({"frames":frames,"requests":[],"cancellations":0,"aliased":false}),
    )
}
#[test]
#[ignore = "hourly: constructor state matches independent runner instances"]
fn constructor_state_matches_independent_runner_instances() {
    let source = include_str!("../../apps/web-fixture/src3-constructors/app.contract");
    let (input, want) = constructor_case(source);
    assert_eq!(hostless(&input).unwrap(), want);
    if let Some(path) = std::env::var_os("EXACT_CONSTRUCTOR_STATE_JOURNEY") {
        std::fs::write(path, json!({"input":input,"want":want}).to_string()).unwrap();
    }
    println!("SOURCE_STATE_CONSTRUCTORS=2 instances, 3 paired frames, 12 text observations, no shared initializer objects");
}
#[test]
fn seeded_constructor_initializers_cannot_share_mutable_objects() {
    let source = include_str!("../../apps/web-fixture/src3-constructors/app.contract");
    let (input, want) = constructor_case(source);
    for slot in 0..2 {
        let mut seeded = input.clone();
        let html = input["html"].as_str().unwrap();
        let anchor = format!("let s{slot}=");
        assert_eq!(html.matches(&anchor).count(), 1);
        let value = html
            .split_once(&anchor)
            .unwrap()
            .1
            .split_once(';')
            .unwrap()
            .0;
        seeded["html"] = json!(html.replace(
            &format!("{anchor}{value};"),
            &format!("{anchor}(globalThis.sharedInitializer{slot}??=({value}));")
        ));
        let seen = hostless(&seeded).unwrap();
        assert_ne!(seen, want, "shared constructor {slot}");
        assert_eq!(seen["aliased"], true);
    }
    println!(
        "SOURCE_STATE_SEEDS=shared record and payload-option initializers refused across two instances"
    );
}

const INIT_IDS: &[&str] = &[
    "summary", "copied", "value-1", "copied-1", "value-2", "copied-2",
];
fn initializer_steps() -> Value {
    json!([{"reply":0,"body":[{"id":1,"title":"A"},{"id":2,"title":"B"}]},
      {"press":"edit-1"},{"press":"reload"},
      {"reply":1,"body":[{"id":1,"title":"C"},{"id":2,"title":"B"}]},
      {"press":"toggle"},{"press":"toggle"}])
}
fn initializer_engine(source: &str, steps: &Value) -> Value {
    let mut engine = boot(source);
    let mut work = engine.take_work();
    let mut frames = vec![texts(&mut engine, INIT_IDS)];
    for step in steps.as_array().unwrap() {
        if let Some(id) = step["press"].as_str() {
            press(&mut engine, id);
        } else {
            let index = step["reply"].as_u64().unwrap() as usize;
            assert_eq!(
                engine.deliver(
                    &work[index].capability,
                    Reply::Response {
                        status: 200,
                        headers: vec![],
                        body: serde_json::to_vec(&step["body"]).unwrap(),
                    }
                ),
                Verdict::Accepted
            );
        }
        work.extend(engine.take_work());
        frames.push(texts(&mut engine, INIT_IDS));
    }
    json!(frames)
}
#[test]
#[ignore = "hourly: initializer activation order retention and retirement match engine"]
fn initializer_activation_order_retention_and_retirement_match_engine() {
    let source = include_str!("../../apps/web-fixture/state-inputs/app.contract");
    let steps = initializer_steps();
    let expected = initializer_engine(source, &steps);
    let (temp, result) = publication_source("constructors", source, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    let actual = hostless(&json!({"html":html,"steps":steps,"ids":INIT_IDS})).unwrap();
    assert_eq!(
        actual["frames"], expected,
        "initializer transitions must follow the runner"
    );
    assert_eq!(actual["requests"].as_array().unwrap().len(), 2);
    for (name, from, to) in [
        (
            "initializer loses its row input",
            "{value:init?init():read()[slot]}",
            "{value:read()[slot]}",
        ),
        (
            "retired row state is kept",
            "scopeRetire(acceptedScope,routeSeen);",
            "",
        ),
    ] {
        assert_eq!(html.matches(from).count(), 1, "seed anchor {name}");
        let seeded = hostless(&json!({"html":html.replace(from,to),"steps":steps,"ids":INIT_IDS}));
        assert!(
            seeded.as_ref().is_err() || seeded.unwrap()["frames"] != expected,
            "{name} must fail the same comparison"
        );
    }
    if let Some(path) = std::env::var_os("EXACT_INITIALIZERS_EXPECTED") {
        std::fs::write(path, serde_json::to_vec(&expected).unwrap()).unwrap();
    }
}

#[test]
#[ignore = "hourly: dialog commands release only after the runner accepts"]
fn dialog_commands_release_only_after_the_runner_accepts() {
    let source = include_str!("../../apps/web-fixture/dialog-command/app.contract");
    let plan = contract::compile(source).unwrap();
    #[path = "support/core_engine.rs"]
    mod core_engine;
    let mut runner = core_engine::TestRunner::boot(plan, (), Default::default(), "/").unwrap();
    let mut expected_effects = vec![0];
    let mut expected_counts = vec!["0".to_string()];
    let mut effects = 0;
    for id in ["refuse", "reveal"] {
        let key = runner.kernel().find_first_by_test_id(id).unwrap();
        let node = runner.kernel().node_by_key(key).unwrap().id;
        let result = runner.dispatch(node, core_engine::TestEvent::Press);
        assert_eq!(result.is_ok(), id == "reveal");
        effects += runner.take_commands().len();
        expected_effects.push(effects);
        let key = runner.kernel().find_first_by_test_id("count").unwrap();
        expected_counts.push(
            runner
                .kernel()
                .node_by_key(key)
                .unwrap()
                .props
                .str(exact_kernel_style::PropId::Text)
                .unwrap()
                .to_string(),
        );
    }
    let (temp, result) = publication_source("constructors", source, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    let steps = json!([{"press":"refuse"},{"press":"reveal"}]);
    let run = |html: &str| {
        hostless(&json!({"html":html,"steps":steps,"ids":["count"],"inspectCommands":true}))
    };
    let actual = run(&html).unwrap();
    assert_eq!(actual["effects"], json!(expected_effects));
    assert_eq!(
        actual["frames"],
        json!(expected_counts
            .iter()
            .map(|count| json!({"count":count}))
            .collect::<Vec<_>>())
    );
    let start = "press:e=>{e.stopPropagation();turn(()=>{";
    let from = format!("{start}dialogCommands.push(\"confirm\");");
    assert_eq!(html.matches(&from).count(), 1, "the refusing handler");
    let replacement = format!("{start}r.querySelectorAll('[id]')[0].showModal();");
    let seeded = run(&html.replace(&from, &replacement)).unwrap();
    assert_eq!(seeded["frames"], actual["frames"]);
    assert_eq!(seeded["effects"][1], 1, "the refusing handler opens early");
}

/// LLP 1191 S4b: a component-owned resource under an `if`. Hiding the arm
/// unmounts the instance; showing it again mounts a new one, pending with
/// the stand-in until its own reply, and a reply to the old one's request
/// lands nowhere.
const MOUNTED: &str = r#"source receive(id: string) as shape string
  url "https://cards.example/{id}"

component App
  state shown = true
  action toggle
    shown = !shown
  view
    column
      button press=toggle testId="toggle"
        text "Toggle"
      if shown
        Card(id="a")
component Card
  props
    id: string
  resource got = receive(id) as shape string
  view
    column
      text `${id}:${got}` testId="got"
      text `${pending(got)}` testId="pending"
"#;
const MOUNTED_IDS: &[&str] = &["got", "pending"];
/// The instance's first answer; hidden and shown again, pending with the
/// stand-in; hidden with its second request out and shown again, when the
/// late reply to that request comes while the third is pending and lands
/// nowhere; then the third's own reply. The instance's first request is
/// the page's `first`, and its next two follow the `booted` the page asks
/// at boot.
fn mounted_steps(first: u64, booted: u64) -> Value {
    json!([{"reply":first,"body":"first"},{"press":"toggle"},{"press":"toggle"},
      {"press":"toggle"},{"press":"toggle"},{"reply":booted,"body":"late","late":true},
      {"reply":booted + 1,"body":"second"}])
}
/// What `mounted_steps` needs of a runtime's `requests` at boot.
fn mounted_at(requests: &Value) -> Value {
    let requests = requests.as_array().unwrap();
    let mut asked = requests.iter();
    let first = asked.position(|url| url == "https://cards.example/a");
    let first = first.expect("the instance asks at boot") as u64;
    mounted_steps(first, requests.len() as u64)
}
/// The frames `mounted_steps` must show, by index: the stand-in again on
/// remount, and still after the retired instance's late reply. Each frame
/// that differs.
fn remounted(frames: &Value) -> Vec<String> {
    let want = [
        (1, json!({"got":"a:first","pending":"false"})),
        (3, json!({"got":"a:","pending":"true"})),
        (5, json!({"got":"a:","pending":"true"})),
        (6, json!({"got":"a:","pending":"true"})),
        (7, json!({"got":"a:second","pending":"false"})),
    ];
    let seen = |i: usize| {
        let frame = frames[i].as_object().into_iter().flatten();
        let ids = frame.filter(|(id, _)| MOUNTED_IDS.contains(&id.as_str()));
        json!(ids
            .map(|(id, v)| (id.clone(), v.clone()))
            .collect::<serde_json::Map<_, _>>())
    };
    (want.into_iter())
        .filter(|(i, want)| seen(*i) != *want)
        .map(|(i, want)| format!("frame {i}: {}, want {want}", seen(i)))
        .collect()
}
/// The same instance under a view `match` arm: the two other arms show no
/// `Card`, and each switch away unmounts it.
const MATCHED: &str = r#"source receive(id: string) -> string:
  url "https://cards.example/{id}"

enum Mode =
  | Shown
  | Hidden(n: number)
  | Gone
component App:
  state mode: Mode = Mode.Shown
  action toggle:
    mode = match mode {
      case Shown => Mode.Hidden(1)
      case _ => Mode.Shown
    }
  view:
    column:
      button(press=toggle, testId="toggle"):
        text("Toggle")
      match mode:
        Hidden(n):
          text("hidden")
        Shown:
          Card(id="a")
        Gone:
          text("gone")
component Card(id: string):
  resource got = receive(id) as shape string
  view:
    column:
      text(`${id}:${got}`, testId="got")
      text(`${pending(got)}`, testId="pending")
"#;
const MOUNTED_APP: &str =
    r#"{"name":"Mounted","app":{"id":"dev.exact.web.mounted","name":"Mounted"}}"#;
fn mounted_html(source: &str, manifest: &str, development: bool) -> String {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("app.contract"), source).unwrap();
    std::fs::write(temp.path().join("app.json"), manifest).unwrap();
    let result = exact_static_web::build_unmeasured(&exact_static_web::Build {
        app: temp.path().into(),
        out: temp.path().join("site"),
        development,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::read_to_string(temp.path().join("site/index.html")).unwrap()
}
/// Read the requests at boot so the steps name the instance's request.
fn mounted_page(source: &str, development: bool) -> Value {
    let html = mounted_html(source, MOUNTED_APP, development);
    let booted = hostless(&json!({"html":html,"steps":[],"ids":MOUNTED_IDS})).unwrap();
    json!({"html":html,"steps":mounted_at(&booted["requests"]),"ids":MOUNTED_IDS})
}
/// The stand-in put back while the instance is unmounted, once in the page.
const STAND_IN_BACK: &str = "this.value=";
#[test]
fn an_unmounted_instance_retires_on_the_web_as_on_the_engine() {
    for (source, development) in [
        (MOUNTED, false),
        (MOUNTED, true),
        (MATCHED, false),
        (MATCHED, true),
    ] {
        let want = journey(source, &mounted_steps(0, 1), MOUNTED_IDS);
        assert_eq!(want["requests"].as_array().unwrap().len(), 3, "{want}");
        assert_eq!(want["cancellations"], 1, "{want}");
        assert_eq!(remounted(&want["frames"]), Vec::<String>::new(), "{want}");
        let page = mounted_page(source, development);
        let html = page["html"].as_str().unwrap();
        assert_eq!(html.matches(STAND_IN_BACK).count(), 1, "{development}");
        assert_eq!(hostless(&page).unwrap(), want, "development: {development}");
    }
}
/// The remount that showed the old instance's answer.
fn kept_the_old_answer(found: &[String]) -> bool {
    let kept = "frame 3: {\"got\":\"a:first\"";
    found.iter().any(|f| f.starts_with(kept))
}
#[test]
fn seeded_web_unmount_that_keeps_the_old_answer_is_refused() {
    let want = journey(MOUNTED, &mounted_steps(0, 1), MOUNTED_IDS);
    for development in [false, true] {
        let mut page = mounted_page(MOUNTED, development);
        let html = page["html"].as_str().unwrap();
        assert_eq!(html.matches(STAND_IN_BACK).count(), 1, "the seed's anchor");
        page["html"] = json!(html.replace(STAND_IN_BACK, "this.kept="));
        let seen = hostless(&page).unwrap();
        let found = remounted(&seen["frames"]);
        assert!(kept_the_old_answer(&found), "{development}: {found:?}");
        assert_ne!(seen, want, "development: {development}");
    }
}
/// `MOUNTED` beside a root `for` resource, which selects the keyed runtime
/// for every row of the page: the instance's row is a family of one there,
/// and its member shows the stand-in again while the instance is unmounted.
fn keyed_mounted() -> String {
    let anchor = "  state shown = true\n";
    assert_eq!(MOUNTED.matches(anchor).count(), 1, "the root's anchor");
    let root = "  state keys = [\"k\"]\n  resource answers = receive(key) for key in keys as shape string\n";
    MOUNTED.replace(anchor, &format!("{anchor}{root}"))
}
/// The keyed family's member put back while the instance is unmounted.
const KEYED_BACK: &str = "resources[i].value=this.initial()";
#[test]
fn seeded_a_keyed_page_retires_an_unmounted_instance_as_the_engine_does() {
    let source = keyed_mounted();
    for development in [false, true] {
        let page = mounted_page(&source, development);
        let html = page["html"].as_str().unwrap();
        assert_eq!(html.matches(KEYED_BACK).count(), 1, "{development}");
        assert_eq!(html.matches(STAND_IN_BACK).count(), 0, "{development}");
        // The keyed runtime asks family by family, the engine row by row:
        // each is told its own index of the instance's first request, and
        // what they ask is compared as a set.
        let booted = journey(&source, &json!([]), MOUNTED_IDS);
        let mut want = journey(&source, &mounted_at(&booted["requests"]), MOUNTED_IDS);
        assert_eq!(remounted(&want["frames"]), Vec::<String>::new(), "{want}");
        let mut seen = hostless(&page).unwrap();
        for journey in [&mut want, &mut seen] {
            let requests = journey["requests"].as_array_mut().unwrap();
            requests.sort_by_key(|url| url.to_string());
        }
        assert_eq!(want["requests"].as_array().unwrap().len(), 4, "{want}");
        assert_eq!(seen, want, "development: {development}");
        // Seed: the keyed row that keeps the old answer, as every keyed
        // page did when its rows read only their first gate entry.
        let mut seeded = page.clone();
        let kept = html.replace(KEYED_BACK, "resources[i].kept=this.initial()");
        seeded["html"] = json!(kept);
        let found = remounted(&hostless(&seeded).unwrap()["frames"]);
        assert!(kept_the_old_answer(&found), "{development}: {found:?}");
    }
}
/// `MOUNTED` on a page with web sign-in, whose account runtime wraps each
/// row's gate: the wrapped gate is called with its row, so the instance's
/// row shows the stand-in again on remount.
fn account_mounted() -> String {
    let anchor = "  state shown = true\n";
    assert_eq!(MOUNTED.matches(anchor).count(), 1, "the reader's anchor");
    let account = "  resource account = exactAccount() as shape Account\n";
    let shape = "type Account = {\n  state: string,\n  subject: string,\n  error: string,\n}\n\n";
    let source = MOUNTED.replace(anchor, &format!("{anchor}{account}"));
    format!("{shape}{source}")
}
const ACCOUNT_GATE: &str = "gate.call(this,item)";
#[test]
fn seeded_an_account_wrapped_gate_puts_the_stand_in_back_on_remount() {
    let source = account_mounted();
    let manifest = include_str!("auth-cookie/app.json");
    // Only the session is asked at boot. The component asks on confirmation.
    let mut steps = mounted_steps(1, 2);
    let session = json!({"reply":0,"headers":{"Exact-Login":"none","Cache-Control":"no-store"},"body":{"state":"signed-out","subject":"","error":""}});
    steps.as_array_mut().unwrap().insert(0, session);
    let run = |html: &str| {
        let mut seen = hostless(&json!({"html":html,"steps":steps,"ids":MOUNTED_IDS})).unwrap();
        assert_eq!(seen["requests"][0], "https://app.example/auth/session");
        assert_eq!(seen["requests"][1], "https://cards.example/a");
        seen["frames"].as_array_mut().unwrap().remove(0);
        assert_eq!(seen["cancellations"], 1, "{seen}");
        remounted(&seen["frames"])
    };
    for development in [false, true] {
        let html = mounted_html(&source, manifest, development);
        assert_eq!(html.matches(ACCOUNT_GATE).count(), 1, "{development}");
        assert_eq!(html.matches(STAND_IN_BACK).count(), 1, "{development}");
        assert_eq!(run(&html), Vec::<String>::new(), "{development}");
        // Seed a wrapper that loses the row when calling its gate.
        let found = run(&html.replace(ACCOUNT_GATE, "gate(item)"));
        assert!(kept_the_old_answer(&found), "{development}: {found:?}");
    }
}
/// The login generation goes only to the page's own origin (LLP 1172.009 E5). The page
/// double's `fetch` refuses a request to another origin that carries it, so a seeded runtime
/// that sends it everywhere never asks the other origin.
#[test]
fn seeded_a_login_generation_sent_to_another_origin_is_refused() {
    let source = account_mounted();
    let manifest = include_str!("auth-cookie/app.json");
    let session = json!({"reply":0,"headers":{"Exact-Login":"none","Cache-Control":"no-store"},"body":{"state":"signed-out","subject":"","error":""}});
    let asked = |html: &str| {
        let input = json!({"html":html,"steps":[session],"ids":MOUNTED_IDS});
        hostless(&input).unwrap()["requests"].clone()
    };
    let guard = "if(url.origin!==location.origin)return send();";
    for development in [false, true] {
        let html = mounted_html(&source, manifest, development);
        assert_eq!(html.matches(guard).count(), 1, "{development}");
        let own = "https://app.example/auth/session";
        assert_eq!(asked(&html), json!([own, "https://cards.example/a"]));
        assert_eq!(asked(&html.replace(guard, "")), json!([own]));
    }
}
/// P9: a plan with no component-owned resource under a region arm has no
/// mount entry, so its resource rows keep their arrow gates and its pages
/// their bytes.
#[test]
fn apps_without_a_mount_entry_emit_no_stand_in_reset() {
    for app in ["hello", "notes", "shop"] {
        let plan = contract::compile_path(&root().join(format!("apps/{app}/app.contract")))
            .unwrap_or_else(|e| panic!("{app}: {e}"));
        let mounts = plan.resources.iter().filter(|r| r.gate.len == 2).count();
        assert_eq!(mounts, 0, "{app}");
    }
}
/// Resources with one gate entry or none: a root resource behind `when`,
/// one without, and a component's own outside every arm.
const ROOT_ONLY: &str = r#"source receive(id: string) as shape string
  url "https://cards.example/{id}"

component App
  state shown = true
  resource got = receive("a") when shown as shape string
  resource always = receive("b") as shape string
  action toggle
    shown = !shown
  view
    column
      button press=toggle testId="toggle"
        text "Toggle"
      text got testId="got"
      text always testId="always"
      Card(id="c")
component Card
  props
    id: string
  resource own = receive(id) as shape string
  view
    text own testId="own"
"#;
/// One digest of every file `source` publishes with `manifest`, by path and bytes.
fn site_digest(source: &str, manifest: &str, development: bool) -> String {
    use sha2::{Digest, Sha256};
    // A development site's provenance names the app's directory: one name
    // for every build.
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("mounted");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    std::fs::write(app.join("app.json"), manifest).unwrap();
    let site = temp.path().join("site");
    let result = exact_static_web::build_unmeasured(&exact_static_web::Build {
        app,
        out: site.clone(),
        development,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let mut files = vec![];
    let mut dirs = vec![site.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => dirs.push(path),
                false => files.push(path),
            }
        }
    }
    files.sort();
    let mut hash = Sha256::new();
    for file in files {
        let name = file
            .strip_prefix(&site)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        hash.update(format!("{name}\0").as_bytes());
        hash.update(std::fs::read(&file).unwrap());
    }
    format!("{:x}", hash.finalize())
}
/// P9, by bytes: pages whose rows have one gate entry or none — unauthenticated,
/// keyed, and authenticated (`auth-cookie`) — publish identical bytes in release
/// and development (`fixtures/mount-entry-main.sha256`).
/// Seed: one byte added to a page is refused.
#[test]
fn seeded_pages_without_a_mount_entry_publish_mains_bytes() {
    let pinned = include_str!("fixtures/mount-entry-main.sha256");
    let pinned = |key: &str| {
        let lines = pinned.lines().filter_map(|line| line.split_once("  "));
        let found = lines
            .into_iter()
            .find_map(|(digest, k)| (k == key).then_some(digest));
        found.unwrap_or_else(|| panic!("record digest for {key}"))
    };
    let anchor = "  state shown = true\n";
    assert_eq!(ROOT_ONLY.matches(anchor).count(), 1, "the root's anchor");
    let each = "  state keys = [\"k\"]\n  resource answers = receive(key) for key in keys as shape string\n";
    let keyed = ROOT_ONLY.replace(anchor, &format!("{anchor}{each}"));
    let auth_src = include_str!("auth-cookie/app.contract").to_owned();
    let auth_manifest = include_str!("auth-cookie/app.json");
    let mut found = vec![];
    for (name, source, manifest) in [
        ("root", ROOT_ONLY.to_owned(), MOUNTED_APP),
        ("keyed", keyed, MOUNTED_APP),
        ("auth", auth_src, auth_manifest),
    ] {
        for development in [false, true] {
            let key = format!("{name}-{development}");
            let digest = site_digest(&source, manifest, development);
            if digest != pinned(&key) {
                found.push(format!("{digest}  {key}"));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    let grown = ROOT_ONLY.replace("text \"Toggle\"", "text \"Toggle \"");
    assert_ne!(
        site_digest(&grown, MOUNTED_APP, false),
        pinned("root-false"),
        "the seed"
    );
}

/// A prop change in a mounted child supersedes the first request. Its
/// replacement, the explicit refresh and the remount each have a fresh ticket.
#[test]
fn a_mounted_scalar_read_tracks_inputs_as_the_engine_does() {
    let source = MOUNTED
        .replace("  state shown = true", "  state shown = true\n  state key = \"a\"\n  action change\n    key = key == \"a\" ? \"b\" : \"a\"")
        .replace("      if shown", "      button press=change testId=\"change\"\n        text \"Change\"\n      if shown")
        .replace("Card(id=\"a\")", "Card(id=key)")
        .replace("  resource got =", "  action again\n    refresh got\n  resource got =")
        .replace("      text `${id}:", "      button press=again testId=\"again\"\n        text \"Again\"\n      text `${id}:");
    let steps = json!([
        {"press":"change"},{"reply":0,"body":"wrong","late":true},
        {"reply":1,"body":"second"},{"press":"again"},{"press":"toggle"},
        {"press":"toggle"},{"reply":2,"body":"retired","late":true},
        {"reply":3,"body":"remounted"}
    ]);
    let expected = journey(&source, &steps, MOUNTED_IDS);
    assert_eq!(expected["cancellations"], 2);
    assert_eq!(expected["frames"][2]["got"], "b:");
    assert_eq!(expected["frames"][8]["got"], "b:remounted");
    for development in [false, true] {
        let mut page = mounted_page(&source, development);
        page["steps"] = steps.clone();
        assert_eq!(
            hostless(&page).unwrap(),
            expected,
            "development={development}"
        );
    }
    let same_url = source.replace("https://cards.example/{id}", "https://cards.example/a");
    let reuse = json!([{"press":"change"}, {"reply":0,"body":"kept"},
                       {"press":"change"}, {"reply":1,"body":"new"}]);
    let expected = journey(&same_url, &reuse, MOUNTED_IDS);
    assert_eq!(expected["cancellations"], 0);
    assert_eq!(expected["requests"].as_array().unwrap().len(), 2);
    let mut page = mounted_page(&same_url, false);
    page["steps"] = reuse;
    assert_eq!(hostless(&page).unwrap(), expected);
}
