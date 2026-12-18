import {afterAll, beforeAll, expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';

import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';

let browser, server, session, scratch, cases, html, scripts;
const send = (method, params = {}) => browser.cdp.send(method, params, session);
async function evaluate(expression) {
  const result = await send('Runtime.evaluate', {expression, returnByValue: true});
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
}

beforeAll(async () => {
  scratch = mkdtempSync(join(tmpdir(), 'exact-form-'));
  const out = join(scratch, 'cases.json');
  const binary = process.env.EXACT_FORM_TEST_BINARY;
  const command = binary
    ? [binary, '--ignored', '--exact', 'form_cases_for_chrome']
    : ['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'form',
      'form_cases_for_chrome', '--', '--ignored'];
  const generated = Bun.spawnSync(command, {
    cwd: resolve(import.meta.dir, '../..'),
    env: {...process.env, EXACT_FORM_CASES: out}, stdout: 'inherit', stderr: 'inherit'
  });
  if (generated.exitCode !== 0) throw new Error('the form publications did not build within their byte bar');
  cases = JSON.parse(readFileSync(out, 'utf8'));
  server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: () => new Response(html, {
    headers: {
      'content-type': 'text/html', 'cache-control': 'no-store',
      ...(!scripts && {'content-security-policy': "script-src 'none'"})
    }
  })});
  browser = await cdpBrowser();
  ({sessionId: session} = await browser.page('about:blank'));
  await send('Page.enable');
}, 180000);

afterAll(async () => {
  server?.stop(true);
  await browser?.close();
  if (scratch) rmSync(scratch, {recursive: true, force: true});
});

let page = 0;
async function open(source, activate = true) {
  html = source;
  scripts = activate;
  const query = `?${++page}`;
  await send('Page.navigate', {url: `http://127.0.0.1:${server.port}/${query}`});
  await fixtureReady({evaluate}, 'contact page', `location.search===${JSON.stringify(query)}&&document.readyState==='complete'`);
  return query;
}

const selector = id => JSON.stringify(`[data-testid="${id}"]`);
async function type(id, text) {
  await evaluate(`{
    const field = document.querySelector(${selector(id)});
    field.focus();
    field.select();
  }`);
  if (text) {
    await send('Input.insertText', {text});
  } else {
    for (const type of ['keyDown', 'keyUp']) {
      await send('Input.dispatchKeyEvent', {type, key: 'Backspace', code: 'Backspace', windowsVirtualKeyCode: 8});
    }
  }
}

async function click(id) {
  const {x, y} = await evaluate(`(()=>{
    const rect = document.querySelector(${selector(id)}).getBoundingClientRect();
    return {x: rect.x + rect.width / 2, y: rect.y + rect.height / 2};
  })()`);
  for (const type of ['mousePressed', 'mouseReleased']) {
    await send('Input.dispatchMouseEvent', {type, x, y, button: 'left', clickCount: 1});
  }
}

async function enter() {
  await evaluate(`document.querySelector(${selector('address')}).focus()`);
  for (const type of ['keyDown', 'keyUp']) {
    await send('Input.dispatchKeyEvent', {type, key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, ...(type === 'keyDown' && {text: '\r'})});
  }
}

const fields = ['name', 'address', 'message'];
async function formState() {
  return evaluate(`(()=>{
    const node = id => document.querySelector('[data-testid="'+id+'"]');
    const fields = ${JSON.stringify(fields)};
    return {
      values: fields.map(id => node(id).value),
      invalid: fields.map(id => node(id).getAttribute('aria-invalid')),
      errors: fields.map(id => node(id+'-error').textContent),
      describedBy: fields.map(id => node(id).getAttribute('aria-describedby')),
      status: node('status').textContent
    };
  })()`);
}

async function compareForm(source) {
  const query = await open(source);
  const failures = [];
  const compare = async (name, expected) => {
    const found = await formState();
    for (const key of Object.keys(expected)) {
      if (JSON.stringify(found[key]) !== JSON.stringify(expected[key])) {
        failures.push(`${name} ${key}: Chrome ${JSON.stringify(found[key])}, runner ${JSON.stringify(expected[key])}`);
      }
    }
  };
  await compare('initial', cases.initial);
  for (const step of cases.cases) {
    for (const [index, id] of fields.entries()) await type(id, step.values[index]);
    if (step.enter) await enter();
    else await click('submit');
    expect(await evaluate('location.search')).toBe(query);
    await compare(step.name, step.state);
  }
  return failures;
}

for (const mode of ['release', 'development']) {
  test(`${mode} contact form matches the runner for button and keyboard submission`, async () => {
    const failures = await compareForm(cases.publications[mode].form);
    expect(failures, failures.join('\n')).toEqual([]);
  }, 60000);

  test(`${mode} cold form agrees with the live page before activation`, async () => {
    await open(cases.publications[mode].form, false);
    expect(await formState()).toEqual(cases.initial);
    for (const [i, step] of cases.cases.entries()) {
      await open(cases.cold[i][mode], false);
      expect(await formState(), step.name).toEqual(step.state);
    }
  }, 60000);

  test(`${mode} form settles confirmed text and discards cancelled composition`, async () => {
    const source = cases.publications[mode].form;
    const composeName = async () => {
      await evaluate(`document.querySelector(${selector('name')}).focus()`);
      await send('Input.imeSetComposition', {text: '候', selectionStart: 1, selectionEnd: 1});
      expect(await evaluate(`document.querySelector(${selector('name')}).value`)).toBe('候');
    };
    await open(source);
    await composeName();
    await send('Input.imeSetComposition', {text: '', selectionStart: 0, selectionEnd: 0});
    await click('submit');
    expect(await formState()).toEqual(cases.cases.find(step => step.name === 'blank').state);

    await open(source);
    await composeName();
    await send('Input.insertText', {text: '候'});
    await type('address', 'name@test.example');
    await type('message', 'Message');
    await enter();
    expect(await formState()).toEqual(cases.cases.find(step => step.enter).state);
  }, 60000);

  test(`${mode} scalar expression boundaries match the runner`, async () => {
    await open(cases.publications[mode].boundary);
    const state = `[${cases.boundary.ids.map(id => `document.querySelector(${selector(id)}).textContent`).join(',')}]`;
    const failures = [];
    const compare = async (name, want) => {
      const found = await evaluate(state);
      for (const [i, id] of cases.boundary.ids.entries()) {
        if (found[i] !== want[i]) failures.push(`${name} ${id}: Chrome ${JSON.stringify(found[i])}, runner ${JSON.stringify(want[i])}`);
      }
    };
    await compare('initial', cases.boundary.initial);
    for (const step of cases.boundary.cases) {
      await type('word', step.word);
      await compare(step.word, step.state);
    }
    await click('refuse');
    const last = cases.boundary.cases.at(-1);
    await compare('refused write', last.state);
    expect(await evaluate(`document.querySelector(${selector('word')}).value`)).toBe(last.word);
    expect(failures, failures.join('\n')).toEqual([]);
  }, 60000);
}

test('seeded inversion of the blank-name comparison is refused by the Chrome trace', async () => {
  const original = cases.publications.release.form;
  const anchor = 'onclick=e=>{e.stopPropagation();const v3=(s0.trim()==="");';
  expect(original.split(anchor).length - 1, 'the comparison seed has one attachment').toBe(1);
  const mutant = original.replace(anchor, anchor.replace('===', '!=='));
  const failures = await compareForm(mutant);
  const blank = failures.filter(failure => failure.startsWith('blank '));
  console.info(`seed refused: ${blank.join('; ')}`);
  expect(blank).toEqual([
    'blank errors: Chrome ["","Enter an address with a dot after the at sign.","Enter a message."], runner ["Enter your name.","Enter an address with a dot after the at sign.","Enter a message."]',
    'blank invalid: Chrome ["false","true","true"], runner ["true","true","true"]'
  ]);
}, 60000);

// Each typed input carries one value and attempts one control patch. A valid
// submit stages seven writes and can reach ten DOM bindings (three values,
// three invalid states and four texts), regardless of the retained controls or
// text nodes elsewhere. The authored validation has at most ten trims, ten
// index reads, five slices and five includes per submit. Each call works on
// the submitted field lengths. Enter may also look up its own form control.
const workBounds = {
  input: {valueReads: 2, valueWrites: 1, attributeReads: 0, attributeWrites: 0,
    textReads: 0, textWrites: 0, trim: 0, indexOf: 0, slice: 0, includes: 0, submitLookup: 0},
  press: {valueReads: 3, valueWrites: 3, attributeReads: 3, attributeWrites: 3,
    textReads: 4, textWrites: 4, trim: 10, indexOf: 10, slice: 5, includes: 5, submitLookup: 0},
  enter: {valueReads: 3, valueWrites: 3, attributeReads: 3, attributeWrites: 3,
    textReads: 4, textWrites: 4, trim: 10, indexOf: 10, slice: 5, includes: 5, submitLookup: 1}
};

async function workOf(operation) {
  await evaluate(`{
    const counts = Object.fromEntries(${JSON.stringify(Object.keys(workBounds.input))}.map(key => [key, 0]));
    const restore = [];
    function method(prototype, name, key, count = () => true) {
      const original = prototype[name];
      prototype[name] = function(...args) {
        if (count(...args)) counts[key]++;
        return Reflect.apply(original, this, args);
      };
      restore.push(() => { prototype[name] = original; });
    }
    function property(prototype, name, reads, writes) {
      const descriptor = Object.getOwnPropertyDescriptor(prototype, name);
      Object.defineProperty(prototype, name, {
        ...descriptor,
        get() { counts[reads]++; return Reflect.apply(descriptor.get, this, []); },
        set(value) { counts[writes]++; return Reflect.apply(descriptor.set, this, [value]); }
      });
      restore.push(() => Object.defineProperty(prototype, name, descriptor));
    }
    property(HTMLInputElement.prototype, 'value', 'valueReads', 'valueWrites');
    property(CharacterData.prototype, 'data', 'textReads', 'textWrites');
    method(Element.prototype, 'getAttribute', 'attributeReads', name => name === 'aria-invalid');
    method(Element.prototype, 'setAttribute', 'attributeWrites', name => name === 'aria-invalid');
    method(Element.prototype, 'querySelector', 'submitLookup', query => query === '[data-submit]');
    for (const name of ['trim', 'indexOf', 'slice', 'includes']) method(String.prototype, name, name);
    globalThis.finishFormReading = () => {
      for (const reset of restore) reset();
      delete globalThis.finishFormReading;
      return counts;
    };
  }`);
  const start = performance.now();
  await operation();
  const counts = await evaluate('finishFormReading()');
  return {counts, ms: Number((performance.now() - start).toFixed(3))};
}

function excessWork(operation, counts) {
  return Object.entries(workBounds[operation === 'blank' ? 'press' : operation])
    .filter(([name, ceiling]) => counts[name] > ceiling)
    .map(([name, ceiling]) => `${name} ${counts[name]} > ${ceiling}`);
}

async function countWork(source) {
  await open(source);
  const blank = await workOf(() => click('submit'));
  const input = await workOf(() => type('name', 'Name'));
  await type('address', 'name@test.example');
  await type('message', 'Message');
  const press = await workOf(() => click('submit'));
  await type('name', 'Name');
  await type('address', 'name@test.example');
  await type('message', 'Message');
  const submitted = await workOf(enter);
  return {blank, input, press, enter: submitted};
}

test('form work follows its inputs at eight and sixty-four retained bindings', async () => {
  const smaller = new Map();
  for (const {size, helper, html} of cases.work) {
    const readings = await countWork(html);
    console.info(`${helper}, ${size} retained bindings: ${JSON.stringify(readings)}`);
    if (helper === 'no slice') expect(readings.enter.counts.slice).toBe(0);
    const failures = Object.entries(readings).flatMap(([op, reading]) => excessWork(op, reading.counts));
    expect(failures, failures.join('\n')).toEqual([]);
    const counts = Object.fromEntries(Object.entries(readings).map(([op, reading]) => [op, reading.counts]));
    if (size === 8) smaller.set(helper, counts);
    else expect(counts).toEqual(smaller.get(helper));
    expect(await formState()).toEqual(cases.cases.find(step => step.enter).state);
  }
}, 60000);

test('seeded scan of retained bindings is refused by the work law', async () => {
  const {html} = cases.work.find(row => row.helper === 'slice' && row.size === 64);
  const anchor = 'onclick=e=>{e.stopPropagation();const v4=';
  expect(html.split(anchor).length - 1, 'the excess-work seed has one attachment').toBe(1);
  const scan = 'for(const node of r.querySelectorAll(\'[data-testid^="retained-"]\'))void node.firstChild.data;';
  const mutant = html.replace(anchor, 'onclick=e=>{e.stopPropagation();' + scan + 'const v4=');
  const {press} = await countWork(mutant);
  const failures = excessWork('press', press.counts);
  console.info(`work seed refused: ${failures.join('; ')}`);
  expect(failures).toEqual(['textReads 68 > 4']);
}, 60000);
