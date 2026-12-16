//! Full live Web vertical-slice E2E test (`LLP 1210.000` Steps 1–3):
//! 1. Verifies `exact_static_web::build` on `apps/hello` emits 0 SDUI files and 0 B delta (`P9`).
//! 2. Builds `apps/notes/assistant.contract` through the real `exact_static_web::build` pipeline,
//!    verifying auto-emitted SRI importmap, `sdui/exact-stream.mjs`, lazy SDUI modules,
//!    `<exact-slot data-exact-surface="remote">`, and strict hash-only `sdui-csp.json`.
//! 3. Serves the actual built site + live Rust-encoded `X3RS` v1/v2 and `X3WD` mortgage+chart
//!    binary endpoints in real headless Chromium, verifying:
//!    - zero console/page/CSP errors under the emitted hash-only CSP header,
//!    - live `X3RS` v1 -> v2 refresh preserving Client Island `<input>` draft state,
//!    - live `X3WD` `<input type="range">` slider drag updating KPI text + SVG `<chart>` geometry
//!      with zero extra HTTP requests,
//!    - real `pointermove` chart scrubbing updating the reticle and callout,
//!    - Tier 2b sandboxed iframe bridge origin/bounds checks.

use exact_sdui_server::assistant;
use exact_static_web::Build;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn b64(bytes: &[u8]) -> String {
    exact_sdui_host::encode_base64(bytes)
}

#[test]
fn hello_build_emits_zero_sdui_bytes_and_notes_assistant_runs_live_in_chromium() {
    let root = repo_root();

    // 1. P9 zero-cost check: `apps/hello` must emit zero SDUI modules and no `sdui-csp.json`.
    let hello_dir = tempfile::tempdir().unwrap();
    let hello_out = hello_dir.path().join("site");
    let hello_env = exact_static_web::build(&Build {
        app: root.join("apps/hello"),
        out: hello_out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        hello_env.exit_code, 0,
        "apps/hello build failed: {:?}",
        hello_env.findings
    );
    assert!(
        !hello_out.join("sdui").exists(),
        "hello must emit 0 SDUI files"
    );
    assert!(
        !hello_out.join("sdui-csp.json").exists(),
        "hello must emit no sdui-csp.json"
    );

    // 2. Build `apps/notes/assistant.contract` through the real `exact_static_web::build` publisher!
    let app_dir = tempfile::tempdir().unwrap();
    let app_src = std::fs::read_to_string(root.join("apps/notes/assistant.contract")).unwrap();
    std::fs::write(app_dir.path().join("app.contract"), &app_src).unwrap();
    std::fs::write(
        app_dir.path().join("app.json"),
        r#"{"name":"Notes Assistant","lang":"en","app":{"id":"com.exact.notes.assistant","name":"Notes Assistant"}}"#,
    )
    .unwrap();
    let out_dir = app_dir.path().join("site");
    let env = exact_static_web::build(&Build {
        app: app_dir.path().to_path_buf(),
        out: out_dir.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env.exit_code, 0,
        "apps/notes/assistant.contract web build failed: {:?}",
        env.findings
    );

    let index_html = std::fs::read_to_string(out_dir.join("index.html")).unwrap();
    assert!(
        index_html.contains("data-exact-surface=\"remote\""),
        "expected <exact-slot data-exact-surface=\"remote\"> in emitted index.html"
    );
    assert!(
        index_html.contains("<script type=\"importmap\">"),
        "expected build-closed importmap in emitted index.html"
    );
    assert!(
        index_html.contains("src=\"/sdui/exact-stream.mjs\""),
        "expected external async exact-stream.mjs in emitted index.html"
    );
    for m in [
        "sdui/exact-stream.mjs",
        "sdui/host-core.mjs",
        "sdui/cell-graph.mjs",
        "sdui/chart.mjs",
        "sdui/webview-bridge.mjs",
        "sdui-csp.json",
    ] {
        assert!(out_dir.join(m).exists(), "missing emitted SDUI asset {m}");
    }

    let csp_manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out_dir.join("sdui-csp.json")).unwrap()).unwrap();
    let index_csp = csp_manifest["policies"]["index.html"]
        .as_str()
        .expect("strict CSP policy for index.html");
    assert!(
        !index_csp.contains("unsafe-inline") && !index_csp.contains("unsafe-eval"),
        "emitted CSP must remain strict hash-only: {index_csp}"
    );

    // 3. Encode real X3RS (v1 + v2) and X3WD (mortgage + 30-year amortization chart) binary frames.
    let [x3rs_v1, x3rs_v2] = [1, 2].map(|version| assistant::screen("Recent", version));
    let x3wd_skel = assistant::mortgage();

    // 4. Launch real headless Chromium if installed on this host (matching web/src/sdui/stream.rs).
    let chrome = std::env::var("CHROME")
        .ok()
        .filter(|p| std::path::Path::new(p).exists())
        .or_else(|| {
            let p = "/usr/bin/google-chrome";
            std::path::Path::new(p).exists().then(|| p.to_string())
        });
    let Some(chrome_path) = chrome else {
        return;
    };
    if !root.join("node_modules/playwright-core").exists() {
        return;
    }

    let cfg = serde_json::json!({
        "chromePath": chrome_path,
        "siteDir": out_dir.to_string_lossy(),
        "csp": index_csp,
        "x3rsV1": b64(&x3rs_v1),
        "x3rsV2": b64(&x3rs_v2),
        "x3wdMortgage": b64(&x3wd_skel),
    });

    let script = r##"
import fs from "node:fs";
import path from "node:path";
import http from "node:http";
import { chromium } from "playwright-core";

const cfg = JSON.parse(process.env.EXACT_LIVE_CFG);
const x3rsV1 = Buffer.from(cfg.x3rsV1, "base64");
const x3rsV2 = Buffer.from(cfg.x3rsV2, "base64");
const x3wdMortgage = Buffer.from(cfg.x3wdMortgage, "base64");
let x3wdFetches = 0;

const server = http.createServer((req, res) => {
  const url = (req.url || "/").split("?")[0];
  if (url === "/x3rs/v1") {
    res.writeHead(200, { "content-type": "application/vnd.exact.x3rs+bin" });
    res.end(x3rsV1);
    return;
  }
  if (url === "/x3rs/v2") {
    res.writeHead(200, { "content-type": "application/vnd.exact.x3rs+bin" });
    res.end(x3rsV2);
    return;
  }
  if (url === "/x3wd/mortgage") {
    x3wdFetches += 1;
    res.writeHead(200, { "content-type": "application/vnd.exact.x3wd+bin" });
    res.end(x3wdMortgage);
    return;
  }
  const rel = url === "/" ? "index.html" : url.replace(/^\/+/, "");
  const full = path.join(cfg.siteDir, rel);
  if (!full.startsWith(cfg.siteDir) || !fs.existsSync(full)) {
    res.writeHead(404);
    res.end("not found");
    return;
  }
  const ct = full.endsWith(".mjs") || full.endsWith(".js")
    ? "text/javascript; charset=utf-8"
    : full.endsWith(".json")
      ? "application/json; charset=utf-8"
      : "text/html; charset=utf-8";
  const headers = { "content-type": ct };
  if (rel === "index.html") headers["content-security-policy"] = cfg.csp;
  res.writeHead(200, headers);
  res.end(fs.readFileSync(full));
});

await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = server.address().port;
const base = `http://127.0.0.1:${port}`;

const browser = await chromium.launch({
  executablePath: cfg.chromePath,
  headless: true,
  args: ["--no-sandbox", "--disable-gpu"],
});

try {
  const page = await browser.newPage({ viewport: { width: 1024, height: 800 } });
  const errors = [];
  const cspViolations = [];
  page.on("pageerror", (e) => errors.push(`pageerror:${e.message}`));
  page.on("console", (m) => { if (m.type() === "error") errors.push(`console:${m.text()}`); });
  await page.addInitScript(() => {
    window.__csp = [];
    document.addEventListener("securitypolicyviolation", (e) => {
      window.__csp.push(`${e.effectiveDirective}:${e.blockedURI}`);
    });
  });

  // Intercept `apps/notes/assistant.contract`'s declared https://notes.example/* fetches so the
  // compiled Contract resource runtime renders real chat rows including `<widget-surface>`!
  await page.route("https://notes.example/**", async (route) => {
    const reqUrl = route.request().url();
    if (reqUrl.includes("/assistant/messages")) {
      await route.fulfill({
        status: 200,
        contentType: "application/json",
        headers: { "access-control-allow-origin": "*" },
        body: JSON.stringify([
          { id: "m1", role: "assistant", body: "Here is your mortgage estimate:", hasWidget: true },
        ]),
      });
    } else if (reqUrl.includes("/screens/assistant")) {
      await route.fulfill({
        status: 200,
        contentType: "application/vnd.exact.x3rs+bin",
        headers: { "access-control-allow-origin": "*" },
        body: x3rsV1,
      });
    } else {
      await route.fulfill({ status: 200, contentType: "application/json", body: "{}" });
    }
  });

  await page.goto(`${base}/`, { waitUntil: "networkidle" });
  try {
    await page.waitForSelector('[data-exact-surface="widget"]', { timeout: 5000 });
  } catch (e) {
    const htmlNow = await page.evaluate(() => document.body.innerHTML);
    const cspNow = await page.evaluate(() => window.__csp || []);
    throw new Error(`waitForSelector failed: ${e.message}\nerrors=${JSON.stringify(errors)}\ncsp=${JSON.stringify(cspNow)}\nbody=${htmlNow.slice(0, 1200)}`);
  }

  // Drive live X3RS v1 -> island edit -> X3RS v2 refresh, live X3WD slider + SVG chart + scrub,
  // and Tier 2b artifact iframe bridge strictly through the emitted SRI importmap!
  const result = await page.evaluate(async () => {
    const core = await import("exact-sdui/host-core");
    const cells = await import("exact-sdui/cell-graph");
    const chart = await import("exact-sdui/chart");
    const webview = await import("exact-sdui/webview-bridge");

    // 1. Live X3RS mount into emitted <exact-slot data-exact-surface="remote"> + Client Island preservation
    const remoteSlot = document.querySelector('[data-exact-surface="remote"]');
    if (!remoteSlot) throw new Error("Missing emitted <remote-surface> slot");

    const islands = {
      NoteComposer(hostEl) {
        const slotDiv = document.createElement("div");
        slotDiv.setAttribute("data-exact-island-slot", "header");
        const input = document.createElement("input");
        input.className = "island-draft";
        hostEl.appendChild(slotDiv);
        hostEl.appendChild(input);
      },
    };

    const r1Bytes = new Uint8Array(await (await fetch("/x3rs/v1")).arrayBuffer());
    const sk1 = core.decodeFrame(r1Bytes, core.MAGIC_X3RS);
    core.patchRemoteDom(remoteSlot, sk1, islands);
    const v1Text = remoteSlot.textContent;
    const draftInput = remoteSlot.querySelector(".island-draft");
    draftInput.value = "My unsaved note draft";

    const r2Bytes = new Uint8Array(await (await fetch("/x3rs/v2")).arrayBuffer());
    const sk2 = core.decodeFrame(r2Bytes, core.MAGIC_X3RS);
    core.patchRemoteDom(remoteSlot, sk2, islands);
    if (remoteSlot.querySelector("[data-exact-island-slot]").textContent !== "Recent Notes v2" ||
        remoteSlot.firstElementChild.lastElementChild.textContent !== "Next note") {
      throw new Error("NoteComposer must contain its header and leave the next note outside");
    }
    const preservedDraft = remoteSlot.querySelector(".island-draft").value;

    // 2. Live X3WD mount directly into the app-rendered `<widget-surface>` from `apps/notes/assistant.contract`!
    const widgetHost = document.querySelector('[data-exact-surface="widget"]');
    if (!widgetHost) throw new Error("Missing app-rendered <widget-surface>");
    widgetHost.replaceChildren();

    const wBytes = new Uint8Array(await (await fetch("/x3wd/mortgage")).arrayBuffer());
    const wsk = core.decodeFrame(wBytes, core.MAGIC_X3WD);
    const graph = new cells.WidgetCellGraph(wsk);
    const leaves = { mountChart: chart.mountChart, formatNumber: cells.formatNumber };
    core.patchWidgetDom(widgetHost, wsk, graph, () => {}, leaves);

    const sliders = widgetHost.querySelectorAll('input[type="range"]');
    const loanSlider = sliders[0];
    const yearsSlider = sliders[1];
    const initialSlider = loanSlider.value;
    const initialText = widgetHost.textContent;
    const initialAxes = widgetHost.querySelector(".exact-chart-axes")?.textContent || "";
    const initialPath = widgetHost.querySelector("svg path")?.getAttribute("d") || "";
    const gradId = widgetHost.querySelector("svg linearGradient")?.getAttribute("id") || "";

    // Drag loan slider from 400000 -> 600000 directly in Chromium DOM (0 server round-trips!)
    loanSlider.value = "600000";
    loanSlider.dispatchEvent(new Event("input", { bubbles: true }));

    const updatedText = widgetHost.textContent;
    const updatedAxes = widgetHost.querySelector(".exact-chart-axes")?.textContent || "";

    // Drag term slider from 30 -> 15 years -> updates SVG chart vertex geometry (30 -> 15 points)!
    yearsSlider.value = "15";
    yearsSlider.dispatchEvent(new Event("input", { bubbles: true }));
    const updatedPath = widgetHost.querySelector("svg path")?.getAttribute("d") || "";

    // Scrub the rendered SVG chart with a real pointermove event
    const svg = widgetHost.querySelector("svg");
    const box = svg.getBoundingClientRect();
    svg.dispatchEvent(new PointerEvent("pointermove", {
      bubbles: true,
      clientX: box.left + box.width * 0.5,
      clientY: box.top + box.height * 0.5,
    }));
    const scrubLabel = widgetHost.querySelector(".exact-chart-callout")?.textContent || "";
    const reticleOpacity = widgetHost.querySelector("svg line")?.getAttribute("opacity") || "";

    // 3. Tier 2b artifact bridge origin & sandbox enforcement
    let sameOriginBlocked = false;
    try {
      webview.mountBridge(document, window, document.createElement("div"), {
        origin: location.origin,
        parent: location.origin,
      });
    } catch { sameOriginBlocked = true; }
    const sheetHost = document.createElement("div");
    const events = [];
    const iframe = webview.mountBridge(document, window, sheetHost, {
      origin: "https://w-test.exact.invalid",
      parent: "https://app.exact.invalid",
      id: "art-42",
      actions: ["save_note"],
      on: (a, p) => events.push([a, p]),
    });
    const iframeSandbox = iframe.getAttribute("sandbox");
    const iframeReferrer = iframe.getAttribute("referrerpolicy");
    // Spoofed origin message MUST be dropped.
    window.dispatchEvent(new MessageEvent("message", {
      origin: "https://evil.example",
      data: { t: "e", g: true, a: "save_note", p: { pwn: 1 } },
    }));

    return {
      v1Text, preservedDraft,
      initialSlider, initialText, updatedText,
      initialAxes, updatedAxes,
      initialPath, updatedPath, gradId,
      scrubLabel, reticleOpacity,
      sameOriginBlocked, iframeSandbox, iframeReferrer,
      spoofedEvents: events.length,
      csp: window.__csp,
    };
  });

  if (errors.length) throw new Error(`Browser errors: ${errors.join("; ")}`);
  if (result.csp.length) throw new Error(`CSP violations: ${result.csp.join("; ")}`);
  if (!result.v1Text.includes("Recent Notes v1")) throw new Error(`v1 missing: ${result.v1Text}`);
  if (result.preservedDraft !== "My unsaved note draft") throw new Error(`island draft lost: ${result.preservedDraft}`);
  if (result.initialSlider !== "400000") throw new Error(`slider init mismatch: ${result.initialSlider}`);
  if (!result.initialText.includes("$2,528.27")) throw new Error(`initial KPI mismatch: ${result.initialText}`);
  if (!result.updatedText.includes("$3,792.41")) throw new Error(`updated KPI mismatch: ${result.updatedText}`);
  if (!result.initialAxes || !result.updatedAxes || result.initialAxes === result.updatedAxes) {
    throw new Error(`Chart axes did not update on loan drag: ${result.initialAxes} vs ${result.updatedAxes}`);
  }
  if (!result.gradId.startsWith("x3a-")) throw new Error(`un-namespaced svg gradient: ${result.gradId}`);
  if (!result.initialPath || !result.updatedPath || result.initialPath === result.updatedPath) {
    throw new Error("SVG chart path did not update on term slider drag");
  }
  if (!result.scrubLabel.includes("$")) throw new Error(`scrub callout missing USD: ${result.scrubLabel}`);
  if (result.reticleOpacity !== "1") throw new Error(`scrub reticle hidden: ${result.reticleOpacity}`);
  if (!result.sameOriginBlocked) throw new Error("Tier 2b bridge failed to reject same-origin/http");
  if (result.iframeSandbox !== "allow-scripts") throw new Error(`bad sandbox: ${result.iframeSandbox}`);
  if (result.iframeReferrer !== "no-referrer") throw new Error(`bad referrer: ${result.iframeReferrer}`);
  if (result.spoofedEvents !== 0) throw new Error(`spoofed origin accepted: ${result.spoofedEvents}`);
  if (x3wdFetches !== 1) throw new Error(`slider drag caused server round-trip: fetches=${x3wdFetches}`);

  console.log("LIVE_CHROMIUM_OK");
} finally {
  await browser.close();
  server.close();
}
"##;

    let out = Command::new("node")
        .args(["--input-type=module", "-e", script])
        .current_dir(&root)
        .env("EXACT_LIVE_CFG", cfg.to_string())
        .output()
        .expect("node must launch headless Chromium E2E test");
    assert!(
        out.status.success(),
        "Live Chromium Notes Assistant E2E failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("LIVE_CHROMIUM_OK"),
        "expected LIVE_CHROMIUM_OK marker"
    );
}
