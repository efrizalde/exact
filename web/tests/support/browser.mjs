import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {tool} from '../../../tools/browser/paths.mjs';

const root = fileURLToPath(new URL('../../../', import.meta.url));

export function webPublisher(configured) {
  return configured ?? tool(root, 'exact', ['--locked', '-p', 'exact-cli', '--bin', 'exact']);
}

export function publishGestures() {
  const publisher = webPublisher(process.env.EXACT_WEB_PUBLISHER);
  const dir = mkdtempSync(join(tmpdir(), 'exact-gestures-'));
  const out = join(dir, 'dist');
  try {
    const build = Bun.spawnSync(
      [publisher, '--static-web', 'build', 'apps/apple-gestures', '--out', out, '--json'],
      {cwd: root, stdout: 'pipe', stderr: 'pipe'},
    );
    if (build.exitCode !== 0 || JSON.parse(build.stdout.toString()).verdict !== 'pass') {
      throw new Error(build.stdout.toString() + build.stderr.toString());
    }
    return {
      wasmBytes: readFileSync(join(out, 'motion.wasm')),
      moduleText: readFileSync(join(out, 'exact-motion.mjs'), 'utf8'),
      html: readFileSync(join(out, 'index.html'), 'utf8'),
    };
  } finally {
    rmSync(dir, {recursive: true, force: true});
  }
}

export const fixtureDeadlineMs = 20000;

// Observe the fixture's own signal under one host deadline. Navigation may
// destroy an execution context; no promise is held inside a departing page.
export async function fixtureReady(page, fixture, signal) {
  let timer, active = true;
  const waiting = (async () => {
    while (active) {
      try { if (await page.evaluate(signal)) return; }
      catch (error) {
        if (!/Execution context was destroyed|Cannot find context|Inspected target navigated or closed/.test(error.message)) throw error;
      }
      await new Promise(resolve => setTimeout(resolve, 10));
    }
  })();
  try {
    await Promise.race([waiting, new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error(`${fixture} did not become ready within ${fixtureDeadlineMs} ms`)), fixtureDeadlineMs);
    })]);
  } finally { active = false; clearTimeout(timer); }
}

// Type-ahead uses Chromium's native input and change path on either desktop theme.
// Sample the offered choice before an Exact listener can repair it.
export async function selectByTyping(evaluate, send, letter, value, label) {
  await evaluate(`{
    const select = document.querySelector('select');
    globalThis.selectInput = null;
    const capture = event => {
      if (event.target !== select) return;
      document.removeEventListener('input', capture, true);
      selectInput = [event.isTrusted, select.value, select.selectedOptions[0]?.text];
    };
    document.addEventListener('input', capture, true);
    select.focus();
  }`);
  const upper = letter.toUpperCase();
  const params = {key: letter, code: 'Key' + upper, windowsVirtualKeyCode: upper.charCodeAt(0)};
  await send('Input.dispatchKeyEvent', {type: 'keyDown', ...params, text: letter});
  await send('Input.dispatchKeyEvent', {type: 'keyUp', ...params});
  const offered = await evaluate('selectInput');
  if (!offered?.[0] || offered[1] !== value || (label !== undefined && offered[2] !== label)) {
    throw Error(`Typing ${letter} should offer ${label ?? value} in a trusted select input; observed ${JSON.stringify(offered)}`);
  }
}

export function stableScroll(node) {
  const offset = () => node ? node.scrollTop : scrollY;
  return new Promise(done => {
    let previous = offset(), stable = 0;
    function sample() {
      const next = offset();
      stable = next === previous ? stable + 1 : 0;
      previous = next;
      if (stable >= 5) done(); else requestAnimationFrame(sample);
    }
    requestAnimationFrame(sample);
  });
}
