import {registerSelectionRegressions} from './support/selection-regressions.mjs';
import {afterAll, beforeAll, expect, test} from 'bun:test';
import {createHash} from 'node:crypto';
import helloPublication from './shadow-before/hello.json';
import {copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {basename, resolve} from 'node:path';
import {brotliCompressSync, constants as compression} from 'node:zlib';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady, webPublisher} from './support/browser.mjs';
import {byTestId, dialogCopySource, frameOfDialogs, openDialogs, registerDialogRegressions} from './support/dialog-regressions.mjs';

const modes = ['release', 'development'];
const kinds = ['input', 'textarea', 'button', 'row', 'mounted', 'absent', 'disabled', 'hidden', 'aria-hidden'];
const fieldKinds = ['input', 'textarea'];
const activations = ['mouse', 'touch', 'Enter', 'Space'];
const app = 'component App:\n';
const column = '  view:\n    column:\n';
const readLog = '      text events testId="events"\n';
const focused = [
  '  state events = ""',
  '  action enter:',
  '    events = events + "focus;"',
  '  action leave:',
  '    events = events + "blur;"',
].join('\n') + '\n';
const focusEvents = 'focus=enter blur=leave';

function focusSource(kind, {mounted = false, events = '', siblings = 8} = {}) {
  const target = (tag, id, extra = '') =>
    `${tag} id=${id} aria-label="Target" ${focusEvents} ${extra}`;
  const view = {
    input: target('input', '"entry"'),
    textarea: target('textarea', '"entry"', 'value="abcdef"'),
    button: target('button "Target"', '"entry"'),
    row: 'for item in rows key=item:\n        ' + target('input', '`entry${item}`'),
    mounted: 'if mounted:\n        ' + target('input', '"entry"'),
    absent: 'if !mounted:\n        text "Not mounted"',
    disabled: target('input', '"entry"', 'disabled=true'),
    hidden: target('input', '"entry"', 'display="none"'),
    'aria-hidden': target('input', '"entry"', 'aria-hidden=true'),
  }[kind];
  return app + withEvents(events) +
    `  state mounted = ${mounted}\n  state rows = ${JSON.stringify(Array.from({length:siblings}, (_, i) => String(i)))}\n` +
    `  action move:\n    mounted = true\n    focus("${kind === 'row' ? 'entry0' : 'entry'}")\n` +
    column + '      button "Move" testId="move" press=move\n' +
    `      ${view}\n` + readLog +
    (kind === 'row' ? '' : '      for item in rows key=item:\n        text "Row" testId="retained"\n');
}

function withEvents(events) {
  return focused.replace('state events = ""', `state events = ${JSON.stringify(events)}`);
}

function blurSource(events = '') {
  return app + withEvents(events) + '  action drop:\n    blur()\n  action escape(k: string):\n    if k == "Escape":\n      blur()\n' + column +
    `      input id="entry" aria-label="Draft" keydown=escape ${focusEvents}\n` +
    '      button "Drop" testId="drop" press=drop retainFocus=true\n' + readLog;
}

function editorSource(kind, hold, {text = 'abcdef', events = '', siblings = 8} = {}) {
  return app + withEvents(events) +
    `  state draft = ${JSON.stringify(text)}\n  state rows = ${JSON.stringify(Array.from({length:siblings}, (_, i) => String(i)))}\n` +
    '  action write(v: string):\n    draft = v\n    events = events + "input;"\n' +
    '  action press:\n    events = events + "press;"\n' +
    '  action rewrite:\n    draft = "abcXYZdef"\n    events = events + "rewrite;"\n' +
    column + `      ${kind} id="entry" aria-label="Draft" value=draft input=write ${focusEvents}\n` +
    `      button "Toolbar" testId="toolbar" press=press${hold ? ' retainFocus=true' : ''}\n` +
    `      button "Rewrite" testId="rewrite" press=rewrite${hold ? ' retainFocus=true' : ''}\n` + readLog +
    '      text draft testId="draft"\n      for item in rows key=item:\n        text "Row" testId="retained"\n';
}

let publisher, temp, browser;
const built = new Map();

beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-focus-controls-'));
  publisher = webPublisher(process.env.EXACT_FOCUS_BIN);
  browser = await cdpBrowser();
}, 120000);

afterAll(async () => {
  await browser?.close();
  if (temp) rmSync(temp, {recursive: true, force: true});
});

async function publish(mode, source, exact = publisher, {fragment, refused, inspect, mountedRefs} = {}) {
  const key = JSON.stringify([exact, mode, source, fragment, mountedRefs]);
  if (built.has(key)) return built.get(key);
  const dir = mkdtempSync(resolve(temp, "page-"));
  const output = resolve(dir, 'site');
  copyFileSync('apps/hello/app.json', resolve(dir, 'app.json'));
  if (mountedRefs) writeFileSync(resolve(dir, 'app.json'), JSON.stringify({
    app: { id: 'dev.example.menu', name: 'Menu' }, web_mounted_references: true,
  }));
  writeFileSync(resolve(dir, 'app.contract'), source);
  const args = ['--static-web', 'build', dir, '--out', output, '--json'];
  if (mode === 'development') args.push('--dev');
  if (fragment) args.push('--fragment', fragment);
  const command = Bun.spawn([exact, ...args], {stderr: 'inherit'});
  const result = await new Response(command.stdout).json();
  const status = await command.exited;
  const messages = result.findings.map(finding => finding.message).join("\n");
  if (inspect) return {status, result, outputExists: existsSync(output), file: basename(dir) + '/app.contract'};
  if (refused) {
    expect(status, 'ambiguous focus target must refuse publication').not.toBe(0);
    expect(messages).toMatch(refused);
    return;
  }
  expect(status, messages).toBe(0);
  const product = {output, html: readFileSync(resolve(output, 'index.html'), 'utf8')};
  built.set(key, product);
  return product;
}

async function page(mode, source, run, {seed = html => html, cold = false, path = '/', onRequest, exact} = {}) {
  const product = typeof source === 'string' ? await publish(mode, source, exact) : source;
  const server = Bun.serve({hostname:'127.0.0.1',port:0, fetch(request) {
    const path = new URL(request.url).pathname;
    const response = onRequest?.(path, request);
    if (response) return response;
    if (path === '/favicon.ico') return new Response(null, {status:204});
    if (!path.endsWith('.js') && !path.endsWith('.json')) {
      const file = path === '/' ? product.html : readFileSync(resolve(product.output, '.' + path, 'index.html'), 'utf8');
      const html = cold ? file.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g, '') : seed(file);
      return new Response(html, {headers:{'content-type':'text/html'}});
    }
    return new Response(Bun.file(resolve(product.output, '.' + path)));
  }});
  const {targetId, sessionId} = await browser.page();
  const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const result = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
    if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  try {
    await send('Page.enable');
    await send('Page.addScriptToEvaluateOnNewDocument', {source: `
      globalThis.pageErrors = [];
      globalThis.shows = [];
      globalThis.historyDraft = null;
      addEventListener('pageshow', e => {
        shows.push(e.persisted);
        if (performance.getEntriesByType('navigation')[0]?.type === 'back_forward') {
          historyDraft = document.getElementById('entry')?.value;
        }
      });
      globalThis.focusCalls = [];
      globalThis.focusWarnings = [];
      console.warn = (...message)=>focusWarnings.push(message.join(' '));
      globalThis.editorWork = {reads:0,writes:0,rows:0};
      addEventListener('error', e => pageErrors.push(e.message));
      for (const name of ['focus', 'blur']) {
        const native = HTMLElement.prototype[name];
        HTMLElement.prototype[name] = function(...args) {
          focusCalls.push([name, this.id, this.isConnected]);
          return native.apply(this, args);
        };
      }
    `});
    await send('Page.navigate', {url: new URL(path, server.url).href});
    await fixtureReady({evaluate}, path, "document.readyState==='complete'");
    const result = await run({evaluate, send});
    expect(await evaluate('pageErrors')).toEqual([]);
    return result;
  } finally {
    await browser.cdp.send('Target.closeTarget', {targetId});
    server.stop(true);
  }
}

async function pointerAt({evaluate}, selector) {
  return evaluate(`(() => {
    const {left, top, width, height} = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();
    return {x: left + width / 2, y: top + height / 2};
  })()`);
}

async function pointer({send}, {x, y}, method) {
  if (method === 'touch') {
    await send('Emulation.setTouchEmulationEnabled', {enabled: true, maxTouchPoints: 1});
    await send('Input.dispatchTouchEvent', {type: 'touchStart', touchPoints: [{x, y}]});
    await send('Input.dispatchTouchEvent', {type: 'touchEnd', touchPoints: []});
  } else {
    for (const type of ['mousePressed', 'mouseReleased']) {
      await send('Input.dispatchMouseEvent', {type, x, y, button:'left', clickCount:1});
    }
  }
}

async function press(p, selector, method = 'mouse') {
  await pointer(p, await pointerAt(p, selector), method);
}

async function key({send}, name, code, number, modifiers = 0) {
  for (const type of ['keyDown', 'keyUp']) {
    const text = type === 'keyDown' && (code === 'Enter' ? '\r' : name.length === 1 ? name : '');
    await send('Input.dispatchKeyEvent', {
      type, key:name, code, windowsVirtualKeyCode:number, modifiers,
      ...(text ? {text, unmodifiedText:text} : {}),
    });
  }
}

async function selectText(p) {
  await press(p, '#entry');
  await key(p, 'Home', 'Home', 36);
  await key(p, 'ArrowRight', 'ArrowRight', 39);
  await key(p, 'ArrowRight', 'ArrowRight', 39, 8);
}

const frameExpression = `(() => {
  const active = document.activeElement;
  const entry = document.getElementById('entry') || document.getElementById('entry0');
  return {
    active: active.id || active.dataset.testid || active.localName,
    ring: active.matches(':focus-visible'),
    selection: entry && [entry.selectionStart, entry.selectionEnd, entry.selectionDirection],
    value: entry?.value ?? null,
    tag: entry?.localName ?? null,
    events: document.querySelector('[data-testid=events]').textContent,
    draft: document.querySelector('[data-testid=draft]')?.textContent,
    focusCalls: structuredClone(focusCalls),
    warnings: structuredClone(focusWarnings),
  };
})()`;
const read = ({evaluate}) => evaluate(frameExpression);

// Browser-owned text may outlive the initial textarea child text. Compare the
// current value and every rendered element, retaining authored attributes.
const project = ({evaluate}, acceptedEditor = false) => evaluate(`(() => {
  const internal = new Set(['data-k', 'data-x', 'data-site', 'value']);
  const node = n => {
    if (n.nodeType === Node.TEXT_NODE) return n.data;
    const editor = n.matches('input,textarea');
    const attrs = Array.from(n.attributes, a=>[a.name,a.value])
      .filter(([name,value])=>(!internal.has(name)||name==='value'&&!editor)&&
        name!=='style'&&!(name==='role'&&n.localName==='button'&&value==='button'));
    if(n.style?.length)attrs.push(['style',Array.from(n.style,name=>
      [name,n.style.getPropertyValue(name),n.style.getPropertyPriority(name)]).sort()]);
    attrs.sort();
    return [n.localName, attrs, editor ? (${acceptedEditor} ? n.model ?? n.value : n.value) : children(n)];
  };
  const children = n => Array.from(n.childNodes).filter(c=>
    c.nodeType===Node.TEXT_NODE ? c.data.trim() : c.nodeType===Node.ELEMENT_NODE&&!c.matches('script')
  ).map(node);
  return children(document.body);
})()`);

async function agreesWithCold(mode, source, actual, options) {
  expect(actual).toEqual(await page(mode, source, project, {cold:true, ...options}));
}

function focusFailures(frame, kind, mode) {
  const blocked = ['absent', 'disabled', 'hidden', 'aria-hidden'].includes(kind);
  const id = kind === 'row' ? 'entry0' : 'entry';
  const failures = [];
  if (frame.active !== (blocked ? 'move' : id)) failures.push('active element');
  if (frame.events !== (blocked ? '' : 'focus;')) failures.push('focus delivery');
  const native = !['absent', 'aria-hidden'].includes(kind);
  if (JSON.stringify(frame.focusCalls) !== JSON.stringify(native ? [['focus', id, true]] : [])) {
    failures.push('native focus attempts');
  }
  if (kind === 'textarea' && frame.value !== 'abcdef') failures.push('textarea value');
  if (['input', 'textarea', 'row', 'mounted'].includes(kind) &&
    JSON.stringify(frame.selection?.slice(0, 2)) !== '[0,0]') failures.push('initial selection');
  if (kind === 'aria-hidden' && frame.warnings.some(message=>/entry.*aria-hidden/.test(message)) !== (mode === 'development')) {
    failures.push('named aria-hidden refusal');
  }
  return failures;
}

async function move(p) {
  await p.evaluate(`document.querySelector('[data-testid=move]').addEventListener('click', () => {
    globalThis.clickFrame = ${frameExpression};
  }, {once:true})`);
  await press(p, '[data-testid=move]');
  return p.evaluate('clickFrame');
}

function replaceOnce(source, anchor, change) {
  const parts = source.split(anchor);
  expect(parts.length, `seed anchor ${anchor}`).toBe(2);
  return parts.join(change);
}

function patch(anchor, change) {
  return source => replaceOnce(source, anchor, change);
}

async function drop(p) {
  await press(p, '#entry');
  await key(p, 'Escape', 'Escape', 27);
  return read(p);
}

function blurFailures(frame) {
  const failures = [];
  if (frame.active !== 'body') failures.push('active element');
  if (frame.events !== 'focus;blur;') failures.push('blur delivery');
  if (JSON.stringify(frame.focusCalls) !== JSON.stringify([['blur', 'entry', true]])) failures.push('native blur attempts');
  return failures;
}

async function activateToolbar(p, act) {
  if (act === 'Enter' || act === 'Space') {
    await key(p, 'Tab', 'Tab', 9);
    await key(p, act === 'Enter' ? 'Enter' : ' ', act, act === 'Enter' ? 13 : 32);
  } else await press(p, '[data-testid=toolbar]', act);
  return read(p);
}

function toolbarFailures(frame, keepsFocus) {
  const failures = [];
  if (frame.active !== (keepsFocus ? 'entry' : 'toolbar')) failures.push('active element');
  if (frame.events !== (keepsFocus ? 'focus;press;' : 'focus;blur;press;')) failures.push('event order');
  if (JSON.stringify(frame.selection) !== '[1,2,"forward"]') failures.push('selection');
  if (frame.value !== 'abcdef') failures.push('value');
  return failures;
}

async function rewrite(p) {
  await selectText(p);
  await key(p, 'ArrowRight', 'ArrowRight', 39);
  expect((await read(p)).selection.slice(0, 2)).toEqual([2, 2]);
  await press(p, '[data-testid=rewrite]');
  return read(p);
}

function rewriteFailures(frame) {
  const failures = [];
  if (frame.active !== 'entry') failures.push('active element');
  if (JSON.stringify(frame.selection?.slice(0, 2)) !== '[2,2]') failures.push('caret');
  if (frame.value !== 'abcXYZdef') failures.push('value');
  if (frame.events !== 'focus;rewrite;') failures.push('event order');
  return failures;
}

async function compose(p) {
  await selectText(p);
  await p.send('Input.imeSetComposition', {text:'日', selectionStart:1, selectionEnd:1});
  return read(p);
}

function compositionFailures(before, frame) {
  const failures = [];
  if (frame.active !== 'entry') failures.push('active element');
  if (frame.value !== before.value) failures.push('marked text');
  if (JSON.stringify(frame.selection) !== JSON.stringify(before.selection)) failures.push('selection');
  if (frame.events !== before.events + 'rewrite;') failures.push('event order');
  return failures;
}

for (const mode of modes) {
  registerSelectionRegressions({mode, app, column, page, key, activeTestId, read, readLog, press, patch});

  test(`${mode} focus commands read the committed DOM in the input task`, async () => {
    const accepted = [];
    for (const kind of kinds) {
      const {initial, frame, dom} = await page(mode, focusSource(kind), async p => {
        const initial = await project(p);
        const frame = await move(p);
        return {initial, frame, dom:await project(p)};
      });
      expect(focusFailures(frame, kind, mode), kind).toEqual([]);
      await agreesWithCold(mode, focusSource(kind), initial);
      await agreesWithCold(mode, focusSource(kind, {mounted:true, events:frame.events}), dom);
      accepted.push(kind);
    }
    expect(accepted.length).toBe(9);
  }, 120000);

  test(`${mode} blur has one native delivery and no work when nothing holds focus`, async () => {
    const frames = await page(mode, blurSource(), async p => {
      const frames = [];
      await press(p, '[data-testid=drop]');
      expect((await read(p)).focusCalls).toEqual([]);
      frames.push(['', await project(p)]);
      await press(p, '#entry');
      frames.push(['focus;', await project(p)]);
      await key(p, 'Escape', 'Escape', 27);
      expect(blurFailures(await read(p))).toEqual([]);
      await press(p, '[data-testid=drop]');
      expect((await read(p)).focusCalls).toEqual([['blur', 'entry', true]]);
      frames.push(['focus;blur;', await project(p)]);
      return frames;
    });
    for (const [events, dom] of frames) await agreesWithCold(mode, blurSource(events), dom);
  }, 30000);

  test(`${mode} toolbar press keeps pointer focus and remains keyboard accessible`, async () => {
    let accepted = 0;
    for (const kind of fieldKinds) for (const hold of [false, true]) for (const act of activations) {
      const keyboard = act === 'Enter' || act === 'Space';
      const {before, frame, dom} = await page(mode, editorSource(kind, hold), async p => {
        await selectText(p);
        expect(await read(p)).toMatchObject({active:'entry', selection:[1, 2, 'forward'], events:'focus;'});
        const before = await project(p);
        if (act === 'mouse') await p.evaluate(`document.querySelector('[data-testid=toolbar]').addEventListener('pointerdown',e=>e.stopPropagation())`);
        const frame = await activateToolbar(p, act);
        expect(toolbarFailures(frame, hold && !keyboard), `${kind} ${hold} ${act}`).toEqual([]);
        return {before, frame, dom:await project(p)};
      });
      await agreesWithCold(mode, editorSource(kind, hold, {events:'focus;'}), before);
      await agreesWithCold(mode, editorSource(kind, hold, {events:frame.events}), dom);
      accepted++;
    }
    expect(accepted).toBe(16);
  }, 120000);

  test(`${mode} input rewrites carry the caret past visible changes only`, async () => {
    const source = editorSource('input', true).replace('abcXYZdef', 'a\\u{d}\\nbcXYZdef');
    await page(mode, source, async p => {
      expect(rewriteFailures(await rewrite(p))).toEqual([]);
    });
  });

  test(`${mode} textarea rewrites preserve selection and defer writes during composition`, async () => {
    const rewritten = await page(mode, editorSource('textarea', true), async p => {
      expect(rewriteFailures(await rewrite(p))).toEqual([]);
      return project(p);
    });
    await agreesWithCold(mode, editorSource('textarea', true, {text:'abcXYZdef', events:'focus;rewrite;'}), rewritten);
    const frames = await page(mode, editorSource('textarea', true), async p => {
      const composing = await compose(p);
      expect(composing).toMatchObject({value:'a日cdef', events:'focus;input;'});
      const before = await project(p, true);
      await press(p, '[data-testid=rewrite]');
      const held = await read(p);
      expect(compositionFailures(composing, held)).toEqual([]);
      expect(held.draft).toBe('abcXYZdef');
      const during = await project(p, true);
      await p.send('Input.insertText', {text:'日'});
      const after = await read(p);
      expect(after).toMatchObject({active:'entry', value:'abcXYZdef', events:'focus;input;rewrite;'});
      return [[composing, before], [held, during], [after, await project(p)]];
    });
    for (const [{draft, events}, dom] of frames) {
      await agreesWithCold(mode, editorSource('textarea', true, {text:draft, events}), dom);
    }
  }, 30000);

  const seeds = [
    ['focus before writes', focusSource('mounted'), move,
      frame => focusFailures(frame, 'mounted'),
      patch('result=commitBrowserTurn(...args);',
        'result=commitBrowserTurn((...bodyArgs)=>{args[0](...bodyArgs);for(const [apply,id,key] of commands)apply(id,key);commands.length=0;},...args.slice(1));'),
      ['active element', 'focus delivery', 'native focus attempts']],
    ['focus deferred to a timer', focusSource('input'), move, frame => focusFailures(frame, 'input'),
      patch('node.focus?.();', 'setTimeout(()=>node.focus?.());'),
      ['active element', 'focus delivery', 'native focus attempts']],
    ['focus twice', focusSource('input'), move, frame => focusFailures(frame, 'input'),
      patch('node.focus?.();', '{node.focus?.();node.focus?.();}'), ['native focus attempts']],
    ['blur delivery twice', blurSource(), drop, blurFailures,
      patch('node.blur?.();', "{node.blur?.();node.dispatchEvent(new FocusEvent('blur'));}"), ['blur delivery']],
    ['toolbar gains touch focus', editorSource('input', true),
      async p => {await selectText(p); return activateToolbar(p, 'touch');},
      frame => toolbarFailures(frame, true),
      patch('if(button&&r.contains(button)', "if(event.pointerType!=='touch'&&button&&r.contains(button)"),
      ['active element', 'event order']],
    ['toolbar loses its Tab stop', editorSource('input', true),
      async p => {await selectText(p); return activateToolbar(p, 'Enter');},
      frame => toolbarFailures(frame, false),
      patch('data-testid="toolbar"', 'data-testid="toolbar" tabindex="-1"'), ['active element', 'event order', 'selection', 'value']],
    ['rewrite moves the caret to the end', editorSource('textarea', true), rewrite, rewriteFailures,
      patch('n.setSelectionRange(carry(selectionStart),carry(selectionEnd),selectionDirection);',
        'n.setSelectionRange(value.length,value.length);'), ['caret']],
    ['rewrite overwrites marked text', editorSource('textarea', true),
      async p => {
        const before = await compose(p);
        await press(p, '[data-testid=rewrite]');
        return [before, await read(p)];
      },
      ([before, after]) => compositionFailures(before, after),
      patch('if(n.composing||n._hold){if(write)n._owed=true;return}',
        'if(n.composing&&write)n.value=n.model;if(n.composing||n._hold){if(write)n._owed=true;return}'),
      ['marked text', 'selection']],
  ];
  for (const [name, source, run, failures, seed, reasons] of seeds) {
    test(`${mode} seed: ${name}`, async () => {
      expect(failures(await page(mode, source, run))).toEqual([]);
      expect(failures(await page(mode, source, run, {seed}))).toEqual(reasons);
      console.info(`${mode} seed ${name} refused for ${reasons.join(', ')}`);
      if (name === 'rewrite moves the caret to the end') console.info(`seed refused: rewrite moves the caret to the end :: ${reasons.join(', ')} (${mode})`);
    });
  }
}

for (const mode of modes) {
  test(`${mode} keeps the focused editor across the 48-node cold patch threshold`, async () => {
    for (const labels of [44, 45]) {
      const source = `component App:
  state draft = ""
  action edit(value: string):
    draft = value
  view:
    column:
      if draft != "":
        text draft testId="echo"
      input id="entry" value=draft input=edit aria-label="Name"
` + '      text "x"\n'.repeat(labels);
      const product = await publish(mode, source);
      expect(product.html.includes('let coldPatch=false')).toBe(mode === 'release' && labels === 45);
      await page(mode, product, async p => {
        await press(p, '#entry');
        for (const [name, code, number, value] of [
          ['a', 'KeyA', 65, 'a'], ['b', 'KeyB', 66, 'ab'],
          ['Backspace', 'Backspace', 8, 'a'], ['Backspace', 'Backspace', 8, ''],
        ]) {
          await key(p, name, code, number);
          expect(await p.evaluate(`(() => {
            const field = document.getElementById('entry');
            return [document.activeElement === field, field.value, field.selectionStart,
              field.selectionEnd, document.querySelector('[data-testid=echo]')?.textContent ?? null];
          })()`)).toEqual([true, value, value.length, value.length, value || null]);
        }
      });
    }
  }, 20000);

  test(`${mode} cold textarea is a native editor with its complete initial value`, async () => {
    const value = '\nfirst\n<&</textarea>\nlast';
    const source = app + column + `      textarea id="entry" aria-label="Draft" value=${JSON.stringify(value)}\n` +
      '      text "" testId="events"\n';
    const frame = await page(mode, source, read, {cold:true});
    expect(frame).toMatchObject({tag:'textarea', value});
  });
}

const routeSource = `routes nav:
  tab home "/":
    detail "/detail"
  tab other "/other"
  notfound
` + app + withEvents('') + `  action move:
    nav = push(nav, "/detail")
    focus("entry")
  view:
    column:
      if top(nav).name == "home":
        button "Open" testId="move" press=move
      else:
        input id="entry" aria-label="Destination" focus=enter blur=leave
` + readLog;

function refusedSource() {
  return focusSource('mounted')
    .replace('  action move:\n', '  state divisor = 0\n  state total = 1\n  action refuse:\n    focus("entry")\n    mounted = true\n    total = total / divisor\n  action move:\n')
    .replace('      button "Move"', '      button "Refuse" testId="refuse" press=refuse\n      text `${total}` testId="total"\n      button "Move"');
}

for (const mode of modes) {
  test(`${mode} focus and blur keep their source order across native event turns`, async () => {
    const source = blurSource().replace('  action drop:\n    blur()', '  action drop:\n    focus("entry")\n    blur()');
    await page(mode, source, async p => {
      await press(p, '[data-testid=drop]');
      expect(await read(p)).toMatchObject({
        active:'body', events:'focus;blur;',
        focusCalls:[['focus', 'entry', true], ['blur', 'entry', true]],
      });
    });
  });

  test(`${mode} command lands on the destination of a same-action navigation`, async () => {
    const result = await page(mode, routeSource, async p => {
      const frame = await move(p);
      expect(await p.evaluate('location.pathname')).toBe('/detail');
      expect(frame).toMatchObject({active:'entry', events:'focus;', focusCalls:[['focus', 'entry', true]]});
      return project(p);
    });
    await agreesWithCold(mode, routeSource.replace('state events = ""', 'state events = "focus;"'), result, {path:'/detail/'});
  });

  test(`${mode} a refused action discards its command and leaves the next turn usable`, async () => {
    await page(mode, refusedSource(), async p => {
      const before = await project(p);
      await press(p, '[data-testid=refuse]');
      expect(await project(p)).toEqual(before);
      const refused = await read(p);
      expect(refused).toMatchObject({active:'refuse', focusCalls:[], events:'', tag:null});
      if (mode === 'development') expect(await p.evaluate('document.body.exact.verdict')).toBe('CommitRefused');
      expect(focusFailures(await move(p), 'mounted')).toEqual([]);
    });
  });

  test(`${mode} document retirement aborts an already captured focus action`, async () => {
    await page(mode, focusSource('mounted'), async p => {
      await p.evaluate(`(() => {
        const door=document.querySelector('[data-testid=move]').onclick;
        addEventListener('unload',()=>{});
        addEventListener('pagehide',event=>{
          door({stopPropagation(){}});
          sessionStorage.setItem('retired',JSON.stringify({
            trusted:event.isTrusted,persisted:event.persisted,
            target:!!document.getElementById('entry'),
            events:document.querySelector('[data-testid=events]').textContent,
            focusCalls,verdict:document.body.exact?.verdict,
          }));
        });
      })()`);
      const next = await p.evaluate("new URL('/next',location.href).href");
      await p.send('Page.navigate', {url:next});
      await fixtureReady(p, 'retired document', "location.pathname==='/next'&&document.readyState==='complete'");
      const result = await p.evaluate("JSON.parse(sessionStorage.getItem('retired'))");
      expect(result).toMatchObject({trusted:true, persisted:false, target:false, events:'', focusCalls:[]});
      if (mode === 'development') expect(result.verdict).toBe('OwnerGone');
    }, {
      onRequest(path, request) {
        if (path === '/next') return new Response('<!doctype html><title>Next page</title><script>window.pageErrors=[]</script>', {headers:{'content-type':'text/html'}});
      },
    });
  }, 30000);

  test(`${mode} authored text can contain command code and legacy hook names`, async () => {
    const marker = '/*turn.effects*/ /*turn.command-begin*/ /*control.focus-missing*/ function focusById(id) { }';
    const source = focusSource('mounted')
      .replace('    focus("entry")', `    events = ${JSON.stringify(marker)}\n    focus("entry")`);
    await page(mode, source, async p => {
      const frame = await move(p);
      expect(frame).toMatchObject({active:'entry', events:marker + 'focus;', focusCalls:[['focus', 'entry', true]]});
    });
  });

  test(`${mode} native focus scrolls and keeps browser focus-ring heuristics`, async () => {
    for (const keyboard of [false, true]) {
      const source = focusSource('button').replace('id="entry"', 'id="entry" margin-top=1600');
      await page(mode, source, async p => {
        if (keyboard) {
          await key(p, 'Tab', 'Tab', 9);
          await key(p, 'Enter', 'Enter', 13);
        } else await move(p);
        const frame = await read(p);
        expect(focusFailures(frame, 'button')).toEqual([]);
        expect(frame.ring).toBe(keyboard);
        expect(await p.evaluate('window.scrollY')).toBeGreaterThan(700);
      });
    }
  });
}

async function commandWork(siblings, selection, seed = html => html) {
  const command = selection === 'blur' ? 'blur' : 'focus';
  const selector = {
    keyed: '[data-testid=move0]', nested:'[data-testid=move-a]',
  }[selection] ?? '[data-testid=move]';
  let source;
  if (['blur','keyed','nested'].includes(selection)) {
    const base = selection === 'blur'
      ? blurSource().replace(`input id="entry" aria-label="Draft" keydown=escape ${focusEvents}`, 'input id="entry" aria-label="Draft" keydown=escape')
      : selection === 'nested' ? nestedRowSource() : literalRowSource({inside:true});
    source = base + `      for i in range(${siblings}) key=i\n        text "Row" testId="retained"\n`;
  } else {
    source = focusSource(selection === 'mounted' ? 'mounted' : 'input', {siblings}).replace(` ${focusEvents}`, '');
  }
  if (selection === 'dialog') {
    source = source.replace(column, '  action open\n    showModal("confirm")\n' + column)
      + '      button "Open" press=open\n      dialog id="confirm"\n        text "Confirm"\n';
  }
  const fragment = selection === 'embedded' ? 'mount' : undefined;
  const product = await publish('development', source, undefined, {fragment});
  const document = fragment ? {...product, html:`<!doctype html><input id="entry"><main id="mount">${product.html}</main>`} : product;
  const root = fragment ? '#mount' : 'body';
  return page('development', document, async p => {
    if (command === 'blur') await press(p, '#entry');
    const point = command === 'focus' && await pointerAt(p, selector);
    await p.evaluate(`(() => {
      const mount=document.querySelector('${root}');
      globalThis.retained=document.querySelectorAll('[data-testid=retained]').length;
      const lookedUp = document.getElementById.bind(document);
      globalThis.lookups=0;
      globalThis.queries=0;
      const mapGet=Map.prototype.get;
      Map.prototype.get=function(key){if(key==='entry')lookups++;return mapGet.call(this,key)};
      document.getElementById=id=>{lookups++;return lookedUp(id)};
      for(const root of [document,mount])for(const name of ['querySelector','querySelectorAll']){
        const query=root[name].bind(root);
        root[name]=selector=>{queries++;return query(selector)};
      }
      globalThis.focusWork={parents:0,attributes:0,refreshes:0,rowLookups:0,closest:0,matches:0,getClientRects:0,getBoundingClientRect:0,getComputedStyle:0};
      for (const name of ['closest','matches','getClientRects','getBoundingClientRect']) {
        const native=Element.prototype[name];
        Element.prototype[name]=function(...args){
          focusWork[name]++;
          return native.apply(this,args);
        };
      }
      const style=globalThis.getComputedStyle;
      globalThis.getComputedStyle=(...args)=>{focusWork.getComputedStyle++;return style(...args)};
      const parent=Object.getOwnPropertyDescriptor(Node.prototype,'parentElement');
      Object.defineProperty(Node.prototype,'parentElement',{...parent,get(){
        focusWork.parents++;
        return parent.get.call(this);
      }});
      const has=Element.prototype.hasAttribute, get=Element.prototype.getAttribute;
      Element.prototype.hasAttribute=function(name){
        if(name==='inert'||name==='aria-hidden')focusWork.attributes++;
        return has.call(this,name);
      };
      Element.prototype.getAttribute=function(name){
        if(name==='inert'||name==='aria-hidden')focusWork.attributes++;
        return get.call(this,name);
      };
      mount.turnWork.turns=0;
      window.commandMount=mount;
      window.started=performance.now();
    })()`);
    if (command === 'blur') await key(p, 'Escape', 'Escape', 27);
    else await pointer(p, point, 'mouse');
    return p.evaluate(`({
      initialVisits:globalThis.initialVisits,
      turns:commandMount.turnWork.turns, lookups, queries, native:focusCalls.length, ...focusWork,
      retained, ms:performance.now()-started
    })`);
  }, {seed:html => {
    if (command === 'focus') {
      const refresh = 'function refreshFocusTarget(node){';
      html = replaceOnce(html, refresh, refresh +
        'if(globalThis.focusWork)focusWork.refreshes++;else globalThis.initialVisits=(globalThis.initialVisits||0)+1;');
      for (const lookup of ['const row=rows.get(key);', 'const parent=rows.get(JSON.stringify(path));']) {
        html = replaceOnce(html, lookup, 'focusWork.rowLookups++;' + lookup);
      }
    }
    return seed(html);
  }});
}

function commandFailures(result, selection) {
  const parents = selection === 'blur' ? 0 : ['keyed','nested'].includes(selection) ? 3 : 2;
  const changes = Number(selection === 'mounted');
  const reads = selection === 'blur' ? 0 : 2 * (parents + 1);
  const limits = {lookups:selection === 'blur' ? 0 : 1 + changes, parents, attributes:reads,
    rowLookups:selection === 'nested' ? 2 : Number(selection === 'keyed'), refreshes:changes};
  const exact = {turns:1, queries:0, native:1, closest:0, matches:0, getClientRects:0, getBoundingClientRect:0, getComputedStyle:0};
  return [
    ...Object.entries(exact).filter(([key, expected]) => result[key] !== expected).map(([key]) => key),
    ...Object.entries(limits).filter(([key, limit]) => result[key] > limit).map(([key]) => key),
  ];
}

test('development focus and blur have bounded mount work at both retained sizes', async () => {
  for (const selection of ['input','mounted','keyed','nested','embedded','dialog','blur']) for (const siblings of [8, 64]) {
    const result = await commandWork(siblings, selection);
    expect(result.retained).toBe(siblings);
    expect(commandFailures(result, selection), JSON.stringify(result)).toEqual([]);
    if (selection === 'input') expect(result.initialVisits).toBe(1);
    console.info('FOCUS_WORK=' + JSON.stringify({selection, ...result}));
  }
});

test('development extra lookups and a layout read fail the command work law', async () => {
  const lookup = 'const group=focusTargets.get(id);';
  const layout = 'node.focus?.();';
  for (const siblings of [8, 64]) {
    const extra = await commandWork(siblings, 'input', patch(lookup, lookup + 'focusTargets.get(id);'));
    expect(commandFailures(extra, 'input')).toEqual(['lookups']);
    const forced = await commandWork(siblings, 'input', patch(layout, 'node.getBoundingClientRect();' + layout));
    expect(commandFailures(forced, 'input')).toEqual(['getBoundingClientRect']);
  }
});

test('development a retaining pointer press has one turn and zero focus moves', async () => {
  for (const kind of fieldKinds) for (const siblings of [8, 64]) for (const method of ['mouse', 'touch']) {
    await page('development', editorSource(kind, true, {siblings}), async p => {
      await selectText(p);
      await p.evaluate(`(() => {
        window.focusMoves=0;
        addEventListener('focus',()=>focusMoves++,true);
        addEventListener('blur',()=>focusMoves++,true);
        document.body.turnWork.turns=0;
        window.started=performance.now();
      })()`);
      const frame = await activateToolbar(p, method);
      const work = await p.evaluate('({turns:document.body.turnWork.turns,focusMoves,ms:performance.now()-started})');
      expect(toolbarFailures(frame, true)).toEqual([]);
      expect(work).toMatchObject({turns:1, focusMoves:0});
      console.info('RETAIN_WORK=' + JSON.stringify({kind, siblings, method, ...work}));
    });
  }
});
const rowLoop = 'let cursor=parent.firstElementChild;for(const row of rows){';
const rowWork = patch(rowLoop, rowLoop + 'editorWork.rows++;');
async function editorWork(kind, siblings, seed = rowWork, exact) {
  return page('development', editorSource(kind, false, {siblings}), async p => {
    await selectText(p);
    await p.evaluate(`(() => {
      const n=document.getElementById('entry'),property=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(n),'value');
      const counts=globalThis.editorWork={reads:0,writes:0,rows:0};
      Object.defineProperty(n,'value',{get(){counts.reads++;return property.get.call(this)},set(v){counts.writes++;property.set.call(this,v)}});
      document.body.turnWork.turns=0;
      window.started=performance.now();
    })()`);
    await key(p, 'z', 'KeyZ', 90);
    const result = await p.evaluate(`({
      ...editorWork, turns:document.body.turnWork.turns,
      retained:document.querySelectorAll('[data-testid=retained]').length,
      ms:performance.now()-started
    })`);
    expect(await read(p)).toMatchObject({value:'azcdef', selection:[2,2,'forward'], events:'focus;input;'});
    return result;
  }, {seed, exact});
}

function editorExcess(result, siblings) {
  const failures = [];
  if (result.reads > 3) failures.push('reads');
  if (result.writes > 0) failures.push('writes');
  if (result.rows > siblings + 6) failures.push('rows');
  if (result.turns !== 1) failures.push('turns');
  return failures;
}

test('development textarea input stays within the text-input work bound', async () => {
  for (const kind of fieldKinds) for (const siblings of [8, 64]) {
    const result = await editorWork(kind, siblings);
    expect(result.retained).toBe(siblings);
    expect(editorExcess(result, siblings), JSON.stringify(result)).toEqual([]);
    console.info('EDITOR_WORK=' + JSON.stringify({kind, ...result}));
  }
});

if (process.env.EXACT_FOCUS_BASELINE) {
  test('the main publisher supplies the text-input reference at both sizes', async () => {
    for (const siblings of [8, 64]) {
      const result = await editorWork('input', siblings, rowWork, process.env.EXACT_FOCUS_BASELINE);
      expect(editorExcess(result, siblings)).toEqual([]);
      expect(result.retained).toBe(siblings);
      console.info('MAIN_EDITOR_WORK=' + JSON.stringify(result));
    }
  });
}

test('development excess editor work fails the same law', async () => {
  for (const siblings of [8, 64]) {
    const result = await editorWork('textarea', siblings, patch(rowLoop, rowLoop + 'editorWork.rows+=2;'));
    expect(editorExcess(result, siblings)).toEqual(['rows']);
    console.info('EDITOR_EXCESS=' + JSON.stringify(result));
  }
});

test('publication selects only the requested helpers and records their bytes', async () => {
  const params = {[compression.BROTLI_PARAM_QUALITY]:11, [compression.BROTLI_PARAM_LGWIN]:22};
  const size = text => ({raw:Buffer.byteLength(text), brotli:brotliCompressSync(text, {params}).length});
  const measure = html => {
    const script = Array.from(html.matchAll(/<script(?:\s[^>]*)?>([\s\S]*?)<\/script>/g), match=>match[1]).join('');
    return {script:size(script), document:size(html)};
  };
  const dialog = replaceOnce(dialogCopySource, '      Pane(prefix=`${prefix}-activity`)\n', '');
  const dialogControl = replaceOnce(dialog, '    showModal(`${prefix}-confirmation`)\n', '');
  const byteCount = {raw:expect.any(Number), brotli:expect.any(Number)};
  const scopedBytes = [];
  for (const mode of modes) {
    const focus = focusSource('input');
    const blur = blurSource().replace(' retainFocus=true', '');
    const retain = editorSource('input', true).replace('press=rewrite retainFocus=true','press=rewrite');
    const textarea = editorSource('textarea', false);
    for (const [name, yes, no, marker] of [
      ['focus', focus, focus.replace('    focus("entry")\n', ''), 'function focusById('],
      ['blur', blur, blur.replaceAll('blur()', 'events = events'), 'function blurActive('],
      ['retainFocus', retain, editorSource('input', false), 'button[data-exact-retain-focus]'],
      ['textarea', textarea, textarea.replace(' value=draft', ''), 'function writeTextarea('],
      ['scopedDialog', dialog, dialogControl, 'r.getRootNode().getElementById(id)'],
    ]) {
      const enabled = (await publish(mode, yes)).html;
      const disabled = (await publish(mode, no)).html;
      expect(enabled).toContain(marker);
      expect(disabled).not.toContain(marker);
      const withFeature = measure(enabled), without = measure(disabled);
      const reading = {mode, name, withFeature, without};
      if (name === 'scopedDialog') scopedBytes.push(reading);
      console.info('FOCUS_BYTES=' + JSON.stringify(reading));
    }
    const controlledInput = editorSource('input', false);
    expect((await publish(mode, controlledInput)).html).toContain('function writeTextarea(');
    expect((await publish(mode, controlledInput.replace(' value=draft', ''))).html).not.toContain('function writeTextarea(');
  }
  expect(scopedBytes, 'both modes record raw and Brotli bytes for the scoped dialog and its control')
    .toEqual(modes.map(mode => ({
      mode, name:'scopedDialog',
      withFeature:{script:byteCount, document:byteCount},
      without:{script:byteCount, document:byteCount},
    })));
});


test('publications without focus helpers match the base publisher digests', async () => {
  const digest = html => createHash('sha256').update(html).digest('hex');
  const fixtures = [
    ['apps/hello', helloPublication.hello],
    // This dialog has no mutations. Its release page omits the write queue.
    ['apps/web-fixture/dialog-command', {
      release: '4032c432dcb634bd82df1b10fea912101b2ca789626d09ca2cd0014c51993c6c',
      development: '606bea8bd9c77d05e5132e22eaea5edbdc113dc36c248229dee3c9bf88ada244',
    }],
  ];
  for (const [fixture, expected] of fixtures) {
    const source = readFileSync(fixture + '/app.contract', 'utf8');
    for (const mode of modes) {
      const {html} = await publish(mode, source);
      expect(digest(html), `${fixture} ${mode} base publication digest`).toBe(expected[mode]);
      expect(digest(html + '\n')).not.toBe(expected[mode]);
    }
  }
});

function literalRowSource({inside = false, copies = 1, dynamic = false} = {}) {
  const rows = JSON.stringify(Array.from({length:copies}, (_, i) => String(i)));
  const changes = dynamic ? `  state rows = ${rows}
  action grow
    rows = ["0","1"]
  action shrink
    rows = ["0"]
` : '';
  const buttons = dynamic ? `      button "Grow" testId="grow" press=grow
      button "Shrink" testId="shrink" press=shrink
` : '';
  return app + changes + '  action move\n    focus("entry")\n' + column + buttons +
    (inside ? '' : '      button "Move" testId="move" press=move\n') +
    `      for item in ${dynamic ? 'rows' : rows} key=item
        row
` + (inside ? '          button "Move" testId=`move${item}` press=move\n' : '') +
    '          input id="entry" testId=`field${item}` aria-label="Entry"\n';
}

function nestedRowSource() {
  return app + '  action move\n    focus("entry")\n' + column +
    '      for shelf in ["a","b"] key=shelf\n        row\n' +
    '          input id="entry" testId=`entry-${shelf}` aria-label="Entry"\n' +
    '          for item in ["shared"] key=item\n' +
    '            button "Move" testId=`move-${shelf}` press=move\n';
}

async function activeTestId(p) {
  return p.evaluate('document.activeElement.dataset.testid');
}

for (const mode of modes) {
  test(`${mode} focus finds a literal id in its calling keyed row`, async () => {
    const source = literalRowSource({inside:true, copies:2});
    const lookup = 'const nodes=focusRowTargets(group.rows,key)||group.nodes;';
    for (const seeded of [false,true]) await page(mode, source, async p => {
      for (const item of [1, 0]) {
        await press(p, `[data-testid=move${item}]`);
        expect(await activeTestId(p), 'target in the same keyed row').toBe((seeded ? 'move' : 'field') + item);
      }
    }, {seed:seeded ? patch(lookup, 'const nodes=group.nodes;') : undefined});
  });

  test(`${mode} nested action finds the field in its enclosing keyed row`, async () => {
    const source = nestedRowSource();
    for (const seeded of [false,true]) await page(mode, source, async p => {
      for (const shelf of ['b','a']) {
        await press(p, `[data-testid=move-${shelf}]`);
        expect(await activeTestId(p)).toBe((seeded ? 'move-' : 'entry-') + shelf);
      }
    }, {seed:seeded ? patch('while(path.length>1){', 'while(false){') : undefined});
  });

  test(`${mode} outside commands focus the only mounted copy of each field`, async () => {
    const source = literalRowSource()
      .replace('  action move\n    focus("entry")',
        '  action first\n    focus("keyboard-first")\n  action last\n    focus("keyboard-last")')
      .replace('      button "Move" testId="move" press=move',
        '      button "Focus first" testId="move-first" press=first\n      button "Focus last" testId="move-last" press=last')
      .replace('          input id="entry" testId=`field${item}` aria-label="Entry"',
        '          input id="keyboard-first" testId="first" aria-label="First field"\n          input id="keyboard-last" testId="last" aria-label="Last field"');
    for (const seeded of [false,true]) await page(mode, source, async p => {
      for (const field of ['first','last']) {
        await press(p, `[data-testid=move-${field}]`);
        expect(await activeTestId(p), `focus on the ${field} field`).toBe(seeded ? 'move-' + field : field);
      }
      expect(await p.evaluate('focusCalls.map(([,id])=>id.split("@")[0])'))
        .toEqual(seeded ? [] : ['keyboard-first','keyboard-last']);
    }, {seed:seeded ? patch('row?.[0]??domId', 'domId') : undefined});
  });

  test(`${mode} publication refuses a known ambiguous focus id`, async () => {
    const source = literalRowSource({copies:2});
    for (const rows of ['["0","1"]', 'range(2)']) {
      const contract = source.replace('["0","1"]', rows).replace('testId=`field${item}`', 'testId="field"');
      await publish(mode, contract, undefined, {refused:/focus.*"entry".*ambiguous/});
    }
  });

  test(`${mode} focus refuses a second live copy and recovers after it leaves`, async () => {
    const source = literalRowSource({dynamic:true});
    for (const seeded of [false,true]) await page(mode, source, async p => {
      await press(p, '[data-testid=grow]');
      expect(await p.evaluate('document.querySelectorAll(\'[data-testid^="field"]\').length')).toBe(2);
      await press(p, '[data-testid=move]');
      expect(await activeTestId(p), 'ambiguous target leaves the caller focused').toBe(seeded ? 'field0' : 'move');
      expect(await p.evaluate('focusWarnings')).toEqual(mode === 'development' && !seeded
        ? [expect.stringMatching(/entry.*ambiguous/)] : []);
      await press(p, '[data-testid=shrink]');
      await press(p, '[data-testid=move]');
      expect(await activeTestId(p)).toBe('field0');
    }, {seed:seeded ? patch('if(nodes.size!==1)', 'if(!nodes.size)') : undefined});
  });

  test(`${mode} two embedded apps focus only inside the owning mount`, async () => {
    const [left, right] = await Promise.all(['left', 'right'].map(fragment =>
      publish(mode, focusSource('input'), undefined, {fragment})));
    for (const seeded of [false,true]) {
      const lookup = 'const node=nodes.values().next().value;';
      const candidate = seeded
        ? replaceOnce(right.html, lookup, 'const node=r.ownerDocument.getElementById(id);if(!r.contains(node))return;')
        : right.html;
      const product = {html:`<!doctype html><div id="left">${left.html}</div><div id="right">${candidate}</div>`};
      await page(mode, product, async p => {
        for (const mount of ['right', 'left']) {
          const blocked = seeded && mount === 'right';
          await press(p, `#${mount} [data-testid=move]`);
          expect(await p.evaluate('document.activeElement.id'), 'embedded field receives focus').toBe(blocked ? '' : 'entry');
          expect(await p.evaluate('document.activeElement.closest("#left,#right").id')).toBe(mount);
        }
      });
    }
  });

  test(`${mode} a refused focus names its reason once in development`, async () => {
    for (const reason of ['missing','outside the mount','inert','aria-hidden']) {
      let source = focusSource(reason === 'inert' ? 'input' : reason === 'outside the mount' ? 'absent' : reason === 'missing' ? 'absent' : 'aria-hidden');
      if (reason === 'inert') source = source.replace('      input id="entry"', '      column id="guard"\n        input id="entry"');
      const fragment = reason === 'outside the mount' ? 'mount' : undefined;
      const product = await publish(mode, source, undefined, {fragment});
      const html = fragment ? `<!doctype html><input id="entry"><div id="mount">${product.html}</div>` : product.html;
      await page(mode, {...product, html}, async p => {
        if (reason === 'inert') await p.evaluate("document.getElementById('guard').inert=true");
        await press(p, '[data-testid=move]');
        expect(await activeTestId(p), reason).toBe('move');
        expect(await p.evaluate('focusWarnings'), reason).toEqual(mode === 'development'
          ? [expect.stringMatching(new RegExp(`entry.*${reason}`))] : []);
      });
    }
  });

  test(`${mode} dialog and blur effects follow the action's order`, async () => {
    for (const [blurFirst, seeded] of [[true,false],[false,false],[true,true]]) {
      const source = app + '  action open\n' +
        (blurFirst ? '    blur()\n    showModal("confirm")\n' : '    showModal("confirm")\n    blur()\n') +
        column + `      input id="origin" aria-label="Origin"
      button "Open" testId="open" press=open retainFocus=true
      dialog id="confirm"
        input id="answer" aria-label="Answer" autofocus=true
`;
      await page(mode, source, async p => {
        await press(p, '#origin');
        await press(p, '[data-testid=open]');
        expect(await p.evaluate('document.querySelector("dialog").open')).toBe(true);
        expect(await p.evaluate('document.activeElement.id'), blurFirst ? 'blur then showModal' : 'showModal then blur')
          .toBe(blurFirst && !seeded ? 'answer' : '');
      }, {seed:seeded ? patch('of commands)apply(target,key);', 'of commands.reverse())apply(target,key);') : undefined});
    }
  });

  test(`${mode} a removed dialog refuses before any queued blur or write`, async () => {
    const source = app + `  state count = 0
  action open
    count = count + 1
    blur()
    showModal("confirm")
` + column + `      input id="origin" aria-label="Origin"
      button "Open" testId="open" press=open retainFocus=true
      text \`\${count}\` testId="count"
      dialog id="confirm"
        text "Confirm"
`;
    await page(mode, source, async p => {
      await press(p, '#origin');
      await p.evaluate('document.getElementById("confirm").remove()');
      await press(p, '[data-testid=open]');
      expect(await p.evaluate('document.activeElement.id')).toBe('origin');
      expect(await p.evaluate('document.querySelector("[data-testid=count]").textContent')).toBe('0');
      expect(await p.evaluate('document.getElementById("confirm")')).toBeNull();
      expect(await p.evaluate('focusCalls')).toEqual([]);
    });
  });

  test(`${mode} a refused native focus listener preserves the inner verdict`, async () => {
    const source = replaceOnce(
      replaceOnce(
        focusSource('input'),
        '  action enter:\n    events = events + "focus;"',
        '  state zero = 0\n  state count = 1\n  action enter:\n    events = "changed"\n    count = count / zero',
      ),
      '      text events',
      '      text `${count}` testId="count"\n      text events',
    );
    for (const seeded of mode === 'development' ? [false,true] : [false]) await page(mode, source, async p => {
      const frame = await move(p);
      expect(frame).toMatchObject({active:'entry', events:''});
      expect(await p.evaluate('document.querySelector("[data-testid=count]").textContent')).toBe('1');
      if (mode === 'development') expect(await p.evaluate('document.body.exact.verdict'), 'refused focus listener verdict')
        .toBe(seeded ? 'Accepted' : 'CommitRefused');
    }, {seed:seeded ? patch('of commands)apply(target,key);','of commands)apply(target,key);verdict=result;') : undefined});
  });

  test(`${mode} Back restores a textarea draft into app state on a recreated document`, async () => {
    const source = editorSource('textarea', false);
    for (const seeded of [false,true]) await page(mode, source, async p => {
      await press(p, '#entry');
      await p.send('Input.insertText', {text:'B'});
      expect((await read(p)).draft).toContain('B');
      await p.evaluate("window.oldDocument=true;addEventListener('unload',()=>{})");
      const history = await p.send('Page.getNavigationHistory');
      await p.send('Page.navigate', {url:await p.evaluate("new URL('/away',location.href).href")});
      await fixtureReady(p, 'away', "location.pathname==='/away'&&document.readyState==='complete'");
      await p.send('Page.navigateToHistoryEntry', {entryId:history.entries[history.currentIndex].id});
      await fixtureReady(p, 'recreated textarea document', "location.pathname==='/'&&shows.length");
      expect(await p.evaluate("[!!window.oldDocument,shows.at(-1),performance.getEntriesByType('navigation')[0].type]"))
        .toEqual([false,false,'back_forward']);
      const frame = await read(p);
      const native = await p.evaluate('historyDraft');
      expect(native).toContain('B');
      expect(frame.draft, 'app draft restored from the native textarea').toBe(seeded ? 'abcdef' : native);
      if (!seeded) {
        expect(frame.value).toBe(frame.draft);
        await press(p, '[data-testid=toolbar]');
        expect((await read(p)).value).toBe(frame.draft);
      }
    }, {
      seed:seeded ? patch("r.querySelectorAll('input,select,textarea')", "r.querySelectorAll('input,select')") : undefined,
      onRequest(path) {
      if (path === '/away') return new Response('<title>Away</title>', {headers:{'content-type':'text/html'}});
      },
    });
  });

  test(`${mode} a constant false arm ships no retaining pointer listener`, async () => {
    const plain = app + column + '      text "Visible"\n';
    const dead = plain + '      if false\n        button "Unreachable" retainFocus=true\n';
    const html = (await publish(mode, dead)).html;
    expect(html, 'unreachable retaining button must ship no listener').not.toContain('button[data-exact-retain-focus]');
    if (mode === 'release') expect(html, 'unreachable retaining button must be byte-free')
      .toBe((await publish(mode, plain)).html);
  });
}
const recoverySource = `routes nav:
  tab home "/"
  tab other "/other"
  notfound

type Reading = { divisor: number }
source readRows() -> Reading[]:
  url "https://focus.example/rows"
source save() -> bool:
  url "https://focus.example/save"
  method "POST"
component App:
  resource readings = readRows() when top(nav).name == "home" as shape Reading[] else empty()
  mutation saved as shape bool refreshes readings
  action submitReading:
    send saved = save()
  derive result = 1 / (1 - readings.length)
  action choose:
    nav = select(nav, "other")
  action move:
    focus("entry")
  view:
    main navigationKey=\`\${top(nav).id}\`:
      button "Other" press=choose
      button "Save" press=submitReading
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          column navigationKey=\`\${visit.id}\`:
            if visit.name == "home":
              button "Move" testId="move" press=move
              input id="entry" aria-label="Entry" testId="entry-field"
              text \`\${result}\` testId="result"
              match failure(readings):
                case some(f):
                  text f.code testId="failure"
                case none:
                  text "none" testId="failure"
`;

for (const mode of modes) {
  test(`${mode} a refused fetch delivery repairs its view without rescheduling`, async () => {
    const release = 'if(!retry){scan(true);schedule();';
    const product = await publish(mode, recoverySource);
    for (const seeded of [false,true]) {
      let requests = 0;
      await page(mode, product, async p => {
        await fixtureReady(p, 'refused delivery', `document.querySelector('[data-testid=failure]').textContent!=='none'`);
        expect(await p.evaluate("document.querySelector('[data-testid=failure]').textContent")).toBe('error');
        expect(await p.evaluate("document.querySelector('[data-testid=result]').textContent")).toBe('1');
        expect(requests).toBe(1);
        expect(await p.evaluate('recoveryScans'), 'recovery turn suppresses scheduling').toBe(seeded ? 2 : 1);
        await press(p, '[data-testid=move]');
        expect(await activeTestId(p)).toBe('entry-field');
      }, {onRequest(path, request) {
        if (path === '/rows') {
          requests++;
          return Response.json([{divisor:0}]);
        }
        let html = replaceOnce(product.html, release, release.replace('scan(true);', 'globalThis.recoveryScans++;scan(true);'));
        if (seeded) html = replaceOnce(html, 'result=commitBrowserTurn(...args);', 'result=commitBrowserTurn(args[0]);');
        html = html.replaceAll('https://focus.example', new URL(request.url).origin)
          .replace('<head>', '<head><script>globalThis.recoveryScans=0;</script>');
        return new Response(html, {headers:{'content-type':'text/html'}});
      }});
    }
  });
}

const workspace = 'panes-workspace';
const dialogRelations = async p => (await frameOfDialogs(p)).map(([name,id,open,popover,...refs]) =>
  [name, open, popover, refs.length, refs.every(ref => ref === id)]);
const activeDialogOpener = `typeof document.querySelector('${byTestId(workspace + '-open')}')?.onclick==='function'`;
const dialogScene = async p => [
  await dialogRelations(p),
  await p.evaluate(`[...document.querySelectorAll('[data-testid$="-count"],[data-testid$="-draft"]')]
    .map(node => [node.dataset.testid, node.textContent])`),
];

async function pressDialogOpener(p) {
  await p.evaluate(`document.querySelector('${byTestId(workspace + '-open')}').focus()`);
  expect(await activeTestId(p)).toBe(workspace + '-open');
  await key(p, 'Enter', 'Enter', 13);
}

async function checkOwnDialog(p, prefix) {
  const dialog = (await frameOfDialogs(p)).find(([name]) => name === prefix + '-dialog');
  expect(dialog, 'both native close buttons name their own dialog').toEqual([
    prefix + '-dialog', expect.any(String), false, null, expect.any(String), expect.any(String),
  ]);
  expect(dialog.slice(4)).toEqual([dialog[1], dialog[1]]);
  await press(p, byTestId(prefix + '-open'));
  expect(await openDialogs(p), 'the press opens only its own dialog').toEqual([dialog[1]]);
}

const refusalCases = [
  ['another component copy', '"right-confirmation"', 'dialog', 'left',
    `browser Command showModal target "right-confirmation" is outside the handler's dialog copy. Put the dialog in the component that opens it.`],
  ['another row', '"left-confirmation"', 'row', 'left',
    `browser Command showModal target "left-confirmation" is outside the handler's dialog copy. Put the dialog in the component that opens it.`],
  ['another arm', '"left-confirmation"', 'arm', 'left',
    `browser Command showModal target "left-confirmation" is outside the handler's dialog copy. Put the dialog in the component that opens it.`],
  ['two dialog declarations', '"left-confirmation"', 'duplicate', 'left',
    'browser Command showModal target "left-confirmation" is declared by more than one dialog in this copy. Give each dialog a distinct id.'],
  ['state argument', 'target', 'dialog', 'left',
    'browser Command showModal needs a constant target id. Pass a literal id or a component prop that expands to one.'],
  ['row argument', 'item', 'rowArgument', 'left',
    'browser Command showModal needs a constant target id. Pass a literal id or a component prop that expands to one.'],
  ['call argument', 'target.trim()', 'dialog', 'left',
    'browser Command showModal needs a constant target id. Pass a literal id or a component prop that expands to one.'],
  ['non-dialog target', '"left-confirmation"', 'column', 'left',
    'browser Command showModal target "left-confirmation" must name a dialog. Give that id to a dialog.'],
];

function dialogRefusalSource(argument, layout, left) {
  const dialog = 'dialog id=`${prefix}-confirmation`';
  const button = layout === 'rowArgument' ? 'button "Open" press=confirm(item)' : 'button "Open" press=confirm';
  const view = {
    dialog: [button, dialog],
    row: [button, 'for item in rows key=item:', '  ' + dialog],
    arm: ['if visible:', '  ' + button, 'else:', '  ' + dialog],
    duplicate: [button, dialog, dialog],
    rowArgument: ['for item in rows key=item:', '  ' + button, '  ' + dialog],
    column: [button, dialog.replace('dialog', 'column')],
  }[layout];
  return `component App:
  view:
    column:
      Pane(prefix="${left}")
      Other()

component Pane:
  props:
    prefix: string
  state target = "left-confirmation"
  state rows = ["left-confirmation"]
  state visible = true
  action confirm${layout === 'rowArgument' ? '(item: string)' : ''}:
    showModal(${argument})
  view:
    column:
${view.map(line => '      ' + line).join('\n')}

component Other:
  view:
    dialog id="right-confirmation"
`;
}

registerDialogRegressions({modes, page, publish, publisher, press, pointerAt, replaceOnce});

for (const mode of modes) {
  test(`${mode} a nested pane opens and closes only its own dialog`, async () => {
    const cold = await page(mode, dialogCopySource, dialogRelations, {cold:true});
    expect(cold).toEqual([
      ['panes-workspace-dialog', false, null, 2, true],
      ['panes-activity-dialog', false, null, 2, true],
    ]);
    const settled = await page(mode, dialogCopySource, async p => {
      await fixtureReady(p, 'the dialog opener is active', activeDialogOpener);
      expect(await dialogRelations(p), 'activation keeps the baked dialog relationships').toEqual(cold);
      expect(await p.evaluate("document.querySelector('[data-testid=authored-dialog-marker]').textContent")).toBe('/*scoped-dialog{*/');
      await checkOwnDialog(p, workspace);
      await key(p, 'Escape', 'Escape', 27);
      await fixtureReady(p, 'Escape closes the dialog', 'document.querySelectorAll("dialog[open]").length===0');
      await checkOwnDialog(p, workspace);
      await press(p, byTestId(workspace + '-cancel'));
      expect(await openDialogs(p), 'the cancel command closes its dialog').toEqual([]);
      await checkOwnDialog(p, workspace);
      await press(p, byTestId(workspace + '-clear'));
      expect(await openDialogs(p), 'the destructive command closes its dialog').toEqual([]);
      expect(await p.evaluate(`document.querySelector('${byTestId(workspace + '-draft')}').textContent`)).toBe('cleared');
      expect(await p.evaluate(`document.querySelector('${byTestId('panes-activity-draft')}').textContent`)).toBe('draft');
      return dialogScene(p);
    });
    const rebuilt = replaceOnce(replaceOnce(dialogCopySource, 'state cleared = false',
      'state cleared = prefix == "panes-workspace"'), 'state count = 0',
      'state count = prefix == "panes-workspace" ? 3 : 0');
    expect(await page(mode, rebuilt, dialogScene, {cold:true}), 'the settled dialog and draft agree with a rebuild')
      .toEqual(settled);
  });

  test(`${mode} the dialog assertion detects a lookup redirected to a sibling copy`, async () => {
    await page(mode, dialogCopySource, async p => {
      await fixtureReady(p, 'the dialog opener is active', activeDialogOpener);
      await p.evaluate(`(() => {
        const other = document.querySelector('[data-testid=panes-activity-dialog]');
        const lookup = Document.prototype.getElementById;
        Document.prototype.getElementById = function(id) {
          return id.startsWith('panes-workspace-confirmation') ? other : lookup.call(this, id);
        };
      })()`);
      await expect(checkOwnDialog(p, workspace)).rejects.toThrow('the press opens only its own dialog');
      expect(await openDialogs(p)).toHaveLength(1);
      expect(await p.evaluate("document.querySelector('[data-testid=panes-activity-dialog]').open")).toBe(true);
    });
  });

  test(`${mode} repeated visits open distinct dialogs`, async () => {
    await page(mode, dialogCopySource, async p => {
      await fixtureReady(p, 'the dialog opener is active', activeDialogOpener);
      const ids = [];
      for (let visit = 1; visit <= 2; visit++) {
        await press(p, byTestId('push-visit'));
        await fixtureReady(p, `pushed visit ${visit} is mounted`, `document.querySelectorAll('[data-testid=pushed-workspace-dialog]').length===${visit}`);
        const [id, index] = await p.evaluate(`(() => {
          const dialogs = [...document.querySelectorAll('[data-testid=pushed-workspace-dialog]')];
          const buttons = [...document.querySelectorAll('[data-testid=pushed-workspace-open]')];
          const index = buttons.findLastIndex(b => b.checkVisibility() && !b.closest('[inert]'));
          return [dialogs[index]?.id, index];
        })()`);
        expect(id, 'the shown visit has a dialog').toEqual(expect.any(String));
        await p.evaluate(`document.querySelectorAll('[data-testid=pushed-workspace-open]')[${index}].scrollIntoView()`);
        const point = await p.evaluate(`(() => {
          const {x, y, width, height} = document.querySelectorAll('[data-testid=pushed-workspace-open]')[${index}].getBoundingClientRect();
          return {x:x+width/2, y:y+height/2};
        })()`);
        await pointer(p, point, 'mouse');
        expect(await openDialogs(p), 'the shown visit opens its keyed dialog').toEqual([id]);
        await key(p, 'Escape', 'Escape', 27);
        await fixtureReady(p, 'Escape closes the visit dialog', 'document.querySelectorAll("dialog[open]").length===0');
        ids.push(id);
      }
      expect(new Set(ids).size, 'two visits resolve to different DOM ids').toBe(2);
      expect((await frameOfDialogs(p)).filter(([name]) => name === 'pushed-workspace-dialog')
        .map(([, id, open]) => [id, open])).toEqual(ids.map(id => [id, false]));
      await press(p, byTestId('pop-visit'));
      await fixtureReady(p, 'Back shows the retained visit', "document.querySelectorAll('[data-testid=pushed-workspace-open]').length===1");
      await checkOwnDialog(p, 'pushed-workspace');
      expect(await openDialogs(p)).toEqual([ids[0]]);
    });
  });

  for (const [kind, argument, layout, left, message] of refusalCases) {
    test(`${mode} a dialog command refuses ${kind} at the call`, async () => {
      const source = dialogRefusalSource(argument, layout, left);
      const {status, result, outputExists, file} = await publish(mode, source, publisher, {inspect:true});
      const start = source.indexOf('showModal(');
      expect(result.findings.map(({id, message, range}) => ({id, message, range})), 'the call names the fix at its own range').toEqual([
        {id:'web.static-required', message, range:{file, start, end:start + 'showModal'.length, line:14, column:5}},
      ]);
      expect(status).toBe(1);
      expect(outputExists).toBe(false);
    });
  }

  test(`${mode} open, popover and missing targets keep the prior turn`, async () => {
    const source = replaceOnce(dialogCopySource, '  action clear:\n', `  state divisor = 0
  action abort:
    count = count + 1
    showModal(\`${'${prefix}'}-confirmation\`)
    count = 1 / divisor
  action clear:
`);
    const withAbort = replaceOnce(source, '      button "Open"', `      button "Abort" press=abort testId=\`${'${prefix}'}-abort\`
      button "Open"`);
    await page(mode, withAbort, async p => {
      await fixtureReady(p, 'the dialog opener is active', activeDialogOpener);
      const opener = byTestId(workspace + '-open');
      const selector = byTestId(workspace + '-dialog');
      const count = () => p.evaluate(`document.querySelector('${byTestId(workspace + '-count')}').textContent`);
      const id = await p.evaluate(`document.querySelector('${selector}').id`);
      await press(p, byTestId(workspace + '-abort'));
      expect(await count(), 'an aborted body leaves its write and modal uncommitted').toBe('0');
      expect(await openDialogs(p)).toEqual([]);
      for (const state of ['open', 'popover', 'missing', 'wrong element']) {
        await p.evaluate(`(() => {
          const node = document.querySelector('${selector}');
          if ('${state}' === 'open') node.show();
          if ('${state}' === 'popover') { node.setAttribute('popover', 'manual'); node.showPopover(); }
          if (['missing', 'wrong element'].includes('${state}')) node.removeAttribute('id');
          if ('${state}' === 'wrong element') document.querySelector('${opener}').id = ${JSON.stringify(id)};
        })()`);
        const browserState = () => p.evaluate(`(() => {
          const node = document.querySelector('${selector}');
          return [node.id, node.open, node.matches(':popover-open')];
        })()`);
        const before = await browserState();
        await pressDialogOpener(p);
        expect(await count(), `${state} target leaves the state write uncommitted`).toBe('0');
        expect(await browserState()).toEqual(before);
        await p.evaluate(`(() => {
          const node = document.querySelector('${selector}');
          node.close();
          if (node.hasAttribute('popover')) { node.hidePopover(); node.removeAttribute('popover'); }
          document.querySelector('${opener}').removeAttribute('id');
          node.id = ${JSON.stringify(id)};
        })()`);
      }
      await checkOwnDialog(p, workspace);
      expect(await count(), 'a later accepted press commits once').toBe('1');
    });
  });

  test(`${mode} the refusal assertion detects skipping dialog validation`, async () => {
    await page(mode, dialogCopySource, async p => {
      await fixtureReady(p, 'the dialog opener is active', activeDialogOpener);
      await p.evaluate("document.querySelector('[data-testid=panes-workspace-dialog]').show()");
      await pressDialogOpener(p);
      const count = await p.evaluate("document.querySelector('[data-testid=panes-workspace-count]').textContent");
      const unchanged = () => expect(count, 'open target leaves the state write uncommitted').toBe('0');
      expect(unchanged).toThrow('open target leaves the state write uncommitted');
      expect(count).toBe('1');
    }, {seed:patch('prepareBrowserDialogs();',
      'for(const effect of browserCommands)effect[1]=r.getRootNode().getElementById(effect[1]);')});
  });

  test(`${mode} a dialog lookup does constant work across unrelated rows`, async () => {
    const cases = ['', 'blur()', 'focus("dialog-probe")'].flatMap(command =>
      [8,64].map(rows => [rows,command,false]));
    for (const [rows, command, seeded] of [...cases, [64,'',true]]) {
      const source = dialogCopySource.replace('[0, 1, 2, 3, 4, 5, 6, 7]', JSON.stringify(Array.from({length:rows}, (_, i) => i)));
      const selected = command
        ? replaceOnce(replaceOnce(source, '    count = count + 1\n', `    count = count + 1\n    ${command}\n`),
          '      button "Push visit"', '      input id="dialog-probe" aria-label="Focus probe"\n      button "Push visit"')
        : source;
      await page(mode, selected, async p => {
        await fixtureReady(p, 'the dialog opener is active', activeDialogOpener);
        expect(await p.evaluate('document.querySelectorAll("[data-testid=unrelated-row]").length')).toBe(rows);
        const target = (await frameOfDialogs(p)).find(([name]) => name === workspace + '-dialog')[1];
        const point = await pointerAt(p, byTestId(workspace + '-open'));
        await p.evaluate(`(() => {
          globalThis.dialogWork = {lookups:0, keys:0, scans:0, opens:0};
          const lookup = Document.prototype.getElementById;
          Document.prototype.getElementById = function(id) {
            dialogWork.lookups++;
            if (id.startsWith('panes-workspace-confirmation')) {
              dialogWork.keys += JSON.parse(decodeURIComponent(id.slice(id.indexOf(':') + 1))).length;
              if (${seeded}) document.querySelectorAll('dialog[data-testid]');
            }
            return lookup.call(this, id);
          };
          const methods = ['querySelector', 'querySelectorAll', 'getElementsByName',
            'getElementsByClassName', 'getElementsByTagName', 'getElementsByTagNameNS'];
          for (const proto of [Document.prototype, Element.prototype, DocumentFragment.prototype]) {
            for (const method of methods) {
              const query = proto[method];
              if (!query) continue;
              proto[method] = function(...args) {
                dialogWork.scans++;
                return query.apply(this, args);
              };
            }
          }
          const open = HTMLDialogElement.prototype.showModal;
          HTMLDialogElement.prototype.showModal = function() {
            dialogWork.opens++;
            return open.call(this);
          };
        })()`);
        const start = performance.now();
        await pointer(p, point, 'mouse');
        const ms = performance.now() - start;
        const counted = await p.evaluate('dialogWork');
        expect(await openDialogs(p), 'the measured press opens its own dialog').toEqual([target]);
        console.log(`${mode} ${rows} unrelated rows, command=${command || 'showModal'}, seeded=${seeded}, ${ms.toFixed(2)} ms, ${JSON.stringify(counted)}`);
        const bound = () => expect(counted, 'one id lookup, one native modal open, zero scans')
          .toEqual({lookups:1, keys:2, scans:0, opens:1});
        if (seeded) expect(bound).toThrow('one id lookup, one native modal open, zero scans');
        else bound();
      });
    }
  });
}
