//! The URL entry. The app opening its own URL qualifies it: the system routes that open to
//! `scene(_:openURLContexts:)` as it routes an outside one. An outside open from `simctl` waits
//! for a person to confirm it, so those cases are recorded as a platform limit.
use super::{check, named, Check as Result};
use exact_apple_tool::{
    build::Product,
    root,
    simulator::{Seen, Simulator},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

const ROOT: &str = "exact3:///";
const UNKNOWN: &str = "exact3:///missing";

fn shows_hello(handled: &Value, _: &[String], _: &str) -> Result<()> {
    let session = &handled["sessions"][0];
    check(
        session["refusal"] == "",
        &format!("a refusal remains: {}", session["refusal"]),
    )?;
    check(
        session["label"] == "Hello world",
        "hello's label is not present",
    )
}

fn refuses_by_name(handled: &Value, refusals: &[String], url: &str) -> Result<()> {
    let refusal = handled["sessions"][0]["refusal"].as_str().unwrap_or("");
    check(
        refusal.contains(url) && refusal.contains("open exact3:///"),
        &format!("the screen's refusal does not name {url}: {refusal:?}"),
    )?;
    check(
        refusals.iter().any(|line| line.contains(url)),
        &format!("no logged refusal names {url}"),
    )
}

type Expect = fn(&Value, &[String], &str) -> Result<()>;

/// The app's events from one launch, in order; a refusal line is the event `refusalLine`.
struct Trace(Vec<Value>);

impl Trace {
    /// The first event at or after `from` that `matches`, or a refusal that names `what`.
    fn find(&self, from: usize, what: &str, matches: impl Fn(&Value) -> bool) -> Result<usize> {
        self.0[from..]
            .iter()
            .position(matches)
            .map(|i| from + i)
            .ok_or_else(|| format!("the app logged no {what}"))
    }

    fn refusals(&self, from: usize, to: usize) -> Vec<String> {
        self.0[from..to]
            .iter()
            .filter(|e| e["event"] == "refusalLine")
            .filter_map(|e| e["line"].as_str().map(String::from))
            .collect()
    }
}

fn is(event: &Value, kind: &str, key: &str, value: &str) -> bool {
    event["event"] == kind && event[key] == value
}

/// Launches hello with `arguments` and collects its events until `done` holds of them.
/// The system's confirmation alert ends the wait as a failure: these opens must not need it.
fn observe(
    device: &mut Simulator,
    hello: &Product,
    arguments: &[&str],
    waiting_for: &str,
    done: impl Fn(&[Value]) -> bool,
) -> Result<(Trace, i32)> {
    let events = device.events()?;
    let launched = device.start(hello, arguments)?;
    let until = Instant::now() + Duration::from_secs(20);
    let mut trace = Vec::new();
    let result = (|| {
        while !done(&trace) {
            match events.next(until, waiting_for)? {
                Seen::SystemAlert(alert) if alert.contains("Open in") => {
                    return Err(format!("the system asked a person to confirm: {alert}"))
                }
                Seen::SystemAlert(_) => {}
                Seen::Refusal(line) => trace.push(json!({"event": "refusalLine", "line": line})),
                Seen::App(event, pid) => {
                    check(
                        pid == launched,
                        &format!("PID {pid} logged {event}; this case launched PID {launched}"),
                    )?;
                    trace.push(event);
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        // Stops the launched app and dismisses any alert, so the next case starts clean.
        device.restart()?;
        return Err(format!("{error}; logged before it: {}", json!(trace)));
    }
    Ok((Trace(trace), launched))
}

/// Keeps the case's events and screen as evidence, then stops the app.
fn finish(device: &mut Simulator, name: &str, trace: &Trace, pid: i32) -> Result<PathBuf> {
    let path = root().join(format!("target/skelios/evidence/{name}.events.json"));
    fs::write(&path, serde_json::to_vec_pretty(&trace.0).unwrap()).map_err(|e| e.to_string())?;
    let screenshot = device.screenshot(&format!("{name}.png"))?;
    device.stop(pid)?;
    Ok(screenshot)
}

/// The running app at `start` opens `url` itself. The URL must arrive through
/// `scene(_:openURLContexts:)` after the app sent it, and its handling must follow that entry.
fn self_open(
    device: &mut Simulator,
    hello: &Product,
    name: &str,
    start: &str,
    first: Expect,
    url: &str,
    then: Expect,
) -> Result<PathBuf> {
    let arguments = ["--url", start, "--open-own-url", url];
    let waiting_for = format!("openURLContexts entry, handling and open result for {url}");
    let (trace, pid) = observe(device, hello, &arguments, &waiting_for, |t| {
        let entered = t.iter().position(|e| is(e, "entry", "url", url));
        entered.is_some_and(|i| t[i..].iter().any(|e| is(e, "handled", "location", url)))
            && t.iter().any(|e| is(e, "ownURLOpened", "url", url))
    })?;
    let result = (|| {
        let launched = trace.find(0, &format!("handling of {start}"), |e| {
            is(e, "handled", "location", start)
        })?;
        first(&trace.0[launched], &trace.refusals(0, launched), start)?;
        let sent = trace.find(launched, &format!("open of its own URL {url}"), |e| {
            is(e, "openOwnURL", "url", url)
        })?;
        let entry = trace.find(sent, &format!("entry for {url}"), |e| {
            is(e, "entry", "url", url)
        })?;
        let event = &trace.0[entry];
        check(
            event["via"] == "openURLContexts" && event["connected"] == true,
            &format!(
                "{url} entered by {}, not scene(_:openURLContexts:) on the connected scene",
                event
            ),
        )?;
        let handled = trace.find(entry, &format!("handling of {url}"), |e| {
            is(e, "handled", "location", url)
        })?;
        then(&trace.0[handled], &trace.refusals(entry, handled + 1), url)?;
        let opened = trace.find(0, "open result", |e| is(e, "ownURLOpened", "url", url))?;
        check(
            trace.0[opened]["opened"] == true,
            &format!("the system reported it did not open {url}"),
        )
    })();
    let screenshot = finish(device, name, &trace, pid)?;
    result.map(|_| screenshot)
}

/// The app is launched with `location` as its launch argument.
fn cold(
    device: &mut Simulator,
    hello: &Product,
    name: &str,
    location: &str,
    expect: Expect,
) -> Result<PathBuf> {
    let waiting_for = format!("willConnectTo entry and handling of {location}");
    let (trace, pid) = observe(device, hello, &["--url", location], &waiting_for, |t| {
        t.iter().any(|e| is(e, "handled", "location", location))
    })?;
    let result = (|| {
        let entry = trace.find(0, "entry", |e| e["event"] == "entry")?;
        check(
            trace.0[entry]["via"] == "willConnectTo",
            &format!("the launch entered by {}", trace.0[entry]),
        )?;
        let handled = trace.find(entry, &format!("handling of {location}"), |e| {
            is(e, "handled", "location", location)
        })?;
        expect(&trace.0[handled], &trace.refusals(0, handled + 1), location)
    })();
    let screenshot = finish(device, name, &trace, pid)?;
    result.map(|_| screenshot)
}

/// The four checks that qualify the URL entry, each waiting on its logged events.
pub fn qualifying(device: &mut Simulator, hello: &Product, cases: &mut Vec<Value>) {
    let mut case = |name: &str, result: Result<PathBuf>| {
        let result = result.map(|_| ());
        named(name, result, cases);
    };
    let name = "running_refusal_then_self_opened_root_shows_hello";
    case(
        name,
        self_open(
            device,
            hello,
            name,
            UNKNOWN,
            refuses_by_name,
            ROOT,
            shows_hello,
        ),
    );
    let name = "running_root_then_self_opened_unknown_is_refused_by_name";
    case(
        name,
        self_open(
            device,
            hello,
            name,
            ROOT,
            shows_hello,
            UNKNOWN,
            refuses_by_name,
        ),
    );
    let name = "cold_launch_with_root_location_shows_hello";
    case(name, cold(device, hello, name, ROOT, shows_hello));
    let name = "cold_launch_with_unknown_location_is_refused_by_name";
    case(name, cold(device, hello, name, UNKNOWN, refuses_by_name));
}

/// What followed an outside open: the app's own entry and handling, or the system's confirmation.
enum Delivery {
    Handled {
        handled: Value,
        pid: i32,
        refusals: Vec<String>,
    },
    Confirmation(String),
}

/// Opens a URL from `simctl` and waits for the app's entry through `via` and its handling.
fn deliver(device: &mut Simulator, url: &str, via: &str) -> Result<Delivery> {
    let events = device.events()?;
    device.open_url(url)?;
    let until = Instant::now() + Duration::from_secs(20);
    let waiting_for = format!("{via} entry and handled event for {url}, or the system's alert");
    let (mut entered, mut refusals) = (false, Vec::new());
    loop {
        match events.next(until, &waiting_for)? {
            Seen::SystemAlert(alert) if alert.contains("Open in") => {
                return Ok(Delivery::Confirmation(alert))
            }
            Seen::SystemAlert(_) => {}
            Seen::Refusal(line) => refusals.push(line),
            Seen::App(event, pid) => {
                device.adopt(pid);
                if event["event"] == "entry" && event["via"] == via && event["url"] == url {
                    entered = true;
                } else if event["event"] == "handled" && event["location"] == url {
                    check(entered, &format!("{url} was handled without a {via} entry"))?;
                    return Ok(Delivery::Handled {
                        handled: event,
                        pid,
                        refusals,
                    });
                }
            }
        }
    }
}

/// One outside open. `before` launches the app first with these arguments; `None` opens it cold.
/// The confirmation is recorded in `limits`; a delivery is recorded there as a platform change,
/// and its handling is then checked like any case.
fn outside_open(
    device: &mut Simulator,
    hello: &Product,
    name: &str,
    before: Option<&[&str]>,
    url: &str,
    expect: Expect,
    limits: &mut Vec<Value>,
) -> Result<()> {
    if let Some(arguments) = before {
        let (tree, pid) = device.launch(hello, &format!("{name}.json"), arguments)?;
        let refusal = tree["sessions"][0]["refusal"] != "";
        if refusal != arguments.contains(&"--url") {
            device.stop(pid)?;
            return Err(format!(
                "the app did not start as the case requires: {tree}"
            ));
        }
    }
    let via = if before.is_some() {
        "openURLContexts"
    } else {
        "willConnectTo"
    };
    let delivery = deliver(device, url, via);
    let limit = format!("{name}_blocked_by_system_open_confirmation");
    match delivery {
        Ok(Delivery::Confirmation(alert)) => {
            let screenshot = device.screenshot(&format!("{limit}.png"))?;
            // A reboot dismisses the alert so that the next case starts without it.
            device.restart()?;
            eprintln!("{limit}: recorded platform limit; SpringBoard logged: {alert}");
            limits.push(json!({"name": limit, "url": url, "observed": "confirmation",
                "alert": alert, "screenshot": screenshot.strip_prefix(root()).unwrap_or(&screenshot)}));
            Ok(())
        }
        Ok(Delivery::Handled {
            handled,
            pid,
            refusals,
        }) => {
            let screenshot = device.screenshot(&format!("{name}.png"))?;
            device.stop(pid)?;
            let result = expect(&handled, &refusals, url);
            eprintln!("{limit}: platform change: simctl delivered {url} without a confirmation");
            limits.push(json!({"name": limit, "url": url, "observed": "delivered",
                "platformChanged": true, "handledAsExpected": result.is_ok(),
                "screenshot": screenshot.strip_prefix(root()).unwrap_or(&screenshot)}));
            result
        }
        Err(error) => {
            device.restart()?;
            Err(error)
        }
    }
}

/// The four `simctl openurl` cases, kept as a recorded platform limit.
pub fn outside_opens(
    device: &mut Simulator,
    hello: &Product,
    cases: &mut Vec<Value>,
) -> Vec<Value> {
    let rows: [(&str, Option<&[&str]>, &str, Expect); 4] = [
        (
            "running_refusal_then_root_url_shows_hello",
            Some(&["--url", UNKNOWN]),
            ROOT,
            shows_hello,
        ),
        (
            "running_root_then_unknown_url_is_refused_by_name",
            Some(&[]),
            UNKNOWN,
            refuses_by_name,
        ),
        (
            "cold_launch_by_root_url_shows_hello",
            None,
            ROOT,
            shows_hello,
        ),
        (
            "cold_launch_by_unknown_url_is_refused_by_name",
            None,
            UNKNOWN,
            refuses_by_name,
        ),
    ];
    let mut limits = Vec::new();
    for (name, before, url, expect) in rows {
        let result = outside_open(device, hello, name, before, url, expect, &mut limits);
        if result.is_err() {
            named(name, result, cases);
        }
    }
    limits
}

#[test]
#[ignore = "exercises SessionView init refusals, open-frame settlement, and transport disposal on a simulator"]
fn session_view_init_refusal_open_frame_and_transport_disposal() -> exact_apple_tool::Result<()> {
    let dir = root()
        .join("target/session-view-probe")
        .join(format!("{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let app_bundle = dir.join("Probe.app");
    fs::create_dir_all(&app_bundle).map_err(|e| e.to_string())?;
    fs::write(dir.join("Scene.h"), exact_scene::C_HEADER).map_err(|e| e.to_string())?;
    fs::write(dir.join("SceneReader.swift"), exact_scene::SWIFT).map_err(|e| e.to_string())?;
    fs::write(app_bundle.join("hello.plan"), b"stub-plan").map_err(|e| e.to_string())?;
    fs::write(app_bundle.join("hello.sites"), b"stub-sites").map_err(|e| e.to_string())?;

    let bridge_h = r#"#pragma once
#include "Session.h"
#include "Carrier.h"
void probe_configure(bool nilSession, bool failSites, bool failInputs);
int probe_free_count(void);
int probe_open_count(void);
int probe_poll_after_free(void);
bool probe_freed_before_close(void);
void probe_mark_transport_closed(void);
void probe_publish(void);
bool probe_install_inputs(void *);
void *probe_create_session(const uint8_t *, size_t, uint64_t, float, float, float);
"#;
    let stubs_c = r#"#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <stdbool.h>
#include "ProbeBridge.h"

static bool g_nil_session = false, g_fail_sites = false, g_fail_inputs = false;
static bool g_session_freed = false, g_transport_closed = false, g_freed_before_close = false;
static int g_free_count = 0, g_open_count = 0, g_poll_after_free = 0;
static char g_error[128] = "";
static ExactSceneHeader g_header = {0};

void probe_configure(bool nilSession, bool failSites, bool failInputs) {
    g_nil_session = nilSession; g_fail_sites = failSites; g_fail_inputs = failInputs;
    g_session_freed = false; g_transport_closed = false; g_freed_before_close = false;
    g_free_count = 0; g_open_count = 0; g_poll_after_free = 0; g_error[0] = '\0';
}
int probe_free_count(void) { return g_free_count; }
int probe_open_count(void) { return g_open_count; }
int probe_poll_after_free(void) { return g_poll_after_free; }
bool probe_freed_before_close(void) { return g_freed_before_close; }
void probe_mark_transport_closed(void) { g_transport_closed = true; }

void *probe_create_session(const uint8_t *b, size_t n, uint64_t id, float w, float h, float f) {
    (void)b; (void)n; (void)id; (void)w; (void)h; (void)f;
    if (g_nil_session) return NULL;
    return calloc(1, 8);
}
bool exact_session_development_sites(void *s, const uint8_t *b, size_t n) {
    (void)s; (void)b; (void)n;
    if (g_fail_sites) { strcpy(g_error, "bad development sites"); return false; }
    return true;
}
bool probe_install_inputs(void *s) {
    (void)s;
    if (g_fail_inputs) { strcpy(g_error, "input install failed"); return false; }
    return true;
}
bool exact_session_open(void *s, const uint8_t *b, size_t n) { (void)s; (void)b; (void)n; g_open_count++; return true; }
bool exact_session_resize(void *s, float w, float h, float f) { (void)s; (void)w; (void)h; (void)f; return true; }
const uint8_t *exact_session_error(void *s, size_t *len) { (void)s; *len = strlen(g_error); return (const uint8_t *)g_error; }
static bool g_publish = false;
void probe_publish(void) { g_publish = true; }
void *exact_session_take(void *s) {
    if (!g_publish) return NULL;
    g_publish = false;
    return s;
}
void exact_session_free(void *s) {
    if (!g_transport_closed) g_freed_before_close = true;
    g_session_freed = true; g_free_count++; free(s);
}
bool exact_session_press(void *s, const ExactSceneTarget *t) { (void)s; (void)t; return true; }
bool exact_session_text(void *s, const ExactSceneTarget *t, const uint8_t *b, size_t n) { (void)s; (void)t; (void)b; (void)n; return true; }
bool exact_session_back(void *s) { (void)s; return true; }
bool exact_session_dismiss_modal(void *s, uint64_t v, uint32_t c) { (void)s; (void)v; (void)c; return true; }
void exact_session_set_webpage_origin(void *s, const uint8_t *b, size_t n) { (void)s; (void)b; (void)n; }
void exact_session_set_dual_screen(void *s, bool d) { (void)s; (void)d; }
int32_t exact_session_set_modal_bounds(void *s, uint32_t g, float w, float h) { (void)s; (void)g; (void)w; (void)h; return 0; }
const uint8_t *exact_session_target_id(void *s, size_t *n) { (void)s; *n = 0; return NULL; }
bool exact_session_sync_auth_fence(void *s) { (void)s; return false; }
uint32_t exact_session_take_window_intent(void *s, const uint8_t **u, size_t *ul, const uint8_t **t, size_t *tl, bool *f, uint64_t *e) { (void)s; if(u)*u=NULL; if(ul)*ul=0; if(t)*t=NULL; if(tl)*tl=0; if(f)*f=false; if(e)*e=0; return 0; }
const uint8_t *exact_session_export_nav(void *s, size_t *n) { (void)s; *n = 0; return NULL; }
bool exact_session_restore_nav(void *s, const uint8_t *b, size_t n) { (void)s; (void)b; (void)n; return false; }
bool exact_session_run(void *s) { (void)s; return true; }
bool exact_session_acknowledge(void *s, const ExactSceneAcknowledgement *a) { (void)s; (void)a; return true; }
bool exact_session_refuse(void *s, const ExactSceneAcknowledgement *a) { (void)s; (void)a; return true; }
const ExactSceneHeader *exact_revision_header(const void *r) { (void)r; return &g_header; }
const void *exact_revision_rows(const void *r, uint32_t a, size_t *c) { (void)r; (void)a; *c = 0; return NULL; }
void exact_revision_release(void *r) { (void)r; }
void *exact_revision_wrong_base(const void *r) { return (void *)r; }
void *exact_snapshot_create(void) { return calloc(1, 8); }
bool exact_snapshot_has_modal(const void *s) { return false; }
bool exact_snapshot_accepts_target(const void *s, uint32_t id, uint32_t generation) { return false; }
void exact_snapshot_scroll_extent(const void *s, uint32_t id, float *w, float *h) {
    *w = 0;
    *h = 0;
}
bool exact_snapshot_apply(void *s, const void *r) { (void)s; (void)r; return true; }
bool exact_snapshot_seed_base(void *s, const void *r) { (void)s; (void)r; return true; }
const uint32_t *exact_snapshot_grid_update(void *s, const void *r, double scale, const uint32_t *dirty, size_t len, size_t *n) {
    (void)s; (void)r; (void)scale; (void)dirty; (void)len; *n = 0; return NULL;
}
ExactPixelRect exact_snapshot_pixel_rect(const void *s, int64_t parent, ExactPixelRect rect) {
    (void)s; (void)parent; return rect;
}
const ExactSceneHeader *exact_snapshot_header(const void *s) { (void)s; return &g_header; }
const ExactSceneNode *exact_snapshot_node(const void *s, uint32_t id) { (void)s; (void)id; return NULL; }
int64_t exact_snapshot_parent(const void *s, uint32_t id) { (void)s; (void)id; return -1; }
const ExactSceneFont *exact_snapshot_font(const void *s, uint32_t id) { (void)s; (void)id; return NULL; }
const uint8_t *exact_snapshot_text(const void *s, uint32_t id, size_t *n) { (void)s; (void)id; *n = 0; return (const uint8_t *)""; }
const uint8_t *exact_snapshot_name(void *s, uint32_t id, size_t *n) { (void)s; (void)id; *n = 0; return (const uint8_t *)""; }
uint32_t exact_snapshot_role(const void *s, uint32_t id) { (void)s; (void)id; return 0; }
bool exact_snapshot_inert(const void *s, uint32_t id) { (void)s; (void)id; return false; }
const uint32_t *exact_snapshot_order(const void *s, size_t *n) { (void)s; *n = 0; return NULL; }
const ExactSceneEntry *exact_snapshot_entries(const void *s, size_t *n) { (void)s; *n = 0; return NULL; }
const uint8_t *exact_snapshot_error(const void *s, size_t *n) { (void)s; *n = 0; return (const uint8_t *)""; }
void exact_snapshot_free(void *s) { free(s); }
const uint32_t *exact_snapshot_all(const void *s, size_t *n) { (void)s; *n = 0; return NULL; }
int64_t exact_snapshot_place(const void *s, uint32_t id) { (void)s; (void)id; return -1; }
const uint32_t *exact_snapshot_children(const void *s, uint32_t id, size_t *n) { (void)s; (void)id; *n = 0; return NULL; }
const void *exact_snapshot_row(const void *s, uint32_t t, uint64_t k) { (void)s; (void)t; (void)k; return NULL; }
void exact_carrier_poll(void *s, void *ctx, void (*start)(void *, void *), void (*abort_fn)(void *, uint64_t)) {
    (void)s; (void)ctx; (void)start; (void)abort_fn;
    if (g_session_freed) g_poll_after_free++;
}
void exact_carrier_release(void *r) { (void)r; }
uint64_t exact_carrier_ticket(const void *r) { (void)r; return 0; }
size_t exact_carrier_body_ceiling(void) { return 1048576; }
const uint8_t *exact_carrier_url(const void *r, size_t *n) { (void)r; *n = 0; return (const uint8_t *)""; }
const uint8_t *exact_carrier_method(const void *r, size_t *n) { (void)r; *n = 3; return (const uint8_t *)"GET"; }
const uint8_t *exact_carrier_request_body(const void *r, size_t *n) { (void)r; *n = 0; return NULL; }
size_t exact_carrier_header_count(const void *r) { (void)r; return 0; }
const uint8_t *exact_carrier_header_name(const void *r, size_t i, size_t *n) { (void)r; (void)i; *n = 0; return NULL; }
const uint8_t *exact_carrier_header_value(const void *r, size_t i, size_t *n) { (void)r; (void)i; *n = 0; return NULL; }
void *exact_carrier_response(uint16_t status) { (void)status; return calloc(1, 4); }
void exact_carrier_header(void *r, const char *n, const char *v) { (void)r; (void)n; (void)v; }
void exact_carrier_body(void *r, const uint8_t *b, size_t n) { (void)r; (void)b; (void)n; }
void *exact_carrier_failure(const char *m, uint32_t k) { (void)m; (void)k; return calloc(1, 4); }
const uint8_t *exact_carrier_deliver(void *s, const void *req, void *rep, size_t *n) { (void)s; (void)req; free(rep); *n = 8; return (const uint8_t *)"Accepted"; }
const uint8_t *exact_carrier_request_debug(const void *r, size_t *n) { (void)r; *n = 2; return (const uint8_t *)strdup("{}"); }
void exact_carrier_debug_free(uint8_t *b, size_t n) { (void)n; free(b); }
bool exact_carrier_open_kept(void *s, const uint8_t *u, size_t ul, const uint8_t *k, size_t kl) { (void)k; (void)kl; return exact_session_open(s, u, ul); }
const uint8_t *exact_carrier_take_kept(void *s, size_t *n) { (void)s; *n = 0; return NULL; }
void exact_carrier_free_bytes(uint8_t *b, size_t n) { (void)n; free(b); }
"#;

    let harness_swift = r#"import UIKit
import ExactTransport

func argument(_ name: String) -> String? { nil }
final class LaunchObservation { var opened: Double? }
func sinceProcessStart() -> Double { 0 }
func observeLaunchTransport(_ owner: TransportOwner) {}
func observeLaunchCommit(_ view: SessionView, _ revision: UInt64) {}
final class ScreenController {
    let count = 1
    var isPrimaryScene = true
    var rootedLaunch = false
    var sessions: [SessionView] = []
    var launchTransports: [TransportOwner] = []
    func shouldAttachTransport() -> Bool { false }
}
func createAppSession(_ b: UnsafePointer<UInt8>?, _ n: Int, _ id: UInt64, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool = true) -> UnsafeMutableRawPointer? {
    probe_create_session(b, n, id, w, h, font)
}
func installAppInputs(_ session: UnsafeMutableRawPointer) -> Bool { probe_install_inputs(session) }
typealias PlatformControl = UIControl
typealias PlatformScroll = UIScrollView
typealias PlatformBox = UIView
typealias PlatformLabel = UILabel
func bindLinkDestination(_ host: SessionView, _ view: UIView) {}
var worldPending = false, delivered = 0
extension SessionView {
    func styledFont(_ id: UInt32, _ font: UIFont) -> UIFont { font }
    func styleText(_ label: UILabel, _ id: UInt32) {}
    func controlFace(_ id: UInt32) {}
    func style(_ id: UInt32) {}
    func refreshAppearance() {}
    func mountOrder(_ roots: [UInt32]) -> [UInt32] { snapshot?.subtree(roots) ?? [] }
    func headingFont(_ id: UInt32) -> UIFont? { nil }
    func rootAccessibility(_ content: () -> [Any]) -> [Any] { content() }
    func baseAccessibility(_ root: UInt32?, forAutomation: Bool) -> [Any] { [] }
    func attachAcceptanceSuites() {}
    func syncTestIdentifiers(_ session: UnsafeMutableRawPointer) {}
    func notifyLateScrollFrame() {}
    func seedCanvasRevision(_ revision: inout Revision) {}
    func notifyCanvasRefused(_ error: Error) {}
    func notifyCanvasImageMountAcknowledged() {}
    func loadVectorsIfNeeded() throws {}
    @discardableResult func followHref(_ id: UInt32) -> Bool { false }
    func captureViewportFrame(_ revision: UInt64) {}
    func refreshImages() {}
    func createSessionInApp(_ app: UnsafeMutableRawPointer, _ id: UInt64, _ primary: Bool, _ rooted: Bool, _ w: Float, _ h: Float, _ font: Float, _ open: Bool) -> UnsafeMutableRawPointer? { nil }
    func runTier2BenchIfNeeded(_ session: UnsafeMutableRawPointer) {}
    func detachAllGestureBridges() {}
    func drainWindowIntents() {}
    func drainWorldCommands() {
        if worldPending { delivered += 1; worldPending = false }
    }
    func apply(_ revision: Revision) throws -> [UInt32] { [] }
    func platformFont(_ id: UInt32) -> UIFont { .preferredFont(forTextStyle: .body) }
    func accessibleContent(_ root: UInt32?, forAutomation: Bool = false) -> [Any] { [] }
}
final class OpenPresentation {
    enum End { case presented, refused(String) }
    private(set) var end: End?
    var attempts = 0
    func finish(_ result: End) { if end == nil { end = result } }
}
final class HostWitness { func delivered() {} }

func check(_ cond: Bool, _ msg: String) {
    if !cond { fputs("FAIL: \(msg)\n", stderr); exit(1) }
}
let frame = CGRect(x: 0, y: 0, width: 390, height: 844)

// 1. Nil session from createAppSession in DEVELOPMENT does not trap and shows refusal.
probe_configure(true, false, false)
do {
    let view = SessionView(frame: frame, identity: 1)
    check(view.session == nil, "expected nil session")
    check(view.failure?.text?.contains("session creation refused") == true, "expected refusal label, got \(String(describing: view.failure?.text))")
    view.installTransport()
    check(view.transport == nil, "transport must not attach to nil session")
}

// 2. Failed development_sites frees raw session and open() preserves init refusal.
probe_configure(false, true, false)
do {
    probe_mark_transport_closed()
    let view = SessionView(frame: frame, identity: 1)
    check(view.session == nil, "failed sites kept session")
    check(probe_free_count() == 1, "failed sites leaked session: free=\(probe_free_count())")
    check(view.failure?.text?.contains("bad development sites") == true, "missing sites refusal")
    view.open("exact3:///")
    check(probe_open_count() == 0, "open() ran on failed session")
    check(view.failure?.text?.contains("bad development sites") == true, "open() wiped sites refusal")
}

// 3. Failed installAppInputs frees raw session and open() preserves init refusal.
probe_configure(false, false, true)
do {
    probe_mark_transport_closed()
    let view = SessionView(frame: frame, identity: 1)
    check(view.session == nil, "failed inputs kept session")
    check(probe_free_count() == 1, "failed inputs leaked session: free=\(probe_free_count())")
    check(view.failure?.text?.contains("input install failed") == true, "missing input refusal")
    view.open("exact3:///")
    check(probe_open_count() == 0, "open() ran on half-initialized session")
    check(view.failure?.text?.contains("input install failed") == true, "open() wiped input refusal")
}

// 4. take() refuses nextOpenFrame when session == nil (and does not drop it silently).
probe_configure(false, false, false)
do {
    probe_mark_transport_closed()
    let view = SessionView(frame: frame, identity: 1)
    check(view.session != nil, "expected booted session")
    view.hostStarted = true
    let first = OpenPresentation()
    worldPending = true
    view.takeOpening(first)
    check(delivered == 1, "opening without a revision left a world command pending")
    guard case .presented = first.end else { check(false, "expected presented"); fatalError() }

    // A timer or surface record can drive take() directly, without runPosted.
    probe_publish()
    worldPending = true
    view.take()
    check(view.acknowledgement != nil, "expected a pending revision")
    view.take()
    check(delivered == 1, "delivered before the revision was accepted")
    let deadline = Date().addingTimeInterval(2)
    while view.acknowledgement != nil && Date() < deadline {
        CFRunLoopRunInMode(.defaultMode, 0.01, true)
    }
    check(view.acknowledgement == nil && delivered == 2, "publication left a world command pending")

    view.dispose()
    check(view.session == nil, "dispose did not clear session")
    let afterDispose = OpenPresentation()
    view.takeOpening(afterDispose)
    guard case let .refused(msg) = afterDispose.end, !msg.isEmpty else {
        check(false, "take() dropped nextOpenFrame when session == nil: \(String(describing: afterDispose.end))")
        fatalError()
    }
}

// 5. SessionView.dispose() closes URLCarrier before freeing session (no poll after free).
probe_configure(false, false, false)
do {
    let view = SessionView(frame: frame, identity: 1)
    check(view.session != nil, "expected booted session for transport test")
    view.installTransport()
    check(view.transport != nil, "expected installed transport")
    probe_mark_transport_closed()
    view.dispose()
    check(view.transport == nil, "dispose did not clear transport")
    let until = Date().addingTimeInterval(0.08)
    while Date() < until { CFRunLoopRunInMode(.defaultMode, 0.01, true) }
    check(probe_poll_after_free() == 0, "carrier polled freed session \(probe_poll_after_free()) times")
}

print("SESSION VIEW PROBE OK")
"#;

    fs::write(dir.join("ProbeBridge.h"), bridge_h).map_err(|e| e.to_string())?;
    fs::write(dir.join("stubs.c"), stubs_c).map_err(|e| e.to_string())?;
    fs::write(dir.join("main.swift"), harness_swift).map_err(|e| e.to_string())?;

    let sdk = exact_apple_tool::sdk_tool(
        "xcrun",
        &exact_apple_tool::strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let triple = "arm64-apple-ios16.0-simulator";
    let transport_a = dir.join("libExactTransport.a");
    exact_apple_tool::run_swift(
        &[
            "swiftc".into(),
            "-swift-version".into(),
            "5".into(),
            "-parse-as-library".into(),
            "-emit-library".into(),
            "-static".into(),
            "-emit-module".into(),
            "-module-name".into(),
            "ExactTransport".into(),
            "-sdk".into(),
            sdk.clone(),
            "-target".into(),
            triple.into(),
            "-D".into(),
            "DEVELOPMENT".into(),
            "-import-objc-header".into(),
            root()
                .join("apple/transport/Carrier.h")
                .display()
                .to_string(),
            "-I".into(),
            dir.display().to_string(),
            "-I".into(),
            root().join("apple/include").display().to_string(),
            "-I".into(),
            root().join("apple/transport").display().to_string(),
            root()
                .join("apple/transport/Carrier.swift")
                .display()
                .to_string(),
            "-emit-module-path".into(),
            dir.join("ExactTransport.swiftmodule").display().to_string(),
            "-o".into(),
            transport_a.display().to_string(),
        ],
        &dir,
    )?;
    let stub_obj = dir.join("stubs.o");
    exact_apple_tool::run(
        "xcrun",
        &[
            "clang".into(),
            "-isysroot".into(),
            sdk.clone(),
            "-target".into(),
            triple.into(),
            "-c".into(),
            dir.join("stubs.c").display().to_string(),
            "-I".into(),
            dir.display().to_string(),
            "-I".into(),
            root().join("apple/include").display().to_string(),
            "-I".into(),
            root().join("apple/transport").display().to_string(),
            "-o".into(),
            stub_obj.display().to_string(),
        ],
    )?;
    let bin = app_bundle.join("Probe");
    exact_apple_tool::run_swift(
        &[
            "swiftc".into(),
            "-sdk".into(),
            sdk,
            "-target".into(),
            triple.into(),
            "-swift-version".into(),
            "5".into(),
            "-D".into(),
            "DEVELOPMENT".into(),
            "-D".into(),
            "RESIDENT".into(),
            "-D".into(),
            "TRANSPORT".into(),
            "-D".into(),
            "FIELD_POLICY".into(),
            "-import-objc-header".into(),
            dir.join("ProbeBridge.h").display().to_string(),
            "-I".into(),
            dir.display().to_string(),
            "-I".into(),
            root().join("apple/include").display().to_string(),
            "-I".into(),
            root().join("apple/transport").display().to_string(),
            dir.join("SceneReader.swift").display().to_string(),
            root()
                .join("apple/scene/SceneReads.swift")
                .display()
                .to_string(),
            root()
                .join("apple/swift/Snapshot.swift")
                .display()
                .to_string(),
            root()
                .join("apple/transport/TransportHost.swift")
                .display()
                .to_string(),
            root()
                .join("apple/swift/Applier.swift")
                .display()
                .to_string(),
            root()
                .join("apple/swift/ApplierTake.swift")
                .display()
                .to_string(),
            dir.join("main.swift").display().to_string(),
            transport_a.display().to_string(),
            stub_obj.display().to_string(),
            "-o".into(),
            bin.display().to_string(),
        ],
        &dir,
    )?;

    let mut device = Simulator::create()?;
    let output = std::process::Command::new("xcrun")
        .args(["simctl", "spawn", &device.id])
        .arg(&bin)
        .output()
        .map_err(|e| e.to_string())?;
    let deleted = device.delete();
    let _ = fs::remove_dir_all(&dir);
    deleted?;
    assert!(
        output.status.success(),
        "session view probe failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
