// The refused-turn product: each shape the web emits today, a turn the engine
// refuses, a second delivery of a refused completion, then one accepted press and
// one accepted reply. The engine is the definition; pages are compared with it.
use exact_core_engine::{Capability, CoreEngine, HostInputs};
use exact_engine_api::*;
use serde::Serialize;
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Step {
    Navigate {
        url: String,
    },
    Press {
        id: String,
    },
    /// Completes the held request with this index (0-based, in issue order).
    Reply {
        ticket: usize,
        reply: Json,
    },
    /// Delivers the last reply for that request a second time.
    Again {
        ticket: usize,
    },
}
fn press(id: &str) -> Step {
    Step::Press { id: id.into() }
}
fn reply(ticket: usize, reply: Json) -> Step {
    Step::Reply { ticket, reply }
}
fn rows(rows: &[(&str, &str)]) -> Json {
    let rows: Vec<_> = rows
        .iter()
        .map(|(id, title)| json!({"id":id,"title":title}))
        .collect();
    json!({"status":200,"body":serde_json::to_string(&rows).unwrap()})
}
fn body(body: &str) -> Json {
    json!({"status":200,"body":body})
}

#[derive(Clone, Debug, Serialize)]
pub struct Case {
    pub name: String,
    /// The emitted page shape: `active`, `resource` or `mutation`.
    pub family: &'static str,
    pub refusal: &'static str,
    pub source: String,
    pub ids: Vec<&'static str>,
    pub steps: Vec<Step>,
}

const ACTIVE: &str = r#"component App
  state n = 1e308
  action blow
    n = n + n
  action bump
    n = n + 1
  view
    column
      button press=blow testId="blow"
        text "Blow"
      button press=bump testId="bump"
        text "Bump"
      text `${n}` testId="n"
"#;

const RESOURCE: &str = r#"type Entry = {
  id: string,
  title: string,
}

source entries(kind: string) -> Entry[]:
  url "https://feed.example/{kind}"

component App:
  state n = 1e308
  resource feed = entries("feed") as shape Entry[] else empty()
  action blow:
    n = n + n
  action bump:
    n = n + 1
  action refreshFeed:
    refresh feed
  view:
    column:
      button press=blow testId="blow":
        text "Blow"
      button press=bump testId="bump":
        text "Bump"
      button press=refreshFeed testId="refresh":
        text "Refresh"
      text `${n}` testId="n"
      text `${feed.length}` testId="count"
      text `${pending(feed)}` testId="pending"
      text `${failed(feed)}` testId="failed"
      match failure(feed):
        some(f):
          text f.code testId="error"
        none:
          text "" testId="error"
      column testId="list":
        for entry in feed key=entry.id:
          text entry.title testId=`row-${entry.id}`
"#;

const MUTATION: &str = r#"type Note = {
  id: string,
  title: string,
}

source notes() -> Note[]:
  url "https://feed.example/notes"

source rename(id: string, title: string) -> Note:
  url "https://feed.example/notes/{id}"
  method "PATCH"
  body json

component App:
  state landed = 0
  state divisor = 1
  resource list = notes() as shape Note[] else empty()
  mutation saved as shape Note queue refreshes list then follow
  action follow:
    landed = landed + 1 / divisor
  action lock:
    divisor = 0
  action blow:
    landed = landed + 1 / 0
  action bump:
    landed = landed + 1
  action save:
    send saved = rename("a", "Title")
  action refreshList:
    refresh list
  view:
    column:
      button press=blow testId="blow":
        text "Blow"
      button press=bump testId="bump":
        text "Bump"
      button press=lock testId="lock":
        text "Lock"
      button press=save testId="save":
        text "Save"
      button press=refreshList testId="refresh":
        text "Refresh"
      text `${landed}` testId="landed"
      text `${list.length}` testId="count"
      text `${pending(list)}` testId="pending"
      text `${failed(list)}` testId="failed"
      match failure(list):
        some(f):
          column:
            text f.code testId="error"
            text f.message testId="message"
        none:
          column:
            text "" testId="error"
            text "" testId="message"
      column testId="list":
        for note in list key=note.id:
          text note.title testId=`row-${note.id}`
      text `${pending(saved)}` testId="saved-pending"
      match failure(saved):
        some(f):
          column:
            text f.code testId="saved-error"
            text f.message testId="saved-message"
        none:
          column:
            text "" testId="saved-error"
            text "" testId="saved-message"
      match saved:
        some(note):
          text note.title testId="saved-value"
        none:
          text "Not saved" testId="saved-value"
"#;

/// The notes publication, whose opening press traps for note 1 after pushing its URL.
/// A note's id is opaque, so the trap reads it as its text.
fn routed() -> String {
    let notes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes/app.contract");
    std::fs::read_to_string(notes)
        .unwrap()
        .replace("https://notes.example", "https://feed.example")
        .replace(" color=\"note.ink\"", "")
        .replace(
            "  state draft = Draft.Clean\n",
            "  state draft = Draft.Clean\n  state k = 0\n",
        )
        .replace(
            "    nav = push(nav, path(\"note\", id))\n",
            "    nav = push(nav, path(\"note\", id))\n    k = k + 1 / (formatId(id) == \"1\" ? 0 : 1)\n",
        )
        .replace(
            "      outlet\n",
            "      text `${k}` testId=\"k\"\n      outlet\n",
        )
}

/// Actions that ask for work and then trap: the work must not be released.
fn effects(source: &str) -> String {
    let (list, send) = if source.contains("mutation saved") {
        ("list", "  action sendBlow\n    send saved = rename(\"a\", \"Title\")\n    landed = landed + 1 / 0\n")
    } else {
        ("feed", "")
    };
    let blow = if list == "list" {
        "landed = landed + 1 / 0"
    } else {
        "n = n + n"
    };
    source
        .replace("  action bump", &format!("{send}  action refreshBlow\n    refresh {list}\n    {blow}\n  action bump"))
        .replace(
            "      button press=bump testId=\"bump\"",
            &format!("{}      button press=refreshBlow testId=\"refreshBlow\"\n        text \"Refresh and blow\"\n      button press=bump testId=\"bump\"",
                if send.is_empty() { "" } else { "      button press=sendBlow testId=\"sendBlow\"\n        text \"Send and blow\"\n" }),
        )
}

/// A derive over the reply that a one-row answer takes outside its type: the
/// commit that lands that answer is refused by a binding.
fn ratio(source: &str, list: &str) -> String {
    source
        .replace(
            "  action bump",
            &format!("  derive ratio = 10 / ({list}.length - 1)\n  action bump"),
        )
        .replace(
            &format!("      text `${{{list}.length}}` testId=\"count\""),
            &format!("      text `${{{list}.length}}` testId=\"count\"\n      text `${{ratio}}` testId=\"ratio\""),
        )
}

/// A derive that traps once its source settles while `divisor` is zero: the reply
/// and the failure that replaces it are both refused, whatever the reply says.
fn settled(source: &str, of: &str) -> String {
    let state = if source.contains("state divisor") {
        ""
    } else {
        "  state divisor = 1\n"
    };
    let lock = if source.contains("action lock") {
        ""
    } else {
        "  action lock\n    divisor = 0\n"
    };
    source
        .replace(
            "  action bump",
            &format!("{state}  derive settled = (pending({of}) || divisor != 0) ? 0 : 1 / 0\n{lock}  action unlock\n    divisor = 1\n  action bump"),
        )
        .replace(
            "      button press=bump testId=\"bump\"",
            &format!("{}      button press=unlock testId=\"unlock\"\n        text \"Unlock\"\n      text `${{settled}}` testId=\"settled\"\n      button press=bump testId=\"bump\"",
                if lock.is_empty() { "" } else { "      button press=lock testId=\"lock\"\n        text \"Lock\"\n" }),
        )
}

#[path = "refusals_numeric.rs"]
mod numeric;

pub fn product() -> Vec<Case> {
    let mut out = vec![];
    let ok = || rows(&[("a", "One"), ("b", "Two")]);
    let ok2 = || rows(&[("b", "Second"), ("c", "Third")]);
    let resource_ids = vec![
        "n", "count", "pending", "failed", "error", "row-a", "row-b", "row-c",
    ];
    out.push(Case {
        name: "active-press-trap".into(),
        family: "active",
        refusal: "a press whose action traps",
        source: ACTIVE.into(),
        ids: vec!["n"],
        steps: vec![press("blow"), press("bump")],
    });
    out.push(Case {
        name: "routed-press-trap".into(),
        family: "routed",
        refusal: "a press that navigates and traps",
        source: routed(),
        ids: vec!["k", "title-1", "title-2", "error"],
        steps: vec![
            reply(
                0,
                body(r#"[{"id":1,"title":"One"},{"id":2,"title":"Two"}]"#),
            ),
            press("row-1"),
            press("row-2"),
            reply(1, body(r#"{"id":2,"title":"Two"}"#)),
        ],
    });
    out.push(Case {
        name: "split-press-trap".into(),
        family: "split",
        refusal: "an action in the activated route traps",
        source: r#"routes nav
  home "/" render=build
  item "/items/:id" render=request
component App
  state count = 0
  state divisor = 0
  action follow(url: string)
    nav = go(nav, url)
  action blow
    count = count + 1 / divisor
  action bump
    count = count + 1
  view
    column navigationKey=top(nav).id.toString() navigate=follow
      link href=path("item", "one") testId="open"
        text "Open"
      button press=blow testId="blow"
        text "Blow"
      button press=bump testId="bump"
        text "Bump"
      text count.toString() testId="count"
      text top(nav).name testId="route"
"#
        .into(),
        ids: vec!["open", "blow", "bump", "count", "route"],
        steps: vec![
            Step::Navigate {
                url: "/items/one".into(),
            },
            press("blow"),
            press("bump"),
        ],
    });
    // Resource pages: a trapping press, then each reply refusal shape. Every word
    // ends with one accepted press and one accepted reply.
    let tail = |next: usize| vec![press("bump"), press("refresh"), reply(next, ok2())];
    let resource = |name: &str,
                    refusal,
                    source: String,
                    ids: Vec<&'static str>,
                    mut steps: Vec<Step>,
                    next| {
        steps.extend(tail(next));
        Case {
            name: format!("resource-{name}"),
            family: "resource",
            refusal,
            source,
            ids,
            steps,
        }
    };
    out.push(resource(
        "press-trap",
        "a press whose action traps",
        RESOURCE.into(),
        resource_ids.clone(),
        vec![reply(0, ok()), press("blow")],
        1,
    ));
    for (name, refusal, answer) in [
        (
            "duplicate-key",
            "a reply whose list has a duplicate key",
            rows(&[("a", "First"), ("a", "Again")]),
        ),
        (
            "wrong-shape",
            "a reply of the wrong shape",
            body(r#"[{"id":1,"title":"One"}]"#),
        ),
        (
            "not-a-list",
            "a reply of the wrong shape",
            body(r#"{"id":"a","title":"One"}"#),
        ),
    ] {
        out.push(resource(
            name,
            refusal,
            RESOURCE.into(),
            resource_ids.clone(),
            vec![reply(0, answer), Step::Again { ticket: 0 }],
            1,
        ));
    }
    let mut ratio_ids = resource_ids.clone();
    ratio_ids.push("ratio");
    out.push(resource(
        "binding-refused",
        "a reply whose update a binding refuses",
        ratio(RESOURCE, "feed"),
        ratio_ids.clone(),
        vec![reply(0, rows(&[("a", "Only")])), Step::Again { ticket: 0 }],
        1,
    ));
    let mut settled_ids = resource_ids.clone();
    settled_ids.push("settled");
    out.push(resource(
        "both-refused",
        "a reply whose update and failure are both refused",
        settled(RESOURCE, "feed"),
        settled_ids,
        vec![
            press("lock"),
            reply(0, ok()),
            Step::Again { ticket: 0 },
            press("unlock"),
        ],
        1,
    ));
    // Mutation pages: the same shapes, plus a continuation (`then`) that traps.
    let mutation_ids = vec![
        "landed",
        "count",
        "pending",
        "failed",
        "error",
        "message",
        "saved-pending",
        "saved-error",
        "saved-message",
        "saved-value",
        "row-a",
        "row-b",
        "row-c",
    ];
    let mutation = |name: &str,
                    refusal,
                    source: String,
                    ids: Vec<&'static str>,
                    mut steps: Vec<Step>,
                    next| {
        steps.extend([press("bump"), press("refresh"), reply(next, ok2())]);
        Case {
            name: format!("mutation-{name}"),
            family: "mutation",
            refusal,
            source,
            ids,
            steps,
        }
    };
    let saved = || body(r#"{"id":"a","title":"Saved"}"#);
    out.push(mutation(
        "press-trap",
        "a press whose action traps",
        MUTATION.into(),
        mutation_ids.clone(),
        vec![reply(0, ok()), press("blow")],
        1,
    ));
    out.push(mutation(
        "then-trap",
        "a continuation whose action traps",
        MUTATION.into(),
        mutation_ids.clone(),
        vec![
            reply(0, ok()),
            press("lock"),
            press("save"),
            reply(1, saved()),
            Step::Again { ticket: 1 },
        ],
        3,
    ));
    for (name, refusal, answer) in [
        (
            "duplicate-key",
            "a reply whose list has a duplicate key",
            rows(&[("a", "First"), ("a", "Again")]),
        ),
        (
            "wrong-shape",
            "a reply of the wrong shape",
            body(r#"[{"id":1,"title":"One"}]"#),
        ),
    ] {
        out.push(mutation(
            name,
            refusal,
            MUTATION.into(),
            mutation_ids.clone(),
            vec![reply(0, answer), Step::Again { ticket: 0 }],
            1,
        ));
    }
    out.push(mutation(
        "saved-wrong-shape",
        "a reply of the wrong shape",
        MUTATION.into(),
        mutation_ids.clone(),
        vec![
            reply(0, ok()),
            press("save"),
            reply(1, body(r#"{"id":"a"}"#)),
            Step::Again { ticket: 1 },
        ],
        3,
    ));
    // A refused press releases none of the work it asked for.
    out.push(mutation(
        "send-trap",
        "a press that sends and traps",
        effects(MUTATION),
        mutation_ids.clone(),
        vec![reply(0, ok()), press("sendBlow"), press("refreshBlow")],
        1,
    ));
    let mut ratio_ids = mutation_ids.clone();
    ratio_ids.push("ratio");
    out.push(mutation(
        "binding-refused",
        "a reply whose update a binding refuses",
        ratio(MUTATION, "list"),
        ratio_ids,
        vec![reply(0, rows(&[("a", "Only")])), Step::Again { ticket: 0 }],
        1,
    ));
    let mut settled_ids = mutation_ids.clone();
    settled_ids.push("settled");
    out.push(mutation(
        "both-refused",
        "a reply whose update and failure are both refused",
        settled(&MUTATION.replace(" refreshes list", ""), "saved"),
        settled_ids,
        vec![
            reply(0, ok()),
            press("save"),
            press("lock"),
            reply(1, saved()),
            Step::Again { ticket: 1 },
            press("unlock"),
        ],
        2,
    ));
    out.extend(numeric::product());
    out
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
fn engine(plan: &[u8]) -> CoreEngine {
    let plan = exact_plan::Plan::decode(plan).unwrap();
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 17.,
    };
    CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport,
            platform: Box::new(Mono),
            column: exact_kernel_style::style::metrics::column(),
        },
    )
    .unwrap()
}
/// The wire record both carriers deliver, as the engine's reply.
pub fn wire(reply: &Json) -> Reply {
    match reply["kind"].as_str() {
        Some(kind) => Reply::Failed {
            kind: match kind {
                "Timeout" => FailureKind::Timeout,
                "Refused" => FailureKind::Refused,
                _ => FailureKind::Network,
            },
            message: reply["message"].as_str().unwrap_or("").into(),
        },
        None => Reply::Response {
            status: reply["status"].as_u64().unwrap() as u16,
            headers: vec![],
            body: reply["body"].as_str().unwrap().as_bytes().to_vec(),
        },
    }
}

/// One frame per checkpoint: boot, then after every step.
pub fn trace(plan: &[u8], case: &Case) -> Vec<Json> {
    let mut engine = engine(plan);
    engine.open("/").unwrap();
    let mut tickets: Vec<Capability> = vec![];
    let mut given: BTreeMap<usize, Json> = BTreeMap::new();
    let mut shown = exact_scene::Snapshot::default();
    let mut frames = vec![frame(
        &mut engine,
        &mut shown,
        &mut tickets,
        &case.ids,
        "Accepted",
        None,
    )];
    for step in &case.steps {
        let (verdict, delivery) = match step {
            Step::Navigate { url } => {
                engine.open(url).unwrap();
                (Verdict::Accepted, None)
            }
            Step::Press { id } => {
                let Answered::Node(Some(node)) = engine
                    .sync(Question::Find {
                        test_id: id.clone(),
                    })
                    .unwrap()
                else {
                    panic!("{}: no {id}", case.name)
                };
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                (engine.run(), None)
            }
            Step::Reply { ticket, .. } | Step::Again { ticket } if *ticket < tickets.len() => {
                let reply = match step {
                    Step::Reply { reply, .. } => reply.clone(),
                    _ => given[ticket].clone(),
                };
                given.insert(*ticket, reply.clone());
                let verdict = engine.deliver(&tickets[*ticket], wire(&reply));
                (
                    verdict,
                    Some(json!({"ticket":tickets[*ticket].info().ticket,"verdict":verdict})),
                )
            }
            _ => panic!("{}: {step:?} before its request", case.name),
        };
        frames.push(frame(
            &mut engine,
            &mut shown,
            &mut tickets,
            &case.ids,
            &format!("{verdict:?}"),
            delivery,
        ));
    }
    frames
}
fn frame(
    engine: &mut CoreEngine,
    shown: &mut exact_scene::Snapshot,
    tickets: &mut Vec<Capability>,
    ids: &[&str],
    verdict: &str,
    delivery: Option<Json>,
) -> Json {
    let work = engine.take_work();
    let released: Vec<_> = work.iter().map(|w| json!({"ticket":w.capability.info().ticket,"method":w.method,"url":w.url,"body":String::from_utf8(w.body.clone()).unwrap(),"forced":w.forced})).collect();
    tickets.extend(work.into_iter().map(|w| w.capability));
    let cancelled = engine.take_cancelled();
    let mut deliveries: Vec<_> = delivery.into_iter().collect();
    // A page's abort completes through its door; the engine is asked the same.
    for ticket in &cancelled {
        let capability = tickets.iter().find(|c| c.info().ticket == *ticket).unwrap();
        let verdict = engine.deliver(
            capability,
            Reply::Failed {
                kind: FailureKind::Refused,
                message: "aborted".into(),
            },
        );
        deliveries.push(json!({"ticket":ticket,"verdict":verdict}));
    }
    if let Some(revision) = engine.take_revision().unwrap() {
        shown.apply(&revision).unwrap();
        let h = revision.header;
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation));
    }
    let mut texts = BTreeMap::new();
    for id in ids {
        let text = match engine
            .sync(Question::Find {
                test_id: (*id).into(),
            })
            .unwrap()
        {
            Answered::Node(Some(node)) if !shown.inert(node) => {
                match engine.sync(Question::Text { node }).unwrap() {
                    Answered::Texts(text) => Json::from(text.join("")),
                    _ => unreachable!(),
                }
            }
            _ => Json::Null,
        };
        texts.insert(*id, text);
    }
    json!({"verdict":verdict,"released":released,"cancelled":cancelled,"deliveries":deliveries,"texts":texts,"url":engine.url()})
}

/// Builds the case's development and release pages beside each other.
pub fn pages(case: &Case, temp: &std::path::Path) -> Result<(Vec<u8>, String, String), String> {
    let app = temp.join(&case.name);
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Refusals","app":{"id":"dev.exact.web.refusals","name":"Refusals"}}"#,
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), &case.source).unwrap();
    let plan = contract::compile_path(&app.join("app.contract"))
        .map_err(|e| format!("{e:?}"))?
        .encode();
    let mut html = vec![];
    for development in [true, false] {
        let out = temp.join(format!("{}-{development}", case.name));
        let mut options = crate::support::options(&app, &out);
        options.development = development;
        let result = exact_static_web::build(&options);
        if result.exit_code != 0 {
            return Err(result
                .findings
                .iter()
                .map(|f| format!("{}: {}", f.id, f.message))
                .collect::<Vec<_>>()
                .join("; "));
        }
        html.push(std::fs::read_to_string(out.join("index.html")).unwrap());
    }
    let release = html.pop().unwrap();
    Ok((plan, html.pop().unwrap(), release))
}

/// A difference the product finds today: the cases it explains and what differs.
pub struct Difference {
    pub class: &'static str,
    pub cases: &'static [&'static str],
    pub sentence: &'static str,
}
pub const DIFFERENCES: &[Difference] = &[Difference {
    class: "shape-message",
    cases: &["mutation-wrong-shape"],
    sentence: "A mutation page says `expected string, got number`; the engine says `expected a string, got a number`; the wording costs 34 Brotli bytes on saves.",
}];
pub fn awaited(case: &str) -> Option<&'static Difference> {
    DIFFERENCES.iter().find(|d| d.cases.contains(&case))
}

/// A seeded fault in the emitted page: (name, case, emitted text, replacement).
pub const SEEDS: &[(&str, &str, &str, &str)] = &[
    (
        "the guard checks writes but not derives",
        "resource-binding-refused",
        "typeof value==='number'&&",
        "name!=='ratio'&&typeof value==='number'&&",
    ),
    (
        "a refused turn leaves a text changed",
        "mutation-press-trap",
        "}catch(error){putBack(saved);",
        "}catch(error){r.querySelector('[data-testid=\"landed\"]').textContent='changed';putBack(saved);",
    ),
    (
        "a refused then is reported accepted",
        "mutation-then-trap",
        "return verdict=result;}",
        "return verdict='Accepted';}",
    ),
    (
        "failure settlement reports the original commit as accepted",
        "mutation-binding-refused",
        ",verdict=result):",
        ",verdict='Accepted'):",
    ),
    (
        "a refused reply is delivered again and applied",
        "mutation-binding-refused",
        "if(entry.status!=='Pending')return entry.status;",
        "",
    ),
    (
        "a refused turn releases its request",
        "mutation-send-trap",
        "}catch(error){putBack(saved);",
        "}catch(error){release();putBack(saved);",
    ),
];

/// Every case as the carriers' payload: its pages, steps, the engine's frames and
/// the difference it awaits.
pub fn payloads(cases: &[Case]) -> Vec<Json> {
    let temp = tempfile::tempdir().unwrap();
    cases
        .iter()
        .map(|case| {
            let (plan, html, release) = pages(case, temp.path()).unwrap_or_else(|e| panic!("{}: {e}", case.name));
            if case.name.starts_with("no-arithmetic-") {
                for page in [&html, &release] {
                    assert!(!page.contains("function finite(") && !page.contains("if(!isFinite("), "{} ships an unused arithmetic check",case.name);
                }
            }
            let mut chunks = BTreeMap::new();
            if matches!(case.family, "routed" | "split") {
                assert!(release.contains("<script type=\"importmap\">"));
                let directory = temp.path().join(format!("{}-false/regions", case.name));
                for file in std::fs::read_dir(directory).unwrap() {
                    let file = file.unwrap();
                    chunks.insert(format!("/regions/{}", file.file_name().to_str().unwrap()),
                        std::fs::read_to_string(file.path()).unwrap());
                }
            }
            let frames = trace(&plan, case);
            if case.name.starts_with("numeric-") { numeric::check(case, &frames); }
            json!({"name":case.name,"family":case.family,"refusal":case.refusal,"html":html,"release":release,"chunks":chunks,
                "ids":case.ids,"steps":case.steps,"expected":frames,"awaited":awaited(&case.name).map(|d| d.class)})
        })
        .collect()
}
/// The seeded payloads, keeping their case names; each must change the emitted page.
pub fn seeded() -> Vec<Json> {
    let product = product();
    SEEDS
        .iter()
        .map(|(name, case, from, to)| {
            let case = product.iter().find(|c| c.name == *case).unwrap();
            let mut payload = payloads(std::slice::from_ref(case)).remove(0);
            for build in ["html", "release"] {
                let page = payload[build].as_str().unwrap();
                assert_eq!(
                    page.matches(from).count(),
                    1,
                    "{name}: the seed must change exactly one place in the emitted {build} page"
                );
                payload[build] = page.replace(from, to).into();
            }
            payload["seed"] = (*name).into();
            payload
        })
        .collect()
}

/// Runs the hostless carrier over the payloads and returns its record.
pub fn hostless(payloads: &[Json]) -> Json {
    use std::io::Write;
    let mut child = std::process::Command::new("bun")
        .arg("web/tests/refusals-hostless.mjs")
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(payloads).unwrap())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "the carrier failed: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
