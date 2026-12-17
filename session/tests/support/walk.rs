//! The notes walk through the built `exact`, one process per verb, on the session's engine
//! or aimed at a host the session holds: the list, Back cancelling a detail request, the
//! cached list, a note, a typed edit, a failed save and a successful one answered by hand,
//! Back, an inspection, a token set and restored across reopens (on the engine, or on a
//! host, whose edit writes the design file once, unless the host states it refuses
//! `set-token`), and a reopen of an earlier checkpoint. Around each token edit the colour a
//! node presents is read with `exact style`; [`close`] then ends the session.
// Each carrier's walk uses the steps its hosts reach.
#![allow(dead_code)]
#[path = "interfaces.rs"]
pub mod interfaces;
use super::exact;
use serde_json::{json, Value};
use std::{cell::Cell, path::Path};

/// The colours `title-1` presents: the design's `note.ink`, and the value the walk sets.
const INK: &str = "#1d4ed8ff";
const EDITED: &str = "#b91c1cff";

/// The step that went wrong first, and what it saw.
pub type Wrong = (String, String);

/// `exact <verb> [host] <rest>`: the words with `host` after the verb.
pub fn aimed<'w>(host: Option<&'w str>, words: &[&'w str]) -> Vec<&'w str> {
    let (verb, rest) = words.split_first().expect("a verb");
    let host = host.into_iter();
    std::iter::once(*verb)
        .chain(host)
        .chain(rest.iter().copied())
        .collect()
}

pub fn run(app: &Path, name: &str, words: &[&str]) -> Result<Value, Wrong> {
    exact(app, words).map_err(|e| (name.to_string(), e))
}

/// A passing envelope whose checkpoint holds `turns` turns and whose result `ok` accepts;
/// returns the checkpoint.
pub fn passes(
    name: &str,
    e: &Value,
    turns: u64,
    ok: impl Fn(&Value) -> bool,
) -> Result<String, Wrong> {
    let checkpoint = e["result"]["checkpoint"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let counted = exact_session::api::parse_checkpoint(&checkpoint).map(|c| c.0);
    let fine = e["verdict"] == "pass" && counted == Some(turns) && ok(&e["result"]);
    fine.then_some(checkpoint)
        .ok_or_else(|| (name.into(), e.to_string()))
}

/// A refused envelope with the finding `id`, whose result is the checkpoint the session
/// stands at, of `turns` turns.
pub fn refused(name: &str, e: &Value, id: &str, turns: u64) -> Result<(), Wrong> {
    let checkpoint = e["result"]["checkpoint"].as_str().unwrap_or_default();
    let counted = exact_session::api::parse_checkpoint(checkpoint).map(|c| c.0);
    let fine = e["verdict"] != "pass" && e["findings"][0]["id"] == id && counted == Some(turns);
    fine.then_some(())
        .ok_or_else(|| (name.into(), e.to_string()))
}

/// Each released or outstanding request as (ticket, method, url).
pub fn asked(list: &Value) -> Vec<(u64, String, String)> {
    let items = list.as_array().cloned().unwrap_or_default();
    let one = |r: Value| {
        (
            r["ticket"].as_u64().unwrap_or(0),
            r["method"].as_str().unwrap_or("").into(),
            r["url"].as_str().unwrap_or("").into(),
        )
    };
    items.into_iter().map(one).collect()
}

pub fn req(ticket: u64, method: &str, url: &str) -> (u64, String, String) {
    (ticket, method.into(), format!("https://notes.example{url}"))
}

/// The walk on the engine, or on an engine behind the host interface: a token edit is
/// kept and a typed edit replayed.
pub fn walk(app: &Path, host: Option<&str>) -> Result<(), Wrong> {
    edits(app, host, "kept", "replayed")
}

/// Each carrier declares its edit answer, so a changed host fails by name.
pub fn expecting(app: &Path, host: Option<&str>, applied: &str) -> Result<(), Wrong> {
    edits(app, host, applied, applied)
}

/// [`expecting`], with the answers to a token edit and to a typed edit apart.
pub fn edits(app: &Path, host: Option<&str>, applied: &str, typed: &str) -> Result<(), Wrong> {
    run_walk(app, host, (applied, typed), false)
}

/// The resident browser reopens only checkpoints compatible with the saved source.
pub fn kept_web(app: &Path) -> Result<(), Wrong> {
    run_walk(app, Some("web"), ("kept", "kept"), true)
}

fn run_walk(
    app: &Path,
    host: Option<&str>,
    answers: (&str, &str),
    kept_web: bool,
) -> Result<(), Wrong> {
    let commands = Cell::new(0);
    let started = std::time::Instant::now();
    let result = (|| {
        if kept_web {
            steps(app, host, answers, &commands, kept_web, true)?;
            commands.set(commands.get() + 1);
            let name = "start a fresh web journal for the read and typed walk";
            let closed = run(app, name, &["close", "web"])?;
            if closed["result"]["closed"] != json!(["web"]) {
                return Err((name.into(), closed.to_string()));
            }
        }
        steps(app, host, answers, &commands, kept_web, false)
    })();
    eprintln!(
        "{} CLI walk: {} commands, {:.3}s; {result:?}",
        host.unwrap_or("engine"),
        commands.get(),
        started.elapsed().as_secs_f64()
    );
    result
}

fn steps(
    app: &Path,
    host: Option<&str>,
    (applied, typed_answer): (&str, &str),
    commands: &Cell<usize>,
    kept_web: bool,
    web_tokens: bool,
) -> Result<(), Wrong> {
    let at = |name, words: &[&str]| {
        commands.set(commands.get() + 1);
        run(app, name, &aimed(host, words))
    };
    let e = at("open /", &["open", "/"])?;
    passes("open /", &e, 1, |r| {
        r["url"] == "/" && asked(&r["released"]) == [req(1, "GET", "/notes")]
    })?;
    let e = at("requests", &["requests"])?;
    passes("requests", &e, 1, |r| {
        asked(&r["outstanding"]) == [req(1, "GET", "/notes")]
    })?;
    let e = at(
        "answer the list",
        &["answer", "1", "--body", "data/notes.json"],
    )?;
    passes("answer the list", &e, 2, |r| {
        r["released"] == json!([]) && r["url"] == "/"
    })?;
    let e = at("show the list", &["show", "list"])?;
    passes("show the list", &e, 2, |r| {
        r["texts"] == json!(["Groceries", "Ideas"])
    })?;

    let e = at("press a row to cancel", &["press", "row-2"])?;
    passes("press a row to cancel", &e, 3, |r| {
        asked(&r["released"]) == [req(2, "GET", "/notes/2")]
    })?;
    let e = at("Back cancels the detail request", &["back"])?;
    passes("Back cancels the detail request", &e, 4, |r| {
        r["url"] == "/" && r["cancelled"] == json!([2])
    })?;
    if host.is_none() {
        let e = at("why the request Back cancelled", &["why", "2"])?;
        passes("why the request Back cancelled", &e, 4, |r| {
            let text = r["text"].as_str().unwrap_or_default();
            text.contains("cancelled by turn 3") && text.contains("input back")
        })?;
        let e = at("the record of Back", &["record"])?;
        passes("the record of Back", &e, 4, |r| {
            r["turns"][0]["input"] == "back" && r["turns"][0]["cancelled"] == json!([2])
        })?;
    }
    let e = at("nothing outstanding after Back", &["requests"])?;
    passes("nothing outstanding after Back", &e, 4, |r| {
        r["outstanding"] == json!([])
    })?;
    let e = at("open / : the cached list", &["open", "/"])?;
    passes("open / : the cached list", &e, 5, |r| {
        r["url"] == "/" && r["released"] == json!([])
    })?;
    let e = at("the cached list shows", &["show", "list"])?;
    passes("the cached list shows", &e, 5, |r| {
        r["texts"] == json!(["Groceries", "Ideas"])
    })?;

    let e = at("press a row", &["press", "row-2"])?;
    let pressed = passes("press a row", &e, 6, |r| {
        r["url"] == "/notes/2" && asked(&r["released"]) == [req(3, "GET", "/notes/2")]
    })?;
    let title_then = at("the title then", &["show", "title"])?["result"]["texts"].clone();
    let asked_then = asked(&at("the requests then", &["requests"])?["result"]["outstanding"]);
    let e = at(
        "answer the note",
        &["answer", "3", "--body", "data/note-2.json"],
    )?;
    passes("answer the note", &e, 7, |_| true)?;
    let e = at("show the note", &["show", "title"])?;
    passes("show the note", &e, 7, |r| r["texts"] == json!(["Ideas"]))?;
    let field = at("inspect the title field", &["inspect", "title"])?;
    passes("inspect the title field", &field, 7, |r| {
        r["text"].as_str().is_some_and(|s| s.starts_with("input "))
    })?;

    let e = at(
        "type a title",
        &["type", "title", "--text", "Ideas, sorted"],
    )?;
    passes("type a title", &e, 8, |r| r["released"] == json!([]))?;
    let e = at("show the typed title", &["show", "title"])?;
    passes("show the typed title", &e, 8, |r| {
        r["texts"] == json!(["Ideas, sorted"])
    })?;
    let body = r#"{"id":"2","title":"Ideas, sorted"}"#;
    let e = at("press save", &["press", "save"])?;
    let saved = passes("press save", &e, 9, |r| {
        r["released"][0]["body"] == body && asked(&r["released"]) == [req(4, "PATCH", "/notes/2")]
    })?;
    let e = at("requests after the save", &["requests"])?;
    passes("requests after the save", &e, 9, |r| {
        asked(&r["outstanding"]) == [req(4, "PATCH", "/notes/2")]
    })?;

    let error = "The note couldn't be saved.";
    let e = at(
        "a wait that misses",
        &["wait", "error", "--shows", error, "--within", "50"],
    )?;
    refused("a wait that misses", &e, "session.wait-missed", 9)?;
    commands.set(commands.get() + 1);
    let waiter = {
        let app = app.to_path_buf();
        let words = ["wait", "error", "--shows", error, "--within", "20000"];
        let words: Vec<String> = aimed(host, &words).iter().map(|w| w.to_string()).collect();
        std::thread::spawn(move || {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            run(&app, "a wait the failure satisfies", &words)
        })
    };
    let e = at("the save fails", &["answer", "4", "--failed", "offline"])?;
    passes("the save fails", &e, 10, |r| {
        asked(&r["released"]) == [req(5, "GET", "/notes")]
    })?;
    let e = waiter.join().expect("the waiter ran")?;
    passes("a wait the failure satisfies", &e, 10, |r| {
        r["held"] == json!(format!("[{error:?}]"))
    })?;
    let e = at("show the error", &["show", "error"])?;
    passes("show the error", &e, 10, |r| r["texts"] == json!([error]))?;
    let e = at("the draft is kept", &["show", "title"])?;
    passes("the draft is kept", &e, 10, |r| {
        r["texts"] == json!(["Ideas, sorted"])
    })?;

    let e = at("save again", &["press", "save"])?;
    passes("save again", &e, 11, |r| {
        r["released"][0]["body"] == body && asked(&r["released"]) == [req(6, "PATCH", "/notes/2")]
    })?;
    let e = at(
        "the save lands",
        &["answer", "6", "--body", "data/note-2-saved.json"],
    )?;
    passes("the save lands", &e, 12, |r| {
        asked(&r["released"]) == [req(7, "GET", "/notes")] && r["cancelled"] == json!([5])
    })?;
    let e = at("the error is gone", &["show", "error"])?;
    refused("the error is gone", &e, "session.no-target", 12)?;
    let e = at("the list asked again", &["requests"])?;
    let pending = passes("the list asked again", &e, 12, |r| {
        asked(&r["outstanding"]) == [req(7, "GET", "/notes")]
    })?;
    match host {
        Some(host) if web_tokens => {
            return host_tokens(app, host, &pending, applied, commands, kept_web);
        }
        Some(host) if !kept_web => host_tokens(app, host, &pending, applied, commands, kept_web)?,
        _ => {}
    }

    let e = at("back", &["back"])?;
    passes("back", &e, 13, |r| {
        r["url"] == "/" && r["cancelled"] == json!([])
    })?;
    let e = at("inspect a title", &["inspect", "title-1"])?;
    let before = passes("inspect a title", &e, 13, |r| {
        let tokens = json!([{ "property": "text_color", "token": "note.ink" }]);
        r["file"] == "app.contract"
            && r["text"] == r#"text n.title color="note.ink" testId=`title-${formatId(n.id)}`"#
            && r["tokens"] == tokens
    })?;
    lookups(&e, &field["result"]["place"], &at)?;
    if host.is_none() {
        tokens(app, &before, commands)?;
    }

    let e = at("reopen", &["reopen", &pressed])?;
    passes("reopen", &e, 6, |r| {
        r["checkpoint"] == pressed && r["url"] == "/notes/2"
    })?;
    let e = at("the title as it was", &["show", "title"])?;
    passes("the title as it was", &e, 6, |r| r["texts"] == title_then)?;
    let e = at("the requests as they were", &["requests"])?;
    passes("the requests as they were", &e, 6, |r| {
        asked(&r["outstanding"]) == asked_then
    })?;
    let e = at("a later checkpoint is gone", &["reopen", &saved])?;
    refused(
        "a later checkpoint is gone",
        &e,
        "session.unknown-checkpoint",
        6,
    )?;
    let e = at("a URL no route matches", &["open", "/nowhere"])?;
    passes("a URL no route matches", &e, 7, |r| r["url"] == "/nowhere")?;
    let e = at("the not-found page", &["show", "not-found"])?;
    passes("the not-found page", &e, 7, |r| {
        r["texts"] == json!(["Page not found", "There is no page at /nowhere.", "Home"])
    })?;
    typed(app, host, typed_answer, commands, kept_web)?;
    let e = at("Back from not-found", &["back"])?;
    let turns = if kept_web { 10 } else { 8 };
    passes("Back from not-found", &e, turns, |r| r["url"] == "/notes/2")?;
    Ok(())
}

/// `lookup` is `inspect`'s inverse: the inspected title's place answers the node inspected
/// and its sibling row's, each under its rows' keys, outermost first, on every host; a place
/// that is no declaration is refused; one whose node is not mounted answers none.
type Lookup<'a> = dyn Fn(&'static str, &[&str]) -> Result<Value, Wrong> + 'a;

fn lookups(inspected: &Value, field: &Value, at: &Lookup<'_>) -> Result<(), Wrong> {
    let p = &inspected["result"]["place"];
    let place = format!("app.contract:{}:{}", p["line"], p["col"]);
    let e = at("lookup the title's place", &["lookup", &place])?;
    passes("lookup the title's place", &e, 13, |r| {
        let nodes = r["nodes"].as_array().cloned().unwrap_or_default();
        let ids: Vec<_> = nodes.iter().map(|n| n["test_id"].clone()).collect();
        let keys: Vec<_> = nodes.iter().map(|n| n["keys"].clone()).collect();
        let keyed = keys == [json!(["0", "1"]), json!(["0", "2"])];
        ids == [json!("title-1"), json!("title-2")] && keyed && r["declaration"] == *p
    })?;
    let e = at("lookup no declaration", &["lookup", "app.contract:1:1"])?;
    refused("lookup no declaration", &e, "session.no-target", 13)?;
    let place = format!("app.contract:{}", field["line"]);
    let e = at("lookup what is not mounted", &["lookup", &place])?;
    passes("lookup what is not mounted", &e, 13, |r| {
        r["nodes"] == json!([]) && r["declaration"] == *field
    })
    .map(drop)
}

/// A token edit a host refused by name, as one that states it refuses `set-token` does:
/// the file and the host's checkpoint stay where they were.
fn refused_by_name(e: &Value, host: &str, before: &str, kept: bool) -> bool {
    let finding = &e["findings"][0];
    e["verdict"] != "pass"
        && finding["id"] == "cli.host-unsupported"
        && finding["host_fact"]["host"] == host
        && e["result"]["checkpoint"] == before
        && kept
}

/// A token edit aimed at a host is an event of that host's journal: it moves the host's
/// checkpoint, and the host states whether it kept or replayed its app's state. The
/// design file changes once per accepted edit. Web replay refuses a checkpoint before a
/// saved edit, and a refused edit writes nothing. The inverse restores the file. A host that states it
/// refuses `set-token` refuses the first edit by name, and the walk goes on.
fn host_tokens(
    app: &Path,
    host: &str,
    before: &str,
    applied: &str,
    commands: &Cell<usize>,
    kept_web: bool,
) -> Result<(), Wrong> {
    let at = |name: &str, words: &[&str]| {
        commands.set(commands.get() + 1);
        run(app, name, &aimed(Some(host), words))
    };
    let design = || std::fs::read(app.join("app.forma")).unwrap_or_default();
    let file =
        |name: &str, holds: bool| holds.then_some(()).ok_or((name.into(), "app.forma".into()));
    let (opened, line) = (design(), |v| format!("  note.ink = {v}  scheme=fixed"));
    let (old, new) = (line("#1d4ed8"), line("#b91c1c"));
    let set = |name, value| at(name, &["set-token", "note.ink", "--value", value]);
    let list = at("the list before the edit", &["show", "list"])?;
    if host == "ios" {
        refused(
            "the covered list before the edit",
            &list,
            "session.refused",
            12,
        )?;
    }
    let shown = list["result"]["texts"].clone();
    let draft = at("the draft before the edit", &["show", "title"])?["result"]["texts"].clone();
    let outstanding = at("the requests before the edit", &["requests"])?;
    let requests = outstanding["result"]["outstanding"].clone();
    let url = json!("/notes/2");
    let name = "the colour before the edit";
    let e = at(name, &STYLE)?;
    if refused_by_name(&e, host, before, true) {
        let name = "set the token on the host: refused by name, as the style read was";
        let e = set(name, "#b91c1c")?;
        let refused = refused_by_name(&e, host, before, design() == opened);
        return refused.then_some(()).ok_or((name.into(), e.to_string()));
    }
    colour(name, &e, 12, before, INK)?;
    let name = "set the token on the host: its checkpoint moves";
    let e = set(name, "#b91c1c")?;
    let after = passes(name, &e, 13, |r| {
        r["checkpoint"] != before && r["diff"] == json!([format!("-{old}"), format!("+{new}")])
    })?;
    let answer_name = format!("{host} token edit answers {applied}");
    (e["result"]["applied"] == applied)
        .then_some(())
        .ok_or((answer_name, e.to_string()))?;
    eprintln!("{host} token edit: {}", e["result"]["applied"]);
    let edited = design();
    file("the host's edit is in the file", edited != opened)?;
    let e = at("the list as it was", &["show", "list"])?;
    if host == "ios" {
        refused("the covered list after the edit", &e, "session.refused", 13)?;
    } else {
        passes("the list as it was", &e, 13, |r| r["texts"] == shown)?;
    }
    let name = "the token edit keeps the typed draft";
    passes(name, &at(name, &["show", "title"])?, 13, |r| {
        r["texts"] == draft
    })?;
    let name = "the token edit keeps the requests";
    let e = at(name, &["requests"])?;
    let listed = e["result"]["outstanding"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    // The CLI exposes tickets, not the replacement capabilities held by the session.
    let comparable = |mut work: Value| {
        if applied == "replayed" {
            for request in work.as_array_mut().into_iter().flatten() {
                request.as_object_mut().unwrap().remove("ticket");
            }
        }
        work
    };
    passes(name, &e, 13, |r| {
        comparable(r["outstanding"].clone()) == comparable(requests.clone())
    })?;
    let name = "the colour after the edit";
    colour(name, &at(name, &STYLE)?, 13, &after, EDITED)?;
    let mut settled = after.clone();
    for (i, request) in listed.iter().enumerate() {
        let ticket = request["ticket"].as_u64().unwrap().to_string();
        let ticket = if applied == "kept" {
            requests[i]["ticket"].as_u64().unwrap().to_string()
        } else {
            ticket
        };
        let name = "answer the request listed after the token edit";
        let e = at(name, &["answer", &ticket, "--body", "data/notes.json"])?;
        settled = passes(name, &e, 14 + i as u64, |r| r["url"] == url)?;
    }
    let turns = 13 + listed.len() as u64;
    let name = "an unknown token on the host";
    let words = ["set-token", "note.nowhere", "--value", "#000000"];
    let e = at(name, &words)?;
    refused(name, &e, "session.refused", turns)?;
    let kept = e["result"]["checkpoint"] == settled;
    kept.then_some(())
        .ok_or((name.to_string(), e.to_string()))?;
    file("a refused edit writes nothing", design() == edited)?;
    let name = "a refused edit leaves the colour";
    colour(name, &at(name, &STYLE)?, turns, &settled, EDITED)?;
    let e = set("set it back on the host", "#1d4ed8")?;
    let back = passes("set it back on the host", &e, turns + 1, |r| {
        r["applied"] == applied && r["diff"] == json!([format!("-{new}"), format!("+{old}")])
    })?;
    let name = "the colour set back";
    colour(name, &at(name, &STYLE)?, turns + 1, &back, INK)?;
    file(
        "set it back on the host: the file restored",
        design() == opened,
    )?;
    if kept_web {
        refuses_saved_source(&at, &after, &back, turns + 1, "app.forma")?;
        refuses_saved_source(&at, before, &back, turns + 1, "app.forma")?;
        file(
            "refused token replay preserves the saved design",
            design() == opened,
        )?;
        colour(
            "refused token replay keeps the colour",
            &at("colour", &STYLE)?,
            turns + 1,
            &back,
            INK,
        )?;
        let name = "reopen the host at the current token checkpoint";
        let replayed = at(name, &["reopen", &back])?;
        passes(name, &replayed, turns + 1, |r| r["checkpoint"] == back)?;
        return colour(
            "the replayed colour",
            &at("colour", &STYLE)?,
            turns + 1,
            &back,
            INK,
        );
    }
    let e = at("reopen the host after the first edit", &["reopen", &after])?;
    passes("reopen the host after the first edit", &e, 13, |r| {
        r["checkpoint"] == after
    })?;
    let once = "the replayed edit reaches the host alone: the file is as last written";
    file(once, design() == opened)?;
    let name = "the replayed edit is presented";
    colour(name, &at(name, &STYLE)?, 13, &after, EDITED)?;
    let e = at("reopen the host before the edits", &["reopen", before])?;
    passes("reopen the host before the edits", &e, 12, |r| {
        r["checkpoint"] == before
    })?;
    let name = "reopen the host before the edits: the colour as launched";
    colour(name, &at(name, &STYLE)?, 12, before, INK)
}

fn refuses_saved_source(
    at: &impl Fn(&str, &[&str]) -> Result<Value, Wrong>,
    older: &str,
    current: &str,
    turns: u64,
    file: &str,
) -> Result<(), Wrong> {
    let name = "reopening across a saved edit names its source";
    let e = at(name, &["reopen", older])?;
    refused(name, &e, "session.not-reproduced", turns)?;
    (e["result"]["checkpoint"] == current
        && e["findings"][0]["message"]
            .as_str()
            .is_some_and(|message| message.contains(file)))
    .then_some(())
    .ok_or((name.into(), e.to_string()))
}

/// A typed edit (LLP 1172.025 A2a) on the not-found page, whose column authors `gap=8`. The
/// edit is refused before any host is asked for a value of the wrong type, a test id no
/// element writes and an app that would not compile, and a refusal writes nothing and moves
/// no checkpoint. An accepted edit prints one diff, the one the source took, and that diff
/// applied to a clean copy gives the same bytes; `style` reads the gap where it is presented;
/// `record` shows the edit on the engine. A second edit and its reopen replay both in order;
/// the inverse restores the source byte for byte; reopens before and between the edits
/// present each value again. On the engine each edit moves the checkpoint between turns; on
/// a host it is one journal event, and its replay writes nothing. A host that states it
/// refuses `set-style` refuses the first edit by name, and the walk goes on.
fn typed(
    app: &Path,
    host: Option<&str>,
    applied: &str,
    commands: &Cell<usize>,
    kept_web: bool,
) -> Result<(), Wrong> {
    let at = |name: &str, words: &[&str]| {
        commands.set(commands.get() + 1);
        run(app, name, &aimed(host, words))
    };
    let source = || std::fs::read_to_string(app.join("app.contract")).unwrap_or_default();
    let file = |name: &str, holds: bool| {
        holds
            .then_some(())
            .ok_or((name.into(), "app.contract".into()))
    };
    let set = |name, value| {
        at(
            name,
            &[
                "set-style",
                "not-found",
                "--property",
                "gap",
                "--value",
                value,
            ],
        )
    };
    let gap = |name: &str, turns, checkpoint: &str, want: &str| {
        let e = at(name, &["style", "not-found", "--property", "row_gap"])?;
        passes(name, &e, turns, |r| {
            r["checkpoint"] == checkpoint && r["value"] == want
        })
        .map(drop)
    };
    let (opened, step) = (source(), u64::from(host.is_some()));
    let name = "a value of the wrong type is refused before any host is asked";
    let e = set(name, "red")?;
    let before = at("the checkpoint before the edits", &["requests"])?["result"]["checkpoint"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    if e["findings"][0]["id"] == "cli.host-unsupported" {
        let name = "a host that refuses set-style by name: nothing written, nothing moved";
        let host = host.unwrap_or_default();
        let fine = refused_by_name(&e, host, &before, source() == opened);
        eprintln!("{host} refuses set-style by name");
        return fine.then_some(()).ok_or((name.into(), e.to_string()));
    }
    refused(name, &e, "session.refused", 7)?;
    let unmoved = |name: &str, e: &Value| {
        let fine = e["result"]["checkpoint"] == before.as_str() && source() == opened;
        fine.then_some(()).ok_or((name.to_string(), e.to_string()))
    };
    unmoved(name, &e)?;
    let name = "a test id no element writes is refused";
    let e = at(
        name,
        &["set-style", "nowhere", "--property", "gap", "--value", "16"],
    )?;
    refused(name, &e, "session.no-target", 7)?;
    unmoved(name, &e)?;
    let name = "an edit whose app would not compile is refused";
    let e = set(name, "-4")?;
    refused(name, &e, "session.refused", 7)?;
    unmoved(name, &e)?;
    gap("the gap before the edit", 7, &before, "8px")?;

    let name = "set the gap: one diff, the source's one write";
    let e = set(name, "16")?;
    let line =
        |v: &str| format!("    column position=\"absolute\" inset=0 gap={v} testId=\"not-found\":");
    let diff = |a: &str, b: &str| json!([format!("-{}", line(a)), format!("+{}", line(b))]);
    let first = passes(name, &e, 7 + step, |r| {
        r["checkpoint"] != before.as_str()
            && r["diff"] == diff("8", "16")
            && r["applied"] == applied
    })?;
    let edited = source();
    let clean = opened.replacen(&line("8"), &line("16"), 1);
    file(
        "the diff applied to a clean copy gives the same bytes",
        edited == clean && edited != opened,
    )?;
    gap("the gap presented after the edit", 7 + step, &first, "16px")?;
    if host.is_none() {
        let name = "the record shows the edit as an event";
        let e = at(name, &["record"])?;
        passes(name, &e, 7, |r| {
            let text = r["text"].as_str().unwrap_or_default();
            r["turns"][0]["input"]["style"]["value"] == "16"
                && text.contains("input edit not-found gap 16")
        })?;
    }
    // On the engine a second edit and its reopen replay both in order; a host's replay of
    // its journal is the conformance check's.
    let last = match host {
        Some(_) => "16",
        None => {
            let name = "a second edit";
            let e = set(name, "12")?;
            let second = passes(name, &e, 7, |r| r["diff"] == diff("16", "12"))?;
            let twice = source();
            let name = "reopen after the second edit replays both in order";
            let e = at(name, &["reopen", &second])?;
            passes(name, &e, 7, |r| r["checkpoint"] == second)?;
            let as_written = "reopen after the second edit: the source as written";
            file(as_written, source() == twice)?;
            gap("the gap after both edits replayed", 7, &second, "12px")?;
            "12"
        }
    };
    let name = "the inverse edit";
    let e = set(name, "8")?;
    let back = passes(name, &e, 7 + 2 * step, |r| r["diff"] == diff(last, "8"))?;
    file(
        "the inverse restores the source byte for byte",
        source() == opened,
    )?;
    gap("the gap set back", 7 + 2 * step, &back, "8px")?;
    if kept_web {
        refuses_saved_source(&at, &first, &back, 7 + 2 * step, "app.contract")?;
        refuses_saved_source(&at, &before, &back, 7 + 2 * step, "app.contract")?;
        file(
            "refused typed replay preserves the saved source",
            source() == opened,
        )?;
        gap(
            "refused typed replay keeps the gap",
            7 + 2 * step,
            &back,
            "8px",
        )?;
        let name = "reopen the host at the current typed checkpoint";
        let replayed = at(name, &["reopen", &back])?;
        passes(name, &replayed, 7 + 2 * step, |r| r["checkpoint"] == back)?;
        return gap("the replayed gap", 7 + 2 * step, &back, "8px");
    }
    let name = "reopen after the first edit";
    let e = at(name, &["reopen", &first])?;
    passes(name, &e, 7 + step, |r| r["checkpoint"] == first)?;
    let replayed = match host {
        None => "reopen on the engine: the source as the first edit left it",
        Some(_) => "reopen on a host: the replayed edit reaches the host alone",
    };
    file(
        replayed,
        source()
            == if host.is_none() {
                edited.clone()
            } else {
                opened.clone()
            },
    )?;
    gap("the first edit presented again", 7 + step, &first, "16px")?;
    let name = "reopen before the edits";
    let e = at(name, &["reopen", &before])?;
    passes(name, &e, 7, |r| r["checkpoint"] == before.as_str())?;
    file(
        "reopen before the edits: the source as opened",
        source() == opened,
    )?;
    gap("the gap as opened", 7, &before, "8px")
}

/// `exact style <test-id> --property text_color` on `title-1`, after the verb's host.
const STYLE: [&str; 4] = ["style", "title-1", "--property", "text_color"];

/// A style read that presents `want` and leaves the checkpoint at `at`, of `turns` turns.
fn colour(name: &str, e: &Value, turns: u64, at: &str, want: &str) -> Result<(), Wrong> {
    passes(name, e, turns, |r| {
        r["checkpoint"] == at && r["value"] == want && r["property"] == "text_color"
    })
    .map(drop)
}

/// `exact close` ends the session: it names each host it closed, `hosts` in order, and then
/// the engine; the session's socket and directory `dir` are gone; and a verb after it is
/// refused by name with its fix.
pub fn close(app: &Path, dir: &Path, hosts: &[&str]) -> Result<(), Wrong> {
    let e = run(app, "close", &["close"])?;
    let closed: Vec<&str> = hosts.iter().copied().chain(["engine"]).collect();
    let r = &e["result"];
    let fine = e["verdict"] == "pass" && r["session"] == "closed" && r["closed"] == json!(closed);
    fine.then_some(())
        .ok_or(("close".to_string(), e.to_string()))?;
    let name = "close removes the session's socket and directory";
    let gone = !dir.exists();
    gone.then_some(())
        .ok_or((name.to_string(), dir.display().to_string()))?;
    let name = "a verb after close is refused by name";
    let e = run(app, name, &["show", "list"])?;
    let f = &e["findings"][0];
    let fix = f["fixes"][0]["action"]["argv"] == json!(["exact", "open", "/"]);
    let fine = e["verdict"] != "pass" && f["id"] == "session.not-running" && fix;
    fine.then_some(()).ok_or((name.to_string(), e.to_string()))
}

/// A token edit is an event of the checkpoint: it moves it, and a reopen rebuilds the app
/// each checkpoint names. Two edits, the second the first's inverse, restore the file.
fn tokens(app: &Path, before: &str, commands: &Cell<usize>) -> Result<(), Wrong> {
    let at = |name, words: &[&str]| {
        commands.set(commands.get() + 1);
        run(app, name, words)
    };
    let design = || std::fs::read(app.join("app.forma")).unwrap_or_default();
    let file =
        |name: &str, holds: bool| holds.then_some(()).ok_or((name.into(), "app.forma".into()));
    let (opened, line) = (design(), |v| format!("  note.ink = {v}  scheme=fixed"));
    let (old, new) = (line("#1d4ed8"), line("#b91c1c"));
    let set = |name, value| at(name, &["set-token", "note.ink", "--value", value]);
    let name = "the colour before the edit";
    colour(name, &at(name, &STYLE)?, 13, before, INK)?;
    let e = set("set the token: the checkpoint moves", "#b91c1c")?;
    let after = passes("set the token: the checkpoint moves", &e, 13, |r| {
        r["checkpoint"] != before && r["diff"] == json!([format!("-{old}"), format!("+{new}")])
    })?;
    let name = "engine token edit answers without an applied field";
    e["result"]
        .get("applied")
        .is_none()
        .then_some(())
        .ok_or((name.into(), e.to_string()))?;
    eprintln!("engine token edit: no applied field");
    let edited = design();
    file("the edit is in the file", edited != opened)?;
    let name = "the colour after the edit";
    colour(name, &at(name, &STYLE)?, 13, &after, EDITED)?;
    let e = at("reopen after the edit", &["reopen", &after])?;
    passes("reopen after the edit", &e, 13, |r| {
        r["checkpoint"] == after
    })?;
    file("reopen after the edit: the edited app", design() == edited)?;
    let name = "reopen after the edit: the edited colour";
    colour(name, &at(name, &STYLE)?, 13, &after, EDITED)?;
    let e = at("reopen before the edit", &["reopen", before])?;
    passes("reopen before the edit", &e, 13, |r| {
        r["checkpoint"] == before
    })?;
    file(
        "reopen before the edit: the app as it was",
        design() == opened,
    )?;
    let name = "reopen before the edit: the colour as it was";
    colour(name, &at(name, &STYLE)?, 13, before, INK)?;
    let e = set("set the token again", "#b91c1c")?;
    passes("set the token again", &e, 13, |r| r["checkpoint"] == after)?;
    let e = set("set it back", "#1d4ed8")?;
    let back = passes("set it back", &e, 13, |r| {
        r["checkpoint"] != after && r["diff"] == json!([format!("-{new}"), format!("+{old}")])
    })?;
    let name = "the colour set back";
    colour(name, &at(name, &STYLE)?, 13, &back, INK)?;
    file(
        "set it back: the file restored byte for byte",
        design() == opened,
    )
}
