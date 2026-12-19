import {readFileSync} from 'node:fs';
import {isDeepStrictEqual} from 'node:util';
import {createHash} from 'node:crypto';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';

const input = JSON.parse(readFileSync(process.argv[2], 'utf8'));
const records = Array.isArray(input) ? input : input.records;
const expected = new Set(input.awaited ?? []);
const observed = new Set();
let html, activate, page = 0;
const server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: () => new Response(`<!--${page}-->${html}`, {
  headers: {'content-type': 'text/html', 'cache-control': 'no-store',
    ...(!activate && {'content-security-policy': "script-src 'none'"})}
})});
const browser = await cdpBrowser();
const {sessionId} = await browser.page('about:blank');
const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
const evaluate = async (expression, awaitPromise = false) => {
  const result = await send('Runtime.evaluate', {expression, returnByValue: true, awaitPromise});
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
  return result.result.value;
};
const node = id => `document.querySelector(${JSON.stringify(`[data-testid="${id}"]`)})`;
async function observeText(value) {
  if (value == null || value.length <= 85) return value;
  const bytes = new TextEncoder().encode(value);
  if (bytes.length <= 256) return value;
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  const observation = {bytes: bytes.length, sha256: Array.from(digest, n => n.toString(16).padStart(2, '0')).join('')};
  if (!value.isWellFormed()) observation.invalidUtf16 = true;
  return observation;
}
const key = async (key, code, windowsVirtualKeyCode, text) => {
  await send('Input.dispatchKeyEvent', {type: 'keyDown', key, code, windowsVirtualKeyCode, text});
  await send('Input.dispatchKeyEvent', {type: 'keyUp', key, code, windowsVirtualKeyCode});
};
async function dispatch(record) {
  const control = node(record.control);
  if (record.event.kind === 'press') {
    await evaluate(`${control}.click()`);
  } else if (record.event.kind === 'submit') {
    await evaluate(`${control}.focus();${record.event.selection ? `${control}.setSelectionRange(${record.event.selection.map(value => JSON.stringify(value)).join(',')})` : ''}`);
    await key('Enter', 'Enter', 13, '\r');
  } else if (record.event.kind === 'edit') {
    await evaluate(`${control}.focus();${control}.select()`);
    if (record.event.value) await send('Input.insertText', {text: record.event.value});
    else await key('Backspace', 'Backspace', 8);
  } else if (record.event.kind === 'longEdit') {
    await evaluate(`{const field=${control};field.hidden=true;field.value=${JSON.stringify(record.event.unit ?? 'a')}.repeat(${record.event.length});field.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertFromPaste'}));}`);
  } else if (record.event.kind === 'cancel' || record.event.kind === 'compose') {
    await evaluate(`${control}.focus();${record.event.selection ? `${control}.setSelectionRange(${record.event.selection})` : ''}`);
    await send('Input.imeSetComposition', {text: '候', selectionStart: 1, selectionEnd: 1});
    if (await evaluate(`${control}.value`) !== (record.event.marked ?? '候')) throw new Error('Chrome did not mark the composition');
    if (record.event.timer) {
      await fixtureReady({evaluate}, record.name, `${node('out')}.textContent===${JSON.stringify(record.event.timerShows ?? record.after[1])}`);
      if (await evaluate(`${control}.value`) !== record.event.marked) throw new Error('Timer interrupted marked text');
    }
    if (record.event.kind === 'cancel') {
      await send('Input.imeSetComposition', {text: '', selectionStart: 0, selectionEnd: 0});
    } else {
      await send('Input.insertText', {text: '候'});
    }
  } else {
    throw new Error(`Unknown test event ${record.event.kind}`);
  }
}

async function open(source, name, live) {
  html = source;
  activate = live;
  page++;
  await send('Page.navigate', {url: `http://127.0.0.1:${server.port}/?${page}`});
  await fixtureReady({evaluate}, name, `document.firstChild?.nodeValue==='${page}'&&document.readyState==='complete'`);
}

async function countWrites(control) {
  await evaluate(`{
    const own = ${node(control)}, counts = {own: 0, unrelated: 0};
    const hooks = [[HTMLInputElement.prototype, 'value'], [CharacterData.prototype, 'data']];
    const saved = hooks.map(([prototype, name]) => Object.getOwnPropertyDescriptor(prototype, name));
    hooks.forEach(([prototype, name], index) => {
      const property = saved[index];
      Object.defineProperty(prototype, name, {...property, set(value) {
        counts[this === own ? 'own' : 'unrelated']++;
        return property.set.call(this, value);
      }});
    });
    const input = HTMLInputElement.prototype, replace = input.setRangeText;
    input.setRangeText = function(...args) {
      counts[this === own ? 'own' : 'unrelated']++;
      return replace.apply(this, args);
    };
    window.readWrites = () => {
      input.setRangeText = replace;
      hooks.forEach(([prototype, name], index) => Object.defineProperty(prototype, name, saved[index]));
      delete window.readWrites;
      return counts;
    };
  }`);
}

const failures = [];
const started = performance.now();
function difference(name, mode, phase, slot, want, found) {
  if (isDeepStrictEqual(want, found)) return;
  const observation = JSON.stringify([slot, want, found], (_, value) =>
    value && typeof value === 'object' && !Array.isArray(value)
      ? Object.fromEntries(Object.keys(value).sort().map(key => [key, value[key]]))
      : value);
  const key = `${name} ${mode} ${phase} ${observation}`;
  console.error(key);
  observed.add(key);
  if (!expected.has(key)) failures.push(key);
}
let exceptions = [];
let resumeFailure;
browser.cdp.listeners.push(message => {
  if (message.sessionId !== sessionId || message.method !== 'Debugger.paused') return;
  const {callFrames, data, reason} = message.params;
  if (reason === 'exception') {
    const description = data?.description?.split('\n')[0] ?? String(data?.value);
    const match = /^(?:\w*Error: )?(\w+)(?: \{ name: (".*") \}|: .*)?$/.exec(description);
    const failure = {reason: match?.[1] ?? description};
    if (match?.[2]) failure.name = JSON.parse(match[2]);
    else {
      const derive = callFrames.find(frame => /^d\d+$/.test(frame.functionName));
      if (derive) failure.derive = +derive.functionName.slice(1);
    }
    exceptions.push(failure);
  }
  send('Debugger.resume').catch(error => { resumeFailure = error; });
});
function takeExceptions(record) {
  if (resumeFailure) throw resumeFailure;
  return exceptions.splice(0).map(({derive, ...failure}) => derive === undefined
    ? failure : {...failure, name: record.derives[derive]});
}
function compareSlots(record, mode, phase, expected, found) {
  for (const [index, id] of record.reads.entries()) {
    difference(record.name, mode, phase, id, expected[index], found[index]);
  }
}
try {
  await send('Page.enable');
  if (input.locale) {
    await send('Emulation.setLocaleOverride', {locale: input.locale});
    const locale = await evaluate('Intl.NumberFormat().resolvedOptions().locale');
    if (locale !== input.locale) throw new Error(`Expected ${input.locale}, got ${locale}`);
  }
  await send('Debugger.enable');
  await send('Debugger.setPauseOnExceptions', {state:'all'});
  await send('Page.addScriptToEvaluateOnNewDocument', {source: "window.pageErrors=[];window.valueChecks={concat:0,list:0,join:0,replacement:0};addEventListener('error',e=>pageErrors.push(e.message));"});
  for (const record of records) {
    const {name, before, after, runner} = record;
    console.log(JSON.stringify({name, runner, before, after, bootRefusal:record.bootRefusal, turnRefusal:record.turnRefusal}));
    for (const [index, publication] of record.publications.entries()) {
      const mode = index ? 'development' : 'release';
      if (publication.refusal) {
        difference(name, mode, 'publication', 'admission', null, publication.refusal);
        continue;
      }
      if (index === 0 && record.compact && publication.writer !== 'small') {
        difference(name, mode, 'writer', 'selection', 'small', publication.writer);
      }
      if (record.boundOnly && publication.html.includes('if(node.model!==undefined)node.value=node.model;')) {
        difference(name, mode, 'selection', 'unbound fallback', false, true);
      }
      const settle = () => evaluate(`(() => {
        const observe = ${observeText};
        const seen = new Map();
        const nodes = [${record.reads.map(node).join(',')}];
        return Promise.all(nodes.map(n => {
          const text = n?.value ?? n?.textContent ?? null;
          if (!seen.has(text)) seen.set(text, observe(text));
          return seen.get(text);
        }));
      })()`, true);
      const width = async phase => {
        if (!record.width) return;
        const found = await evaluate(`getComputedStyle(${node(record.width.child)}.parentElement).width`);
        const expected = record.width[phase];
        if (found !== expected) difference(name, mode, `width-${phase}`, record.width.child, expected, found);
      };
      await open(publication.html, name, false);
      const cold = await settle();
      await width('before');
      await open(publication.html, name, true);
      const mounted = await settle();
      const bootErrors = takeExceptions(record);
      const bootPages = await evaluate('pageErrors.slice()');
      difference(name, mode, 'startup', 'errors', [], bootPages);
      difference(name, mode, 'startup', 'refusals', record.bootRefusal ? [record.bootRefusal] : [], bootErrors);
      if (record.bootRefusal) {
        await dispatch(record);
        const live = await settle();
        console.log(JSON.stringify({name, mode, bootErrors, cold, mounted, live}));
        compareSlots(record, mode, 'after refused startup', cold, live);
        difference(name, mode, 'after refused startup', 'errors', bootPages, await evaluate('pageErrors'));
        continue;
      }
      compareSlots(record, mode, 'cold', before, cold);
      compareSlots(record, mode, 'mounted', before, mounted);
      await width('before');
      const scriptFailure = await evaluate(`[...document.querySelectorAll('script:not([src]):not([type])')].flatMap(node=>{try{new Function(node.textContent);return []}catch(error){return [String(error)]}})`);
      if (record.trusted) {
        await evaluate(`${node(record.control)}.focus()`);
        await send('Input.insertText', {text: 'a'});
        const settled = await settle();
        compareSlots(record, mode, 'real-input', record.trusted, settled);
        difference(name, mode, 'real-input', 'errors', [], await evaluate('pageErrors.slice()'));
        difference(name, mode, 'real-input', 'refusals', [], takeExceptions(record));
        await open(publication.html, name, true);
      }
      const measured = record.event.writes !== undefined;
      if (measured) await countWrites(record.control);
      const rangeWork = () => evaluate(`(() => {
        const work = [...document.querySelectorAll('*')].find(node=>node.turnWork)?.turnWork;
        return {edges: work?.rangeEdges ?? 0, checks: work?.rangeChecks ?? 0, order: work?.rangeOrder ?? 0};
      })()`);
      const rangeBefore = record.rangeWork && mode === 'development' ? await rangeWork() : null;
      const deriveWork = () => evaluate(`(() => {
        const counts = [...document.querySelectorAll('*')].find(node=>node.turnWork)?.turnWork?.derives;
        return [counts?.[0] ?? 0, counts?.[1] ?? 0];
      })()`);
      const deriveBefore = record.deriveWork && mode === 'development' ? await deriveWork() : null;
      if (record.rangeWork && mode === 'release' && publication.html.includes('$work.rangeEdges')) {
        difference(name, mode, 'range-instrumentation', 'release counter', false, true);
      }
      const started = performance.now();
      if (record.dropInput) {
        // The negative control removes the edited field's input reader.
        await evaluate(`${node(record.control)}.oninput=null`);
      }
      await dispatch(record);
      if (record.deriveWork) {
        const retained = await evaluate(`document.querySelectorAll('[data-testid="retained"]').length`);
        difference(name, mode, 'derive-work', 'retained', record.deriveWork.retained, retained);
        if (deriveBefore) {
          const counts = (await deriveWork()).map((count, i) => count - deriveBefore[i]);
          console.log(JSON.stringify({name, mode, retained, counts, ms: +(performance.now() - started).toFixed(3)}));
          difference(name, mode, 'derive-work counts', 'counts', record.deriveWork.counts, counts);
        }
      }
      if (record.seedText) {
        await evaluate(`{
          const text=${JSON.stringify(record.seedText.unit)}.repeat(${record.seedText.length});
          ${node(record.control)}.value=text;
          ${node('out')}.textContent=text;
        }`);
      }
      if (rangeBefore) {
        const elapsed = performance.now() - started;
        const after = await rangeWork();
        const work = {edges: after.edges - rangeBefore.edges, checks: after.checks - rangeBefore.checks, order: after.order - rangeBefore.order};
        console.log(JSON.stringify({name, mode, work, ms: +elapsed.toFixed(3)}));
        if (!isDeepStrictEqual(work, record.rangeWork)) {
          difference(name, mode, 'range-work', 'work', record.rangeWork, work);
        }
      }
      if (record.valueWork && mode === 'development') {
        const work = await evaluate('window.valueChecks');
        console.log(JSON.stringify({name, mode, work, ms: +(performance.now() - started).toFixed(3)}));
        difference(name, mode, 'value-work', 'checks', record.valueWork, work);
      }
      if (measured) {
        const ms = performance.now() - started;
        const found = await evaluate('readWrites()');
        const limit = record.event.writes[index];
        const excess = found.own > limit || found.unrelated > 0;
        console.log(JSON.stringify({name, mode, writes: found, limit, ms: +ms.toFixed(3), excess}));
        if (record.event.seed ? found.own !== limit + 1 || found.unrelated !== 0 : excess) {
          difference(name, mode, 'work', 'writes', {own:limit, unrelated:0}, found);
        }
      }
      const live = await settle();
      if (record.presentation) {
        const found = await evaluate(`(() => {
          const field = ${node(record.control)};
          return {ariaInvalid:field.getAttribute('aria-invalid'),title:document.title,
            focused:document.activeElement===field,selection:[field.selectionStart,field.selectionEnd,
              // A collapsed selection's direction is the platform's default: "none" on macOS, "forward" elsewhere
              // (HTML, "selection direction").
              field.selectionStart===field.selectionEnd?'forward':field.selectionDirection]};
        })()`);
        for (const [key, value] of Object.entries(record.presentation)) {
          difference(name, mode, 'presentation', key, value, found[key]);
        }
      }
      await width('after');
      const {verdict, pageErrors} = await evaluate(`({
        verdict:[...document.querySelectorAll('*')].find(n=>n.exact)?.exact?.verdict??null,
        pageErrors:pageErrors.slice(${bootPages.length}),
      })`);
      const reasons = takeExceptions(record);
      const script = [...html.matchAll(/<script>([^]*?)<\/script>/g)].map(match=>match[1]).join('');
      console.log(JSON.stringify({name, mode, cold, mounted, live, verdict, reasons, scriptFailure, pageErrors,
        sha256: createHash('sha256').update(html).digest('hex'),
        scriptBytes: Buffer.byteLength(script)}));
      difference(name, mode, 'script', 'syntax errors', [], scriptFailure);
      difference(name, mode, 'turn', 'page errors', [], pageErrors);
      compareSlots(record, mode, 'turn', after, live);
      if (record.seedLive) compareSlots(record, mode, 'seed', record.seedLive, live);
      const expectedReasons = record.turnRefusal ? [record.turnRefusal] : [];
      difference(name, mode, 'turn', 'refusals', expectedReasons, reasons);
      if (mode === 'development') {
        difference(name, mode, 'turn', 'verdict', record.turnRefusal ? 'CommitRefused' : 'Accepted', verdict);
      }
      if (record.event.checkbox) {
        const [x, y] = await evaluate(`(() => {const box=${node(record.event.checkbox)}.getBoundingClientRect();return [box.x+box.width/2,box.y+box.height/2]})()`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await send('Input.dispatchMouseEvent', {type, x, y, button:'left', clickCount:1});
        }
        difference(name, mode, 'checkbox', 'checked', record.checkboxAfter, await evaluate(`${node(record.event.checkbox)}.checked`));
        compareSlots(record, mode, 'checkbox', record.checkboxSlots, await settle());
        difference(name, mode, 'checkbox', 'refusals', [], takeExceptions(record));
      }
      if (record.followup) {
        for (const [index, value] of record.event.edits.entries()) {
          await dispatch({...record, event:{kind:'edit', value}});
          const expected = record.followupTurns[index];
          const found = await settle();
          compareSlots(record, mode, `followup-${index}`, expected, found);
          difference(name, mode, `followup-${index}`, 'page errors', pageErrors, (await evaluate('pageErrors')).slice(bootPages.length));
          difference(name, mode, `followup-${index}`, 'refusals', [], takeExceptions(record));
        }
      }
      if (record.rebuilt) {
        const rebuilt = record.rebuilt[index];
        if (rebuilt.refusal) {
          difference(name, mode, 'rebuild-admission', 'admission', null, rebuilt.refusal);
        } else {
          await open(rebuilt.html, name, false);
          const settled = await settle();
          const expected = record.rebuiltWant ?? record.followup ?? after;
          compareSlots(record, mode, 'rebuild', expected, settled);
          await width('after');
        }
      }
    }
  }
} finally {
  server.stop(true);
  await browser.close();
}
for (const key of expected) {
  if (!observed.has(key)) failures.push(`Stale expected difference ${key}`);
}
const elapsed = Math.round(performance.now() - started);
console.log(`${observed.size} differences across ${records.length} records, ${elapsed} ms in Chrome`);
if (!Array.isArray(input) && elapsed > 300_000) failures.push(`Chrome exceeded 300 seconds`);
for (const failure of failures) console.error(`Unexpected: ${failure}`);
if (failures.length) process.exitCode = 1;
