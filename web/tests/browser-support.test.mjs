import {test, expect} from 'bun:test';
import {chmodSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {cdpBrowser, chromiumSandboxArgs} from '../../tools/browser/launch.mjs';
import {fixtureReady, fixtureDeadlineMs} from './support/browser.mjs';

const REPO_ROOT = resolve(import.meta.dir, '../..');
const LAUNCH_PATH = resolve(REPO_ROOT, 'tools/browser/launch.mjs');
const LAUNCH_URL = pathToFileURL(LAUNCH_PATH).href;

test('the browser sandbox follows the environment', () => {
  expect(chromiumSandboxArgs({})).toEqual([]);
  expect(chromiumSandboxArgs({CHROME_NO_SANDBOX:'1'})).toEqual(['--no-sandbox']);
  expect(() => chromiumSandboxArgs({CHROME_NO_SANDBOX:'yes'})).toThrow('CHROME_NO_SANDBOX');
});

test.concurrent('a real fixture signals readiness and a never-ready seed names its deadline', async () => {
  const browser = await cdpBrowser();
  const {targetId, sessionId} = await browser.page();
  const page = {evaluate: async expression => {
    const result = await browser.cdp.send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true}, sessionId);
    if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  }};
  try {
    await page.evaluate('globalThis.fixtureSignal=false;requestAnimationFrame(()=>fixtureSignal=true)');
    await fixtureReady(page, 'ready fixture', 'globalThis.fixtureSignal');
    await expect(fixtureReady(page, 'never-ready seed', 'false'))
      .rejects.toThrow(`never-ready seed did not become ready within ${fixtureDeadlineMs} ms`);
  } finally {
    await browser.cdp.send('Target.closeTarget', {targetId});
    await browser.close();
  }
}, 30000);

function groupStillAlive(pid) {
  if (!pid || process.platform === 'win32') return false;
  try {
    process.kill(-pid, 0);
    return true;
  } catch (error) {
    return error?.code !== 'ESRCH';
  }
}

async function runChild(cmd, {cwd = REPO_ROOT, env, timeoutMs = 30000}) {
  const child = Bun.spawn(cmd, {cwd, env, stdout: 'pipe', stderr: 'pipe'});
  let timer;
  const timedOut = new Promise((_, reject) => {
    timer = setTimeout(() => {
      try { child.kill('SIGKILL'); } catch {}
      reject(new Error(`child timed out after ${timeoutMs} ms: ${cmd.join(' ')}`));
    }, timeoutMs);
  });
  try {
    const [exitCode, stdout, stderr] = await Promise.race([
      Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]),
      timedOut,
    ]);
    return {exitCode, stdout, stderr};
  } finally {
    clearTimeout(timer);
  }
}

async function waitForFile(path, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (existsSync(path)) {
      const value = readFileSync(path, 'utf8').trim();
      if (value) return value;
    }
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  throw new Error(`timed out waiting for ${path}`);
}

test.concurrent('cdpBrowser shares across test modes, supervises abrupt exits, and cleans up profiles and group records', async () => {
  const isoTmp = mkdtempSync(join(tmpdir(), 'exact-cdp-cleanup-'));
  const groupsDir = join(isoTmp, 'groups');
  const scriptDir = mkdtempSync(join(tmpdir(), 'exact-cdp-probe-'));
  const childEnv = {
    ...process.env,
    TMPDIR: isoTmp,
    TEMP: isoTmp,
    TMP: isoTmp,
    EXACT_HOURLY_CHILD_GROUPS: groupsDir,
    CHROME_NO_SANDBOX: '1',
  };
  const liveProfiles = () => readdirSync(isoTmp).filter(name => name.startsWith('exact-cdp-'));
  const liveRecords = () => (process.platform === 'win32' || !existsSync(groupsDir) ? [] : readdirSync(groupsDir));
  const assertClean = (label, {expectGroupsDir = true, pgids = []} = {}) => {
    expect(liveProfiles(), `${label} profiles`).toEqual([]);
    if (process.platform !== 'win32' && expectGroupsDir) {
      expect(existsSync(groupsDir), `${label} groupsDir created`).toBe(true);
      expect(liveRecords(), `${label} group records`).toEqual([]);
    }
    for (const pgid of pgids) {
      expect(groupStillAlive(pgid), `${label} pgid ${pgid} alive`).toBe(false);
    }
  };
  const waitClean = async (label, {expectGroupsDir = true, pgids = [], timeoutMs = 12000} = {}) => {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const done = liveProfiles().length === 0
        && (!expectGroupsDir || liveRecords().length === 0)
        && pgids.every(pgid => !groupStillAlive(pgid));
      if (done) break;
      await new Promise(resolve => setTimeout(resolve, 50));
    }
    assertClean(label, {expectGroupsDir, pgids});
  };
  try {
    // 1. beforeAll + multiple tests share one browser that stays alive until the suite completes.
    const beforeAllProbe = join(scriptDir, 'before-all.test.mjs');
    const beforeAllPidFile = join(scriptDir, 'before-all.pgid');
    writeFileSync(
      beforeAllProbe,
      `import {afterAll, beforeAll, describe, expect, test} from 'bun:test';
import {readdirSync, readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
describe('beforeAll shared browser', () => {
  let browser;
  beforeAll(async () => {
    browser = await cdpBrowser();
  });
  afterAll(async () => {
    await browser?.close();
  });
  for (const label of ['first', 'second']) {
    test(label, async () => {
      const {targetId, sessionId} = await browser.page();
      try {
        const res = await browser.cdp.send('Runtime.evaluate', {expression: '1 + 1', returnByValue: true}, sessionId);
        expect(res.result.value).toBe(2);
        const profiles = readdirSync(process.env.TMPDIR).filter(name => name.startsWith('exact-cdp-'));
        expect(profiles.length).toBe(1);
        if (process.platform !== 'win32') {
          const records = readdirSync(process.env.EXACT_HOURLY_CHILD_GROUPS);
          expect(records.length).toBe(1);
          writeFileSync(${JSON.stringify(beforeAllPidFile)}, records[0]);
          const [profile, started] = readFileSync(join(process.env.EXACT_HOURLY_CHILD_GROUPS, records[0]), 'utf8').trim().split('\\t');
          expect(profile.startsWith(process.env.TMPDIR)).toBe(true);
          expect(started.length).toBeGreaterThan(0);
        }
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    });
  }
});
`,
    );
    const runBeforeAll = await runChild([process.execPath, 'test', '--timeout', '30000', beforeAllProbe], {env: childEnv});
    expect(runBeforeAll.exitCode, runBeforeAll.stderr + runBeforeAll.stdout).toBe(0);
    const beforeAllPgid = existsSync(beforeAllPidFile) ? Number(readFileSync(beforeAllPidFile, 'utf8').trim()) : 0;
    await waitClean('beforeAll suite', {pgids: beforeAllPgid ? [beforeAllPgid] : []});

    // 2. Sequential tests share the same CDP transport and clean up on exit.
    const sequentialProbe = join(scriptDir, 'sequential.test.mjs');
    writeFileSync(
      sequentialProbe,
      `import {expect, test} from 'bun:test';
import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
let firstCdp;
test('first', async () => {
  const b = await cdpBrowser();
  firstCdp = b.cdp;
  await b.close();
});
test('second reuses shared cdp', async () => {
  const b = await cdpBrowser();
  expect(b.cdp).toBe(firstCdp);
  await b.close();
});
`,
    );
    const runSequential = await runChild([process.execPath, 'test', '--timeout', '30000', sequentialProbe], {env: childEnv});
    expect(runSequential.exitCode, runSequential.stderr + runSequential.stdout).toBe(0);
    await waitClean('sequential suite');

    // 3. Concurrent tests clean up cleanly on exit.
    const concurrentProbe = join(scriptDir, 'concurrent.test.mjs');
    writeFileSync(
      concurrentProbe,
      `import {expect, test} from 'bun:test';
import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
for (const n of [1, 2]) {
  test.concurrent('concurrent ' + n, async () => {
    const b = await cdpBrowser();
    const {targetId, sessionId} = await b.page();
    try {
      const res = await b.cdp.send('Runtime.evaluate', {expression: String(n), returnByValue: true}, sessionId);
      expect(res.result.value).toBe(n);
    } finally {
      await b.cdp.send('Target.closeTarget', {targetId});
      await b.close();
    }
  });
}
`,
    );
    const runConcurrent = await runChild(
      [process.execPath, 'test', '--concurrent', '--timeout', '30000', concurrentProbe],
      {env: childEnv},
    );
    expect(runConcurrent.exitCode, runConcurrent.stderr + runConcurrent.stdout).toBe(0);
    await waitClean('concurrent suite');

    // 4. Multi-file bun test and duplicate launcher module instances both drain cleanly.
    const runMultiFile = await runChild(
      [process.execPath, 'test', '--timeout', '30000', beforeAllProbe, sequentialProbe],
      {env: childEnv},
    );
    expect(runMultiFile.exitCode, runMultiFile.stderr + runMultiFile.stdout).toBe(0);
    await waitClean('multi-file suite');

    const multiInstanceProbe = join(scriptDir, 'multi-instance.test.mjs');
    writeFileSync(
      multiInstanceProbe,
      `import {expect, test} from 'bun:test';
import {readdirSync} from 'node:fs';
test('closeSharedCdpBrowsers drains all launcher module instances concurrently', async () => {
  const modA = await import(${JSON.stringify(LAUNCH_PATH)});
  const modB = await import(${JSON.stringify(`${LAUNCH_PATH}?second`)});
  expect(modA.cdpBrowser).not.toBe(modB.cdpBrowser);
  const hooks = process.listenerCount('beforeExit');
  const a = await modA.cdpBrowser();
  const b = await modB.cdpBrowser();
  expect(readdirSync(process.env.TMPDIR).filter(n => n.startsWith('exact-cdp-')).length).toBe(2);
  await a.close();
  await b.close();
  await modA.closeSharedCdpBrowsers();
  expect(process.listenerCount('beforeExit')).toBe(hooks);
  expect(a.cdp.closed).toBeTruthy();
  expect(b.cdp.closed).toBeTruthy();
  expect(readdirSync(process.env.TMPDIR).filter(n => n.startsWith('exact-cdp-')).length).toBe(0);
  if (process.platform !== 'win32') {
    expect(readdirSync(process.env.EXACT_HOURLY_CHILD_GROUPS).length).toBe(0);
  }
});
`,
    );
    const runMultiInstance = await runChild(
      [process.execPath, 'test', '--timeout', '30000', multiInstanceProbe],
      {env: childEnv},
    );
    expect(runMultiInstance.exitCode, runMultiInstance.stderr + runMultiInstance.stdout).toBe(0);
    assertClean('duplicate launcher module instances');

    // 5. Failing tests (normal and --bail) and subdirectory runs clean up.
    const failingProbe = join(scriptDir, 'failing.test.mjs');
    writeFileSync(
      failingProbe,
      `import {expect, test} from 'bun:test';
import {readdirSync} from 'node:fs';
import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
test('fails after acquiring cdpBrowser', async () => {
  await cdpBrowser();
  expect(readdirSync(process.env.TMPDIR).filter(n => n.startsWith('exact-cdp-')).length).toBe(1);
  if (process.platform !== 'win32') {
    expect(readdirSync(process.env.EXACT_HOURLY_CHILD_GROUPS).length).toBe(1);
  }
  console.log('EXACT_CDP_FAIL_MARKER_REACHED');
  expect(1).toBe(2);
});
`,
    );
    const runFailing = await runChild([process.execPath, 'test', '--timeout', '30000', failingProbe], {env: childEnv});
    expect(runFailing.exitCode).not.toBe(0);
    expect(runFailing.stdout).toContain('EXACT_CDP_FAIL_MARKER_REACHED');
    await waitClean('failing suite');

    const runBail = await runChild(
      [process.execPath, 'test', '--bail', '--timeout', '30000', failingProbe],
      {env: childEnv},
    );
    expect(runBail.exitCode).not.toBe(0);
    expect(runBail.stdout).toContain('EXACT_CDP_FAIL_MARKER_REACHED');
    await waitClean('bail suite');

    const runSubdir = await runChild(
      [process.execPath, 'test', '--timeout', '30000', sequentialProbe],
      {cwd: join(REPO_ROOT, 'web'), env: childEnv},
    );
    expect(runSubdir.exitCode, runSubdir.stderr + runSubdir.stdout).toBe(0);
    await waitClean('subdirectory bun test');

    // 6. Standalone script cleans up synchronously via closeSharedCdpBrowsers and beforeExit.
    const scriptProbe = join(scriptDir, 'script.mjs');
    writeFileSync(
      scriptProbe,
      `import {readdirSync} from 'node:fs';
import {cdpBrowser, closeSharedCdpBrowsers} from ${JSON.stringify(LAUNCH_URL)};
const [first, peer] = await Promise.all([cdpBrowser(), cdpBrowser()]);
if (first.cdp !== peer.cdp || first.browserContextId === peer.browserContextId) {
  throw Error('concurrent callers must share a transport and own separate contexts');
}
await peer.close();
if (readdirSync(process.env.TMPDIR).filter(n => n.startsWith('exact-cdp-')).length !== 1) {
  throw Error('expected exact-cdp profile while first browser is open');
}
if (process.platform !== 'win32' && readdirSync(process.env.EXACT_HOURLY_CHILD_GROUPS).length !== 1) {
  throw Error('expected hourly group record while first browser is open');
}
await first.close();
await closeSharedCdpBrowsers();
if (!first.cdp.closed) throw Error('expected first cdp transport to be closed after closeSharedCdpBrowsers');
if (readdirSync(process.env.TMPDIR).filter(n => n.startsWith('exact-cdp-')).length !== 0) {
  throw Error('expected exact-cdp profile removed after closeSharedCdpBrowsers');
}
if (process.platform !== 'win32' && readdirSync(process.env.EXACT_HOURLY_CHILD_GROUPS).length !== 0) {
  throw Error('expected hourly group record removed after closeSharedCdpBrowsers');
}
const second = await cdpBrowser();
if (second.cdp === first.cdp) throw Error('expected fresh cdp transport after closeSharedCdpBrowsers');
if (process.platform !== 'win32' && readdirSync(process.env.EXACT_HOURLY_CHILD_GROUPS).length !== 1) {
  throw Error('expected fresh hourly group record after relaunch');
}
await second.close();
`,
    );
    const runScript = await runChild([process.execPath, scriptProbe], {env: childEnv});
    expect(runScript.exitCode, runScript.stderr + runScript.stdout).toBe(0);
    assertClean('standalone script');

    if (process.platform !== 'win32') {
      // 7. Standalone throw cleans up via outside-the-group watcher.
      const throwProbe = join(scriptDir, 'throw-script.mjs');
      writeFileSync(
        throwProbe,
        `import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
await cdpBrowser();
console.log('EXACT_CDP_THROW_MARKER_REACHED');
throw new Error('intentional standalone failure');
`,
      );
      const runThrow = await runChild([process.execPath, throwProbe], {env: childEnv});
      expect(runThrow.exitCode).not.toBe(0);
      expect(runThrow.stdout).toContain('EXACT_CDP_THROW_MARKER_REACHED');
      await waitClean('abnormally exiting standalone script');

      // 8. SIGKILL of parent with EXACT_HOURLY_CHILD_GROUPS unset reaps Chromium and removes profile.
      const noGroupsEnv = {...childEnv};
      delete noGroupsEnv.EXACT_HOURLY_CHILD_GROUPS;
      const sigkillReady = join(scriptDir, 'sigkill-ready');
      const sigkillProbe = join(scriptDir, 'sigkill-script.mjs');
      writeFileSync(
        sigkillProbe,
        `import {writeFileSync} from 'node:fs';
import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
await cdpBrowser();
writeFileSync(${JSON.stringify(sigkillReady)}, 'ready');
await new Promise(() => {});
`,
      );
      const sigkillChild = Bun.spawn([process.execPath, sigkillProbe], {
        cwd: REPO_ROOT, env: noGroupsEnv, stdout: 'pipe', stderr: 'pipe',
      });
      let sigkillFailed = true;
      try {
        await waitForFile(sigkillReady);
        expect(liveProfiles().length).toBe(1);
        sigkillFailed = false;
      } finally {
        try { sigkillChild.kill('SIGKILL'); } catch {}
        await sigkillChild.exited.catch(() => {});
        if (sigkillFailed) {
          await waitClean('SIGKILL teardown', {expectGroupsDir: false}).catch(() => {});
        }
      }
      await waitClean('SIGKILL without EXACT_HOURLY_CHILD_GROUPS', {expectGroupsDir: false});

      // 9. SIGKILL during graceful closeSharedCdpBrowsers (stubborn SIGTERM-ignoring browser + helper)
      //    and simulated hourly kill(-pgid, SIGKILL) both reap the group and remove profile & record.
      const slowReady = join(scriptDir, 'slow-ready');
      const slowChrome = join(scriptDir, 'slow-chrome');
      writeFileSync(
        slowChrome,
        `#!/bin/sh
trap '' TERM
/bin/sh -c 'trap "" TERM; exec /bin/sleep 60' </dev/null >/dev/null 2>&1 3<&- 4>&- &
exec ${JSON.stringify(process.execPath)} -e '
  const {writeFileSync} = require("node:fs");
  process.on("SIGTERM", () => {});
  const out = require("node:fs").createWriteStream(null, {fd: 4});
  const inp = require("node:fs").createReadStream(null, {fd: 3});
  let buf = "";
  inp.setEncoding("utf8");
  inp.on("data", chunk => {
    buf += chunk;
    let i;
    while ((i = buf.indexOf("\\0")) >= 0) {
      const msg = JSON.parse(buf.slice(0, i));
      buf = buf.slice(i + 1);
      if (msg.method === "Target.createBrowserContext") {
        out.write(JSON.stringify({id: msg.id, result: {browserContextId: "ctx-1"}}) + "\\0");
      } else if (msg.method === "Browser.close") {
        writeFileSync(${JSON.stringify(slowReady)}, String(process.pid));
      }
    }
  });
  setTimeout(() => process.exit(1), 60000);
' -- "$@"
`,
      );
      chmodSync(slowChrome, 0o755);
      const slowKillProbe = join(scriptDir, 'slow-kill.mjs');
      writeFileSync(
        slowKillProbe,
        `import {cdpBrowser, closeSharedCdpBrowsers} from ${JSON.stringify(LAUNCH_URL)};
await cdpBrowser();
await closeSharedCdpBrowsers();
`,
      );
      const slowChild = Bun.spawn([process.execPath, slowKillProbe], {
        cwd: REPO_ROOT, env: {...childEnv, CHROME: slowChrome}, stdout: 'pipe', stderr: 'pipe',
      });
      let slowPgid = 0;
      let slowFailed = true;
      try {
        slowPgid = Number(await waitForFile(slowReady));
        expect(liveProfiles().length).toBe(1);
        expect(liveRecords()).toEqual([String(slowPgid)]);
        slowFailed = false;
      } finally {
        try { slowChild.kill('SIGKILL'); } catch {}
        await slowChild.exited.catch(() => {});
        if (slowFailed) {
          if (slowPgid) { try { process.kill(-slowPgid, 'SIGKILL'); } catch {} }
          await waitClean('SIGKILL during graceful close teardown', {pgids: slowPgid ? [slowPgid] : []}).catch(() => {});
        }
      }
      await waitClean('SIGKILL during graceful close', {pgids: slowPgid ? [slowPgid] : []});

      // Simulated hourly kill: hourly SIGKILLs both Bun and Chromium's PGID, leaving outside-the-group watcher to clean profile & record.
      const hourlyReady = join(scriptDir, 'hourly-ready');
      const hourlyProbe = join(scriptDir, 'hourly-kill.mjs');
      writeFileSync(
        hourlyProbe,
        `import {readdirSync, writeFileSync} from 'node:fs';
import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
await cdpBrowser();
const rec = readdirSync(process.env.EXACT_HOURLY_CHILD_GROUPS)[0];
writeFileSync(${JSON.stringify(hourlyReady)}, rec);
await new Promise(() => {});
`,
      );
      const hourlyChild = Bun.spawn([process.execPath, hourlyProbe], {
        cwd: REPO_ROOT, env: childEnv, stdout: 'pipe', stderr: 'pipe',
      });
      let hourlyPgid = 0;
      let hourlyFailed = true;
      try {
        hourlyPgid = Number(await waitForFile(hourlyReady));
        hourlyFailed = false;
      } finally {
        try { hourlyChild.kill('SIGKILL'); } catch {}
        await hourlyChild.exited.catch(() => {});
        if (hourlyPgid) { try { process.kill(-hourlyPgid, 'SIGKILL'); } catch {} }
        if (hourlyFailed) {
          await waitClean('simulated hourly kill teardown', {pgids: hourlyPgid ? [hourlyPgid] : []}).catch(() => {});
        }
      }
      await waitClean('simulated hourly kill of Chromium PGID', {pgids: hourlyPgid ? [hourlyPgid] : []});

      // 10. Registration failure does not attach spurious cleanupError and leaves zero profiles.
      const blockingFile = join(isoTmp, 'not-a-dir');
      writeFileSync(blockingFile, 'occupied');
      const regFailProbe = join(scriptDir, 'reg-fail.mjs');
      writeFileSync(
        regFailProbe,
        `import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
let caught = null;
try { await cdpBrowser(); } catch (e) { caught = e; }
if (!caught) throw Error('expected hourly group registration failure');
if (caught.cleanupError) throw Error('unexpected cleanupError: ' + caught.cleanupError.message);
console.log('EXACT_CDP_REG_FAIL_CAUGHT', caught.message);
`,
      );
      const runRegFail = await runChild([process.execPath, regFailProbe], {
        env: {...childEnv, EXACT_HOURLY_CHILD_GROUPS: blockingFile},
      });
      expect(runRegFail.exitCode, runRegFail.stderr + runRegFail.stdout).toBe(0);
      expect(runRegFail.stdout).toContain('EXACT_CDP_REG_FAIL_CAUGHT');
      expect(liveProfiles(), 'registration failure profiles').toEqual([]);

      writeFileSync(join(scriptDir, 'ps'), '#!/bin/sh\nexit 1\n', {mode: 0o755});
      const noIdentity = await runChild([process.execPath, regFailProbe], {
        env: {...childEnv, PATH: scriptDir + ':' + childEnv.PATH},
      });
      expect(noIdentity.exitCode, noIdentity.stderr).toBe(0);
      expect(noIdentity.stdout).toContain('start time');
      assertClean('unavailable process start time');

      // 11. Missing-interpreter launch failure does not mutate process.exitCode or leak profiles.
      const badChrome = join(scriptDir, 'bad-chrome');
      writeFileSync(badChrome, '#!/nonexistent/exact-missing-interpreter\n');
      chmodSync(badChrome, 0o755);
      const badLaunchProbe = join(scriptDir, 'bad-launch.mjs');
      writeFileSync(
        badLaunchProbe,
        `import {cdpBrowser} from ${JSON.stringify(LAUNCH_URL)};
let caught = null;
try { await cdpBrowser(); } catch (e) { caught = e; }
if (!caught) throw Error('expected missing-interpreter launch failure');
console.log('EXACT_CDP_BAD_LAUNCH_CAUGHT');
`,
      );
      const runBadLaunch = await runChild([process.execPath, badLaunchProbe], {
        env: {...childEnv, CHROME: badChrome},
      });
      expect(runBadLaunch.exitCode, runBadLaunch.stderr + runBadLaunch.stdout).toBe(0);
      expect(runBadLaunch.stdout).toContain('EXACT_CDP_BAD_LAUNCH_CAUGHT');
      assertClean('missing-interpreter launch failure');

      // A wrapper may omit the profile argument. Losing the identity check
      // must stop escalation without certifying that the live group exited.
      const wrapper = join(scriptDir, 'wrapper');
      writeFileSync(wrapper, '#!/bin/sh\nexec "$SLOW_CHROME"\n', {mode: 0o755});
      rmSync(slowReady);
      let pid;
      try {
        const refusal = await runChild([process.execPath, slowKillProbe], {
          env: {...childEnv, CHROME: wrapper, SLOW_CHROME: slowChrome},
        });
        pid = Number(readFileSync(slowReady, 'utf8'));
        expect(refusal.exitCode).not.toBe(0);
        expect(refusal.stderr).toContain(`Chrome ${pid} did not exit`);
        expect(groupStillAlive(pid)).toBe(true);
        expect(liveRecords()).toEqual([String(pid)]);
        const [profile] = readFileSync(join(groupsDir, String(pid)), 'utf8').split('\t');
        expect(existsSync(profile)).toBe(true);
      } finally {
        if (!pid && existsSync(slowReady)) pid = Number(readFileSync(slowReady, 'utf8'));
        if (pid > 0 && groupStillAlive(pid)) process.kill(-pid, 'SIGKILL');
      }
      await waitClean('wrapper group exit', {pgids: [pid]});
    }
  } finally {
    rmSync(isoTmp, {recursive: true, force: true});
    rmSync(scriptDir, {recursive: true, force: true});
  }
}, 90000);
