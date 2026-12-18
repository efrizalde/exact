import { spawn, spawnSync } from "node:child_process";

import { createHash } from "node:crypto";

import { accessSync, constants, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, rmdirSync, statSync, unlinkSync, writeFileSync } from "node:fs";

import { homedir, tmpdir } from "node:os";

import { delimiter, dirname, resolve } from "node:path";

import { createRequire } from "node:module";

import { fileURLToPath } from "node:url";

import { types as utilTypes } from "node:util";

const ROOT = resolve(fileURLToPath(new URL('../..', import.meta.url)));

/** Preserve the original operation failure and any owned cleanup handle. */
export function retainCleanupError(error, failure) {
  error.message += `; cleanup: ${failure.message}`;
  error.cleanupError = failure;
}

/** Browser-process diagnostics that do not describe the page or Exact. Page
 * exceptions and console errors arrive over CDP separately and remain logs. */
export function browserDiagnosticNoise(line) {
  return /crashpad|updater|gcm|VERBOSE|DevTools listening/i.test(line)
    // Linux without a session bus or GSettings schemas: Chrome's dbus client and GLib report it on every launch.
    || /:ERROR:dbus\/(bus|object_proxy)\.cc:\d+\] (Failed to connect to the bus|Failed to call method: org\.freedesktop\.DBus)/.test(line) || /GLib-GIO-CRITICAL \*\*: [\d:.]+: g_settings_schema_source_lookup: assertion 'source != NULL' failed$/.test(line)
    || /CVDisplayLinkCreateWithCGDisplay failed|CVReturn:\s*-6670/i.test(line)
    // macOS Chrome's allocator shim, at every launch with no page loaded (Chrome 154; the app
    // read it as an Exact or wasm fault), and its on-device model service starting. Neither is the page's.
    || /^Trying to load the allocator multiple times\. This is \*not\* supported\.$|^Created TensorFlow Lite XNNPACK delegate for CPU\.$/.test(line)
    // The browser process checking the renderer's paint-timing report
    // against itself (two paints in one frame, image before first): its
    // bookkeeping, not the page's. The page's own errors come over CDP.
    || /\bpage_load_metrics_update_dispatcher\.cc:\d+\] Invalid first_\w+ [\d.]+ s for \w+ [\d.]+ s$/.test(line);
}

/** Only the caller's throwaway browser profile. Bun 1.4.2 on Windows ignores
 * rmSync's maxRetries: a real sharing lock fails in <1 ms. Yield between bounded
 * attempts so browser shutdown can finish; a persistent lock still fails. */
export async function removeBrowserProfile(profile) {
  for (let attempt = 0; ; attempt++) {
    try { rmSync(profile, {recursive:true, force:true}); return; }
    catch (error) {
      if (attempt === 5 || !['EBUSY','ENOTEMPTY','EPERM'].includes(error.code)) throw error;
      await new Promise(resolve => setTimeout(resolve, 100 * (attempt + 1)));
    }
  }
}

/** A drive's Chrome quits as a person's does; its process group is killed after a crash or the shutdown deadline.
 * A named store's Chrome writes `localStorage` only at shutdown, and a branded
 * Chrome on macOS removes the copy of its bundle it made at launch (`…/X/com.google.Chrome.code_sign_clone/`) only on
 * a clean exit. Its exit, not its reply, is waited for: Chrome often closes the pipe before it answers.
 * Branded Chrome can take over four seconds after closing its pipe to exit. Give it ten seconds;
 * forced termination has two more. A caller must retain the profile if termination fails. */
export async function quitBrowser(child, cdp, exited, { ms = 10000, kill = () => process.kill(-child.pid, 'SIGKILL') } = {}) {
  if (!child.pid) return;
  let timer, finished;
  try { cdp?.send('Browser.close', {}, undefined, ms).catch(() => {}); } catch {}
  try {
    finished = await Promise.race([exited.then(() => true), new Promise(resolve => {
      timer = setTimeout(() => resolve(false), ms);
    })]);
  }
  finally { clearTimeout(timer); }
  if (finished && child.exitCode === 0) return;
  try { kill(); } catch {}
  try {
    await Promise.race([exited, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(`Chrome ${child.pid} did not exit`)), 2000);
    })]);
  } finally { clearTimeout(timer); }
  if (child.exitCode === null && child.signalCode === null) throw new Error(`Chrome ${child.pid} did not exit`);
}

/** The helper never establishes browser exit; both recorded children must exit.
 * `terminate` is the owned helper-spawn boundary used by the refusal fixtures. */
export async function closeWindowsBrowser(child, cdp, exited, profile, terminate = pid =>
  spawn('taskkill', ['/PID', String(pid), '/T', '/F'], {windowsHide:true, stdio:['ignore','pipe','pipe']})) {
  const start = performance.now(), elapsed = () => Math.round(performance.now() - start);
  const detail = {}, wait = async promise => {
    let timer;
    try { return await Promise.race([promise.then(() => true), new Promise(resolve => { timer = setTimeout(() => resolve(false), 2000); })]); }
    finally { clearTimeout(timer); }
  };
  const bounded = value => value == null ? null : String(value).slice(-2048);
  const didExit = process => process.exitCode !== null || process.signalCode !== null;
  if (cdp) {
    try { await cdp.send('Browser.close', {}, undefined, 2000); detail.cdp = {outcome:'reply', ms:elapsed()}; }
    catch (error) { detail.cdp = {error:bounded(error.message), ms:elapsed()}; }
    await wait(exited);
  }
  detail.graceMs = elapsed();
  let helper, helperExit = Promise.resolve();
  if (!didExit(child)) {
    const began = performance.now();
    const info = detail.taskkill = {pid:null, status:null, signal:null, error:null, stdout:'', stderr:'', deadline:false};
    try {
      helper = terminate(child.pid);
      info.pid = helper.pid ?? null;
      for (const name of ['stdout','stderr']) {
        helper[name]?.setEncoding('utf8');
        helper[name]?.on('data', data => { info[name] = bounded(info[name] + data); });
        helper[name]?.on('error', error => { info[`${name}Error`] = bounded(error.message); });
      }
      helperExit = new Promise(resolve => {
        helper.once('exit', () => { info.ms = Math.round(performance.now() - began); resolve(); });
        helper.on('error', error => {
          info.error = bounded(error.message);
          // Failed spawn owns no process. An error on a launched child is not exit.
          if (!helper.pid) resolve();
        });
      });
      if (!await wait(helperExit)) {
        info.deadline = true;
        try { info.killSent = helper.kill('SIGKILL'); }
        catch (error) { info.killError = bounded(error.message); }
      }
    } catch (error) { info.error = bounded(error.message); }
    info.waitMs = Math.round(performance.now() - began);
  }
  // Reap the helper and observe Chrome concurrently within the existing final
  // wait. Neither helper success nor closed output pipes certify either exit.
  await wait(Promise.all([exited, helperExit]));
  const helperLive = helper?.pid && !didExit(helper);
  if (helper) {
    Object.assign(detail.taskkill, {status:helper.exitCode, signal:helper.signalCode});
    helper.stdout?.destroy(); helper.stderr?.destroy();
  }
  if (!didExit(child) || helperLive) {
    Object.assign(detail, {totalMs:elapsed(), exitCode:child.exitCode, signalCode:child.signalCode});
    const reason = !didExit(child) ? `Chrome ${child.pid} did not exit` : `Chrome termination helper ${helper.pid} did not exit`;
    const error = new Error(`${reason}; owned profile retained at ${profile}; shutdown ${JSON.stringify(detail)}`);
    if (helperLive) error.ownedHelper = helper;
    throw error;
  }
}

/** Where a web drive's named scratch store lives (`--storage <name>`), kept between drives: Chrome's profile for it, beside the native stores' cache
 * (agent-test.mjs `storeBase`), and the port its page is served on — an origin's storage is its host and port's, so
 * one name is one port, from its hash, below the ephemeral range. A store is its app's: its id's and its directory's
 * (LLP 1116.004 D8), so two apps of one id never open each other's. */
/** The store a drive with `env` uses: the driver's environment under the drive's own, as `runTests` places and removes
 * it and a native host sees it . `app` is resolveApp's: its `id` and `dir`. */
export const driveStore = (app, storage, env, platform = process.platform) => {
  const launched = { ...process.env, ...(env ?? {}) };
  return webStore(app, storage, launched, launched.HOME || homedir(), platform);
};

/** An app directory's twelve hex digits, which name its development stores: a drive's profiles here, and the
 * page's own storage in a development web build (host/web-js/build.mjs `DEVELOPMENT_STORE`). `dir` is canonical
 * (resolveApp's, through symlinks), so one app has one digest however it was reached. */
export const appDigest = dir => createHash('sha256').update(dir).digest('hex').slice(0, 12);

/** A host file as a development web build ships it for the app at `dir`: its `DEVELOPMENT_STORE` names the app's
 * own store (storage-environment.js, rt.js `Kept`). A release ships the file as written, null: the id alone. */
export const developmentStore = (code, dir) => code.replaceAll('const DEVELOPMENT_STORE = null;', `const DEVELOPMENT_STORE = ${JSON.stringify(appDigest(dir))};`);

export function webStore({ id, dir }, storage, env = process.env, home = homedir(), platform = process.platform) {
  if (!id || !dir) throw new Error('webStore: an app\'s id and directory name its store');
  const cache = platform === 'darwin' ? resolve(home, 'Library/Caches') : env.XDG_CACHE_HOME?.startsWith('/') ? env.XDG_CACHE_HOME : resolve(home, '.cache');
  const digest = appDigest(dir), base = resolve(cache, 'exact', id, `agent-web-${digest}`);
  return { base, profile: resolve(base, storage), port: 20000 + createHash('sha256').update(`${id}/${digest}/${storage}`).digest().readUInt32BE(0) % 28000 };
}

/** Chrome's flags for conformance's network (host/web-js/conformance/net.mjs), when
 *  `EXACT_NET_PROXY` names its proxy: every outside request goes through it, loopback
 *  (the page's own server) excepted, and its run's certificate is trusted by its SPKI
 *  digest (`EXACT_NET_SPKI`). */
export function netFlags(environment = process.env) {
  if (!environment.EXACT_NET_PROXY) return [];
  return [`--proxy-server=http://${environment.EXACT_NET_PROXY}`, `--ignore-certificate-errors-spki-list=${environment.EXACT_NET_SPKI}`,
    // Chrome's implicit bypass covers link-local addresses too: `<-loopback>` drops it, and loopback is named instead
    '--proxy-bypass-list=<-loopback>;127.0.0.1;localhost;[::1]',
    // Chrome's own services (sign-in, updates, safe browsing), which would otherwise ask the proxy for Google's hosts
    '--disable-background-networking', '--disable-sync', '--no-pings', '--disable-domain-reliability', '--disable-client-side-phishing-detection',
    '--disable-features=AutofillServerCommunication,OptimizationHints,MediaRouter,CertificateTransparencyComponentUpdater,NetworkTimeServiceQuerying'];
}

/** Playwright's launch and context options for the same network: Firefox and WebKit through the
 *  proxy, loopback direct, and the run's certificate accepted (Playwright has no SPKI pin). */
export function netOptions(environment = process.env) {
  if (!environment.EXACT_NET_PROXY) return { launch: {}, context: {} };
  return { launch: { proxy: { server: `http://${environment.EXACT_NET_PROXY}`, bypass: '127.0.0.1,localhost' } }, context: { ignoreHTTPSErrors: true } };
}

/** The one port a web drive's page is served on, `--port <n>` else `EXACT_PORT`, or null for the default (a free port;
 * a named store's from its hash). Builders on a shared machine must keep every listener in an assigned range. A test run serves its tests on it one at a time. A named store's data is its origin's,
 * so drive one store on one port. */
export function webPort(flag, env = process.env) {
  const given = flag ?? env.EXACT_PORT;
  if (given === undefined || given === '') return null;
  const port = Number(given);
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error(`${flag === undefined ? 'EXACT_PORT' : '--port'} ${given}: a port number, 1–65535`);
  return port;
}

/** Temporary tests own a fresh page origin; a persistent named drive keeps its port. */
export function webPortRange(env = process.env) {
  if (env.PORT_LO === undefined && env.PORT_HI === undefined) return null;
  const lo = Number(env.PORT_LO), hi = Number(env.PORT_HI);
  if (!Number.isInteger(lo) || !Number.isInteger(hi) || lo < 1 || hi > 65535 || lo > hi)
    throw new Error(`PORT_LO/PORT_HI must name an inclusive port range, 1–65535 (got ${env.PORT_LO}/${env.PORT_HI})`);
  return [lo, hi];
}

export function drivePagePort(fixed, kept, temporary = false, env = process.env) {
  if (fixed != null) return fixed;
  const range = webPortRange(env), port = !temporary ? kept?.port : null;
  return port != null && (!range || (port >= range[0] && port <= range[1])) ? port : 0;
}

/** Listen on `port` (0: any free one). A named port still held is asked again for `ms`: the run's last page, or the
 * last run's, can still be letting go of it . `named` (`--port`/EXACT_PORT)
 * says so in the refusal, and when the port is in Linux's ephemeral range, which any outgoing connection can borrow. */
export async function listenOn(server, port, host = '127.0.0.1', ms = port ? 2000 : 0, named = false, env = process.env) {
  const range = port === 0 ? webPortRange(env) : null;
  if (range) {
    for (let candidate = range[0]; candidate <= range[1]; candidate++) {
      try { return await listenOn(server, candidate, host, 0, false, {}); }
      catch (error) { if (error.code !== 'EADDRINUSE') throw error; }
    }
    throw Object.assign(new Error(`ports ${range[0]}–${range[1]} (PORT_LO/PORT_HI) are all in use`), {code: 'EADDRINUSE'});
  }
  for (const end = Date.now() + ms; ; await new Promise((r) => setTimeout(r, 100))) {
    try {
      return await new Promise((ok, fail) => {
        const listening = () => { server.off('error', failed); ok(server.address().port); }, failed = (e) => { server.off('listening', listening); fail(e); };
        server.once('error', failed).once('listening', listening).listen(port, host);
      });
    }
    catch (e) {
      if (e.code === 'EADDRINUSE' && Date.now() < end) { server.close(() => {}); continue; }
      if (e.code !== 'EADDRINUSE' || !named) throw e;
      let range = null; try { range = readFileSync('/proc/sys/net/ipv4/ip_local_port_range', 'utf8').trim().split(/\s+/).map(Number); } catch {}
      const borrowed = range && port >= range[0] && port <= range[1] ? `; it is in this machine's ephemeral range (${range[0]}–${range[1]}), which outgoing connections borrow for a while, so a port outside it is steadier` : '';
      throw Object.assign(new Error(`port ${port} (--port or EXACT_PORT) is in use: another drive or program holds it${borrowed}`), { code: e.code });
    }
  }
}

/** A launching Chrome's stderr, unfiltered: the last lines, and the first fatal one, which the native stack trace
 * after it pushes out of any tail. */
export function launchLog(limit = 8) {
  const log = { tail: [], fatal: null, add(line) {
    if (!log.fatal && /:FATAL:|\bCheck failed\b/.test(line)) log.fatal = line;
    log.tail.push(line); if (log.tail.length > limit) log.tail.shift();
  } };
  return log;
}

/** Why Chrome did not start or answer, from its `launchLog` (the pipe only closes). */
export function launchFailure(error, log, { alive, chrome, env = process.env }) {
  const tail = log.tail.slice(-6), lines = log.fatal && !tail.includes(log.fatal) ? [log.fatal, '…', ...tail] : tail;
  const temp = env.TMPDIR || tmpdir(), socket = /Socket path too long/i.test(log.fatal ?? '')
    ? `\nChrome keeps a Unix socket under TMPDIR (${temp}, ${temp.length} characters), and a socket's path must fit in 107 bytes: give the drive a shorter TMPDIR.` : '';
  return new Error(`Chrome ${alive ? 'did not answer' : 'did not start'} (${error.message}); CHROME=${chrome}\n${lines.map(l => '  chrome: ' + l).join('\n') || '  (it printed nothing)'}${socket || (alive ? '' : '\nSet CHROME to a browser that runs here.')}`);
}

// Desktop input, matching Viewport::default() even on headless Linux without devices.
// Blink's ui::PointerType fine is 4; ui::HoverType hover is 2. CDP emulation can override them.
export const DESKTOP_INPUT = '--blink-settings=primaryPointerType=4,availablePointerTypes=4,primaryHoverType=2,availableHoverTypes=2';

/** The needs that take Playwright's full Chromium (Chrome for Testing, run with `--headless=new`) in place of its
 * headless shell: WebGPU and WebGL on the GPU (the shell has only SwiftShader, whose fallback adapter a GPU app takes
 * silently and then draws wrong), the PDF viewer, HEVC, the back/forward cache (the shell restores no page
 * from it), and timings that should match a person's browser. */
export const CHROMIUM_NEEDS = ['gpu', 'pdf', 'hevc', 'bfcache', 'perf'];

const SHELL = { 'darwin-arm64': 'chrome-headless-shell-mac-arm64', 'darwin-x64': 'chrome-headless-shell-mac-x64',
  'linux-x64': 'chrome-headless-shell-linux64', 'linux-arm64': 'chrome-headless-shell-linux-arm64', 'win32-x64': 'chrome-headless-shell-win64' };

/** Playwright's two Chromium builds, from its full build's path: the headless shell is the same revision, beside it in
 * the same browsers directory (Playwright has no public path for the shell). */
export function chromiumBuilds(full, platform = process.platform, arch = process.arch) {
  const at = /^(.*)([/\\])chromium-(\d+)\2/.exec(full), dir = SHELL[`${platform}-${arch}`];
  if (!at || !dir) return { full, shell: null };
  const [, browsers, separator, revision] = at, exe = platform === 'win32' ? '.exe' : '';
  return { full, shell: [browsers, `chromium_headless_shell-${revision}`, dir, `chrome-headless-shell${exe}`].join(separator) };
}

let pinned;

// The checkout's own copy, by path. A process Bun started with no node_modules resolves a bare `playwright-core`
// to the newest version in its cache (https://bun.sh/docs/runtime/autoimport), whose Chromium is another revision,
// and keeps doing so after `exact setup` installs the pinned one.
const playwrightFull = () => pinned ??= createRequire(import.meta.url)(resolve(ROOT, 'node_modules/playwright-core')).chromium.executablePath();

const playwrightVersion = () => JSON.parse(readFileSync(resolve(ROOT, 'package.json'), 'utf8')).devDependencies['playwright-core'];

const executableAt = (path) => { try { accessSync(path, constants.X_OK); return true; } catch { return false; } };

/** What a web drive of `app` (resolveApp's) needs of Chromium: the GPU when the app has a GPU module. */
export const webNeeds = () => [];

/** The Chromium a drive or test launches: CHROME when it is set (a bare name is resolved through PATH; one that names
 * no browser is `unavailable`), else the build Playwright pins (package.json): its headless shell, or its full build for a need in CHROMIUM_NEEDS. A browser
 * that is not there is no error: `unavailable` says why and how to install it, so a test can skip on it. `environment`,
 * `platform`, `arch` and `full` (the full build's path) are the machine's unless a test of this function names them. */
export function chromium({ needs = [], environment = process.env, platform = process.platform, arch = process.arch, full } = {}) {
  const unknown = needs.filter((need) => !CHROMIUM_NEEDS.includes(need));
  if (unknown.length) throw new Error(`chromium: unknown need ${unknown.join(', ')} (${CHROMIUM_NEEDS.join(', ')})`);
  if (environment.CHROME) {
    const name = environment.CHROME, candidates = /[/\\]/.test(name) ? [resolve(name)]
      : (environment.PATH ?? '').split(delimiter).filter(Boolean).map((dir) => resolve(dir, name));
    const executable = candidates.find(executableAt);
    return { executable: executable ?? name, unavailable: executable ? null : `CHROME names no browser: ${name}` };
  }
  const builds = chromiumBuilds(full ?? playwrightFull(), platform, arch), wantsFull = needs.length > 0;
  const executable = wantsFull ? builds.full : builds.shell;
  if (executable && executableAt(executable)) return { executable, unavailable: null };
  const [what, browser] = wantsFull ? ['Chromium', 'chromium'] : ['Chromium headless shell', 'chromium-headless-shell'];
  const where = executable ? `at ${executable}` : `for ${platform}-${arch}`;
  return { executable: executable ?? builds.full, unavailable: `${what} is missing ${where}; install it with bunx playwright@${playwrightVersion()} install ${browser}, or set CHROME to a browser` };
}

const sharedBrowsers = new Map();
const BROWSER_DISCONNECT_WAIT_MS = 1000;

function waitForBrowserDisconnect(browser) {
  return new Promise(resolve => {
    const disconnected = () => {
      clearTimeout(timer);
      resolve(true);
    };
    const timer = setTimeout(() => {
      browser.off('disconnected', disconnected);
      resolve(false);
    }, BROWSER_DISCONNECT_WAIT_MS);
    browser.once('disconnected', disconnected);
  });
}

/** Sandboxing is the host's choice; only an explicit setting disables it. */
export function chromiumSandboxArgs(environment = process.env) {
  const setting = environment.CHROME_NO_SANDBOX;
  if (setting === undefined || setting === '0') return [];
  if (setting === '1') return ['--no-sandbox'];
  throw Error('Set CHROME_NO_SANDBOX to 0 or 1');
}

/** A test suite's browser: the process's one Playwright browser of this engine (`chromium`, `firefox`, `webkit`), Chromium
 * build (`needs`, as `chromium` takes them) and launch options, shared by every suite that asks for the same, so only the
 * first suite to ask launches it. An open interrupted by a browser exit retries once on the shared replacement.
 * What a suite opens on it is its own: `newContext` and `newPage` each make a browser context, and `close`
 * closes those, never the browser, which Playwright closes when the process exits. */
export async function suiteBrowser(engine = 'chromium', { needs = [], timeout, ...launch } = {}) {
  const playwright = await import('playwright-core');
  const options = { headless: true, ...(engine === 'chromium' ? { executablePath: chromium({ needs }).executable, chromiumSandbox: !chromiumSandboxArgs().length } : {}), ...launch };
  // A launch timeout is not part of the key: it launches the same browser.
  const key = JSON.stringify([engine, options]);
  const forget = (launching) => { if (sharedBrowsers.get(key) === launching) sharedBrowsers.delete(key); };
  const sharedBrowser = () => {
    if (sharedBrowsers.has(key)) return sharedBrowsers.get(key);
    const launching = playwright[engine].launch({ ...options, timeout });
    sharedBrowsers.set(key, launching);
    launching.then((browser) => browser.on('disconnected', () => forget(launching)), () => forget(launching));
    return launching;
  };
  let lastLaunch = sharedBrowser();
  let browser = await lastLaunch;
  const open = async (operation) => {
    let launching = lastLaunch, used = browser, opened;
    try { opened = await operation(used); }
    catch (error) {
      const targetClosed = /^(?:[^:\n]+: )?Target page, context or browser has been closed\b/.test(error?.message);
      if (used.isConnected() && (!targetClosed || !await waitForBrowserDisconnect(used))) throw error;
      forget(launching);
      console.error(`Playwright ${engine}: the shared browser exited; retrying on a new browser`);
      launching = sharedBrowser();
      used = await launching;
      opened = await operation(used);
    }
    lastLaunch = launching;
    browser = used;
    return opened;
  };
  const contexts = new Set();
  const own = (context) => { contexts.add(context); context.on('close', () => contexts.delete(context)); return context; };
  return {
    get browser() { return browser; },
    newContext: (options) => open(async (used) => own(await used.newContext(options))),
    newPage: (options) => open(async (used) => (own(await used.newContext(options))).newPage()),
    close: async () => { await Promise.all([...contexts].map((context) => context.close().catch(() => {}))); },
  };
}

const sharedCdpBrowsers = new Map();
const pendingCdpLaunches = new Map();
const closingCdpBrowsers = new Set();
const SHARED_CDP_CLOSERS_KEY = Symbol.for('exact.closeSharedCdpBrowsers');

// One-line POSIX sh startup barrier: pauses Chromium exec until watcher and hourly group
// registration complete, then replaces itself in-place so the PID, PGID, start time, and
// profile arg persist. On pre-"go" abort or parent kill before watcher start, removes the profile.
const UNIX_CDP_BARRIER = 'IFS= read -r start && [ "$start" = "go" ] && exec "$@" </dev/null; rm -rf -- "$0" 2>/dev/null || :; exit 0';

// Outside-the-group POSIX sh watcher (own PGID, separate from Chromium's): stays armed until Bun
// writes "done" (all cleanup succeeded), "exited" (group exit confirmed; disarm signaling permanently
// and reply "ok" in a subshell so broken stdout never kills the watcher with SIGPIPE), or "cleanup"
// (retry owned file removal only). On abrupt Bun exit (EOF) while still armed, verifies leader
// identity before SIGTERM -> SIGKILL escalation, stops signaling permanently once the group
// disappears, and runs bounded lock-coordinated, byte-exact file retries with stale-lock recovery.
const UNIX_CDP_WATCHER = [
  'profile=$0; pgid=$1; record=$2; started=$3',
  'my_start=$(ps -o lstart= -p "$$" 2>/dev/null | sed "s/^ *//;s/ *$//")',
  'record_dir=""; record_lock=""; no_owner_ticks=0',
  'if [ -n "$record" ]; then record_dir=$(dirname -- "$record"); record_lock="${record_dir}/.${pgid}.lock"; fi',
  'reclaim_stale_lock() {',
  '  [ -d "$record_lock" ] || return 0',
  '  valid_owner=0',
  '  if [ -f "$record_lock/owner" ]; then',
  '    if IFS="	" read -r own_pid own_start < "$record_lock/owner" 2>/dev/null; then',
  '      case "$own_pid" in ""|0*|*[!0-9]*) ;; *) [ "${#own_pid}" -le 9 ] && valid_owner=1 ;; esac',
  '    fi',
  '  fi',
  '  if [ "$valid_owner" -eq 1 ]; then',
  '    no_owner_ticks=0; dead=0',
  '    if ! kill -0 "$own_pid" 2>/dev/null; then dead=1',
  '    elif [ -n "$own_start" ]; then',
  '      cur_start=$(ps -o lstart= -p "$own_pid" 2>/dev/null | sed "s/^ *//;s/ *$//")',
  '      if [ -n "$cur_start" ] && [ "$cur_start" != "$own_start" ]; then dead=1; fi',
  '    fi',
  '    if [ "$dead" -eq 1 ]; then',
  '      stale="${record_lock}.stale.$$"',
  '      if mv -- "$record_lock" "$stale" 2>/dev/null; then rm -rf -- "$stale" 2>/dev/null || :; fi',
  '    fi',
  '  else',
  '    no_owner_ticks=$((no_owner_ticks + 1))',
  '    if [ "$no_owner_ticks" -ge 5 ]; then',
  '      stale="${record_lock}.stale.$$"',
  '      if mv -- "$record_lock" "$stale" 2>/dev/null; then rm -rf -- "$stale" 2>/dev/null || :; fi',
  '      no_owner_ticks=0',
  '    fi',
  '  fi',
  '}',
  'remove_record_once() {',
  '  [ -n "$record" ] || return 0',
  '  if ! mkdir -- "$record_lock" 2>/dev/null; then',
  '    parent_dir=$(dirname -- "$record_dir")',
  '    if [ ! -e "$record_dir" ] && [ -x "$parent_dir" ]; then return 0; fi',
  '    reclaim_stale_lock',
  '    if ! mkdir -- "$record_lock" 2>/dev/null; then return 1; fi',
  '  fi',
  '  no_owner_ticks=0',
  '  printf "%s\\t%s\\n" "$$" "$my_start" > "$record_lock/owner.tmp" 2>/dev/null && mv -f -- "$record_lock/owner.tmp" "$record_lock/owner" 2>/dev/null || :',
  '  rc=0',
  '  if [ -e "$record" ] || [ -L "$record" ]; then',
  '    if [ -f "$record" ] && [ ! -L "$record" ]; then',
  '      printf "%s\\t%s\\n" "$profile" "$started" | cmp -s -- - "$record" 2>/dev/null',
  '      cmp_rc=$?',
  '      if [ "$cmp_rc" -eq 0 ]; then',
  '        rm -f -- "$record" 2>/dev/null || :',
  '        if [ -e "$record" ] || [ -L "$record" ]; then rc=1; fi',
  '      elif [ "$cmp_rc" -ne 1 ]; then',
  '        rc=1',
  '      fi',
  '    fi',
  '  fi',
  '  rm -f -- "$record_lock/owner" "$record_lock/owner.tmp" 2>/dev/null || :',
  '  rmdir -- "$record_lock" 2>/dev/null || :',
  '  return "$rc"',
  '}',
  'cleanup_files() {',
  '  i=0',
  '  while [ "$i" -lt 30 ]; do',
  '    if [ -e "$profile" ] || [ -L "$profile" ]; then rm -rf -- "$profile" 2>/dev/null || :; fi',
  '    prof_ok=0',
  '    if [ ! -e "$profile" ] && [ ! -L "$profile" ]; then',
  '      parent_prof=$(dirname -- "$profile")',
  '      if [ -x "$parent_prof" ]; then prof_ok=1; fi',
  '    fi',
  '    rec_ok=0',
  '    if remove_record_once; then rec_ok=1; fi',
  '    if [ "$prof_ok" -eq 1 ] && [ "$rec_ok" -eq 1 ]; then return 0; fi',
  '    sleep 0.05; i=$((i+1))',
  '  done',
  '  return 1',
  '}',
  'leader_matches() {',
  '  kill -0 "$pgid" 2>/dev/null || return 0',
  '  line=$(ps -ww -o stat=,lstart=,args= -p "$pgid" 2>/dev/null) || { ! kill -0 "$pgid" 2>/dev/null; return; }',
  '  IFS=" \t" read -r stat rest <<EOF',
  '$line',
  'EOF',
  '  [ -n "$stat" ] || return 1',
  '  case "$rest" in "$started"*) ;; *) return 1 ;; esac',
  '  case "$stat" in Z*) return 0 ;; esac',
  '  case "$rest" in *"$profile"*) return 0 ;; *) return 1 ;; esac',
  '}',
  'finish_if_gone() {',
  '  if ! kill -0 -"$pgid" 2>/dev/null; then cleanup_files || exit 1; exit 0; fi',
  '}',
  'owned=1',
  'signal_group() {',
  '  [ "$owned" -eq 1 ] || return',
  '  if leader_matches; then kill -"$1" -"$pgid" 2>/dev/null || :; else owned=0; fi',
  '}',
  'exited=0',
  'while IFS= read -r cmd; do',
  '  case "$cmd" in',
  '    done) exit 0 ;;',
  '    exited) exited=1; (printf "ok\\n") 2>/dev/null || : ;;',
  '    cleanup) cleanup_files || exit 1; exit 0 ;;',
  '  esac',
  'done',
  'if [ "$exited" -eq 1 ]; then cleanup_files || exit 1; exit 0; fi',
  'i=0; while [ "$i" -lt 60 ]; do finish_if_gone; sleep 0.05; i=$((i+1)); done',
  'finish_if_gone',
  'signal_group TERM',
  'i=0; while [ "$i" -lt 20 ]; do finish_if_gone; sleep 0.05; i=$((i+1)); done',
  'i=0; while [ "$i" -lt 20 ]; do finish_if_gone; signal_group KILL; sleep 0.05; i=$((i+1)); done',
  'finish_if_gone',
  'exit 1',
].join('\n');

const WINDOWS_CDP_WATCHER = [
  'const {rmSync} = require("node:fs");',
  'process.stdout.on("error", () => {});',
  '(async () => {',
  '  const [profile, pid] = process.argv.slice(1);',
  '  let exited = false, mode = "eof", buf = "";',
  '  const removeProfile = async () => {',
  '    for (let i = 0; i < 6; i++) {',
  '      try { rmSync(profile, {recursive: true, force: true}); process.exit(0); }',
  '      catch (e) { if (i === 5 || !["EBUSY", "ENOTEMPTY", "EPERM"].includes(e.code)) process.exit(1); await new Promise(ok => setTimeout(ok, 100 * (i + 1))); }',
  '    }',
  '    process.exit(1);',
  '  };',
  '  for await (const chunk of process.stdin) {',
  '    buf += Buffer.isBuffer(chunk) ? chunk.toString("utf8") : String(chunk);',
  '    let nl;',
  '    while ((nl = buf.indexOf("\\n")) >= 0) {',
  '      const cmd = buf.slice(0, nl).trim();',
  '      buf = buf.slice(nl + 1);',
  '      if (cmd === "done") process.exit(0);',
  '      if (cmd === "exited") { exited = true; try { process.stdout.write("ok\\n"); } catch {} }',
  '      if (cmd === "cleanup") { exited = true; mode = "cleanup"; break; }',
  '    }',
  '    if (mode === "cleanup") break;',
  '  }',
  '  const tail = buf.trim();',
  '  if (tail === "done") process.exit(0);',
  '  if (tail === "exited" || tail === "cleanup") exited = true;',
  '  if (!exited) {',
  // On abrupt exit the CDP pipe closes. Only the launcher owns the child
  // handle. The watcher must never kill a process by a possibly reused PID.
  '    const until = Date.now() + 10000;',
  '    for (;;) {',
  '      try { process.kill(Number(pid), 0); }',
  '      catch (e) { if (e.code === "ESRCH") break; throw e; }',
  '      if (Date.now() >= until) process.exit(1);',
  '      await new Promise(ok => setTimeout(ok, 100));',
  '    }',
  '  }',
  '  await removeProfile();',
  '})();',
].join('\n');

async function drainLocalSharedCdpBrowsers() {
  const failures = [];
  while (sharedCdpBrowsers.size > 0 || closingCdpBrowsers.size > 0 || pendingCdpLaunches.size > 0) {
    const batch = new Set();
    for (const shared of [...sharedCdpBrowsers.values()]) batch.add(shared.close());
    for (const pending of [...closingCdpBrowsers]) batch.add(pending);
    const [closeResults, launchResults] = await Promise.all([
      Promise.allSettled([...batch]),
      Promise.allSettled([...pendingCdpLaunches.values()]),
    ]);
    for (const result of closeResults) {
      if (result.status === 'rejected') failures.push(result.reason);
    }
    for (const result of launchResults) {
      if (result.status === 'rejected' && result.reason?.cleanupError) failures.push(result.reason.cleanupError);
    }
  }
  if (failures.length === 1) throw failures[0];
  if (failures.length > 1) throw new AggregateError(failures, `failed to close ${failures.length} shared CDP browsers`);
}

/** Drain every active launcher, including modules loaded while a close is pending. */
export async function closeSharedCdpBrowsers() {
  const failures = [];
  while (process.listenerCount(SHARED_CDP_CLOSERS_KEY)) {
    const drains = process.listeners(SHARED_CDP_CLOSERS_KEY);
    const results = await Promise.allSettled(drains.map(drain => drain()));
    for (const result of results) {
      if (result.status === 'rejected') failures.push(result.reason);
    }
  }
  if (failures.length === 1) throw failures[0];
  if (failures.length > 1) throw new AggregateError(failures, 'failed to close shared CDP browsers');
}

function closeOnIdle() {
  drainLocalSharedCdpBrowsers().catch(error => {
    console.error(error);
    process.exitCode = 1;
  });
}

// A launcher participates in process teardown only while it owns work.
// Separate module instances can drain each other without retaining old sessions.
function registerSharedCdpTeardown() {
  if (process.listeners(SHARED_CDP_CLOSERS_KEY).includes(drainLocalSharedCdpBrowsers)) return;
  process.on(SHARED_CDP_CLOSERS_KEY, drainLocalSharedCdpBrowsers);
  process.on('beforeExit', closeOnIdle);
}

function releaseSharedCdpTeardown() {
  if (sharedCdpBrowsers.size || closingCdpBrowsers.size || pendingCdpLaunches.size) return;
  process.off(SHARED_CDP_CLOSERS_KEY, drainLocalSharedCdpBrowsers);
  process.off('beforeExit', closeOnIdle);
}

function processAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0 || pid > 2147483647) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error?.code !== 'ESRCH';
  }
}

function groupStillAlive(pid) {
  try {
    process.kill(-pid, 0);
    return true;
  } catch (error) {
    return error?.code !== 'ESRCH';
  }
}

function readProcessStart(pid) {
  try {
    const r = spawnSync('ps', ['-o', 'lstart=', '-p', String(pid)], { encoding: 'utf8' });
    if (r.status === 0) return r.stdout.trim();
  } catch {
    // The caller decides whether a missing start time prevents the operation.
  }
  return '';
}

function unixLeaderMatches(pid, profile, started) {
  // Surviving group members keep the PGID reserved after their leader exits.
  if (!processAlive(pid)) return true;
  if (!started) return false;
  try {
    const r = spawnSync('ps', ['-ww', '-o', 'stat=,lstart=,args=', '-p', String(pid)], { encoding: 'utf8' });
    if (r.status !== 0) return !processAlive(pid);
    const match = r.stdout.trim().match(/^(\S+)\s+([\s\S]+)$/);
    if (!match) return false;
    const [, stat, rest] = match;
    return rest.startsWith(started) && (stat.startsWith('Z') || rest.includes(profile));
  } catch {
    return false;
  }
}

// Only ESRCH confirms exit. A failed identity check forbids signaling the
// group and leaves the profile and hourly record in place while it lives.
function unixBrowserGroup(pid, profile, started) {
  let gone = false, owned = true;
  const exited = () => gone ||= !groupStillAlive(pid);
  const kill = () => {
    if (exited() || !owned) return;
    owned = unixLeaderMatches(pid, profile, started);
    if (!owned) return;
    try {
      process.kill(-pid, 'SIGKILL');
    } catch (error) {
      if (error?.code === 'ESRCH') gone = true;
    }
  };
  return {
    kill,
    async stop() {
      for (let attempt = 0; attempt < 20; attempt++) {
        kill();
        if (exited()) return true;
        await new Promise(resolve => setTimeout(resolve, 50));
      }
      return exited();
    },
  };
}

function reclaimAbandonedLock(lockPath, missingOwnerTicks) {
  const ownerPath = resolve(lockPath, 'owner');
  let ownerText = null;
  try { ownerText = readFileSync(ownerPath, 'utf8'); }
  catch (error) { if (error?.code !== 'ENOENT') return missingOwnerTicks; }
  const removeStale = () => {
    const stale = `${lockPath}.stale.${process.pid}.${Date.now()}`;
    try { renameSync(lockPath, stale); rmSync(stale, { recursive: true, force: true }); } catch {}
  };
  if (ownerText !== null && ownerText.endsWith('\n')) {
    const [pidText, ownerStart = ''] = ownerText.trimEnd().split('\t');
    const ownerPid = /^[1-9]\d{0,9}$/.test(pidText) ? Number(pidText) : 0;
    if (ownerPid > 0 && ownerPid <= 2147483647) {
      const current = ownerStart && readProcessStart(ownerPid);
      if (!processAlive(ownerPid) || (current && current !== ownerStart)) removeStale();
      return 0;
    }
  }
  const nextTicks = missingOwnerTicks + 1;
  if (nextTicks >= 5) {
    removeStale();
    return 0;
  }
  return nextTicks;
}

async function withGroupRecordLock(groupsDir, pgid, fn, { allowMissingDir = false } = {}) {
  const lockPath = resolve(groupsDir, `.${pgid}.lock`);
  let acquired = false;
  let missingOwnerTicks = 0;
  for (let attempt = 0; attempt < 40; attempt++) {
    try {
      mkdirSync(lockPath);
      acquired = true;
      break;
    } catch (error) {
      if (error?.code === 'EEXIST') {
        missingOwnerTicks = reclaimAbandonedLock(lockPath, missingOwnerTicks);
        if (attempt === 39) throw error;
        await new Promise(resolve => setTimeout(resolve, 25));
        continue;
      }
      if (allowMissingDir && error?.code === 'ENOENT') {
        try { lstatSync(groupsDir); }
        catch (dirError) {
          if (dirError?.code === 'ENOENT') return;
          throw dirError;
        }
      }
      throw error;
    }
  }
  if (!acquired) throw new Error(`failed to acquire hourly group lock ${lockPath}`);
  const ownerPath = resolve(lockPath, 'owner');
  const ownerTmp = resolve(lockPath, 'owner.tmp');
  try {
    try {
      writeFileSync(ownerTmp, `${process.pid}\t${readProcessStart(process.pid)}\n`);
      renameSync(ownerTmp, ownerPath);
    } catch {
      try { unlinkSync(ownerTmp); } catch {}
    }
    return await fn(lockPath);
  } finally {
    try { unlinkSync(ownerTmp); } catch {}
    try { unlinkSync(ownerPath); } catch {}
    try { rmdirSync(lockPath); } catch {}
  }
}

async function writeGroupRecord(groupsDir, pgid, recordPath, expectedContent) {
  await withGroupRecordLock(groupsDir, pgid, lockPath => {
    const tmpPath = resolve(lockPath, 'tmp');
    try {
      writeFileSync(tmpPath, expectedContent);
      renameSync(tmpPath, recordPath);
    } catch (error) {
      try { unlinkSync(tmpPath); } catch {}
      throw error;
    }
  });
}

async function removeOwnedGroupRecord(groupsDir, pgid, recordPath, expectedContent) {
  const expectedBuf = Buffer.from(expectedContent, 'utf8');
  await withGroupRecordLock(groupsDir, pgid, () => {
    let stat;
    try {
      stat = lstatSync(recordPath);
    } catch (error) {
      if (error?.code === 'ENOENT') return;
      throw error;
    }
    if (!stat.isFile()) return;
    let actual;
    try {
      actual = readFileSync(recordPath);
    } catch (error) {
      if (error?.code === 'ENOENT') return;
      throw error;
    }
    if (!actual.equals(expectedBuf)) return;
    try {
      unlinkSync(recordPath);
    } catch (error) {
      if (error?.code !== 'ENOENT') throw error;
    }
  }, { allowMissingDir: true });
}

function releaseHandles(handles) {
  for (const handle of handles) {
    try { handle?.destroy?.(); } catch {}
    handle?.unref?.();
  }
}

/** A test suite's Chromium over the DevTools pipe, for a test that speaks CDP itself (`Cdp`): the process's one browser
 * for this build (`needs`, as `chromium` takes them) and these flags (`args`, after the common ones), shared by every
 * suite that asks for the same, so only the first suite to ask launches it. The suite has a browser context of its
 * own: `page(url)` opens a target in it and attaches (flatten), and `close` disposes of the context, never the
 * browser, which quits before normal script exit or via its outside-the-group watcher when the parent test runner or
 * script terminates. If it exits earlier the next suite launches another.
 * `lines` holds the browser's stderr, past its diagnostic noise; a suite may empty it. */
async function launchSharedCdpBrowser(key, executable, args) {
  const profile = mkdtempSync(resolve(tmpdir(), 'exact-cdp-'));
  const unix = process.platform !== 'win32';
  const groupsDir = unix && process.env.EXACT_HOURLY_CHILD_GROUPS;
  const chromeArgs = ['--headless=new', '--remote-debugging-pipe', `--user-data-dir=${profile}`, ...chromiumSandboxArgs(),
    '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-background-networking', '--disable-component-update', ...args,
    'about:blank'];
  let child;
  try {
    child = unix
      ? spawn('/bin/sh', ['-c', UNIX_CDP_BARRIER, profile, executable, ...chromeArgs], {
          detached: true, stdio: ['pipe', 'ignore', 'pipe', 'pipe', 'pipe'],
        })
      : spawn(executable, chromeArgs, {
          detached: false, stdio: ['ignore', 'ignore', 'pipe', 'pipe', 'pipe'],
        });
  } catch (error) {
    try { await removeBrowserProfile(profile); }
    catch (cleanupError) { retainCleanupError(error, cleanupError); }
    throw error;
  }
  let spawnError = null;
  let onChildError = null;
  const spawnFailed = new Promise(resolve => {
    child.on('error', error => {
      spawnError ??= error;
      resolve(error);
      onChildError?.(error);
    });
  });
  child.stdin?.on('error', () => {});
  const started = unix && child.pid ? readProcessStart(child.pid) : '';
  const group = unix && child.pid ? unixBrowserGroup(child.pid, profile, started) : null;
  const abortLaunch = async error => {
    try {
      child.stdin?.end();
      if (group) {
        if (!await group.stop()) throw new Error(`Chrome process group ${child.pid} still alive after launch failed`);
      } else if (child.pid) {
        const exited = new Promise(resolve => {
          if (child.exitCode !== null || child.signalCode !== null) resolve();
          else child.once('exit', resolve);
        });
        await closeWindowsBrowser(child, null, exited, profile);
      }
      await removeBrowserProfile(profile);
    } catch (failure) {
      retainCleanupError(error, failure);
    } finally {
      releaseHandles([child, child.stdin, child.stderr, child.stdio[3], child.stdio[4]]);
    }
    throw error;
  };
  if (group && !started) return abortLaunch(new Error(`Cannot read start time for Chrome ${child.pid} with ps`));
  if (!child.pid || !child.stdio[3] || !child.stdio[4]) {
    let timer;
    const error = spawnError ?? await Promise.race([
      spawnFailed,
      new Promise(resolve => { timer = setTimeout(() => resolve(new Error('failed to launch CDP browser')), 1000); }),
    ]).finally(() => clearTimeout(timer));
    return abortLaunch(error);
  }
  const groupRecord = groupsDir ? resolve(groupsDir, String(child.pid)) : null;
  const expectedGroupRecord = groupRecord ? `${profile}\t${started}\n` : null;
  let watcher = null;
  let watcherDone = false;
  let watcherDisarmed = false;
  const notifyWatcherExited = () => {
    if (!watcher || watcherDisarmed) return Promise.resolve(true);
    if (watcher.exitCode !== null || watcher.signalCode !== null || !processAlive(watcher.pid)) {
      watcherDisarmed = true;
      return Promise.resolve(true);
    }
    const stdin = watcher.stdin;
    const stdout = watcher.stdout;
    if (!stdin || !stdout) return Promise.resolve(false);
    return new Promise(done => {
      let settled = false;
      let buf = '';
      const settle = confirmed => {
        if (settled) return;
        settled = true;
        if (confirmed) watcherDisarmed = true;
        clearTimeout(timer);
        stdout.off?.('data', onData);
        stdout.off?.('error', onDisconnect);
        stdout.off?.('close', onDisconnect);
        stdout.off?.('end', onDisconnect);
        stdin.off?.('error', onDisconnect);
        stdin.off?.('close', onDisconnect);
        watcher.off?.('exit', onExit);
        stdout.unref?.();
        stdin.unref?.();
        done(confirmed);
      };
      const onExit = () => settle(true);
      const onDisconnect = () => {
        if (watcher.exitCode !== null || watcher.signalCode !== null || !processAlive(watcher.pid)) settle(true);
      };
      const onData = chunk => {
        buf += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk);
        if (buf.includes('ok\n')) settle(true);
      };
      const timer = setTimeout(() => settle(watcher.exitCode !== null || watcher.signalCode !== null || !processAlive(watcher.pid)), 2000);
      stdout.ref?.();
      stdin.ref?.();
      stdout.on?.('data', onData);
      stdout.once?.('error', onDisconnect);
      stdout.once?.('close', onDisconnect);
      stdout.once?.('end', onDisconnect);
      stdin.once?.('error', onDisconnect);
      stdin.once?.('close', onDisconnect);
      watcher.once?.('exit', onExit);
      try { stdin.write('exited\n'); }
      catch { onDisconnect(); }
    });
  };
  const finishWatcher = cmd => {
    if (watcherDone || !watcher) return Promise.resolve();
    watcherDone = true;
    const stdin = watcher.stdin;
    if (!stdin) return Promise.resolve();
    return new Promise(done => {
      let settled = false;
      const settle = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        stdin.off?.('error', settle);
        stdin.off?.('close', settle);
        stdin.unref?.();
        done();
      };
      const timer = setTimeout(settle, 200);
      timer.unref?.();
      stdin.ref?.();
      stdin.once?.('error', settle);
      stdin.once?.('close', settle);
      try { stdin.end(`${cmd}\n`, settle); }
      catch { settle(); }
    });
  };
  try {
    const args = unix
      ? ['-c', UNIX_CDP_WATCHER, profile, String(child.pid), groupRecord ?? '', started]
      : ['-e', WINDOWS_CDP_WATCHER, profile, String(child.pid)];
    watcher = spawn(unix ? '/bin/sh' : process.execPath, args, {
      detached: true, windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'],
    });
    watcher.on('error', () => {});
    watcher.stdin?.on('error', () => {});
    watcher.stdout?.on('error', () => {});
    if (!watcher.pid || !watcher.stdin || !watcher.stdout) throw new Error('failed to launch CDP browser watcher');
  } catch (error) {
    releaseHandles([watcher, watcher?.stdin, watcher?.stdout]);
    return abortLaunch(error);
  }
  // Register the detached browser process group with hourly's row guard before releasing the
  // startup barrier, so killing the test process cannot leave an unregistered Chromium group.
  if (groupRecord) {
    let dirReady = false;
    try {
      mkdirSync(groupsDir, { recursive: true });
      dirReady = true;
      await writeGroupRecord(groupsDir, child.pid, groupRecord, expectedGroupRecord);
    } catch (error) {
      try { child.stdin?.end(); } catch {}
      const groupExited = await group.stop();
      if (groupExited) {
        const disarmed = await notifyWatcherExited();
        if (disarmed) {
          let cleanupFailed = false;
          if (dirReady && existsSync(groupRecord)) {
            try { await removeOwnedGroupRecord(groupsDir, child.pid, groupRecord, expectedGroupRecord); }
            catch (cleanupError) { cleanupFailed = true; retainCleanupError(error, cleanupError); }
          }
          try { await removeBrowserProfile(profile); }
          catch (cleanupError) { cleanupFailed = true; retainCleanupError(error, cleanupError); }
          await finishWatcher(cleanupFailed ? 'cleanup' : 'done');
        } else {
          retainCleanupError(error, new Error(`CDP browser watcher ${watcher?.pid ?? ''} did not acknowledge disarm`));
        }
      } else {
        retainCleanupError(error, new Error(`Chrome process group ${child.pid} still alive after exit`));
      }
      releaseHandles([child, child.stdin, child.stderr, child.stdio[3], child.stdio[4]]);
      watcher?.unref?.();
      watcher?.stdin?.unref?.();
      watcher?.stdout?.unref?.();
      throw error;
    }
  }
  if (unix) {
    try { child.stdin.end('go\n'); } catch {}
  } else {
    const stopOnExit = () => {
      if (child.exitCode === null && child.signalCode === null) {
        spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' });
      }
    };
    process.once('exit', stopOnExit);
    child.once('exit', () => process.off('exit', stopOnExit));
  }
  const shared = { cdp: new Cdp(child.stdio[3], child.stdio[4]), lines: [], pendingAcquisitions: 0 };
  child.stderr.on('data', (d) => { for (const l of String(d).split('\n')) if (l && !browserDiagnosticNoise(l)) shared.lines.push(l); });
  let closing;
  const backgroundClose = () => {
    if (closing) return;
    const promise = shared.close();
    promise.catch(error => {
      if (shared.pendingAcquisitions === 0) {
        console.error(error);
        process.exitCode = 1;
      }
    });
  };
  const exited = new Promise(resolve => {
    const ended = why => {
      if (sharedCdpBrowsers.get(key) === shared) sharedCdpBrowsers.delete(key);
      shared.cdp.fail(why); resolve();
      backgroundClose();
    };
    child.once('exit', () => ended('Chrome exited'));
    onChildError = error => {
      if (!child.pid) ended(error.message);
      else backgroundClose();
    };
  });
  shared.cdp.closeListeners.add(() => {
    if (sharedCdpBrowsers.get(key) === shared) sharedCdpBrowsers.delete(key);
    backgroundClose();
  });
  shared.close = () => {
    if (closing) return closing;
    if (sharedCdpBrowsers.get(key) === shared) sharedCdpBrowsers.delete(key);
    closing = (async () => {
      const cleanupErrors = [];
      let shutdownError = null;
      if (child.pid) {
        try {
          if (!unix) await closeWindowsBrowser(child, shared.cdp, exited, profile);
          else await quitBrowser(child, shared.cdp, exited, { kill: group.kill });
        } catch (error) {
          shutdownError = error;
        }
      }
      const confirmed = group ? await group.stop() : !shutdownError;
      if (confirmed) {
        const disarmed = await notifyWatcherExited();
        if (disarmed) {
          if (groupRecord) {
            try { await removeOwnedGroupRecord(groupsDir, child.pid, groupRecord, expectedGroupRecord); }
            catch (error) { cleanupErrors.push(error); }
          }
          try { await removeBrowserProfile(profile); }
          catch (error) { cleanupErrors.push(error); }
          await finishWatcher(cleanupErrors.length === 0 ? 'done' : 'cleanup');
        } else {
          cleanupErrors.push(new Error(`CDP browser watcher ${watcher?.pid ?? ''} did not acknowledge disarm`));
        }
      } else if (group) {
        cleanupErrors.push(new Error(`Chrome process group ${child.pid} still alive after exit`));
      }
      if (shutdownError) {
        for (const error of cleanupErrors) retainCleanupError(shutdownError, error);
        throw shutdownError;
      }
      if (cleanupErrors.length === 1) throw cleanupErrors[0];
      if (cleanupErrors.length > 1) throw new AggregateError(cleanupErrors, `failed to clean up CDP browser profile ${profile}`);
    })();
    closingCdpBrowsers.add(closing);
    closing.finally(() => {
      closingCdpBrowsers.delete(closing);
      releaseSharedCdpTeardown();
    }).catch(() => {});
    return closing;
  };
  // Shared, it must not hold the process open: a pending call's deadline does that while one waits.
  for (const handle of [child, child.stdin, child.stderr, child.stdio[3], child.stdio[4], watcher, watcher?.stdin, watcher?.stdout]) handle?.unref?.();
  sharedCdpBrowsers.set(key, shared);
  return shared;
}

export async function cdpBrowser({ needs = [], args = [] } = {}) {
  const { executable, unavailable } = chromium({ needs });
  if (unavailable) throw new Error(unavailable);
  const key = JSON.stringify([executable, chromiumSandboxArgs(), args]);
  let shared = sharedCdpBrowsers.get(key);
  if (!shared) {
    const pending = pendingCdpLaunches.get(key);
    if (pending) {
      shared = await pending;
    } else {
      const launchPromise = launchSharedCdpBrowser(key, executable, args);
      pendingCdpLaunches.set(key, launchPromise);
      registerSharedCdpTeardown();
      try {
        shared = await launchPromise;
      } finally {
        if (pendingCdpLaunches.get(key) === launchPromise) pendingCdpLaunches.delete(key);
        releaseSharedCdpTeardown();
      }
    }
  }
  const { cdp, lines } = shared;
  let browserContextId;
  shared.pendingAcquisitions++;
  try {
    ({ browserContextId } = await cdp.send('Target.createBrowserContext'));
  } catch (error) {
    try { await shared.close(); }
    catch (cleanupError) { retainCleanupError(error, cleanupError); }
    throw error;
  } finally {
    shared.pendingAcquisitions--;
  }
  return {
    cdp, lines, browserContextId,
    page: async (url = 'about:blank') => {
      const { targetId } = await cdp.send('Target.createTarget', { url, browserContextId });
      const { sessionId } = await cdp.send('Target.attachToTarget', { targetId, flatten: true });
      return { targetId, sessionId };
    },
    close: () => cdp.send('Target.disposeBrowserContext', { browserContextId }).catch(() => {}),
  };
}

/** LLP 1027.000.000 D3: the date at the agent clock's zero, unless the drive names one.
 * `now` names the machine's clock, read once at launch: a drive against a live backend
 * (a server running on real time) dates what it shows and writes as the server does. */
export const AGENT_EPOCH = '2026-01-01T00:00:00Z';

/** A page script that holds what a comparison of two pages must hold equal, on every carrier:
 * `mediaClock: 'frozen'` plays media at rate 0 from its first load, so both pages read one
 * position, not the wall clock's (play, pause and seeks still happen; an authored rate still
 * applies; time does not advance, so ending and looping are not exercised); `lineHeight`
 * (cross-browser conformance's) gives the body a fixed line height in place of `normal`, whose
 * value each engine takes from its own font metrics (plain HTML, 16px system-ui: Chrome and
 * WebKit 18 px, Firefox 20 px). It is an adopted sheet, in place before any page script, after
 * the shell's own `body { font }` in the cascade; authored line heights still apply. '' for neither. */
export function parityScript({ mediaClock = 'wall', lineHeight = null } = {}) {
  if (!['wall', 'frozen'].includes(mediaClock)) throw new Error(`mediaClock: ${mediaClock} (wall or frozen)`);
  if (lineHeight != null && !/^\d+(\.\d+)?$/.test(String(lineHeight))) throw new Error(`lineHeight: ${lineHeight} is a unitless number`);
  // The freeze is invisible to the page: each element's real rates are 0 (so time stands still), while
  // `playbackRate` and `defaultPlaybackRate` hold the page's own values. Writes are validated as the real
  // setters validate them (a detached element takes the value first); a change fires `ratechange`; a load
  // (`load()`, `src`, `srcObject`, the `src` attribute) resets the page's rate to its default at once, as
  // every engine does (plain HTML: rate 2, then a new src: Chrome, Firefox and WebKit read 1 at once and
  // fire one ratechange, and a load drops the rate events still pending). Every trusted `ratechange` on a
  // frozen element (made by createElement or `new Audio`, or seen at loadstart) is the freeze's own and is
  // swallowed before any listener (a capture listener on the element from its creation, and on the window),
  // so no count depends on when the page attached its handlers. The page's
  // events are dispatched by the freeze (untrusted).
  const media = mediaClock === 'frozen' ? `{ const P = HTMLMediaElement.prototype, d = k => Object.getOwnPropertyDescriptor(P, k), real = { rate: d('playbackRate'), def: d('defaultPlaybackRate'), src: d('src'), srcObject: d('srcObject') }, load = P.load, setAttribute = Element.prototype.setAttribute, page = new WeakMap();
    let check = null; const swallow = e => { if (e.isTrusted) e.stopImmediatePropagation(); }; const valid = (k, n) => { check ??= document.createElement('audio'); real[k].set.call(check, n); return real[k].get.call(check); };
    const of = m => { let v = page.get(m); if (!v) { v = { rate: real.rate.get.call(m), def: real.def.get.call(m) }; page.set(m, v); m.addEventListener('ratechange', swallow, true); real.def.set.call(m, 0); real.rate.set.call(m, 0); } return v; };
    const make = Document.prototype.createElement; Document.prototype.createElement = function (...a) { const e = make.apply(this, a); if (e instanceof HTMLMediaElement) of(e); return e; };
    const Audio0 = globalThis.Audio; if (Audio0) { globalThis.Audio = function Audio(...a) { const e = new Audio0(...a); of(e); return e; }; globalThis.Audio.prototype = Audio0.prototype; }
    const pending = new WeakMap(), told = m => { const t = setTimeout(() => { pending.get(m)?.delete(t); m.dispatchEvent(new Event('ratechange')); }, 0); (pending.get(m) ?? pending.set(m, new Set()).get(m)).add(t); };
    const reset = m => { const v = of(m); for (const t of pending.get(m) ?? []) clearTimeout(t); pending.get(m)?.clear(); if (v.rate !== v.def) { v.rate = v.def; told(m); } };
    for (const k of ['rate', 'def']) Object.defineProperty(P, k === 'rate' ? 'playbackRate' : 'defaultPlaybackRate', { configurable: true, enumerable: true, get() { return of(this)[k]; }, set(n) { const x = valid(k, n), v = of(this); if (v[k] !== x) { v[k] = x; told(this); } } });
    for (const k of ['src', 'srcObject']) if (real[k]) Object.defineProperty(P, k, { configurable: true, enumerable: true, get() { return real[k].get.call(this); }, set(x) { real[k].set.call(this, x); reset(this); } });
    P.load = function () { const r = load.call(this); reset(this); return r; };
    Element.prototype.setAttribute = function (name, value) { const r = setAttribute.call(this, name, value); if (this instanceof HTMLMediaElement && String(name).toLowerCase() === 'src') reset(this); return r; };
    addEventListener('ratechange', e => { if (page.has(e.target)) swallow(e); }, true);
    addEventListener('loadstart', e => { if (e.target instanceof HTMLMediaElement) { of(e.target); real.def.set.call(e.target, 0); real.rate.set.call(e.target, 0); } }, true); }` : '';
  // The cross-browser parity sheet (`lineHeight` set) also pins a native field's (`data-native`) line
  // height, `normal` in each engine's own metric. Its padding and border, like every native button's,
  // are the page's own since LLP 1116 D1 (host/web/index.html), the same in every engine. Over index.html's
  // field rule, under a field's authored (inline) rows.
  const controls = `#exact-root input[data-native],#exact-root textarea[data-native]{line-height:${lineHeight}}`;
  const line = lineHeight != null ? `{ const s = new CSSStyleSheet(); s.replaceSync('body{line-height:${lineHeight}} ${controls}'); document.adoptedStyleSheets = [...document.adoptedStyleSheets, s]; }` : '';
  return media + line;
}

/** The fault table's launch lines (LLP 1103 D3; the runner's `Faults::parse`): `<prefix>` or `<prefix>\t<times>`, or a reload's whole entry. Refused here, before any process starts, as the host would. */
export function faultSpec(spec) {
  const lines = String(spec ?? '').split('\n').filter(l => l.trim());
  for (const line of lines) {
    const [prefix, ...counts] = line.split('\t');
    if (!prefix) throw new Error('fail fetch: each fault names a non-empty URL prefix');
    if (counts.length > 4 || counts.some((c, i) => !(c === '-' || /^\d+$/.test(c)) && !(i === 3 && /^[01]$/.test(c)))) throw new Error(`fail fetch: an unreadable fault line: ${JSON.stringify(line)}`);
    if (counts[0] === '0') throw new Error('fail fetch: `times` is a positive integer');
  }
  return lines.join('\n');
}

/** `address` as every browser carrier opens it: under the agent, with the launch facts, the drive's auth fixture,
 * whose sign-in URLs a held request shows whole (LLP 1146 D4), its storage, and hatches off when the drive turns them
 * off (LLP 1075.003.000.001 §2.6). */
export function agentPage(address, { facts, storage, env }) {
  address.searchParams.set('agent', '1');
  for (const [key, value] of Object.entries(facts)) address.searchParams.set(key, value);
  if (env?.EXACT_AUTH_FIXTURE) address.searchParams.set('authFixture', env.EXACT_AUTH_FIXTURE);
  if (storage !== undefined) address.searchParams.set('storage', storage);
  if ((env?.EXACT_HATCHES ?? process.env.EXACT_HATCHES) === 'off') address.searchParams.set('hatches', 'off');
  return address;
}

/** The page address with the fault table a reload carries (LLP 1103 D3); `undefined` leaves the launch's. */
export function withFaults(href, failFetch) {
  if (failFetch === undefined) return href;
  const url = new URL(href);
  if (failFetch) url.searchParams.set('failFetch', failFetch); else url.searchParams.delete('failFetch');
  return url.href;
}

/** The page address at another date at the clock's zero (a test's `reload`, LLP 1116.009 D1): `epoch` Unix ms, else the address as it is. */
export function withEpoch(href, epoch) {
  if (epoch === undefined) return href;
  const url = new URL(href);
  url.searchParams.set('epoch', String(epoch));
  return url.href;
}

/** Launch lines from `state.faults` (LLP 1103 D3): a reload relaunches with the table as it is now. */
export const faultSpecOf = faults => (faults ?? []).map(f => [f.prefix, f.times ?? '-', f.left ?? '-', f.hits, f.armed ? 1 : 0].join('\t')).join('\n');

export function launchFacts({seed, locale, formatLocale, timeZone, epoch, failFetch, env = {}}) {
  seed = Number(seed ?? env.EXACT_AGENT_SEED ?? 1);
  // An ISO date, Unix milliseconds or `now` (the machine's clock, read here, once); hosts are told milliseconds.
  epoch = String(epoch ?? env.EXACT_AGENT_EPOCH ?? AGENT_EPOCH);
  epoch = epoch === 'now' ? Date.now() : /^\d+$/.test(epoch) ? Number(epoch) : /^\d{4}-\d\d-\d\d(T|$)/.test(epoch) ? Date.parse(epoch) : NaN;
  if (!Number.isSafeInteger(epoch) || epoch < 0) throw new Error('epoch: an ISO date, Unix milliseconds at or after 1970, or now');
  locale = locale ?? env.EXACT_AGENT_LOCALE ?? 'en-US';
  timeZone = timeZone ?? env.EXACT_AGENT_TIME_ZONE ?? 'UTC';
  // Below 2^32, as every host draws it (LLP 1116.005 D5): refused, not wrapped.
  if (!Number.isSafeInteger(seed) || seed < 0 || seed >= 2 ** 32) throw new Error('seed: a whole number from 0 through 2^32 - 1 (4294967295)');
  // Refuse malformed drive input before starting a process on any host.
  locale = Intl.getCanonicalLocales(locale)[0];
  if (!locale) throw new Error('locale: a BCP 47 language tag');
  new Intl.DateTimeFormat(locale, {timeZone}).format(0);
  // The Region's format apart from the language (`exactTime().formatLocale`); unsaid, the hosts answer the locale.
  formatLocale = formatLocale ?? env.EXACT_AGENT_FORMAT_LOCALE;
  if (formatLocale !== undefined) formatLocale = Intl.getCanonicalLocales(formatLocale)[0];
  failFetch = faultSpec(failFetch ?? env.EXACT_AGENT_FAIL_FETCH);
  return {seed, locale, timeZone, epoch, ...(formatLocale ? {formatLocale} : {}), ...(failFetch ? {failFetch} : {})};
}

export function launchEnvironment(facts) {
  return {EXACT_AGENT_SEED: String(facts.seed), EXACT_AGENT_LOCALE: facts.locale, EXACT_AGENT_TIME_ZONE: facts.timeZone, EXACT_AGENT_EPOCH: String(facts.epoch), ...(facts.formatLocale ? {EXACT_AGENT_FORMAT_LOCALE: facts.formatLocale} : {}), ...(facts.failFetch ? {EXACT_AGENT_FAIL_FETCH: facts.failFetch} : {})};
}

// LLP 1015.000: capture bounded primitive params, never claim they are wire bytes.
const cdpFailures = new WeakMap(), CDP_STRING_LIMIT = 256 * 1024;

const cdpIdentity = value => typeof value === 'string' && value.length <= 256 ? value : null;

export const cdpFailureContext = error => cdpFailures.get(error);

function associateCdpFailure(error, context) {
  try {
    const prior = cdpFailures.get(error);
    cdpFailures.set(error, prior && prior !== context
      ? Object.freeze({schema:1, omitted:'shared-error', ambiguous:true}) : context);
  } catch { /* A primitive throw remains a primitive throw. */ }
  return error;
}

export function copyCdpFailureContext(from, to) {
  const context = cdpFailureContext(from);
  return context ? associateCdpFailure(to, context) : to;
}

/** Also the offline test seam: no getter, Proxy trap, coercion or hashing. */
export function captureCdpRequest(method, params, sessionId, requestId, timeoutMs) {
  const snapshot = {method:cdpIdentity(method), requestId, cdpSessionId:cdpIdentity(sessionId),
    timeoutMs:typeof timeoutMs === 'number' && Number.isFinite(timeoutMs) ? timeoutMs : null};
  const field = method === 'Runtime.evaluate' ? 'expression' : method === 'Page.navigate' ? 'url' : null;
  if (!field) return snapshot;
  const unavailable = omitted => { snapshot.parameter = {field, omitted}; return snapshot; };
  try {
    if (typeof utilTypes.isProxy !== 'function') return unavailable('proxy-check-unavailable');
    if (!params || typeof params !== 'object' || utilTypes.isProxy(params)) return unavailable('not-plain-data');
    const prototype = Object.getPrototypeOf(params);
    if (prototype !== null && (utilTypes.isProxy(prototype) || prototype !== Object.prototype)) return unavailable('not-plain-data');
    if (Object.getOwnPropertyDescriptor(params, 'toJSON') || prototype && Object.getOwnPropertyDescriptor(prototype, 'toJSON'))
      return unavailable('serialization-hook');
    const property = Object.getOwnPropertyDescriptor(params, field);
    if (!property || !Object.hasOwn(property, 'value') || typeof property.value !== 'string') return unavailable('not-string-data');
    const characters = property.value.length;
    snapshot.parameter = characters > CDP_STRING_LIMIT ? {field, characters, omitted:'length-limit'}
      : {field, characters, value:property.value};
  } catch { return unavailable('capture-unavailable'); }
  return snapshot;
}

function releaseCdpRequest(snapshot) { if (snapshot.parameter) delete snapshot.parameter.value; }

function finishCdpFailure(error, snapshot, category, input) {
  try {
    const {parameter, ...identity} = snapshot;
    const context = {schema:1, ...identity, category, source:'captured-primitive-params'};
    if (parameter) {
      const {value, ...metadata} = parameter;
      if (typeof value === 'string') {
        metadata.utf8Bytes = Buffer.byteLength(value, 'utf8');
        metadata.sha256 = createHash('sha256').update(value, 'utf8').digest('hex');
      }
      context.parameter = Object.freeze(metadata);
    }
    const pipe = {};
    try {
      for (const key of ['writableLength','writableNeedDrain','destroyed']) {
        const value = input?.[key];
        if (typeof value === 'boolean' || typeof value === 'number' && Number.isFinite(value)) pipe[key] = value;
      }
    } catch { pipe.omitted = 'unavailable'; }
    context.input = Object.freeze(pipe);
    associateCdpFailure(error, Object.freeze(Buffer.byteLength(JSON.stringify(context), 'utf8') <= 8192
      ? context : {schema:1, omitted:'context-limit'}));
  } catch { associateCdpFailure(error, Object.freeze({schema:1, omitted:'metadata-unavailable'})); }
  finally { releaseCdpRequest(snapshot); }
  return error;
}

/** The DevTools protocol over Chrome's --remote-debugging-pipe (fd 3 in, fd 4 out; NUL-delimited JSON). A closed pipe or a dead Chrome fails every pending call; every call has a deadline. */
export class Cdp {
  constructor(input, output) {
    this.input = input;
    this.next = 1;
    this.pending = new Map();
    this.listeners = [];
    this.closeListeners = new Set();
    this.closed = null;
    let buf = '';
    output.setEncoding('utf8');
    output.on('data', (d) => {
      buf += d;
      let i;
      while ((i = buf.indexOf('\0')) >= 0) {
        const msg = JSON.parse(buf.slice(0, i));
        buf = buf.slice(i + 1);
        if (msg.id) {
          const p = this.pending.get(msg.id);
          this.pending.delete(msg.id);
          if (msg.error) p?.reject(new Error(`${msg.error.message} (${p.method})`), 'protocol');
          else p?.resolve(msg.result);
        } else for (const l of this.listeners) l(msg);
      }
    });
    output.on('end', () => this.fail('the DevTools pipe closed'));
    output.on('error', (e) => this.fail(`the DevTools pipe failed: ${e.message}`));
    input.on('error', (e) => this.fail(`the DevTools pipe failed: ${e.message}`));
  }
  fail(why) {
    this.closed ??= why;
    for (const [id, p] of this.pending) { this.pending.delete(id); p.reject(new Error(`${why} (${p.method})`), 'transport'); }
    for (const listener of this.closeListeners) listener(this.closed);
    this.closeListeners.clear();
  }
  send(method, params = {}, sessionId, timeoutMs = 15000) {
    if (this.closed) return Promise.reject(finishCdpFailure(new Error(`${this.closed} (${method})`),
      captureCdpRequest(method, params, sessionId, null, timeoutMs), 'closed', this.input));
    const id = this.next++;
    const snapshot = captureCdpRequest(method, params, sessionId, id, timeoutMs);
    return new Promise((resolve, reject) => {
      const fail = (error, category) => reject(finishCdpFailure(error, snapshot, category, this.input));
      const timer = setTimeout(() => { this.pending.delete(id); fail(new Error(`${method} did not answer within ${timeoutMs} ms`), 'timeout'); }, timeoutMs);
      this.pending.set(id, { resolve: (v) => { clearTimeout(timer); releaseCdpRequest(snapshot); resolve(v); },
        reject: (e, category = 'transport') => { clearTimeout(timer); fail(e, category); }, method });
      try { this.input.write(JSON.stringify({ id, method, params, sessionId }) + '\0'); }
      catch (error) {
        // Keep the existing executor rejection and pending timer; only metadata is retired.
        finishCdpFailure(error, snapshot, 'send-refusal', this.input);
        throw error;
      }
    });
  }
}

/** The tab closed as a person closes it , the Chrome carrier's `tap {close:true}`: `Page.close` runs
 * the page's `beforeunload`; a handler that prevented it opens Chrome's "Leave site?" (given the page's sticky
 * activation, as for a person), answered "Stay". Either the dialog or the target's detach comes; after the second the
 * page is gone. */
export async function closePage(req, { cdp, sessionId, call, frame }) {
  if (Object.keys(req).some(k => !['op', 'close'].includes(k)) || req.close !== true) return { malformed: true, error: 'tap close takes no other input fields' };
  let listener, timer;
  const outcome = new Promise((ok) => {
    listener = (msg) => {
      if (msg.sessionId === sessionId && msg.method === 'Page.javascriptDialogOpening' && msg.params.type === 'beforeunload') ok('dialog');
      else if (msg.method === 'Target.detachedFromTarget' && msg.params.sessionId === sessionId) ok('closed');
    };
    cdp.listeners.push(listener);
    timer = setTimeout(() => ok('timeout'), 5000);
  });
  try {
    call('Page.close').catch(() => {});
    const how = await outcome;
    if (how === 'timeout') return { error: 'the page neither closed nor asked to stay within 5 s of Page.close' };
    if (how === 'closed') return { closed: true, delivery: 'browser-window', native: 'Page.close' };
    await call('Page.handleJavaScriptDialog', { accept: false });
    await frame();
    return { closed: false, kept: 'a `beforeunload` called `preventDefault()`: the browser asked "Leave site?", answered "Stay"', delivery: 'browser-window', native: 'Page.close' };
  } finally { clearTimeout(timer); cdp.listeners.splice(cdp.listeners.indexOf(listener), 1); }
}

/** The agent's `back` on the web (LLP 1116.006 D4), the carrier's half: an open modal `dialog` or `role="alertdialog"`
 * popover takes the Escape a person presses, a real key the browser makes the dialog's close request (`closedby="none"`
 * keeps it open, as a `cancel` handler that prevents it does). `escape` presses it (CDP's, or Playwright's keyboard).
 * Null with none open: the page's agent then takes the browser's Back from the selected route (navigation.js `back`). */
export async function backLayer(req, { evaluate, escape, frame }) {
  if (Object.keys(req).some(k => !['op', 'back'].includes(k)) || req.back !== true) return { malformed: true, error: 'tap back takes no other input fields' };
  const open = `document.querySelectorAll('dialog:modal, [role="alertdialog"]:popover-open').length`, before = await evaluate(open);
  if (!before) return null;
  await escape();
  await frame();
  return { back: 'dialog', delivery: 'platform', ...(await evaluate(open) >= before ? { refused: 'the dialog stayed open: its closedby is "none", or a `cancel` handler prevented the close' } : {}) };
}

/** Escape pressed through CDP, down and up, as a keyboard's (`backLayer`). */
export const cdpEscape = (call) => async () => { for (const type of ['rawKeyDown', 'keyUp']) await call('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 }); };
