import {afterAll, beforeAll, expect, test} from 'bun:test';
import {copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';

const ROOT = resolve(import.meta.dir, '../..');
const MODES = ['release', 'development'];

const IME_APP_CONTRACT = `component App:
  state draft = ""
  state inputCount = 0
  state note = ""
  state noteCount = 0
  state clamped = "ok"
  state clampedCount = 0
  action writeDraft(v: string):
    draft = v
    inputCount = inputCount + 1
  action writeNote(v: string):
    note = v
    noteCount = noteCount + 1
  action writeClamped(v: string):
    if v.length <= 4:
      clamped = v
    clampedCount = clampedCount + 1
  action serverReset:
    draft = "server-reset"
    note = "server-reset"
  view:
    main display="flex" flex-direction="column" width=420 padding=16 gap=12:
      input id="draft-field" aria-label="Draft" value=draft input=writeDraft width=380 height=40 testId="draft-input"
      text \`Draft: \${draft}\` testId="draft-mirror"
      text inputCount.toString() testId="draft-count"
      textarea id="note-field" aria-label="Note" value=note input=writeNote width=380 height=80 testId="note-input"
      text \`Note: \${note}\` testId="note-mirror"
      text noteCount.toString() testId="note-count"
      input id="clamped-field" aria-label="Clamped" value=clamped input=writeClamped width=380 height=40 testId="clamped-input"
      text \`Clamped: \${clamped}\` testId="clamped-mirror"
      text clampedCount.toString() testId="clamped-count"
      button "Server Reset" press=serverReset retainFocus=true width=220 height=40 testId="server-reset"
`;

const SINGLE_LINE_IME_CONTRACT = `component App:
  state draft = "ok"
  action writeDraft(v: string):
    draft = v
  view:
    main display="flex" flex-direction="column" width=420 padding=16 gap=12:
      input id="draft-field" aria-label="Draft" value=draft input=writeDraft width=380 height=40 testId="draft-input"
      text \`Draft: \${draft}\` testId="draft-mirror"
`;

function publish(exact, root, name, source) {
  const app = join(root, name);
  mkdirSync(app);
  copyFileSync(join(ROOT, 'apps/hello/app.json'), join(app, 'app.json'));
  writeFileSync(join(app, 'app.contract'), source);
  const pages = {};
  for (const mode of MODES) {
    const out = join(root, name + '-' + mode);
    const args = [exact, '--static-web', 'build', app, '--out', out];
    if (mode === 'development') args.push('--dev');
    const built = Bun.spawnSync(args, {cwd: ROOT});
    if (built.exitCode !== 0) throw Error(`${name} ${mode}: ${built.stdout}\n${built.stderr}`);
    const html = readFileSync(join(out, 'index.html'), 'utf8');
    expect(html.includes('$work'), `${name} ${mode} instrumentation`).toBe(mode === 'development');
    pages[mode] = html;
  }
  return pages;
}

let browser, editor, singleLine;

beforeAll(async () => {
  const exact = webPublisher();
  const root = mkdtempSync(join(tmpdir(), 'exact-web-ime-'));
  try {
    editor = publish(exact, root, 'editor', IME_APP_CONTRACT);
    singleLine = publish(exact, root, 'single', SINGLE_LINE_IME_CONTRACT);
  } finally {
    rmSync(root, {recursive: true, force: true});
  }
  browser = await suiteBrowser();
}, 120_000);

afterAll(async () => { await browser?.close(); });

// DevTools enters Blink's editor directly. Delivery by an installed input method
// still needs a separate check.
function observeComposition() {
  window.imeEvents = [];
  window.imeErrors = [];
  addEventListener('unhandledrejection', e => window.imeErrors.push(String(e.reason)));
  for (const type of ['compositionstart', 'compositionupdate', 'compositionend', 'input']) {
    addEventListener(type, e => {
      if (type === 'input' && !e.isComposing) return;
      window.imeEvents.push({type, field: e.target.dataset.testid, trusted: e.isTrusted, data: e.data});
    }, true);
  }
}

function checkEvents(events, expected) {
  // Blink can report an untrusted end for Input.insertText.
  for (const [field, data] of expected) {
    const end = events.findIndex(e => e.type === 'compositionend');
    expect(events[end]).toMatchObject({field, data});
    const session = events.slice(0, end);
    expect(session[0]).toMatchObject({type: 'compositionstart', field, trusted: true});
    const updates = session.slice(1);
    expect(updates.filter(e => e.field !== field || !e.trusted || e.type === 'compositionstart')).toEqual([]);
    const types = updates.map(e => e.type);
    expect(types).toContain('compositionupdate');
    expect(types).toContain('input');
    events = events.slice(end + 1);
  }
  expect(events).toEqual([]);
}

async function drive(html, journey, mode) {
  const page = await browser.newPage({viewport: {width: 960, height: 720}});
  const errors = [];
  try {
    page.on('pageerror', err => errors.push(err.message));
    page.on('console', msg => {
      if (msg.type() === 'error') errors.push(msg.text());
    });
    await page.addInitScript(observeComposition);
    const url = 'https://ime.example/';
    await page.route(url, route => route.fulfill({body: html, contentType: 'text/html; charset=utf-8'}));
    await page.goto(url);
    const cdp = await page.context().newCDPSession(page);
    const compose = text => cdp.send('Input.imeSetComposition', {
      text, selectionStart: text.length, selectionEnd: text.length,
    });
    const insert = text => cdp.send('Input.insertText', {text});
    const expected = await journey(page, compose, insert, mode);
    checkEvents(await page.evaluate(() => window.imeEvents), expected);
  } finally {
    try {
      errors.push(...await page.evaluate(() => window.imeErrors ?? []));
      expect(errors, 'runtime errors').toEqual([]);
    } finally {
      await page.context().close();
    }
  }
}

function readField(page, name) {
  return page.evaluate(name => {
    const by = suffix => document.querySelector(`[data-testid="${name}-${suffix}"]`);
    const field = by('input');
    return {
      value: field.value,
      mirror: by('mirror').textContent,
      count: Number(by('count')?.textContent),
      focused: document.activeElement === field,
      selection: [field.selectionStart, field.selectionEnd],
      composing: field.composing,
    };
  }, name);
}

async function runImeJourney(page, compose, insert, mode) {
  const draft = page.getByTestId('draft-input');
  const reset = page.getByTestId('server-reset');
  const readDraft = () => readField(page, 'draft');

  await draft.click();
  await compose('k');
  const initial = await readDraft();
  expect(initial.value).toBe('k');
  if (initial.mirror !== 'Draft: k' || initial.count !== 1) {
    throw Error(`input reader did not observe active marked text (${mode}): mirror="${initial.mirror}" count=${initial.count}`);
  }
  await compose('か');
  expect(await readDraft()).toMatchObject({value: 'か', mirror: 'Draft: か', count: 2});
  await compose('かん');
  expect(await readDraft()).toMatchObject({value: 'かん', mirror: 'Draft: かん', count: 3});
  await reset.click();
  const held = await readDraft();
  expect(held).toMatchObject({focused: true, mirror: 'Draft: server-reset', count: 3});
  if (held.value !== 'かん') {
    throw Error(`marked text overwritten during active IME composition (${mode}): draft-input.value="${held.value}" expected="かん"`);
  }
  await insert('漢字');
  const committed = await readDraft();
  expect(committed).toMatchObject({value: '漢字', mirror: 'Draft: 漢字'});
  if (committed.count !== 4) {
    throw Error(`composition commit repeated input handler (${mode}): count=${committed.count} expected=4`);
  }

  // The input reader has already heard the marked text when the commit repeats it.
  await draft.selectText();
  await compose('かな');
  const same = {value: 'かな', mirror: 'Draft: かな', count: 5};
  expect(await readDraft()).toMatchObject(same);
  await insert('かな');
  expect(await readDraft()).toMatchObject(same);

  await draft.selectText();
  await insert('前後');
  await draft.evaluate(n => n.setSelectionRange(1, 1));
  await compose('ちゅう');
  expect(await readDraft()).toMatchObject({value: '前ちゅう後', mirror: 'Draft: 前ちゅう後', count: 7});
  await insert('中');
  expect(await readDraft()).toMatchObject({value: '前中後', mirror: 'Draft: 前中後', selection: [2, 2], count: 8});

  await draft.evaluate(n => n.setSelectionRange(n.value.length, n.value.length));
  await compose('あ');
  await reset.click();
  expect(await readDraft()).toMatchObject({value: '前中後あ', focused: true, mirror: 'Draft: server-reset', count: 9});
  await compose('');
  expect(await readDraft()).toMatchObject({value: '前中後', mirror: 'Draft: 前中後', count: 10});
  await reset.click();
  const cancelled = await readDraft();
  expect(cancelled).toMatchObject({mirror: 'Draft: server-reset', focused: true, count: 10});
  if (cancelled.value !== 'server-reset') {
    throw Error(`composition state stayed stuck after cancellation (${mode}): draft-input.value="${cancelled.value}"`);
  }

  const clamped = page.getByTestId('clamped-input');
  await clamped.click();
  await clamped.selectText();
  await compose('あいうえおか');
  expect(await readField(page, 'clamped')).toMatchObject({value: 'あいうえおか', mirror: 'Clamped: ok', count: 1});
  await insert('あいうえおか');
  expect(await readField(page, 'clamped')).toMatchObject({value: 'ok', mirror: 'Clamped: ok', count: 1});

  const note = page.getByTestId('note-input');
  await note.click();
  await note.selectText();
  await insert('line1\n');
  const before = await readField(page, 'note');
  expect(before).toMatchObject({value: 'line1\n', mirror: 'Note: line1\n'});
  expect(before.count).toBeGreaterThan(0);
  await compose('にほん');
  expect(await readField(page, 'note')).toMatchObject({
    value: 'line1\nにほん', mirror: 'Note: line1\nにほん', count: before.count + 1,
  });
  await reset.click();
  expect(await readField(page, 'note')).toMatchObject({
    value: 'line1\nにほん', focused: true, mirror: 'Note: server-reset', count: before.count + 1,
  });
  await insert('日本');
  expect(await readField(page, 'note')).toMatchObject({
    value: 'line1\n日本', mirror: 'Note: line1\n日本', count: before.count + 2,
  });

  return [
    ['draft-input', '漢字'], ['draft-input', 'かな'], ['draft-input', '中'],
    ['draft-input', ''], ['clamped-input', 'あいうえおか'], ['note-input', '日本'],
  ];
}

async function runSingleLineImeJourney(page, compose, insert, mode) {
  const draft = page.getByTestId('draft-input');
  await draft.click();
  await draft.selectText();
  await compose('かん');
  expect(await readField(page, 'draft')).toMatchObject({value: 'かん', mirror: 'Draft: かん', composing: true});
  await insert('漢字');
  const committed = await readField(page, 'draft');
  expect(committed).toMatchObject({value: '漢字', mirror: 'Draft: 漢字'});
  if (committed.composing) {
    throw Error(`single-line text.js composition state stuck after commit (${mode}): value="${committed.value}"`);
  }
  await insert('!');
  expect(await readField(page, 'draft')).toMatchObject({value: '漢字!', mirror: 'Draft: 漢字!'});
  return [['draft-input', '漢字']];
}

const dropEnd = ["n.addEventListener('compositionend',finish);", ''];

async function refuse(html, journey, mode, seed, edits, expected) {
  for (const [needle, replacement] of edits) {
    const parts = html.split(needle);
    expect(parts.length, `${seed} (${mode}) needs one ${needle}`).toBe(2);
    html = parts.join(replacement);
  }
  let diagnostic;
  try {
    await drive(html, journey, mode);
  } catch (error) {
    diagnostic = error.message;
  }
  expect(diagnostic, `${seed} (${mode})`).toBe(expected);
  return diagnostic;
}

for (const mode of MODES) {
  test(`${mode} Chromium preserves marked text, commits once and reconciles cancelled and refused edits`, async () => {
    await drive(editor[mode], runImeJourney, mode);
  });
  test(`${mode} Chromium releases the single-line writer after composition`, async () => {
    expect(singleLine[mode]).toContain('if(!n.composing&&!n._hold&&n.value!==n.model){');
    await drive(singleLine[mode], runSingleLineImeJourney, mode);
  });
  test(`${mode} Chromium refuses five composition faults with their own diagnostics`, async () => {
    const check = (seed, edits, expected) => refuse(editor[mode], runImeJourney, mode, seed, edits, expected);
    const overwrite = await check('chrome-ime-composition', [
      ['if(n.composing||n._hold){', 'if(false){'],
    ], `marked text overwritten during active IME composition (${mode}): draft-input.value="server-reset" expected="かん"`);
    const doubled = await check('chrome-ime-double-commit', [
      ['if(n._input&&n._heard!==value)controlRun(', 'if(n._input)controlRun('],
      ['if(n._heard===p.value)return;', ''],
    ], `composition commit repeated input handler (${mode}): count=5 expected=4`);
    const dropped = await check('chrome-ime-drop-commit', [dropEnd],
      `composition state stayed stuck after cancellation (${mode}): draft-input.value="前中後"`);
    const skipped = await check('chrome-ime-skip-composing-input', [
      ['if(n.composing){if(n._heard===p.value)return;n._heard=p.value;}', 'if(n.composing)return;'],
    ], `input reader did not observe active marked text (${mode}): mirror="Draft: " count=0`);
    const single = await refuse(singleLine[mode], runSingleLineImeJourney, mode, 'chrome-ime-text-drop-commit', [dropEnd],
      `single-line text.js composition state stuck after commit (${mode}): value="漢字"`);
    console.error(`seed refused: chrome-ime-composition :: ${overwrite}`);
    console.error(`seed refused: chrome-ime-double-commit :: ${doubled}`);
    console.error(`seed refused: chrome-ime-drop-commit :: ${dropped}`);
    console.error(`seed refused: chrome-ime-skip-composing-input :: ${skipped}`);
    console.error(`seed refused: chrome-ime-text-drop-commit :: ${single}`);
  });
}
