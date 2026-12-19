// What a real control does: `bun web/tests/controls/model/platform.mjs`.
//
// Each observation opens a plain HTML control (no page script of ours) in headless Chromium and
// acts on it with the browser's own input through the DevTools protocol: keys, a mouse, touches,
// an input method's composition, a reload, a history traversal. It records the notifications the
// control sent (`input`, `change`, with the value at each) and the value it was left with.
// `platform.json` holds the record; this script fails when the browser no longer gives it, and
// `--write` records it again. `check.mjs` replays each record's `events` through the model's
// platform half and requires the same notifications and value (LLP 1172.011.000 §8).
//
// An observation whose act cannot be performed here says so in `unobserved`; the model's
// statement for it stays emulated.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { cdpBrowser, closeSharedCdpBrowsers, retainCleanupError } from '../../../../tools/browser/launch.mjs';

const file = join(import.meta.dirname, 'platform.json');
const page = (body) => `<!doctype html><meta charset="utf-8"><body>${body}<script>
globalThis.at={script:document.getElementById('c').value};addEventListener('load',()=>at.load=c.value);addEventListener('pageshow',()=>at.pageshow=c.value);globalThis.seen=[];for(const t of ['input','change','compositionstart','compositionend','reset','pointercancel','pagehide','pageshow'])
addEventListener(t,e=>seen.push(t==='pagehide'||t==='pageshow'?[t,e.persisted]:e.target.matches?.('input,select')?[t,e.target.type==='checkbox'?e.target.checked:e.target.value]:[t]),true);
addEventListener('blur',e=>{if(e.target===window)seen.push(['windowblur'])},true);</script>`;
const TEXT = '<input id="c" value="A">', RANGE = '<input id="c" type="range" min="0" max="10" step="1" value="2" style="width:200px">';
const SELECT = '<select id="c"><option value="a">a<option value="b" selected>b<option value="c">c</select>';
const text = { on: { change: 'keep' } }, range = { kind: 'range', min: 0, max: 10, step: 1, on: { change: 'keep' } };

// Each observation: the markup, the model's world and events for the same act, and the act.
// `d` is the driver below; a step returns nothing, and the record is read after the last.
const observations = [
  { id: 'text-typed-blur', says: 'a typed text field sends input at each insertion and change when focus leaves',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['blur', 'c']],
    act: async (d) => { await d.focus(); await d.type(process.argv.includes('--seed') ? 'seeded value' : 'B'); await d.blur(); } },
  { id: 'text-written-blur', says: 'a typed field the page then writes still sends change when focus leaves, with the written value',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['written', 'c', 'X'], ['blur', 'c']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.set('X'); await d.blur(); } },
  { id: 'text-written-back-blur', says: 'a typed field the page writes back to its value at focus sends no change',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['written', 'c', 'A'], ['blur', 'c']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.set('A'); await d.blur(); } },
  { id: 'text-silent', says: 'a script\'s assignment sends nothing',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['silent', 'c', 'Z']],
    act: async (d) => { await d.set('Z'); } },
  { id: 'compose-commit', says: 'a composition sends input at each update, and its commit sends one more with the same text',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['compose', 'c', 'か'], ['commit', 'c']],
    act: async (d) => { await d.focus(); await d.end(); await d.compose('か'); await d.commit('か'); } },
  { id: 'compose-cancel', says: 'a cancelled composition removes the marked text and sends input for the removal',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['compose', 'c', 'か'], ['abandon', 'c']],
    act: async (d) => { await d.focus(); await d.end(); await d.compose('か'); await d.compose(''); } },
  { id: 'compose-cancel-selection', says: 'a cancelled composition that replaced a selection leaves the selection deleted',
    html: '<input id="c" value="ABCD">', world: { slots: { c: 'ABCD' }, controls: { c: text } }, events: [['focus', 'c'], ['compose', 'c', 'x', 'BC'], ['abandon', 'c']],
    act: async (d) => { await d.focus(); await d.evaluate('c.setSelectionRange(1,3)'); await d.compose('x'); await d.compose(''); } },
  { id: 'compose-blur', says: 'focus leaving a field commits its marked text and then sends change',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['compose', 'c', 'か'], ['blur', 'c']],
    act: async (d) => { await d.focus(); await d.end(); await d.compose('か'); await d.blur(); } },
  { id: 'checkbox-click', says: 'a clicked checkbox sends input, then change',
    html: '<input id="c" type="checkbox">', world: { slots: { c: false }, controls: { c: { kind: 'checkbox', on: { change: 'keep' } } } }, events: [['click', 'c']],
    act: async (d) => { await d.click(0.5); } },
  { id: 'range-key', says: 'an arrow key on a range sends input, then change',
    html: RANGE, world: { slots: { c: 2 }, controls: { c: range } }, events: [['focus', 'c'], ['pick', 'c', 3]],
    act: async (d) => { await d.focus(); await d.key('ArrowRight', 'ArrowRight', 39); } },
  { id: 'range-drag', says: 'a dragged range sends input as the thumb moves and change at release',
    html: RANGE, world: { slots: { c: 2 }, controls: { c: range } }, events: [['down', 'c', 8], ['up', 'c']],
    act: async (d) => { await d.mouse('mousePressed', 0.2); await d.mouse('mouseMoved', 0.8); await d.mouse('mouseReleased', 0.8); } },
  { id: 'range-press-release', says: 'a thumb pressed and released where it is sends nothing',
    html: RANGE, world: { slots: { c: 2 }, controls: { c: range } }, events: [['down', 'c', 2], ['up', 'c']],
    act: async (d) => { await d.mouse('mousePressed', 0.2); await d.mouse('mouseReleased', 0.2); } },
  { id: 'range-drag-written', says: 'a write under a held thumb moves it, and release still sends change',
    html: RANGE, world: { slots: { c: 2 }, controls: { c: range } }, events: [['down', 'c', 8], ['written', 'c', 4], ['up', 'c']],
    act: async (d) => { await d.mouse('mousePressed', 0.2); await d.mouse('mouseMoved', 0.8); await d.set('4'); await d.mouse('mouseReleased', 0.8); } },
  { id: 'range-drag-blur', says: 'a dragged range whose focus leaves sends change then, and the drag goes on: a later move sends input and the release change',
    html: RANGE + '<input id="o">', world: { slots: { c: 2 }, controls: { c: range, o: {} } }, events: [['down', 'c', 8], ['focus', 'o'], ['move', 'c', 4], ['up', 'c']],
    act: async (d) => { await d.mouse('mousePressed', 0.2); await d.mouse('mouseMoved', 0.8); await d.evaluate('o.focus()'); await d.mouse('mouseMoved', 0.4); await d.mouse('mouseReleased', 0.4); } },
  { id: 'range-drag-disabled', says: 'a range disabled during a drag sends change, and the drag is over',
    html: RANGE, world: { slots: { c: 2 }, controls: { c: range } }, events: [['down', 'c', 8], ['disable', 'c'], ['move', 'c', 4], ['up', 'c']],
    act: async (d) => { await d.mouse('mousePressed', 0.2); await d.mouse('mouseMoved', 0.8); await d.evaluate('c.disabled=true'); await d.mouse('mouseMoved', 0.4); await d.mouse('mouseReleased', 0.4); } },
  { id: 'range-drag-written-moved', says: 'after a write under a held thumb, the next move puts the thumb back under the pointer and sends input',
    html: RANGE, world: { slots: { c: 2 }, controls: { c: range } }, events: [['down', 'c', 8], ['written', 'c', 4], ['move', 'c', 8], ['up', 'c']],
    act: async (d) => { await d.mouse('mousePressed', 0.2); await d.mouse('mouseMoved', 0.8); await d.set('4'); await d.mouse('mouseMoved', 0.81); await d.mouse('mouseReleased', 0.81); } },
  { id: 'range-touch-cancel', says: 'a cancelled touch drag sends pointercancel, leaves the thumb where it was dragged and sends no change',
    html: RANGE, world: { slots: { c: 2 }, controls: { c: range }, touch: true }, events: [['down', 'c', 8], ['cancel', 'c']], touch: true,
    act: async (d) => { await d.touch('touchStart', 0.2); await d.touch('touchMove', 0.8); await d.touch('touchCancel'); } },
  { id: 'range-drag-window-blur', says: 'a window that loses focus during a mouse drag releases the thumb where it is, which sends change',
    html: RANGE, world: { slots: { c: 2 }, controls: { c: range } }, events: [['down', 'c', 8], ['windowblur']],
    act: async (d) => { await d.mouse('mousePressed', 0.2); await d.mouse('mouseMoved', 0.8); await d.away(); } },
  { id: 'select-key', says: 'a key that picks an option of a closed select sends input, then change',
    html: SELECT, world: { slots: { c: 'b' }, controls: { c: { kind: 'select', on: { change: 'keep' } } } }, events: [['focus', 'c'], ['pick', 'c', 'c']],
    act: async (d) => { await d.focus(); await d.char('c'); } },
  { id: 'text-window-blur', says: 'a window that loses focus sends the focused, edited field change',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['windowblur']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.away(); } },
  { id: 'form-reset', says: 'a form\'s reset control restores each control\'s default and sends no input or change',
    html: '<form><input id="c" value="A"><button id="r" type="reset">r</button></form>', world: { slots: { c: 'A' }, controls: { c: { ...text, form: 'f' } } },
    events: [['focus', 'c'], ['type', 'c', 'B'], ['blur', 'c'], ['reset', 'f']], // The click takes focus to the button first.
    act: async (d) => { await d.focus(); await d.type('B'); await d.click(0.5, 'r'); } },
  { id: 'removed-focused', says: 'removing a focused, edited field sends it change',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['remove', 'c']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.evaluate('globalThis.kept=c;c.remove()'); }, value: 'kept.value' },
  { id: 'disabled-focused', says: 'disabling a focused, edited field sends it change',
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['disable', 'c']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.evaluate('c.disabled=true'); } },
  { id: 'reload', says: 'a reload starts every control from its markup: nothing is restored',
    html: TEXT + '<input id="k" type="checkbox">', world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['reload']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.evaluate('k.checked=true'); await d.reload(); }, also: 'k.checked' },
  { id: 'history-return', says: 'a return through history to a page the browser did not keep restores what each control held, typed or written, after load and before pageshow, and sends nothing',
    html: TEXT + '<input id="k" type="checkbox">', world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['return']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.evaluate('k.checked=true'); await d.leaveAndReturn(); }, also: 'k.checked', when: true },
  { id: 'history-return-autocomplete-off', says: 'a field with autocomplete off is not restored',
    html: '<input id="c" value="A" autocomplete="off">', world: { slots: { c: 'A' }, controls: { c: { ...text, unrestored: true } } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['return']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.leaveAndReturn(); } },
  { id: 'history-return-kept', says: 'a return to a page the browser kept shows it as it was left, between pagehide and pageshow that say so', needs: ['bfcache'],
    html: TEXT, world: { slots: { c: 'A' }, controls: { c: text } }, events: [['focus', 'c'], ['type', 'c', 'B'], ['freeze'], ['thaw']],
    act: async (d) => { await d.focus(); await d.type('B'); await d.leaveAndReturn(); } },
];
const unobserved = [
  { id: 'password-manager', says: 'a password manager may fill a field and send nothing, or only input', why: 'no password manager runs in this browser' },
  { id: 'spellcheck-speech-datalist', says: 'a spellcheck or speech replacement and a datalist choice send input like a key', why: 'the headless browser offers none of them' },
  { id: 'drop', says: 'text dropped on a field sends input without focus', why: 'not tried: the protocol\'s drag needs an intercepted drag from another element' },
  { id: 'select-open-list', says: 'a highlighted option of an open select list sends input, Enter then sends change, and Escape puts the value back with no change',
    why: 'a click opens the list (`:open` matches), and no key acts on it afterwards: neither Enter nor Escape changes the value, closes the list or sends anything' },
  { id: 'autofill', says: 'autofill sends input and change to the field it fills', why: 'the protocol has no `Autofill.trigger` in this browser' },
  { id: 'touch-window-blur', says: 'a window that loses focus during a touch drag', why: 'not tried: only the mouse drag was observed' },
];

async function observe(browsers, server, o) {
  const browser = await browsers(o.needs);
  server.html = page(o.html);
  const { targetId, sessionId } = await browser.page(), send = (m, p = {}) => browser.cdp.send(m, p, sessionId);
  const evaluate = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  const loaded = async () => { for (let i = 0; i < 400 && !(await evaluate("document.readyState==='complete'&&!!globalThis.seen").catch(() => false)); i++) await new Promise((r) => setTimeout(r, 10)); };
  const at = (f, id = 'c') => evaluate(`(()=>{const b=document.getElementById('${id}').getBoundingClientRect();return {x:b.x+8+(b.width-16)*${f},y:b.y+b.height/2}})()`);
  const key = async (k, code, n, text) => { await send('Input.dispatchKeyEvent', { type: 'keyDown', key: k, code, windowsVirtualKeyCode: n, ...(text ? { text } : {}) }); await send('Input.dispatchKeyEvent', { type: 'keyUp', key: k, code, windowsVirtualKeyCode: n }); };
  const d = {
    evaluate, key,
    focus: () => evaluate('c.focus()'), blur: () => evaluate('c.blur()'), end: () => evaluate('c.setSelectionRange(c.value.length,c.value.length)'),
    type: async (t) => { await evaluate('c.select()'); await send('Input.insertText', { text: t }); },
    char: (ch) => key(ch, 'Key' + ch.toUpperCase(), ch.toUpperCase().charCodeAt(0), ch),
    set: (v) => evaluate(`c.value=${JSON.stringify(v)}`),
    compose: (t) => send('Input.imeSetComposition', { text: t, selectionStart: t.length, selectionEnd: t.length }),
    commit: (t) => send('Input.insertText', { text: t }),
    click: async (f, id) => { const p = await at(f, id); for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', { type, ...p, button: 'left', clickCount: 1 }); },
    mouse: async (type, f) => send('Input.dispatchMouseEvent', { type, ...(await at(f)), button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1 }),
    touch: async (type, f) => send('Input.dispatchTouchEvent', { type, touchPoints: f === undefined ? [] : [await at(f)] }),
    // The window is minimized, which takes its focus: the page is sent the window's blur.
    away: async () => { const { windowId } = await browser.cdp.send('Browser.getWindowForTarget', { targetId }); await browser.cdp.send('Browser.setWindowBounds', { windowId, bounds: { windowState: 'minimized' } }); await new Promise((r) => setTimeout(r, 200)); },
    reload: async () => { await send('Page.reload'); await new Promise((r) => setTimeout(r, 150)); await loaded(); },
    leaveAndReturn: async () => {
      await send('Page.navigate', { url: server.url.href + 'other' }); await new Promise((r) => setTimeout(r, 150));
      const h = await send('Page.getNavigationHistory'); await send('Page.navigateToHistoryEntry', { entryId: h.entries[h.currentIndex - 1].id });
      await new Promise((r) => setTimeout(r, 200)); await loaded();
    },
  };
  try {
    await send('Page.enable'); await send('DOM.enable').catch(() => {});
    if (o.touch) await send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 1 });
    await send('Page.navigate', { url: server.url.href });
    await loaded();
    await o.act(d);
    await new Promise((r) => setTimeout(r, 30));
    const seen = await evaluate('seen'), value = await evaluate(o.value ?? "(()=>{const c=document.getElementById('c');return c.type==='checkbox'?c.checked:c.value})()");
    return { sent: seen, value, ...(o.also ? { also: await evaluate(o.also) } : {}), ...(o.when ? { at: await evaluate('at') } : {}) };
  } catch (error) { return { failed: error.message.split('\n')[0] }; } finally {
    await browser.cdp.send('Target.closeTarget', { targetId });
  }
}

export const recorded = () => JSON.parse(readFileSync(file, 'utf8'));

if (import.meta.main) {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: (r) => new Response(new URL(r.url).pathname === '/other' ? '<!doctype html><title>other</title>' : server.html, { headers: { 'content-type': 'text/html' } }) });
  const opened = new Map();
  const browsers = async (needs = []) => { const k = needs.join(); if (!opened.has(k)) opened.set(k, await cdpBrowser({ needs })); return opened.get(k); };
  let out, bodyError;
  try {
    const { product } = await (await browsers()).cdp.send('Browser.getVersion');
    out = { engine: product.replace(/\/(\d+)\..*/, ' $1'), input: 'trusted, through the DevTools protocol, headless', observed: [], unobserved };
    for (const o of observations) out.observed.push({ id: o.id, says: o.says, world: o.world, events: o.events, ...(await observe(browsers, server, o)) });
  } catch (error) {
    bodyError = error;
    throw error;
  } finally {
    try {
      for (const b of opened.values()) await b.close();
      await closeSharedCdpBrowsers();
    } catch (cleanupError) {
      if (bodyError) retainCleanupError(bodyError, cleanupError);
      else throw cleanupError;
    } finally {
      server.stop(true);
    }
  }
  const text = JSON.stringify(out, null, 1) + '\n';
  if (process.argv.includes('--write')) { writeFileSync(file, text); console.info(`recorded ${out.observed.length} observations`); process.exit(0); }
  const before = recorded();
  let failures = 0;
  for (const o of out.observed) {
    const was = before.observed.find((b) => b.id === o.id);
    if (JSON.stringify(was && { ...was, says: 0, world: 0, events: 0 }) !== JSON.stringify({ ...o, says: 0, world: 0, events: 0 })) { failures++; console.error(`FAIL ${o.id}: the browser now gives ${JSON.stringify({ sent: o.sent, value: o.value, also: o.also, at: o.at, failed: o.failed })}`); }
  }
  console.info(JSON.stringify({ engine: out.engine, observed: out.observed.length, unobserved: unobserved.length, failures }));
  process.exit(failures ? 1 : 0);
}
