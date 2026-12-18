// Compare the expression and day-label pages with the hostless engine on the
// same rows. EXACT_EXPR_RECORD=1 records only the original expression page's
// hash and texts in web/tests/expr-chrome.json.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';

import {fixtureReady} from './support/browser.mjs';
const root = resolve(import.meta.dir, '../..');
let browser, session, server, temp, data, version;

const send = (method, params = {}) => browser.cdp.send(method, params, session);
const evaluate = async expression => {
  const result = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
};

const texts = `Object.fromEntries([...document.querySelectorAll('[data-testid]')].map(e=>[e.dataset.testid,e.textContent]))`;

async function show(html, ids = data.ids) {
  server?.stop(true);
  server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: request => new URL(request.url).pathname === '/rows'
    ? new Response(data.rows, { headers: { 'content-type': 'application/json' } })
    : new Response(html.replaceAll('https://expr.example', `http://127.0.0.1:${server.port}`), { headers: { 'content-type': 'text/html' } }) });
  const url = `http://127.0.0.1:${server.port}/`;
  await send('Page.navigate', { url });
  await fixtureReady({evaluate}, 'expressions', `location.href === ${JSON.stringify(url)} && Object.keys(${texts}).length>=${ids.length}`);
  return evaluate(texts);
}

beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-expr-'));
  const out = resolve(temp, 'cases.json');
  const cargo = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--lib', 'expr_cases_for_the_browser', '--', '--ignored'],
    { cwd: root, env: { ...process.env, EXACT_EXPR_CASES: out }, stdout: 'inherit', stderr: 'inherit' });
  if (cargo.exitCode !== 0) throw new Error('the expression cases did not build');
  data = JSON.parse(readFileSync(out, 'utf8'));
  if (!process.env.CHROME && process.platform === 'darwin') process.env.CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
  const { cdpBrowser } = await import('../../tools/browser/launch.mjs');
  browser = await cdpBrowser();
  ({ sessionId: session } = await browser.page('about:blank'));
  version = (await browser.cdp.send('Browser.getVersion')).product;
  await send('Page.enable');
}, 180000);

afterAll(async () => {
  server?.stop(true);
  await browser?.close();
  if (temp) rmSync(temp, { recursive: true, force: true });
});

const differences = found => data.ids.filter(id => found[id] !== data.engine[id])
  .map(id => `${id}: Chrome shows ${JSON.stringify(found[id] ?? 'missing')}, the runner ${JSON.stringify(data.engine[id])}`);

test('every lowered expression row presents in Chrome what the runner presents', async () => {
  const found = await show(data.html);
  const failures = differences(found);
  console.info(`expressions: ${data.ids.length} ids, ${failures.length} differ; ${version}`);
  if (process.env.EXACT_EXPR_RECORD === '1') {
    const record = { chrome: version, script: data.script, texts: Object.fromEntries(data.ids.map(id => [id, found[id] ?? 'missing'])) };
    writeFileSync(resolve(root, 'web/tests/expr-chrome.json'), JSON.stringify(record, null, 1) + '\n');
  }
  expect(failures, failures.join('\n')).toEqual([]);
}, 60000);

test('the four day label styles match the runner on their own page', async () => {
  const {days} = data;
  expect(await show(days.html, days.ids)).toEqual(days.engine);
}, 60000);

test('seeded wrong lowerings differ in Chrome', async () => {
  for (const s of data.seeds) {
    expect(data.html, `${s.seed} applies`).toContain(s.from);
    const found = await show(data.html.replace(s.from, s.to));
    expect(differences(found).some(d => d.startsWith(s.id)), `${s.seed} is refused`).toBe(true);
  }
}, 120000);
