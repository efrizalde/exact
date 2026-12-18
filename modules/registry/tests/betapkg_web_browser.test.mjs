// The thirteen Beta packages' Web adapters in real browsers (LLP 1172.008 E7).
//
// A loopback server serves each adapter as written, under `script-src 'self'` with no
// `unsafe-eval`, to a page whose driver (`betapkg_web_browser/driver.mjs`) loads every adapter,
// exercises it against the browser's own APIs (WebCrypto, popups, the clipboard, network and
// viewport events, notifications, sandboxed frames, file choosers, the microphone) and posts
// each check back. The test performs the trusted clicks, network changes, resizes and
// permission grants the driver asks for. Each seed edits one served adapter and the check
// written for its guard fails.
import { afterAll, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { tool } from "../../../tools/browser/paths.mjs";
import { suiteBrowser } from "../../../tools/browser/launch.mjs";
import { withStaticHandler } from "../../../web/tests/route-loading/publication-host.mjs";

const ROOT = resolve(import.meta.dir, "../../..");
const HERE = resolve(import.meta.dir, "betapkg_web_browser");
const PACKAGES = ["auth-session", "background", "clipboard", "device", "keyboard", "local-auth", "local-server", "media", "notifications", "oauth", "photos", "sign-in", "webview"];
const FRAME_ORIGIN = "https://frame.exact.test";
const CSP = `default-src 'self'; script-src 'self'; connect-src 'self' blob:; frame-src ${FRAME_ORIGIN}; img-src 'self' blob:; media-src 'self' blob:`;
const PAGE = `<!doctype html><meta charset="utf-8"><title>Beta packages</title>
<button id="gesture">gesture</button>
<div id="root-a"><input id="input-a"></div><div id="root-b"><input id="input-b"></div>
<div id="frames"></div>
<script type="module" src="/driver.mjs"></script>`;
const FRAME = `<!doctype html><script>
let topNavigation = "allowed";
try { top.location.href = "https://evil.example/"; } catch { topNavigation = "blocked"; }
parent.postMessage({ frame: true, origin: self.origin, topNavigation }, "*");
</script>`;

/** Per engine: launch options, the permissions its context starts with, and the checks it
 * cannot run with the reason the driver gives. */
const ENGINES = {
  chromium: {
    launch: { args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] },
    permissions: ["clipboard-read", "clipboard-write", "microphone", "camera"],
    // The headless shell denies notifications even when the context grants them.
    skips: [
      "notifications: a granted reminder is shown",
      "notifications: destroy cancels a pending reminder",
      "notifications: a repeating reminder that fires after a revoke stops and a later grant shows nothing",
    ],
  },
  firefox: {
    launch: {
      firefoxUserPrefs: {
        "media.navigator.streams.fake": true,
        "media.navigator.permission.disabled": true,
        "dom.events.testing.asyncClipboard": true,
      },
    },
    permissions: [],
    skips: ["clipboard: a read inside a click returns what was written", "clipboard: HTML pastes as plain text"],
  },
};

const html = (body, headers = {}) => new Response(body, { headers: { "content-type": "text/html", ...headers } });
const js = (body) => new Response(body, { headers: { "content-type": "text/javascript" } });
const base64Url = (bytes) => Buffer.from(bytes).toString("base64").replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

/** `source` with each anchor, present exactly once, replaced. */
function mutated(source, edits, file) {
  for (const [anchor, replacement] of edits) {
    const count = source.split(anchor).length - 1;
    if (count !== 1) throw new Error(`seed anchor in ${file} matches ${count} times: ${anchor}`);
    source = source.replace(anchor, replacement);
  }
  return source;
}

const state = { page: null, context: null, seed: null, report: null, idp: null, choosers: 0 };
const server = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  async fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path === "/") return html(PAGE, { "content-security-policy": CSP });
    if (path === "/driver.mjs") return js(readFileSync(resolve(HERE, "driver.mjs")));
    if (path === "/callback.mjs") return js(readFileSync(resolve(HERE, "callback.mjs")));
    if (path === "/callback.html") return html('<!doctype html><script type="module" src="/callback.mjs"></script>', { "content-security-policy": "script-src 'self'" });
    const adapter = /^\/modules\/packages\/([a-z-]+)\/web\/([a-z-]+\.mjs)$/.exec(path);
    if (adapter && PACKAGES.includes(adapter[1]) && !adapter[2].endsWith(".test.mjs")) {
      const rel = `${adapter[1]}/web/${adapter[2]}`;
      let source = readFileSync(resolve(ROOT, "modules/packages", rel), "utf8");
      if (state.seed?.file === rel) source = mutated(source, state.seed.edits, rel);
      return js(source);
    }
    if (path === "/idp/authorize") {
      state.idp.challenge = url.searchParams.get("code_challenge");
      state.idp.stateLength = (url.searchParams.get("state") ?? "").length;
      const returned = url.searchParams.get("mode") === "wrong-state" ? "other" : url.searchParams.get("state");
      return Response.redirect(`${url.origin}/callback.html?code=code-1&state=${encodeURIComponent(returned)}`, 302);
    }
    if (path === "/idp/token" && request.method === "POST") {
      const form = new URLSearchParams(await request.text());
      state.idp.tokenCalls += 1;
      const challenge = base64Url(createHash("sha256").update(form.get("code_verifier") ?? "").digest());
      if (form.get("code") !== "code-1" || challenge !== state.idp.challenge) return new Response("bad verifier", { status: 400 });
      state.idp.verified = true;
      return Response.json({ access_token: "at-1", refresh_token: "rt-1", expires_in: 3600 });
    }
    if (path === "/idp/last") return Response.json(state.idp);
    if (path === "/idp/auth-session") return Response.redirect(`${url.origin}/callback.html?state=${encodeURIComponent(url.searchParams.get("state"))}`, 302);
    if (path === "/idp/hold") return html("<!doctype html><p>waiting</p>");
    if (path === "/action") return Response.json(await act(url.searchParams.get("name"), url.searchParams.get("arg")));
    if (path === "/report" && request.method === "POST") {
      state.report(JSON.parse(await request.text()));
      return new Response("ok");
    }
    return new Response("not found", { status: 404 });
  },
});

/** The trusted input and browser changes the driver asks for. */
async function act(name, arg) {
  try {
    if (name === "click") await state.page.click(arg);
    else if (name === "offline-blip") {
      // Answered first: an offline page cannot read the answer. Offline for 200 ms, then back.
      const context = state.context;
      setTimeout(async () => {
        await context.setOffline(true);
        await Bun.sleep(200);
        await context.setOffline(false);
      }, 50);
    }
    else if (name === "resize") {
      const [width, height] = arg.split("x").map(Number);
      await state.page.setViewportSize({ width, height });
    } else if (name === "grant") await state.context.grantPermissions([arg], { origin: server.url.origin });
    else if (name === "revoke") await state.context.clearPermissions();
    else return { ok: false, error: `unknown action ${name}` };
    return { ok: true };
  } catch (error) {
    return { ok: false, error: String(error?.message ?? error) };
  }
}

const browsers = {};
afterAll(async () => {
  for (const b of Object.values(browsers)) await b.close();
  server.stop(true);
});

/** Loads the driver in a fresh context of `engine` (only `only`'s checks when given) and
 * returns its checks. */
async function run(engine, { only = null, seed = null } = {}) {
  const spec = ENGINES[engine];
  browsers[engine] ??= await suiteBrowser(engine, spec.launch);
  const context = await browsers[engine].newContext({ permissions: spec.permissions, viewport: { width: 1000, height: 700 } });
  await context.route(`${FRAME_ORIGIN}/**`, (route) => route.fulfill({ status: 200, contentType: "text/html", body: FRAME }));
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  state.choosers = 0;
  page.on("filechooser", async (chooser) => {
    state.choosers += 1;
    // The first chooser picks a PNG; a later one stays open until the session ends it.
    if (state.choosers === 1) {
      await chooser.setFiles({ name: "a.png", mimeType: "image/png", buffer: Buffer.from([137, 80, 78, 71, 13, 10, 26, 10, 0]) });
    }
  });
  Object.assign(state, { page, context, seed, idp: { tokenCalls: 0, verified: false } });
  const report = new Promise((resolve) => (state.report = resolve));
  const query = new URLSearchParams({ engine, ...(only ? { only } : {}) });
  await page.goto(`${server.url.origin}/?${query}`);
  const results = await Promise.race([report, Bun.sleep(90_000).then(() => null)]);
  await context.close();
  if (!results) throw new Error(`${engine}: the driver never reported; page errors: ${errors.join("; ")}`);
  return results;
}

const name = (r) => `${r.pkg}: ${r.name}`;

for (const engine of Object.keys(ENGINES)) {
  test(`every Beta package's Web adapter passes in ${engine}`, async () => {
    const results = await run(engine);
    const failed = results.filter((r) => !r.ok).map((r) => `${name(r)}: ${r.detail}`);
    const skipped = results.filter((r) => r.skipped).map(name).sort();
    const packages = new Set(results.map((r) => r.pkg));
    console.log(`${engine}: ${results.length - skipped.length} checks passed, ${skipped.length} skipped, ${failed.length} failed`);
    for (const r of results.filter((r) => r.skipped)) console.log(`  skipped ${name(r)}: ${r.skipped}`);
    expect(failed).toEqual([]);
    expect(skipped).toEqual([...ENGINES[engine].skips].sort());
    for (const pkg of PACKAGES) expect(packages.has(pkg)).toBe(true);
    expect(results.length).toBe(EXPECTED_CHECKS);
  }, 180_000);
}

const EXPECTED_CHECKS = 115;

/** One guard removed from a served adapter, and the check written for it. */
const SEEDS = [
  { tag: "oauth-state", file: "oauth/web/oauth.mjs", edits: [["if (!constantTimeEqual(returnedState, state)) {", "if (false) {"]], fails: "oauth: a callback with another state is refused before the token exchange" },
  { tag: "oauth-s256", file: "oauth/web/oauth.mjs", edits: [["return base64UrlEncode(new Uint8Array(digest));", "return base64UrlEncode(new Uint8Array(digest).reverse());"]], fails: "oauth: WebCrypto S256 challenge matches RFC 7636" },
  { tag: "auth-session-destroy", file: "auth-session/web/auth-session.mjs", edits: [['activeCleanup(makeError("SESSION_DESTROYED"', 'void (makeError("SESSION_DESTROYED"']], fails: "auth-session: destroy ends an open sheet" },
  { tag: "clipboard-activation", file: "clipboard/web/clipboard.mjs", edits: [["if (needsActivation && call.userActivation !== true) {", "if (false) {"]], fails: "clipboard: a read without user activation is refused" },
  { tag: "device-listener", file: "device/web/device.mjs", edits: [['win.removeEventListener("online", onNetworkSignal);', ""]], fails: "device: destroy leaves no listener or interval" },
  { tag: "device-global", file: "device/web/device.mjs", edits: [['export const PACKAGE_ID = "@exact/device";', 'export const PACKAGE_ID = "@exact/device";\nglobalThis.exactDeviceLeak = 1;']], fails: "device: device.mjs loads with no global added" },
  { tag: "keyboard-root", file: "keyboard/web/keyboard.mjs", edits: [["        root.contains(active);", "        true;"]], fails: "keyboard: another session's dismiss leaves the focus" },
  { tag: "webview-sandbox", file: "webview/web/webview.mjs", edits: [['export const DEFAULT_SANDBOX = "allow-scripts allow-forms";', 'export const DEFAULT_SANDBOX = "allow-scripts allow-forms allow-same-origin";']], fails: "webview: the framed page runs in an opaque origin and cannot navigate the top" },
  { tag: "webview-partition", file: "webview/web/webview.mjs", edits: [['    if (partition !== null) {\n      throw new DeclaredRefusalError("attachPartition");\n    }\n', ""]], fails: "webview: a partitioned mount is refused" },
  { tag: "photos-revoke", file: "photos/web/photos.mjs", edits: [["    for (const url of objectUrls) {\n      revokeObjectURL(url);\n    }\n", ""]], fails: "photos: destroy revokes the staged object URLs" },
  { tag: "local-server-refusal", file: "local-server/web/local-server.mjs", edits: [['throw new DeclaredRefusalError("bindLoopback");', "return { listenerId: 1 };"]], fails: "local-server: bindLoopback is the declared Web refusal" },
  { tag: "notifications-permission", file: "notifications/web/notifications.mjs", edits: [["    requireGranted();\n    clearTimer(reminder.id);", "    clearTimer(reminder.id);"]], fails: "notifications: a reminder without the permission is refused and leaves no record" },
  { tag: "sign-in-apple-destroy", file: "sign-in/web/apple.mjs", edits: [["      endActive?.();\n", ""]], fails: "sign-in: destroy ends an Apple sign-in the provider never answers" },
  { tag: "media-fragmented-by-type", file: "media/web/audio.mjs", edits: [["fragmentedMp4 = await hasMovieFragment(blob);", 'fragmentedMp4 = /mp4/i.test(String(rec?.mimeType ?? ""));']], fails: "media: an MP4 recording with one moov and no moof is not fragmented MP4" },
  { tag: "media-moof", file: "media/web/audio.mjs", edits: [['if (type === "moof") return true;', 'if (type === "moof") return false;']], fails: "media: an MP4 recording with a moof box is fragmented MP4" },
  { tag: "media-camera-revoke", file: "media/web/camera.mjs", edits: [["          URLObj.revokeObjectURL(url);\n", ""]], fails: "media: destroy revokes the photo's object URL" },
  { tag: "sign-in-apple-digest-race", file: "sign-in/web/apple.mjs", edits: [["        // A `destroy()` after the digest settled but before this line opens no sheet.\n        ensureAlive();\n", ""]], fails: "sign-in: an Apple destroy after the nonce digest settles opens no sheet" },
  { tag: "sign-in-google-destroy", file: "sign-in/web/google.mjs", edits: [['      attempt?.abort(makeError("SESSION_DESTROYED"', '      void (makeError("SESSION_DESTROYED"']], fails: "sign-in: destroy ends a Google sign-in the prompt never answers" },
  { tag: "once-listener-kept", file: "sign-in/web/google.mjs", edits: [['      controller.signal.removeEventListener("abort", onAbort);\n', ""]], fails: "sign-in: destroy leaves no listener or interval" },
  { tag: "import-listener", file: "device/web/device.mjs", edits: [['export const PACKAGE_ID = "@exact/device";', 'export const PACKAGE_ID = "@exact/device";\nglobalThis.addEventListener("online", () => {});']], fails: "device: destroy leaves no listener or interval" },
  { tag: "notifications-unavailable", file: "notifications/web/notifications.mjs", edits: [["    requireShowable();\n", ""]], fails: "notifications: a page with neither the Notification API nor a service worker refuses a reminder" },
  // The headless Chromium shell keeps notifications denied, so the revoke-and-grant check runs in Firefox.
  { tag: "notifications-revoked-interval", engine: "firefox", file: "notifications/web/notifications.mjs", edits: [["      clearTimer(reminder.id);\n      active.delete(reminder.id);\n", "      active.delete(reminder.id);\n"]], fails: "notifications: a repeating reminder that fires after a revoke stops and a later grant shows nothing" },
  { tag: "background-eval", file: "background/web/background.mjs", edits: [['export const PACKAGE_ID = "@exact/background";', 'export const PACKAGE_ID = "@exact/background";\ntry { eval("1"); } catch {}']], fails: "page: no script was refused by the page's policy (no eval)" },
];

test("each seeded adapter guard fails the check written for it, in chromium unless the seed names an engine", async () => {
  const refused = [];
  for (const seed of SEEDS) {
    const pkg = seed.file.split("/")[0];
    const results = await run(seed.engine ?? "chromium", { only: pkg, seed });
    const failed = results.filter((r) => !r.ok).map(name);
    expect({ seed: seed.tag, failed: failed.includes(seed.fails) }).toEqual({ seed: seed.tag, failed: true });
    refused.push(seed.tag);
    console.log(`${seed.tag}: refused by "${seed.fails}"`);
  }
  expect(refused.length).toBe(SEEDS.length);
}, 600_000);

test("published package commands send named options after an accepted turn on a nested route", async () => {
  const exact = tool(ROOT, "exact", ["-p", "exact-cli", "--bin", "exact"]);
  const app = mkdtempSync(join(tmpdir(), "exact-published-clipboard-"));
  const browser = await suiteBrowser();
  const manifest = {app: {id: "dev.exact.packagecopy", name: "Clipboard"}, packages: ["@exact/clipboard"]};
  const source = `use writeText from "@exact/clipboard"
routes nav:
  home "/":
    entry "/entries/:id"

component App:
  state draft = ""
  state count = 1
  state divisor = 0
  action edit(value: string):
    draft = value
  action refuse:
    writeText(text="refused")
    count = 1 / divisor
  action copy:
    writeText(text=draft)
    writeText(text="finished")
  view:
    column:
      input value=draft input=edit aria-label="Text to copy" testId="draft"
      text top(nav).name testId="active-route"
      text count.toString() testId="count"
      button press=refuse testId="refuse":
        text "Refuse"
      button press=copy testId="copy":
        text "Copy"
`;
  try {
    writeFileSync(join(app, "app.contract"), source);
    function publish(grants, out, development) {
      writeFileSync(join(app, "app.json"), JSON.stringify({...manifest, grants}));
      const args = [exact, "--static-web", "build", app, "--out", out, "--json"];
      if (development) args.push("--dev");
      const result = Bun.spawnSync(args, {cwd: ROOT});
      return JSON.parse(result.stdout.toString());
    }
    const denied = publish([], join(app, "denied"), false);
    expect(denied.findings.map(f => f.message).join(" ")).toContain("clipboard.write");
    for (const dev of [false, true]) {
      const site = join(app, dev ? "dev" : "release");
      const result = publish(["clipboard.write"], site, dev);
      expect(result.verdict, JSON.stringify(result.findings)).toBe("pass");
      writeFileSync(site + ".json", JSON.stringify(result));
      await withStaticHandler(site, async origin => {
        const page = await browser.newPage();
        try {
          await page.addInitScript(() => {
            globalThis.writes = [];
            Object.defineProperty(navigator, "clipboard", {value: {writeText: async text => { writes.push(text); }}});
          });
          await page.goto(new URL("/entries/42", origin).href);
          expect(await page.getByTestId("active-route").textContent()).toBe("entry");
          await page.getByTestId("draft").fill("Field notes 📝");
          await page.getByTestId("refuse").click();
          await page.getByTestId("copy").click();
          await page.waitForFunction(() => writes.includes("finished"), null, {timeout: 3000});
          expect(await page.evaluate(() => writes)).toEqual(["Field notes 📝", "finished"]);
          expect(await page.getByTestId("count").textContent()).toBe("1");
        } finally {
          await page.close();
        }
      });
    }
  } finally {
    await browser.close();
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);

test("a local provider can retry a stopped recording and discard it", async () => {
  const exact = tool(ROOT, "exact", ["-p", "exact-cli", "--bin", "exact"]);
  const app = mkdtempSync(join(tmpdir(), "exact-voice-"));
  const site = join(app, "release");
  const browser = await suiteBrowser("chromium", ENGINES.chromium.launch);
  try {
    writeFileSync(join(app, "app.contract"), `use startAudioRecording, stopAudioRecording, RecordingOutput from "@exact/media"
use recognize from "local/voice"
component App:
  mutation stopped as shape RecordingOutput
  mutation transcript as shape string
  action record:
    startAudioRecording()
  action finish:
    send stopped = stopAudioRecording()
  action attempt(file: string):
    send transcript = recognize(path=file)
  view:
    column:
      button "Record" press=record
      button "Stop" press=finish
      match stopped:
        some(result):
          match result.path:
            some(file):
              button "Recognize" press=attempt(file)
            none:
              text "No clip"
        none:
          text "Waiting"
      text (failed(transcript) ? "Retry" : "Ready")
`);
    const provider = join(app, "modules/voice");
    mkdirSync(join(provider, "web"), {recursive: true});
    writeFileSync(join(provider, "module.contract"), `module:
  requires fs.read
  requires fs.write
  async recognize(path: string) -> string
`);
    writeFileSync(join(provider, "web/index.mjs"), `
export function implementation({storage}) {
  const reads = [];
  return {async recognize({path}) {
    const bytes = new Uint8Array(await storage.fs.readFile(path));
    reads.push([path, [...bytes]]);
    bytes.fill(0);
    if (reads.length === 1) throw Error("recognizer unavailable");
    await storage.fs.rm(path);
    try { await storage.fs.readFile(path); }
    catch (error) { window.result = [reads, error.code]; }
    return "recognized";
  }};
}`);
    function publish(scope) {
      writeFileSync(join(app, "app.json"), JSON.stringify({
        app: {id: "dev.exact.voice", name: "Voice"},
        packages: ["@exact/media", "local/voice"],
        grants: ["media.microphone", "fs.read " + scope, "fs.write " + scope],
      }));
      const build = Bun.spawnSync([exact, "--static-web", "build", app, "--out", site, "--json"], {cwd: ROOT});
      return JSON.parse(build.stdout.toString());
    }
    const denied = publish("app:/tmp2").findings.map(f => f.message).join(" ");
    expect(denied).toContain("fs.read app:/tmp");
    expect(denied).toContain("fs.write app:/tmp");
    const result = publish("app:/tmp");
    expect(result.verdict, JSON.stringify(result.findings)).toBe("pass");
    writeFileSync(site + ".json", JSON.stringify(result));
    await withStaticHandler(site, async origin => {
      const page = await browser.newPage({permissions: ["microphone"]});
      try {
        await page.addInitScript(() => {
          window.chunks = [];
          window.MediaRecorder = class extends MediaRecorder {
            start() {
              this.addEventListener("dataavailable", e => chunks.push(e.data));
              super.start(100);
            }
          };
        });
        await page.goto(origin);
        const click = name => page.getByRole("button", {name}).click({timeout: 5000});
        await click("Record");
        await page.waitForFunction(() => chunks.filter(chunk => chunk.size).length >= 2, null, {timeout: 5000});
        await click("Stop");
        await click("Recognize");
        await page.getByText("Retry", {exact: true}).waitFor({timeout: 5000});
        await click("Recognize");
        await page.waitForFunction(() => window.result, null, {timeout: 5000});
        const [reads, code] = await page.evaluate(() => window.result);
        const bytes = await page.evaluate(async () => [...new Uint8Array(await new Blob(chunks).arrayBuffer())]);
        expect(reads[0][0]).toMatch(/^app:\/tmp\//);
        expect(reads[0][1]).toEqual(bytes);
        expect(reads[1]).toEqual(reads[0]);
        expect(code).toBe("ENOENT");
      } finally {
        await page.close();
      }
    });
  } finally {
    await browser.close();
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);

test("published sign-in passes each configured client ID to its browser SDK", async () => {
  const exact = tool(ROOT, "exact", ["-p", "exact-cli", "--bin", "exact"]);
  const browser = await suiteBrowser();
  const app = mkdtempSync(join(tmpdir(), "exact-published-sign-in-"));
  const site = join(app, "site");
  const apple = "dev.example.notes", google = "notes.apps.googleusercontent.com";
  try {
    writeFileSync(join(app, "app.json"), JSON.stringify({
      app: {id: "dev.exact.notes", name: "Notes"},
      packages: ["@exact/sign-in"],
      grants: ["signin.apple", "signin.google"],
      config: {"@exact/sign-in": {"apple.clientId": apple, "google.serverClientId": google}},
    }));
    writeFileSync(join(app, "app.contract"), `use signInWithApple, signInWithGoogle, SignInCredential from "@exact/sign-in"
component App:
  mutation apple as shape SignInCredential
  mutation google as shape SignInCredential
  action openApple:
    send apple = signInWithApple(nonce="apple-test-12345678")
  action openGoogle:
    send google = signInWithGoogle(nonce="google-test-12345678")
  view:
    column:
      button "Apple" press=openApple
      text (match apple { case some(x) => x.userId, case none => match failure(apple) { case some(e) => e.code, case none => "" } }) testId="Apple"
      button "Google" press=openGoogle
      text (match google { case some(x) => x.userId, case none => match failure(google) { case some(e) => e.code, case none => "" } }) testId="Google"
`);
    const build = Bun.spawnSync([exact, "--static-web", "build", app, "--out", site, "--json"], {cwd: ROOT});
    expect(build.exitCode, build.stdout.toString()).toBe(0);
    writeFileSync(site + ".json", build.stdout);
    await withStaticHandler(site, async origin => {
      const page = await browser.newPage();
      await page.addInitScript(() => {
        // Echo the ID from the SDK request in the subject the app displays.
        const token = (sub, nonce) => "e30." + btoa(JSON.stringify({sub, nonce})) + ".sig";
        window.AppleID = {auth: {
          signIn: ({clientId, nonce}) => ({authorization: {id_token: token(clientId, nonce)}}),
        }};
        let request;
        window.google = {accounts: {id: {
          initialize(options) { request = options; },
          prompt() { request.callback({credential: token(request.client_id, request.nonce)}); },
        }}};
      });
      await page.goto(origin);
      const replies = [];
      for (const provider of ["Apple", "Google"]) {
        await page.getByRole("button", {name: provider}).click();
        replies.push(await page.getByTestId(provider).filter({hasText: /\S/}).textContent());
      }
      await page.close();
      expect(replies).toEqual([apple, google]);
    });
  } finally {
    await browser.close();
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);
