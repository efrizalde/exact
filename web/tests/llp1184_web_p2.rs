//! Regression tests for LLP 1184 Web P2 fixes.

use exact_static_web::route_embed::{EmbedBuild, HistoryMode};
use exact_static_web::{build, build_embed, Build};
use std::{fs, path::Path, process::Command};

fn write(dir: &Path, rel: &str, body: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(p, body).unwrap();
}

fn fixture(source: &str) -> (tempfile::TempDir, Build) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir(&app).unwrap();
    write(
        &app,
        "app.json",
        r#"{"name":"Test","app":{"id":"dev.exact.test","name":"Test"}}"#,
    );
    write(&app, "app.contract", source);
    let request = Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    };
    (temp, request)
}

fn run_bun(script: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let out = Command::new("bun")
        .args(["-e", script])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "bun failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn run_node_esm(script: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let out = Command::new("node")
        .args(["--input-type=module", "-e", script])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "node failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn p2_sdui_surface_host_cancels_cleanup_on_async_unmount() {
    let script = r#"
import fs from "node:fs";
import path from "node:path";

const dir = fs.mkdtempSync("/tmp/exact-p2-sh-");
try {
  const src = fs.readFileSync("./web/src/sdui/surface-host.mjs", "utf8")
    .replace('"exact-sdui/host-core"', JSON.stringify(path.resolve("./web/src/sdui/host-core.mjs")))
    .replace('"exact-sdui/cell-graph"', JSON.stringify(path.resolve("./web/src/sdui/cell-graph.mjs")))
    .replace('"exact-sdui/chart"', JSON.stringify(path.resolve("./web/src/sdui/chart.mjs")));
  const modPath = path.join(dir, "surface-host.mjs");
  fs.writeFileSync(modPath, src);
  const { observeSduiSurfaces } = await import(modPath);

  let obsCb = null;
  globalThis.MutationObserver = class {
    constructor(cb) { obsCb = cb; }
    observe() {}
    disconnect() {}
  };
  globalThis.window = { addEventListener() {} };

  let surface = {
    isConnected: true,
    hidden: false,
    insertAdjacentElement() {},
  };
  let hostRemoved = false;
  const doc = {
    body: {},
    querySelector(sel) {
      return sel === '[data-testid="remote"]' && surface.isConnected ? surface : null;
    },
    createElement() {
      return {
        className: "",
        attrs: {},
        setAttribute(k, v) { this.attrs[k] = v; },
        remove() { hostRemoved = true; },
      };
    },
  };

  let finishMount = null;
  let cancelledCount = 0;
  let sawCancelledFlag = false;

  observeSduiSurfaces(doc, [
    ["remote", async (_host, entry) => {
      await new Promise((resolve) => { finishMount = resolve; });
      sawCancelledFlag = entry.cancelled === true;
      // Assign entry.cleanup after async unmount (mirroring demo-client.mjs).
      entry.cleanup = () => { cancelledCount++; };
    }],
  ]);

  // Wait a microtask for handler invocation to start awaiting finishMount.
  await Promise.resolve();
  if (!finishMount) throw new Error("async mount handler did not start");

  // Unmount surface BEFORE async mount resolves.
  surface.isConnected = false;
  obsCb();
  if (!hostRemoved) throw new Error("host was not removed on unmount");
  if (cancelledCount !== 0) throw new Error("cleanup ran prematurely");

  // Now resolve async mount; observeSduiSurfaces must immediately invoke entry.cleanup!
  finishMount();
  await new Promise((r) => setTimeout(r, 10));
  if (!sawCancelledFlag) throw new Error("entry.cancelled was not set on unmount");
  if (cancelledCount !== 1) throw new Error(`expected cleanup once, got ${cancelledCount}`);

  // Also test returning a cleanup function directly from an async mount after unmount.
  let surface2 = { isConnected: true, hidden: false, insertAdjacentElement() {} };
  let finish2 = null;
  let returnedCleanupCalls = 0;
  const doc2 = {
    body: {},
    querySelector(sel) {
      return sel === '[data-testid="remote2"]' && surface2.isConnected ? surface2 : null;
    },
    createElement() {
      return { className: "", setAttribute() {}, remove() {} };
    },
  };
  let obsCb2 = null;
  globalThis.MutationObserver = class {
    constructor(cb) { obsCb2 = cb; }
    observe() {}
  };
  observeSduiSurfaces(doc2, [
    ["remote2", async () => {
      await new Promise((resolve) => { finish2 = resolve; });
      return () => { returnedCleanupCalls++; };
    }],
  ]);
  await Promise.resolve();
  surface2.isConnected = false;
  obsCb2();
  finish2();
  await new Promise((r) => setTimeout(r, 10));
  if (returnedCleanupCalls !== 1) throw new Error(`expected returned cleanup once, got ${returnedCleanupCalls}`);
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
"#;
    run_node_esm(script);

    // Confirm demo-client.mjs also checks entry.cancelled around awaits.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let demo = fs::read_to_string(root.join("apps/sdui-demo/web/demo-client.mjs")).unwrap();
    assert!(
        demo.contains("if (entry.cancelled)"),
        "demo-client.mjs must guard async mount against entry.cancelled"
    );
}

#[test]
fn p2_sdui_exact_stream_replays_slot_cold_log_to_descendant_island() {
    let script = r#"
import { startStream } from "./web/src/sdui/exact-stream.mjs";

const templates = [];
const slots = new Map();
const islands = [];
let obsCb = null;

class MockObserver {
  constructor(cb) { obsCb = cb; }
  observe() {}
  disconnect() {}
}

const slot = {
  _log: [["input", "hello-early"], ["click", "send"]],
  replaced: null,
  replaceChildren(frag) { this.replaced = frag; },
};
slots.set("composer", slot);

// Descendant [data-exact-island] has NO own _coldLog; closest("exact-slot") resolves to `slot`.
const descendantIsland = {
  dataset: {},
  getAttribute: (k) => (k === "data-exact-island" ? "exact-island/composer" : null),
  closest: (sel) => (sel === "exact-slot" ? slot : null),
};

const tpl = {
  getAttribute: () => "composer",
  content: {
    cloneNode() {
      islands.push(descendantIsland);
      return { nodeType: "fragment" };
    },
  },
  remove() {
    const idx = templates.indexOf(this);
    if (idx >= 0) templates.splice(idx, 1);
  },
};

const doc = {
  readyState: "loading",
  defaultView: { MutationObserver: MockObserver },
  documentElement: {
    querySelectorAll(sel) {
      if (sel === "template[data-exact-swap]") return templates.slice();
      if (sel === "[data-exact-island]") return islands.slice();
      return [];
    },
    querySelector(sel) {
      const m = /^exact-slot\[data-exact-slot="(.+)"\]$/.exec(sel);
      return m ? (slots.get(m[1]) || null) : null;
    },
  },
  addEventListener() {},
};

const mounted = [];
startStream(doc, async (spec) => ({
  mount(el, log) { mounted.push({ spec, el, log }); },
}));

templates.push(tpl);
obsCb();
await new Promise((r) => setTimeout(r, 10));

if (mounted.length !== 1) throw new Error(`expected 1 island mount, got ${mounted.length}`);
if (mounted[0].log.length !== 2 || mounted[0].log[0][1] !== "hello-early" || mounted[0].log[1][1] !== "send") {
  throw new Error(`descendant island lost slot _coldLog: ${JSON.stringify(mounted[0].log)}`);
}
"#;
    run_node_esm(script);
}

#[test]
fn p2_sdui_ime_compositionend_large_number_format_and_decode_frame_parity() {
    let script = r#"
import { decodeFrame, patchWidgetDom, MAGIC_X3RS, MAGIC_X3WD } from "./web/src/sdui/host-core.mjs";
import { WidgetCellGraph, formatNumber } from "./web/src/sdui/cell-graph.mjs";

// 1. IME compositionend commits composed text so subsequent re-render keeps it.
function makeEl(tag) {
  return {
    tag, textContent: "", value: "", checked: false, hidden: false,
    children: [], attrs: {}, listeners: {},
    style: { props: {}, display: "", setProperty(k, v) { this.props[k] = v; } },
    setAttribute(k, v) { this.attrs[k] = v; },
    appendChild(c) { this.children.push(c); return c; },
    replaceChildren(...xs) { this.children = [...xs]; },
    addEventListener(k, fn) { (this.listeners[k] ||= []).push(fn); },
  };
}
const mockDoc = { createElement: makeEl };
const host = makeEl("div");
host.ownerDocument = mockDoc;
const skel = {
  tag: 2, skeletonId: 1n, version: 1, stylePresets: [],
  cells: [{ name: "q", init: { k: 2, v: "old" } }],
  tables: [], calcs: [], series: [],
  nodes: [
    { parent: 0xffff, kind: 9, styleRule: 0, attrs: [{ at: 2, id: 0 }], action: null },
  ],
};
const g = new WidgetCellGraph(skel);
patchWidgetDom(host, skel, g, null, {});
const inp = host._x3els[0]._i;
if (inp.value !== "old") throw new Error(`initial input value mismatch: ${inp.value}`);

// Start composition, type intermediate input (must NOT commit), then finish composition.
for (const fn of inp.listeners.compositionstart || []) fn();
inp.value = "にほん";
for (const fn of inp.listeners.input || []) fn();
if (g.vals[0].v !== "old") throw new Error("intermediate IME input committed prematurely");

inp.value = "日本語";
for (const fn of inp.listeners.compositionend || []) fn();
if (g.vals[0].v !== "日本語") throw new Error(`compositionend did not commit text: ${g.vals[0].v}`);
// Re-render must preserve composed text instead of clobbering with stale value.
patchWidgetDom(host, skel, g, null, {});
if (inp.value !== "日本語") throw new Error(`re-render overwrote IME text: ${inp.value}`);

// 2. Large number formatting >= 1e21 matches Rust u128 fixed-decimal output (no scientific notation).
for (const [val, fmt, want] of [
  [1e21, 0, "999999999999999916113.92"],
  [1e21, 1, "1000000000000000000000"],
  [1e22, 4, "$9,999,999,999,999,999,832,227.84"],
  [-1e22, 4, "-$9,999,999,999,999,999,832,227.84"],
  [1e35, 4, "$10,000,000,000,000,000,198,846,248,386.56"],
  [1e25, 5, "$10,000,000,000,000,000,905,969,664"],
]) {
  const got = formatNumber(val, fmt);
  if (got.includes("e+") || got.includes("E+")) {
    throw new Error(`formatNumber(${val}, ${fmt}) emitted scientific notation: ${got}`);
  }
  if (got !== want) {
    throw new Error(`formatNumber(${val}, ${fmt}): got ${got}, want ${want}`);
  }
}

// 3. decodeFrame structural rejections matching sdui/wire/src/codec.rs.
function u16(v) { return [v & 255, (v >>> 8) & 255]; }
function u32(v) { return [v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255]; }
function u64(v) {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigUint64(0, BigInt(v), true);
  return [...b];
}
function str(s) {
  const b = new TextEncoder().encode(s);
  return [...u16(b.length), ...b];
}
function bytes(arr) { return [...u32(arr.length), ...arr]; }
function frame(magic, tag, body) {
  return new Uint8Array([...u32(magic), 1, tag, ...body]);
}
function expectDecodeErr(buf, magic, wantErr, label) {
  let got = "";
  try { decodeFrame(buf, magic); } catch (e) { got = e.message; }
  if (got !== wantErr) throw new Error(`${label}: expected ${wantErr}, got ${got || "OK"}`);
}

// 3a. Empty styleIr with node.styleRule > 0 must reject with InvalidTag.
const nodeStyleRule1 = [
  ...u16(0xffff), 4, ...u32(1), ...u16(1), // parent, Text, templateId=1, styleRule=1
  0, // attrs count
  0, // action none
];
const badStyleRule = frame(MAGIC_X3RS, 2, [
  ...u64(1), ...u32(1),
  ...u16(0), ...u16(0), ...u16(0), ...u16(0),
  ...u16(1), ...nodeStyleRule1,
  ...bytes([]),
]);
expectDecodeErr(badStyleRule, MAGIC_X3RS, "InvalidTag", "styleRule>0 on empty styleIr");

// 3b. Table with col_count === 0 must reject with BudgetExceeded.
const zeroColTable = frame(MAGIC_X3WD, 2, [
  ...u64(2), ...u32(1),
  ...u16(0),
  ...u16(1), ...str("empty"), ...u16(0), ...u16(0),
  ...u16(0), ...u16(0), ...u16(0), ...bytes([]),
]);
expectDecodeErr(zeroColTable, MAGIC_X3WD, "BudgetExceeded", "table col_count=0");

// 3c. TableCount inside series.from / series.to must reject with NestedTableScan.
const litZero = [0, 0, 0,0,0,0,0,0,0,0];
const tableCountExpr = [11, ...u16(0), ...u16(0), 4, ...litZero]; // TableCount(tbl=0, col=0, op=Eq, rhs=0)
const badSeriesFrom = frame(MAGIC_X3WD, 2, [
  ...u64(3), ...u32(1),
  ...u16(0),
  ...u16(1), ...str("t"), ...u16(1), ...str("c"), ...u16(0),
  ...u16(0),
  ...u16(1), ...str("s"), ...tableCountExpr, ...litZero, ...u16(10), ...litZero, ...litZero,
  ...u16(0), ...bytes([]),
]);
expectDecodeErr(badSeriesFrom, MAGIC_X3WD, "NestedTableScan", "TableCount in series.from");

const badSeriesTo = frame(MAGIC_X3WD, 2, [
  ...u64(4), ...u32(1),
  ...u16(0),
  ...u16(1), ...str("t"), ...u16(1), ...str("c"), ...u16(0),
  ...u16(0),
  ...u16(1), ...str("s"), ...litZero, ...tableCountExpr, ...u16(10), ...litZero, ...litZero,
  ...u16(0), ...bytes([]),
]);
expectDecodeErr(badSeriesTo, MAGIC_X3WD, "NestedTableScan", "TableCount in series.to");
"#;
    run_node_esm(script);
}

#[test]
fn p2_route_guard_enforce_preserves_inactive_tabs_on_commit_refused() {
    let source = r#"routes nav
  tab home "/" Home
    secret "/secret" Secret
      when signedIn else redirect login
  tab other "/other" Other
    detail "/other/detail" Detail
  login "/login" Login
  notfound NotFound

component App
  state signedIn = true
  action lock
    signedIn = false
  provide
    lock = lock
  view
    main navigationKey=`${top(nav).id}`
      outlet
      row role="tablist"
        button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=lock
          text "Home"
        button role="tab" aria-controls="panel-other" aria-selected=(nav.tab == "other") press=lock
          text "Other"

component Home
  inject
    lock: action
  view
    button press=lock
      text "Lock"
component Secret
  view
    text "Secret"
component Other
  view
    text "Other"
component Detail
  view
    text "Detail"
component Login
  view
    text "Login"
component NotFound
  props
    url: string
  view
    text url
"#;
    let (_tmp, req) = fixture(source);
    let env = build(&req);
    assert_eq!(env.exit_code, 0, "{:?}", env.findings);
    let mut js = fs::read_to_string(req.out.join("index.html")).unwrap();
    if let Ok(entries) = fs::read_dir(req.out.join("regions")) {
        for entry in entries.flatten() {
            if let Ok(text) = fs::read_to_string(entry.path()) {
                js.push('\n');
                js.push_str(&text);
            }
        }
    }
    let guard_start = js.find("const routeGuards=").expect("routeGuards emitted");
    let guard_end = js[guard_start..]
        .find("function routeGuardEnforce()")
        .expect("routeGuardEnforce emitted");
    let enforce_rest = &js[guard_start + guard_end..];
    // Extract routeGuards + routeAdmit + routeGuardEnforce by matching braces of routeGuardEnforce.
    let fn_open = enforce_rest.find('{').unwrap();
    let mut depth = 0usize;
    let mut fn_end = 0usize;
    for (i, ch) in enforce_rest[fn_open..].char_indices() {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                fn_end = fn_open + i + 1;
                break;
            }
        }
    }
    let guards_code = &js[guard_start..guard_start + guard_end + fn_end];

    let check = format!(
        r##"
const routeRows = [
  {{ name: "home", parts: [], parent: null, notfound: false }},
  {{ name: "secret", parts: ["secret"], parent: 0, notfound: false }},
  {{ name: "other", parts: ["other"], parent: null, notfound: false }},
  {{ name: "detail", parts: ["other", "detail"], parent: 2, notfound: false }},
  {{ name: "login", parts: ["login"], parent: null, notfound: false }},
  {{ name: "notfound", parts: [], parent: null, notfound: true }},
];
function urlEncode(s) {{ return encodeURIComponent(s); }}
function routeURL(raw) {{
  const map = {{
    "/": {{ row: routeRows[0], url: "/", fragment: "" }},
    "/secret": {{ row: routeRows[1], url: "/secret", fragment: "" }},
    "/other": {{ row: routeRows[2], url: "/other", fragment: "" }},
    "/other/detail": {{ row: routeRows[3], url: "/other/detail", fragment: "" }},
    "/login": {{ row: routeRows[4], url: "/login", fragment: "" }},
  }};
  const base = raw.split("?")[0].split("#")[0];
  return {{ ...(map[base] || {{ row: routeRows[5], url: base, fragment: "" }}) }};
}}
function routeShape(v) {{
  return Object.defineProperties(v, {{
    stack: {{
      get() {{ return this.tabs.find(t => t[0] === this.tab)?.[1] || []; }},
      set(x) {{ this.tabs.find(t => t[0] === this.tab)[1] = x; }},
      enumerable: true,
    }},
  }});
}}
let s0 = true;
const routeMove = (_op, cur) => cur;
let nav = routeShape({{
  tab: "other",
  tabs: [
    ["home", [[1, "home", "/", "home", [], ""], [2, "secret", "/secret", "home", [], ""]]],
    ["other", [[3, "other", "/other", "other", [], ""]]],
  ],
  next: 4,
}});
{guards_code}

// Shallow snapshot matching mutation.js `snapshot()` / `putBack(saved)`:
const savedNav = nav;
const originalHomeTab = savedNav.tabs[0];
const originalHomeStackLen = originalHomeTab[1].length;

// Simulate a turn that sets signedIn = false, runs routeGuardEnforce(), then throws (CommitRefused).
try {{
  s0 = false;
  routeGuardEnforce();
  if (nav.tabs[0][1].length !== 1) throw new Error("expected inactive tab truncated during turn");
  throw new Error("SimulatedCommitRefused");
}} catch (e) {{
  if (e.message !== "SimulatedCommitRefused") throw e;
  // Shallow rollback puts back the saved nav reference.
  nav = savedNav;
  s0 = true;
}}

if (nav.tabs[0][1].length !== originalHomeStackLen || nav.tabs[0][1][1][1] !== "secret") {{
  throw new Error("routeGuardEnforce mutated saved nav.tabs in place, breaking atomic rollback: " + JSON.stringify(nav.tabs));
}}
"##
    );
    run_bun(&check);
}

#[test]
fn p2_tx_lazy_and_tx_wake_skip_disabled_inert_clicks_and_restore_radio() {
    // Build a large routed app that triggers tx_lazy and inspect + execute its wake() logic.
    let mut source = String::from(
        r#"routes nav:
  home "/" render=build:
    detail "/detail" render=request
component App:
  state count = 0
  state open = true
  action inc:
    count = count + 1
    open = !open
  action goDetail:
    nav = go(nav, "/detail")
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      if top(nav).name == "home":
        button("Inc", press=inc)
        button("GoDetail", press=goDetail)
        if open:
          text `${count}`
        link href="/detail":
          text "Detail"
"#,
    );
    for i in 0..320 {
        source.push_str(&format!(
            "        if open:\n          text `Padding row {i} count=${{count}} to exceed the 24 KiB tx_lazy inline threshold cleanly with plenty of bytes`\n"
        ));
    }
    source.push_str("      else:\n        text \"Detail page\"\n");
    let (_tmp, req) = fixture(&source);
    let env = build(&req);
    assert_eq!(env.exit_code, 0, "{:?}", env.findings);
    let html = fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(
        html.contains("n.type==='checkbox'||n.type==='radio'"),
        "tx_lazy must restore both checkbox and radio inputs via .checked"
    );
    assert!(
        html.contains("if(!r.contains(t)||t.disabled||t.closest('[inert]'))continue;"),
        "tx_lazy must skip replaying clicks onto disabled or inert controls"
    );

    // Also verify tx_wake source contains both guards (direct behavior check via Bun simulation of exact door logic).
    let tx_wake_src =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tx_wake.rs")).unwrap();
    assert!(tx_wake_src.contains("n.type==='checkbox'||n.type==='radio'"));
    assert!(tx_wake_src.contains("if(!r.contains(t)||t.disabled||t.closest('[inert]'))continue;"));

    // Execute the exact pre-wake replay semantics in Bun to verify:
    // 1. Clicking button A disables button B (and marks container C inert); held clicks on B and C are skipped.
    // 2. A radio input modified before wake restores `.checked` (not `.value`) and dispatches `change`.
    let script = r#"
const r = {
  contains(n) { return n.connected !== false; },
};
let inertActive = false;
const events = [];
const btnA = {
  connected: true,
  disabled: false,
  _press: true,
  closest: () => null,
  _door() {
    events.push("A");
    btnB.disabled = true;
    inertActive = true;
  },
};
const btnB = {
  connected: true,
  disabled: false,
  _press: true,
  closest: () => null,
  _door() { events.push("B-LEAKED"); },
};
const btnC = {
  connected: true,
  disabled: false,
  _press: true,
  closest: (sel) => (sel === "[inert]" && inertActive ? {} : null),
  _door() { events.push("C-LEAKED"); },
};
const radio = {
  connected: true,
  type: "radio",
  localName: "input",
  value: "opt1",
  checked: true,
  model: false,
  dispatched: [],
  dispatchEvent(ev) { this.dispatched.push(ev.type); },
};

const dirty = new Set([radio]);
const q = [[0, btnA, {}], [0, btnB, {}], [0, btnC, {}]];
const ev = (n, t) => n.dispatchEvent({ type: t });

// Mirror exact wake() lines from tx_lazy.rs & tx_wake.rs:
const vs = [...dirty].map(n => [n, n.type === 'checkbox' || n.type === 'radio' ? n.checked : n.value]);
dirty.clear();
// Simulate _boot resetting radio.checked to false before restoration:
radio.checked = false;
for (const [n, v] of vs) {
  if (!r.contains(n)) continue;
  if (n.type === 'checkbox' || n.type === 'radio') {
    if (n.checked !== v) n.checked = v;
    if (n.model !== v) ev(n, 'change');
  } else {
    if (n.value !== v) n.value = v;
    if (n.model !== v) ev(n, n.localName === 'select' ? 'change' : 'input');
  }
}
for (const [k, t, e] of q.splice(0)) {
  if (!r.contains(t) || t.disabled || t.closest('[inert]')) continue;
  if (k) ev(t, 'submit'); else if (t._door && t._press) t._door(e); else t.click();
}

if (radio.checked !== true) throw new Error("radio.checked was not restored");
if (radio.value !== "opt1") throw new Error("radio.value was clobbered");
if (radio.dispatched.join(",") !== "change") throw new Error("radio did not dispatch change");
if (events.join(",") !== "A") throw new Error(`unexpected replayed clicks: ${events.join(",")}`);
"#;
    run_bun(script);
}

#[test]
fn p2_embed_build_combines_abort_signal_and_escapes_backslash_in_by_id() {
    let source = r#"component App:
  state count = 0
  action inc:
    count = count + 1
  view:
    column:
      button("Add", press=inc)
      text `${count}`
"#;
    let (_tmp, req) = fixture(source);
    let env = build_embed(
        &req,
        &EmbedBuild {
            custom_element: None,
            history: HistoryMode::Memory,
        },
    );
    assert_eq!(env.exit_code, 0, "{:?}", env.findings);
    let bundle = fs::read_to_string(req.out.join("index.js")).unwrap();
    assert!(bundle.contains("const __sig="), "missing __sig combiner");
    assert!(
        bundle.contains("replace(/\\\\/g,'\\\\\\\\').replace(/\"/g,'\\\\\"')"),
        "__byId must escape backslashes before quotes:\n{bundle}"
    );

    // Extract __byId and __sig / __on directly from the emitted bundle and verify runtime behavior.
    let by_id_line = bundle
        .lines()
        .find(|l| l.contains("const __byId="))
        .expect("__byId line");
    let sig_line = bundle
        .lines()
        .find(|l| l.contains("const __sig="))
        .expect("__sig line");
    let on_line = bundle
        .lines()
        .find(|l| l.contains("const __on="))
        .expect("__on line");

    let script = format!(
        r#"
const instPrefix = (id) => "ex1-" + id;
let lastSelector = null;
const doc = {{}};
const r = {{
  querySelector(sel) {{
    lastSelector = sel;
    return {{ sel }};
  }},
}};
const routeEmbedAc = new AbortController();
{by_id_line}
{sig_line}
{on_line}

// 1. __byId escapes both backslash and quote in IDs.
__byId('a\\b"c');
if (lastSelector !== '[id="ex1-a\\\\b\\"c"]') {{
  throw new Error("unexpected __byId selector: " + lastSelector);
}}

// 2. __on respects BOTH caller-supplied opt.signal AND routeEmbedAc.signal.
const callerAc = new AbortController();
const target = new EventTarget();
let fires = 0;
__on(target, "ping", () => {{ fires++; }}, {{ signal: callerAc.signal }});
target.dispatchEvent(new Event("ping"));
if (fires !== 1) throw new Error("listener did not fire before abort");
callerAc.abort();
target.dispatchEvent(new Event("ping"));
if (fires !== 1) throw new Error("caller signal abort failed to detach listener");

// Also verify routeEmbedAc.abort() detaches a listener with an active caller signal.
const callerAc2 = new AbortController();
let fires2 = 0;
__on(target, "ping2", () => {{ fires2++; }}, {{ signal: callerAc2.signal }});
target.dispatchEvent(new Event("ping2"));
if (fires2 !== 1) throw new Error("second listener did not fire");
routeEmbedAc.abort();
target.dispatchEvent(new Event("ping2"));
if (fires2 !== 1) throw new Error("embed destroy abort failed to detach listener");
"#
    );
    run_bun(&script);
}

#[test]
fn p2_dynamic_asset_sources_ignores_unrelated_ui_text_literals() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    let out = tmp.path().join("site");
    write(
        &app,
        "app.json",
        r#"{"name":"AssetScope","app":{"id":"dev.exact.assetscope","name":"AssetScope"}}"#,
    );
    let png_1x1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    fs::create_dir_all(app.join("assets")).unwrap();
    fs::write(app.join("assets/real.png"), png_1x1).unwrap();
    fs::write(app.join("assets/alt.png"), png_1x1).unwrap();

    // App has dynamic image bindings (state + action write) AND unrelated UI text starting with "assets/".
    write(
        &app,
        "app.contract",
        r#"component App:
  state img = "assets/real.png"
  action swap:
    img = "assets/alt.png"
  view:
    column:
      image img aria-label="pic" width=20 height=20
      text "assets/nonexistent-example.png"
      button("Swap", press=swap)
"#,
    );
    let env = build(&Build {
        app: app.clone(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env.exit_code, 0,
        "unrelated UI text starting with assets/ must not fail build: {:?}",
        env.findings
    );
    let published: Vec<String> = fs::read_dir(out.join("assets"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert!(
        published
            .iter()
            .any(|n| n.starts_with("real.") && n.ends_with(".png")),
        "missing real.png in {published:?}"
    );
    assert!(
        published
            .iter()
            .any(|n| n.starts_with("alt.") && n.ends_with(".png")),
        "missing alt.png written by action in {published:?}"
    );

    // Seeded negative check: a missing asset ACTUALLY reachable from the dynamic image binding MUST still fail!
    write(
        &app,
        "app.contract",
        r#"component App:
  state img = "assets/real.png"
  action swap:
    img = "assets/missing-from-action.png"
  view:
    column:
      image img aria-label="pic" width=20 height=20
      button("Swap", press=swap)
"#,
    );
    let fail_out = tmp.path().join("site-fail");
    let refused = build(&Build {
        app,
        out: fail_out,
        development: false,
        fragment: None,
    });
    assert_ne!(refused.exit_code, 0);
    assert!(
        refused
            .findings
            .iter()
            .any(|f| f.message.contains("assets/missing-from-action.png")),
        "expected missing asset refusal: {:?}",
        refused.findings
    );
}

#[test]
fn p2_auth_js_expires_stale_leave_fence_and_caps_commit_refused_retries() {
    let script = r#"
import { readFileSync } from "node:fs";

const authJs = readFileSync("./web/src/auth.js", "utf8");
function makeAuth({ turnResult = "Accepted", seed = [] } = {}) {
  const timers = [];
  let nextTimer = 1;
  const setTimer = (fn, ms) => {
    const id = nextTimer++;
    timers.push({ id, fn, ms, cleared: false });
    return id;
  };
  const clearTimer = (id) => {
    const t = timers.find(x => x.id === id);
    if (t) t.cleared = true;
  };
  let fetchCount = 0;
  const forced = new Set();
  const resources = [{ value: { state: "signed-out", subject: "", error: "" }, gate: () => true, decode: v => v }];
  const mutations = [{ value: null, active: [], waiting: [], due: Infinity, next: Infinity, stalled: null }];
  class MockBC { constructor() {} postMessage() {} close() {} }
  const src = authJs
    .replace("/*account.app*/''", "'dev.exact.test'")
    .replace("/*account.issuer*/''", "'https://issuer.test'")
    .replace("/*account.session*/''", "'/auth/session'")
    .replace("/*account.rows*/[]", "[0]")
    .replace("/*account.scoped*/[]", "[]")
    .replace("/*account.sign-in*/-1", "0")
    .replace("/*account.sign-out*/-1", "1")
    .replace(seed[0] ?? "/*no seed*/", seed[1]);
  if (seed.length && authJs.split(seed[0]).length !== 2) throw new Error("the seed's anchor");
  let curResult = turnResult;
  let turnCalls = 0;
  const env = new Function(
    "r", "resources", "mutations", "forced", "turn", "land", "fetch",
    "BroadcastChannel", "addEventListener", "crypto", "setTimeout", "clearTimeout",
    `let held=0,retired=0;
     const read=()=>[],restore=()=>{},release=()=>{retired++;};
     const navigator={locks:{request:async(name,options,run)=>{held++;await run();held--;}}};
     ${src}
     return {
       getHold: () => accountHold,
       getHeld: () => held,
       getRetired: () => retired,
       getPendingLeaves: () => accountPendingLeaves,
       accountHeard,
       accountSeen,
       accountCommit,
     };`
  )(
    {}, resources, mutations, forced,
    (fn) => { turnCalls++; fn(); return curResult; },
    () => {},
    async () => { fetchCount++; return { ok: true, json: async () => ({ state: "signed-out", subject: "", error: "" }) }; },
    MockBC,
    () => {},
    { randomUUID: () => "tab-self", subtle: { digest: async () => new ArrayBuffer(32) } },
    setTimer,
    clearTimer,
  );
  return {
    env, timers, forced, resources,
    getTurnCalls: () => turnCalls,
    setTurnResult: (r) => { curResult = r; },
    getFetchCount: () => fetchCount,
  };
}

// 1. Peer tab crashes after starting sign-out: TTL expires the fence and asks session to reconcile.
const a = makeAuth();
a.env.accountHeard({ tab: "crashed-tab", subject: "", sure: false });
if (a.env.getPendingLeaves().size !== 1 || !a.env.getHold()) {
  throw new Error("expected tab to be fenced after peer leave start");
}
// While fenced and before TTL, other tab's sure broadcast is ignored.
a.forced.clear();
a.env.accountHeard({ tab: "live-tab-2", subject: "bob", sure: true });
if (a.forced.size !== 0) throw new Error("fence should still hold before TTL");

// Expire the TTL timer (simulating crashed-tab never completing).
const leaveTimer = a.timers.find(t => !t.cleared);
if (!leaveTimer || leaveTimer.ms <= 0) throw new Error("expected bounded TTL timer for pending leave");
leaveTimer.fn();
if (a.env.getPendingLeaves().size !== 0) throw new Error("pending leave entry was not expired");
if (!a.forced.has(0)) throw new Error("TTL expiry did not trigger accountAsk reconciliation");

// Now subsequent broadcasts from live tabs are accepted again.
a.forced.clear();
a.env.accountHeard({ tab: "live-tab-2", subject: "bob", sure: true });
if (!a.forced.has(0)) throw new Error("live peer broadcast still fenced after TTL expiry");

// 2. Persistent CommitRefused caps retries with exponential backoff instead of looping synchronously.
const b = makeAuth({ turnResult: "CommitRefused" });
const delays = [];
for (let i = 0; i < 6; i++) {
  b.env.accountSeen({ state: "signed-in", subject: "alice", error: "" });
  const beforeTimers = b.timers.length;
  b.env.accountCommit("CommitRefused");
  if (b.timers.length > beforeTimers) {
    delays.push(b.timers[b.timers.length - 1].ms);
  }
}
if (delays.length !== 3) throw new Error(`expected retry cap of 3, got ${delays.length}: ${JSON.stringify(delays)}`);
if (!(delays[0] > 0 && delays[1] > delays[0] && delays[2] > delays[1])) {
  throw new Error(`expected exponential backoff delays, got ${JSON.stringify(delays)}`);
}
// Successful commit resets refusal counter so a later transient refusal can retry again.
b.setTurnResult("Accepted");
b.env.accountSeen({ state: "signed-in", subject: "alice", error: "" });
b.env.accountCommit("Accepted");
b.setTurnResult("CommitRefused");
b.env.accountSeen({ state: "signed-in", subject: "alice", error: "" });
const beforeResetRetry = b.timers.length;
b.env.accountCommit("CommitRefused");
if (b.timers.length !== beforeResetRetry + 1) {
  throw new Error("refusal counter did not reset after Accepted commit");
}

// 3. A peer's account POST fences this tab even when the fence turn cannot commit: the tab
// yields its lock so the POST can leave, retires its requests and reports an error. Each
// seed restores a fence that needs its turn to commit.
const yielded = async (seed) => {
  const c = makeAuth({ turnResult: "CommitRefused", seed });
  const lock = c.env.getHeld(), before = c.env.getRetired();
  c.env.accountHeard({ tab: "peer", subject: "", sure: false });
  await null;
  await null;
  return [lock, c.env.getHeld(), c.env.getRetired() > before, c.resources[0].value.state].join();
};
if (await yielded([]) !== "1,0,true,error") throw new Error("a refused fence kept its lock or its requests: " + await yielded([]));
for (const seed of [
  ["if(result!=='CommitRefused')return result;", "return result;"],
  ["    accountFenceTurn();\n    accountRelease();", "    if(accountFenceTurn()==='Accepted')accountRelease();"],
]) {
  if (await yielded(seed) === "1,0,true,error") throw new Error("seed not refused: " + seed[0]);
}
"#;
    run_bun(script);
}

/// A press that sends an account POST fences before its turn ends. When the turn is refused
/// the POST never leaves, so the tab fences again as for a new login and reads the session,
/// or reports an error. A POST that left stays outstanding. The check runs the request
/// runtime of a published page, and each seed removes one part of the recovery.
#[test]
fn p2_auth_refused_account_press_reads_the_session_again() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/auth-cookie");
    let app = temp.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::copy(fixture.join("app.json"), app.join("app.json")).unwrap();
    let source = fs::read_to_string(fixture.join("app.contract")).unwrap();
    let action = "  action signIn:\n";
    let button = "      button \"Ping\" press=pingNow testId=\"ping\"\n";
    assert!(source.contains(action) && source.contains(button));
    let source = source
        .replace(
            action,
            &format!("  state draft = \"\"\n  action keep:\n    draft = \"kept\"\n{action}"),
        )
        .replace(
            button,
            &format!("{button}      button draft press=keep testId=\"draft\"\n"),
        );
    write(&app, "app.contract", &source);
    let request = Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    };
    let result = build(&request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let page = fs::read_to_string(request.out.join("index.html")).unwrap();
    let runtime = &page[page.find("let s0=").unwrap()..page.find("function patch(").unwrap()];
    let script = r#"
// Presses sign-out on a signed-in page with a draft while the next `refusals` turns cannot
// commit, and reports the press's verdict and what the page holds once it settles.
const pressed = async (refusals, seed = []) => {
  const requests = [], notices = [];
  let refuse = 0;
  if (seed.length && RUNTIME.split(seed[0]).length !== 2) throw new Error("the seed's anchor: " + seed[0]);
  const node = id => "view()[0].children.find(node=>node.attrs['data-testid']==='" + id + "')";
  const page = new Function("r", "location", "addEventListener", "BroadcastChannel", "navigator", "fetch", "setTimeout", "patch", "console",
    RUNTIME.replace(seed[0] ?? "/*no seed*/", seed[1]) + `;return {
      press(id){${node("'+id+'")}.press({stopPropagation(){}});},
      seen(user,login){accountCommit(turn(()=>accountSeen(user,login)));},
      state:()=>[verdict,accountHold,accountTell,resources[accountRows[0]].value[0],${node("draft")}.children[0].text]};`)(
    {}, new URL("http://127.0.0.1:8787/"), () => {},
    class { postMessage(message) { notices.push(message); } },
    { locks: { request: async (name, options, run) => (run || options)() } },
    (url, options) => {
      requests.push(options.method + " " + new URL(url, "http://127.0.0.1:8787/").pathname);
      return new Promise(() => {});
    },
    () => 0,
    () => { if (refuse-- > 0) throw Error("refused"); },
    { error() {} },
  );
  page.seen({ state: "signed-in", subject: "one", error: "" }, "a".repeat(24));
  page.press("draft");
  if (page.state().join() !== "Accepted,false,false,signed-in,kept") throw new Error("setup: " + page.state());
  requests.length = notices.length = 0;
  refuse = refusals;
  page.press("sign-out");
  const verdict = page.state()[0];
  await null;
  await null;
  return [verdict, ...page.state().slice(1), requests.join("+"), notices.length].join();
};
const settled = async seed => [await pressed(0, seed), await pressed(1, seed), await pressed(2, seed), await pressed(Infinity, seed)].join(";");
// Each account reader asks for the session.
const asked = "GET /auth/session+GET /auth/session";
const expected = [
  "Accepted,true,true,signed-out,,POST /auth/sign-out,1",
  "CommitRefused,true,false,signed-out,," + asked + ",0",
  "CommitRefused,true,false,error,," + asked + ",0",
  "CommitRefused,true,false,error,,,0",
].join(";");
if (await settled() !== expected) throw new Error("account press: " + await settled());
const recovery = "if(mutations.some(m=>m.active.some(e=>e.request===request)))return;";
const reset = "accountHold=accountTell=false;";
for (const seed of [[recovery, "return;"], [recovery, ""], [reset, "accountTell=false;"], [reset, "accountHold=false;"]]) {
  if (await settled(seed) === expected) throw new Error("seed not refused: " + seed);
}
"#;
    run_bun(&script.replace("RUNTIME", &format!("{runtime:?}")));
}

#[test]
fn p2_route_window_and_route_session_close_bc_prune_windows_and_stream_blocks_template_breakout() {
    // 1. sdui/stream.rs rejects </template> breakout in any casing.
    for payload in [
        "</template><script>alert(1)</script>",
        "<div>ok</div></template><img src=x onerror=alert(1)>",
        "<div>ok</div></TEMPLATE><span>escaped</span>",
        "<div>ok</div></TeMpLaTe\t>",
    ] {
        assert!(
            exact_static_web::sdui::stream::emit_deferred_slot_template("s1", payload).is_err(),
            "must reject </template breakout: {payload}"
        );
    }
    assert!(exact_static_web::sdui::stream::emit_deferred_slot_template(
        "s1",
        "<div data-exact-island=\"exact-island/a\">Safe</div>"
    )
    .is_ok());

    // 2. route_window.rs closes routeWinBc on pagehide, reopens on persisted pageshow, and prunes closed WindowProxy refs.
    //    route-session.js closes routeAfBc on pagehide and reopens + polls on persisted pageshow.
    let app_src = r#"routes nav
  home "/" Home
    item "/items/:id: uint" Item window=reuse
      when signedIn else redirect login
  login "/login" Login
  notfound NotFound

component App
  state signedIn = true
  action openItem
    openWindow(path("item", 1))
  action logout
    signedIn = false
    nav = reset(nav, "/login")
  provide
    openItem = openItem
    logout = logout
  view
    main navigationKey=`${top(nav).id}`
      outlet

component Home
  inject
    openItem: action
    logout: action
  view
    column
      button press=openItem
        text "Open"
      button press=logout
        text "Out"
component Item
  props
    id: number
  view
    text `${id}`
component Login
  view
    text "Login"
component NotFound
  props
    url: string
  view
    text url
"#;
    let (_tmp, req) = fixture(app_src);
    let env = build(&req);
    assert_eq!(env.exit_code, 0, "{:?}", env.findings);
    let html = fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(
        html.contains(
            "addEventListener('pagehide',()=>{try{routeWinBc?.close();}catch{}routeWinBc=null;})"
        ),
        "route_window must close routeWinBc on pagehide"
    );
    assert!(
        html.contains(
            "addEventListener('pagehide',()=>{try{routeAfBc?.close();}catch{}routeAfBc=null;})"
        ),
        "route-session must close routeAfBc on pagehide"
    );

    // Execute the emitted route_window snippet in Bun to verify pagehide/pageshow + WindowProxy pruning.
    let win_start = html
        .find("const routeWinPolicies=")
        .expect("routeWinPolicies");
    let win_rest = &html[win_start..];
    let win_end = win_rest
        .find("try{routeWinBc?.postMessage({type:'focus',key:name});}catch{}}")
        .expect("end of routeOpenWindow")
        + "try{routeWinBc?.postMessage({type:'focus',key:name});}catch{}}".len();
    let win_code = &win_rest[..win_end];

    let script = format!(
        r#"
const listeners = new Map();
const addEventListener = (t, fn) => {{ (listeners.get(t) || listeners.set(t, []).get(t)).push(fn); }};
const channels = [];
class BroadcastChannel {{
  constructor(name) {{ this.name = name; this.closed = false; channels.push(this); }}
  postMessage() {{}}
  close() {{ this.closed = true; }}
}}
const opened = [];
const window = {{
  name: "",
  open(url, name) {{
    const proxy = {{ url, name, closed: false, focus() {{}}, location: {{ pathname: url, search: "", assign() {{}} }} }};
    opened.push(proxy);
    return proxy;
  }},
  focus() {{}},
}};
const routeAuthGen = "0";
const routeURL = (raw) => ({{ row: {{ name: "item" }}, url: raw, fragment: "" }});
function urlDecode(s) {{ return decodeURIComponent(s); }}
function urlEncode(s) {{ return encodeURIComponent(s); }}

{win_code}

if (channels.length !== 1 || channels[0].closed) throw new Error("expected 1 open routeWinBc");

// Open 3 distinct item windows, close the first two, then open a 4th: closed proxies must be pruned!
routeOpenWindow("/items/1", true);
routeOpenWindow("/items/2", true);
routeOpenWindow("/items/3", true);
if (routeWins.size !== 3) throw new Error(`expected 3 tracked windows, got ${{routeWins.size}}`);
opened[0].closed = true;
opened[1].closed = true;
routeOpenWindow("/items/4", true);
if (routeWins.size !== 2) throw new Error(`closed WindowProxy entries were not pruned: size=${{routeWins.size}}`);

// pagehide closes routeWinBc; persisted pageshow reopens it cleanly.
for (const fn of listeners.get("pagehide") || []) fn({{ persisted: true }});
if (!channels[0].closed || routeWinBc !== null) throw new Error("routeWinBc did not close on pagehide");
for (const fn of listeners.get("pageshow") || []) fn({{ persisted: true }});
if (channels.length !== 2 || channels[1].closed || routeWinBc !== channels[1]) {{
  throw new Error("routeWinBc did not reopen on persisted pageshow");
}}
"#
    );
    run_bun(&script);
}
