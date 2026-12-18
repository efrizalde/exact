// The published control runtime beside its model: `bun web/tests/controls/model/emitted.mjs`.
//
// A fixture app is published for each sequence as four pages: in release and in development, alone
// and beside a handled checkbox (the page shape that selects the writer for mixed controls). Each
// is opened in headless Chromium, the driver performs the sequence's events, and after every event
// it reads every control's value, every slot and, for each handler, how many turns it has run and
// the last payload it took. A pair (sequence, page) agrees with the model when all of that equals
// the model's after every event, and when a turn the model gives no work touches no control.
//
// Three things are checked. Each page ends with the values its sequence states for the published
// runtime. Every pair listed in `agree.json` still agrees: the list may only grow, and
// `EXACT_CONTROL_RATCHET=write` adds the pairs that newly agree. And `EXACT_CONTROL_WALKS=<n>`
// seeded walks (default 4; the hourly run sets 200) are driven through a page of sixteen controls
// in each build beside the model, and their agreeing pairs join the same list.
//
// The browser test tool helper locates the built `exact`. With
// `EXACT_CONTROL_SUBJECT=candidate` nothing is asserted: each pair is reported as agreeing with
// the model or not, and the list as kept, lost or gained, which is how another build of the
// publisher is read against it. `EXACT_CONTROL_RULE=early=keep,reset=leave` compares a candidate
// with the model under other answers to the decisions. `EXACT_CONTROL_ONLY=<id,id>` runs the
// named sequences; `EXACT_CONTROL_RECORD=<file>` writes every observation as JSON, and with
// `EXACT_CONTROL_TRACE=1` the events the page saw after each step.
//
// What a driven event is. Typing, composition, keys, a drag, a touch, a window blur and a return
// through history are the browser's own (trusted) input. A committed choice, a checkbox click, a
// drop, an autofill and an extension's input are notifications the driver dispatches over a value
// it sets; `platform.json` holds what a real control sends for the first two, and the rest are
// the classes `EMULATED` names: for those the platform's part is the model's statement only.
// A refused turn leaves nothing to count, so a refusing handler's deliveries are seen only by
// what they do not change.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { cdpBrowser, closeSharedCdpBrowsers, retainCleanupError } from '../../../../tools/browser/launch.mjs';
import { tool } from '../../../../tools/browser/paths.mjs';
import { RULE, rules } from './session.mjs';
import { sequences } from './sequences.mjs';
import { outcome, unmet } from './check.mjs';
import { pageWalk } from './walks.mjs';

const here = import.meta.dirname, repo = resolve(here, '../../../..');
let walkCount;
if (import.meta.main) {
  const rawWalks = process.env.EXACT_CONTROL_WALKS;
  if (rawWalks !== undefined && (!rawWalks.trim() || !Number.isSafeInteger(Number(rawWalks)) || Number(rawWalks) < 1)) {
    throw new RangeError(`EXACT_CONTROL_WALKS must be a positive integer, got ${JSON.stringify(rawWalks)}`);
  }
  walkCount = rawWalks === undefined ? 4 : Number(rawWalks);
}
const exact = import.meta.main ? tool(repo, 'exact', ['-p', 'exact-cli', '--bin', 'exact']) : undefined;
const candidate = process.env.EXACT_CONTROL_SUBJECT === 'candidate', tracing = !!process.env.EXACT_CONTROL_TRACE;
const sliceTwo = process.argv.includes('--slice-2');
const resourceReplies = process.argv.includes('--resource-replies');
const workCases = sequences.filter(q => /^work-(unrelated|owed)-(8|512)$/.test(q.id));
const sliceCases = /^(own|turn|ime|end)-/;
const inputOnly = {...sequences.find(q => q.id === 'ime-held-input'), id: 'ime-input-only'};
const extraCases = ['end-token', 'end-unread-editable', 'end-unread-editable-turn', inputOnly.id];
const workSeed = process.argv.includes('--seed-control-work');
const scanSeed = process.argv.includes('--seed-control-scan');
const tokenSeed = process.argv.includes('--seed-control-token');
const controlSeeds = [
  ['--seed-control-ime', 'ime-update-heard', 'if(input&&n.composing){', 'if(input&&n.composing){return;'],
  ['--seed-control-return', 'return-restored-no-reader', "if(hidden||e.persisted||performance", "if(true||e.persisted||performance"],
  ['--seed-control-input-only', inputOnly.id, "if(n.composing||n._hold){", "if(false){"],
];

function once(source, anchor, replace) {
  if (source.split(anchor).length !== 2) throw Error('seed needs exactly one ' + anchor);
  return source.replace(anchor, replace);
}

// ---- A fixture for a sequence's world: one state per slot, one node per control, one button per
// turn the sequence runs, and one text per slot to read it back.
const lit = (v) => (typeof v === 'string' ? JSON.stringify(v) : String(v));
const TYPE = { text: 'string', checkbox: 'bool', range: 'number', select: 'string' }, EMPTY = { text: '', checkbox: false, range: 0, select: '' };
// An event whose platform part no real control was seen to perform here.
export const EMULATED = ['offer', 'escape', 'autofill', 'fill', 'drop', 'restore', 'freeze', 'thaw'];
const PROP = { input: 'input', change: 'change', press: 'press', blur: 'blur', key: 'keyup' };
function replySpec(q) {
  const replies = q.events.filter(([kind, a]) => kind === 'reply' && a && typeof a === 'object');
  if (!replies.length) return null;
  const slots = new Set(replies.flatMap(([, a]) => Object.keys(a)));
  if (slots.size !== 1) return null;
  const [slot] = slots;
  if (typeof q.world.slots[slot] !== 'string') return null;
  return { slot, count: replies.length };
}
export function contract(q, ballast = false, replyUrl = null) {
  const { slots, controls } = q.world;
  const reply = replyUrl ? replySpec(q) : null;
  const replySlot = reply?.slot ?? null;
  const state = { ...slots, zero: 0, boom: 1, kept: 0, ...(reply ? { reply_seen: 0 } : {}) }, actions = [], view = [], buttons = new Map(), counted = [];
  const show = new Set(), lock = new Set(), max = new Set();
  for (const [name, c] of Object.entries(controls)) {
    if (c.absent) show.add(name);
    if (c.disabled) lock.add(name);
    for (const h of Object.values(c.on ?? {})) { if (h?.[0] === 'gone') show.add(name); if (h?.[0] === 'lock') lock.add(name); }
  }
  for (const [kind, name] of q.events) {
    if (kind === 'remove' || kind === 'mount') show.add(name);
    if (kind === 'disable' || kind === 'enable') lock.add(name);
    if (kind === 'bounds') max.add(name);
  }
  for (const name of show) state['show_' + name] = !controls[name].absent;
  for (const name of lock) state['lock_' + name] = controls[name].disabled === true;
  for (const name of max) state['max_' + name] = controls[name].max;
  const liveSlot = (s) => (replySlot === s ? `(reply_res.seq > reply_seen ? reply_res.value : ${s})` : s);
  const markWritten = (body, target) => { if (replySlot && target === replySlot) body.push('reply_seen = reply_res.seq'); };
  for (const [name, c] of Object.entries(controls)) {
    const kind = c.kind ?? 'text', slot = c.unbound || c.literal !== undefined || c.derive ? null : c.bind ?? name, props = [];
    for (const [event, h] of Object.entries(c.on ?? {})) {
      const payload = event === 'input' || event === 'change', word = Array.isArray(h) ? h[0] : h, body = [];
      const take = () => { if (payload && slot) { markWritten(body, slot); body.push(`${slot} = v`); } };
      if (word === 'refuse' || word === 'throw') { take(); body.push('boom = 1 / zero'); } // the assignment shows the turn was refused, not kept
      else if (word === 'set') { markWritten(body, slot); body.push(`${slot} = ${lit(h[1])}`); }
      else if (word === 'store') { markWritten(body, h[1]); body.push(`${h[1]} = v`); }
      else if (word === 'cap') { markWritten(body, slot); body.push(`${slot} = v > ${h[1]} ? ${h[1]} : v`); }
      else if (word === 'also') { take(); markWritten(body, h[1]); body.push(`${h[1]} = ${lit(h[2])}`); }
      else if (word === 'gone') { take(); body.push(`show_${name} = false`); }
      else if (word === 'lock') { take(); body.push(`lock_${name} = true`); }
      else if (word === 'accept') take();
      else if (word !== 'keep') throw Error('no fixture for handler ' + JSON.stringify(h));
      // A turn the handler accepts counts itself and keeps its payload; a refused turn keeps nothing.
      if (word !== 'refuse' && word !== 'throw') {
        state[`${name}_${event}_n`] = 0; body.push(`${name}_${event}_n = ${name}_${event}_n + 1`); counted.push(`${name}_${event}_n`);
        if (payload) { state[`${name}_${event}_v`] = EMPTY[kind]; body.push(`${name}_${event}_v = v`); counted.push(`${name}_${event}_v`); }
      }
      const params = payload ? `(v: ${TYPE[kind]})` : event === 'key' ? '(key: string)' : '';
      actions.push(`  action ${name}_${event}${params}:`, ...body.map((l) => '    ' + l));
      props.push(`${PROP[event]}=${name}_${event}`);
    }
    if (c.editable) props.push("readonly=false");
    if (lock.has(name)) props.push(`disabled=lock_${name}`);
    props.push(`aria-label="${name}" testId="${name}"`);
    const value = c.literal !== undefined ? lit(c.literal) : c.derive ? `\`\${${c.derive[1]} > ${c.derive[2]} ? ${c.derive[2]} : ${c.derive[1]}}\`` : liveSlot(slot);
    const pad = show.has(name) ? '        ' : '      ', lines = [];
    if (kind === 'text') lines.push(`input ${c.unbound ? '' : `value=${value} `}${props.join(' ')}`);
    else if (kind === 'checkbox') lines.push(`input type="checkbox" checked=${value} ${props.join(' ')}`);
    else if (kind === 'range') lines.push(`input type="range" value=${value} min=${c.min} max=${max.has(name) ? 'max_' + name : c.max} step=${c.step} ${props.join(' ')}`);
    else lines.push(`select value=${value} ${props.join(' ')}:`, ...(c.options ?? ['a', 'b', 'c']).map((o) => `  option "${o}" value="${o}"`));
    if (show.has(name)) view.push(`      if show_${name}:`);
    view.push(...lines.map((l) => pad + l));
  }
  for (const event of q.events) {
    const [kind, a, b] = event, id = JSON.stringify(event);
    if (reply && kind === 'reply') continue;
    let body = null;
    if (['turn', 'timer', 'reply', 'route', 'other'].includes(kind)) {
      if (a === 'refuse') body = ['boom = 1 / zero'];
      else {
        body = [];
        for (const [k, v] of Object.entries(a ?? {})) { markWritten(body, k); body.push(`${k} = ${lit(v)}`); }
      }
    }
    else if (kind === 'remove' || kind === 'mount') body = [`show_${a} = ${kind === 'mount'}`];
    else if (kind === 'disable' || kind === 'enable') body = [`lock_${a} = ${kind === 'disable'}`];
    else if (kind === 'bounds') body = [`max_${a} = ${b.max}`];
    if (!body || buttons.has(id)) continue;
    const name = 'b' + buttons.size;
    buttons.set(id, name);
    actions.push(`  action ${name}:`, ...(body.length ? body : ['kept = kept + 1']).map((l) => '    ' + l));
    view.push(`      button press=${name} testId="${name}":`, `        text "${name}"`);
  }
  if (reply && reply.count > 1) {
    actions.push('  action reply_next:', '    refresh reply_res');
    view.push('      button press=reply_next testId="reply-next":', '        text "reply-next"');
  }
  // The direct writers publish no conditional, no boolean and no comparison; one handled checkbox
  // selects the writer that does.
  if (ballast === 'select') {
    state.ballast = 'a';
    view.push('      select value=ballast aria-label="ballast":', '        option "a" value="a"');
  } else if (ballast) {
    state.ballast = false;
    actions.push('  action ballast_input(v: bool):', '    ballast = v');
    view.push('      input type="checkbox" checked=ballast input=ballast_input aria-label="ballast"');
  }
  for (const slot of Object.keys(slots)) view.push(`      text \`\${${liveSlot(slot)}}\` testId="slot-${slot}"`);
  for (const slot of counted) view.push(`      text \`\${${slot}}\` testId="ran-${slot}"`);
  const prelude = reply ? [
    'type ReplyAnswer = { seq: number, value: string }',
    'source readReply() -> ReplyAnswer:', `  url ${lit(replyUrl)}`, '  method "GET"',
  ] : [];
  const resources = reply ? ['  resource reply_res = readReply() as shape ReplyAnswer else empty()'] : [];
  const source = [...prelude, 'component App:', ...Object.entries(state).map(([k, v]) => `  state ${k} = ${lit(v)}`), ...resources, ...actions, '  view:', '    column:', ...view, ''].join('\n');
  return { source, buttons, reply };
}

const published = new Map();
function publish(source, development) {
  const id = source + development;
  if (!published.has(id)) {
    const app = mkdtempSync(join(tmpdir(), 'control-model-')), out = join(app, 'out');
    writeFileSync(join(app, 'app.json'), readFileSync(join(repo, 'apps/hello/app.json')));
    writeFileSync(join(app, 'app.contract'), source);
    try {
      execFileSync(exact, ['--static-web', 'build', app, '--out', out, ...(development ? ['--dev'] : [])], { stdio: 'pipe' });
      published.set(id, { html: readFileSync(join(out, 'index.html'), 'utf8') });
    } catch (error) { published.set(id, { refused: String(error.stdout || error.message).trim().split('\n').slice(0, 4).join(' | ') }); }
  }
  return published.get(id);
}

// The writers a page's script carries, by the text only each one has.
const WRITERS = { direct: ".querySelector('[data-x=", rows: 'function input(', hooks: 'function controlPublish(', editor: 'function editValue(', resource: "setAttribute('value'" };
const writers = (script) => Object.entries(WRITERS).filter(([, mark]) => script.includes(mark)).map(([name]) => name).join('+') || 'none';

// ---- The driver: one event as the browser's input, or as a dispatched event over a set value.
// The driver's own reads of a control are not the page's: `controlWork.own` says whose they are.
const PROBE = `globalThis.pageErrors=[];globalThis.pageEvents=[];addEventListener('error',e=>pageErrors.push(e.message));
  globalThis.compositionTarget=null;
  addEventListener('compositionstart',e=>{compositionTarget=e.target},true);
  addEventListener('compositionend',e=>{if(compositionTarget===e.target)compositionTarget=null},true);
  globalThis.controlWork={touches:0,reads:0,writes:0,scans:0,moves:0,focusReads:0,own:0};
  const focus=Object.getOwnPropertyDescriptor(Document.prototype,'activeElement');
  Object.defineProperty(Document.prototype,'activeElement',{...focus,get(){
    if(!controlWork.own)controlWork.focusReads++;
    return focus.get.call(this);
  }});
  const insert=Element.prototype.insertBefore;
  Element.prototype.insertBefore=function(node,before){
    if(!controlWork.own&&node.isConnected&&node.parentNode===this)controlWork.moves++;
    return insert.call(this,node,before);
  };
  const query=Element.prototype.querySelectorAll;
  Element.prototype.querySelectorAll=function(selector){if(!controlWork.own&&/^(?:input|select)(?:, *(?:input|select))*$/.test(selector))controlWork.scans++;return query.call(this,selector);};
  for(const [type,name] of [[HTMLSelectElement,'selectedIndex'],[HTMLSelectElement,'value'],[HTMLInputElement,'checked'],[HTMLInputElement,'value']]){
    const d=Object.getOwnPropertyDescriptor(type.prototype,name);Object.defineProperty(type.prototype,name,{...d,get(){if(!controlWork.own){controlWork.touches++;controlWork.reads++;}return d.get.call(this)},set(v){if(!controlWork.own){controlWork.touches++;controlWork.writes++;}return d.set.call(this,v)}})}`;
const READ = `(() => { controlWork.own++; try { const out = { host: {}, slots: {}, ran: {}, errors: globalThis.pageErrors, touches: controlWork.touches, reads: controlWork.reads, writes: controlWork.writes, scans:controlWork.scans, moves:controlWork.moves, focusReads:controlWork.focusReads, visits: document.body.turnWork?.controlVisits ?? globalThis.controlWork.visits ?? 0 };
  for (const n of document.querySelectorAll('[data-testid]')) { const id = n.dataset.testid;
    if (id.startsWith('slot-')) out.slots[id.slice(5)] = n.textContent;
    else if (id.startsWith('ran-')) out.ran[id.slice(4)] = n.textContent;
    else if (n.matches('input,select')) out.host[id] = n.type === 'checkbox' ? n.checked : n.value; }
  return out; } finally { controlWork.own--; } })()`;
async function drive(browser, server, q, development, ballast, walkModel, replyUrl = null) {
  let { source, buttons, reply } = contract(q, ballast, replyUrl), page = publish(source, development);
  if (page.refused && !ballast) { ballast = true; ({ source, buttons, reply } = contract(q, true, replyUrl)); page = publish(source, development); }
  if (page.refused) return { refused: page.refused };
  server.resetReplies?.();
  // A page that ships no script has nothing to activate.
  const start = page.html.lastIndexOf('<script>');
  const cold = start < 0 ? page.html : page.html.slice(0, start);
  const rest = start < 0 ? '' : page.html.slice(start + '<script>'.length);
  let [script, tail = ''] = rest.split('</script>');
  if (scanSeed && workCases.includes(q))
    script = once(script, 'function turn(body){', "function turn(body){r.querySelectorAll('input,select');");
  if (workSeed && workCases.includes(q)) {
    script = once(script, 'function turn(body){', "function turn(body){for(const n of r.querySelectorAll('input'))void n.value;");
  }
  if (tokenSeed && q.id === 'end-token') script = once(script, '&&n._edit===edit', '');
  const derivedSeed = !development && !ballast && q.id === 'turn-derived-draft' && process.argv.includes('--seed-control-derived');
  if (derivedSeed) script = once(script, 'if(n1.model!==next)', 'if(true)');
  const placementSeed = !ballast && q.id.startsWith('work-removal-') && process.argv.includes('--seed-control-placement');
  if (placementSeed) {
    const cached = 'if(node&&node._row===row){if(node===cursor';
    script = once(script, cached + '||!fresh&&node.contains(focus===undefined?focus=document.activeElement:focus)', cached);
  }
  // The page activates itself as it loads unless the sequence acts before activation.
  const self = q.events[0]?.[0] === 'activate';
  const seed = ballast && controlSeeds.find(([flag, id]) => id === q.id && process.argv.includes(flag));
  if (seed) script = once(script, seed[2], seed[3]);
  const seeded = seed || derivedSeed || placementSeed || (workSeed || scanSeed) && workCases.includes(q) || tokenSeed && q.id === 'end-token';
  server.html = self ? seeded ? cold + '<script>' + script + '</script>' + tail : page.html : cold + tail;
  const { targetId, sessionId } = await browser.page(), send = (m, p = {}) => browser.cdp.send(m, p, sessionId);
  const evaluate = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw Error(r.exceptionDetails.exception?.description ?? JSON.stringify(r.exceptionDetails));
    return r.result.value;
  };
  // `e` is the driver looking or setting up; `act` is an act whose listeners are the page's work.
  const e = (expression) => evaluate(`(() => { globalThis.controlWork && controlWork.own++; try { return (0, eval)(${JSON.stringify(expression)}); } finally { globalThis.controlWork && controlWork.own--; } })()`);
  const act = evaluate, own = (code) => `controlWork.own++; try { ${code} } finally { controlWork.own--; }`;
  const usable = (name) => e(`(() => { const n = ${el(name)}; return !!n && !n.disabled; })()`);
  const el = (name) => `document.querySelector('[data-testid="${name}"]')`;
  const kindOf = (name) => q.world.controls[name].kind ?? 'text';
  const key = async (k, code, n) => { for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', { type, key: k, code, windowsVirtualKeyCode: n }); };
  const at = (name, value) => { const c = q.world.controls[name]; return e(`(() => { const b = ${el(name)}.getBoundingClientRect(); return { x: b.x + 8 + (b.width - 16) * ${(value - c.min) / ((name in limits ? limits[name] : c.max) - c.min)}, y: b.y + b.height / 2 }; })()`); };
  const set = (name, value) => (kindOf(name) === 'checkbox' ? `n.checked = ${value}` : `n.value = ${JSON.stringify(String(value))}`);
  const fire = (name, value, events) => act(`(() => { const n = ${el(name)}; ${own(value === undefined ? '' : set(name, value))}
    ${events.map((t) => `n.dispatchEvent(new ${t === 'input' ? 'InputEvent' : 'Event'}('${t}', { bubbles: true }));`).join('')} })()`);
  const limits = {}, composing = {}, touch = q.events.some((x) => x[0] === 'cancel');
  const loaded = async () => { for (let i = 0; i < 400 && !(await e("document.readyState==='complete'").catch(() => false)); i++) await new Promise((r) => setTimeout(r, 10)); };
  const mouse = async (type, name, value) => send('Input.dispatchMouseEvent', { type, ...(last = value === undefined ? last : await at(name, value)), button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1 });
  let last = null;
  let typing = 'lands', previous = { touches: 0, reads: 0, writes: 0, visits: 0, scans: 0, moves: 0, focusReads: 0 };
  let started;
  const steps = [];
  // The page's text as the world's values.
  const read = (seen) => {
    const host = {}, slots = {}, ran = {};
    for (const [name, v] of Object.entries(seen.host)) if (q.world.controls[name]) host[name] = kindOf(name) === 'range' ? Number(v) : v;
    for (const [name, v] of Object.entries(seen.slots)) { const t = typeof q.world.slots[name]; slots[name] = t === 'boolean' ? v === 'true' : t === 'number' ? Number(v) : v; }
    for (const [id, v] of Object.entries(seen.ran)) {
      const [, name, event, what] = id.match(/^(.*)_([a-z]+)_([nv])$/), k = kindOf(name);
      (ran[`${name}.${event}`] ??= {})[what] = what === 'n' ? Number(v) : k === 'checkbox' ? v === 'true' : k === 'range' ? Number(v) : v;
    }
    for (const [id, r] of Object.entries(ran)) if (!r.n) delete ran[id]; // A handler that has not run has no payload.
    return { ...seen, host, slots, ran };
  };
  // After each event the page settles and is read.
  const settle = async () => {
    await evaluate('new Promise((done) => setTimeout(done, 5))');
    const now = read(await evaluate(READ));
    const counts = Object.fromEntries(Object.keys(previous).map((key) => [key, now[key] - previous[key]]));
    steps.push({ ...now, ...counts, ms: performance.now() - started, ...(tracing ? { events: await evaluate('pageEvents.splice(0)') } : {}) });
    for (const key of Object.keys(previous)) previous[key] = now[key];
  };
  try {
    await send('Page.enable');
    await send('Page.addScriptToEvaluateOnNewDocument', { source: `${PROBE}
      if(${tracing})for(const t of ['beforeinput','input','change','compositionstart','compositionend','focusout','pointercancel','touchcancel','reset','click'])
        addEventListener(t,e=>{controlWork.own++;try{pageEvents.push(t+' '+(e.target.dataset?.testid??'')+' '+JSON.stringify(e.target.type==='checkbox'?e.target.checked:e.target.value))}finally{controlWork.own--}},true);` });
    if (touch) await send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 1 });
    await send('Page.navigate', { url: server.url.href });
    await loaded();
    if (process.argv.includes('--seed') && q.id === 'own-accepted' && !development && !ballast) {
      await act(`${el('t')}.addEventListener('beforeinput', e => e.preventDefault())`);
    }
    let replyIdx = 0;
    for (const event of q.events) {
      started = performance.now();
      const [kind, name, a, b] = event;
      if (reply && kind === 'reply') {
        if (replyIdx > 0) await act(`document.querySelector('[data-testid="reply-next"]').click()`);
        await server.releaseReply(replyIdx, { seq: replyIdx + 1, value: name[reply.slot] });
        replyIdx++;
        await evaluate('new Promise((done) => setTimeout(done, 25))');
      } else if (buttons.has(JSON.stringify(event))) {
        if (kind === 'bounds') limits[name] = a.max;
        await act(`document.querySelector('[data-testid=${buttons.get(JSON.stringify(event))}]').click()`);
      } else if (kind === 'activate') { if (!self) await act(`(() => { const s = document.createElement('script'); s.textContent = ${JSON.stringify(script)}; document.body.appendChild(s); })()`); }
      else if (kind === 'focus') await act(`${el(name)}?.focus()`);
      else if (kind === 'blur') await act(`${el(name)}?.blur()`);
      else if (['type', 'paste', 'undo', 'redo', 'spellcheck', 'speech', 'datalist'].includes(kind)) {
        // Finish a marked range before selecting the whole field for an ordinary edit.
        if (composing[name] && await e(`compositionTarget===${el(name)} && document.activeElement===compositionTarget`)) {
          await send('Input.insertText', { text: composing[name] });
          composing[name] = null;
        }
        if (!(await e(`document.activeElement === ${el(name)} && (${el(name)}.select(), true)`))) { await settle(); continue; }
        await e("globalThis.typingCancelled = false; addEventListener('beforeinput', (b) => { globalThis.typingCancelled = b.defaultPrevented; }, { once: true })");
        if (a === '') await key('Backspace', 'Backspace', 8); else await send('Input.insertText', { text: a });
        // A page that cancels the browser's insertion is recorded, and the edit is then made as a script's.
        if (await e('globalThis.typingCancelled')) { typing = 'cancelled'; await fire(name, a, ['input']); }
      } else if (kind === 'synthetic') { if (await e(`!!${el(name)}`)) await fire(name, a, ['input']); }
      else if (kind === 'drop' || kind === 'fill') { if (await usable(name)) await fire(name, a, ['input']); }
      else if (kind === 'autofill') { if (await usable(name)) await fire(name, a, ['input', 'change']); }
      else if (kind === 'silent' || kind === 'restore') await e(`(() => { const n = ${el(name)}; if (n) ${set(name, a)}; })()`);
      else if (kind === 'key') { if (await e(`document.activeElement === ${el(name)}`)) await key('Shift', 'ShiftLeft', 16); }
      else if (kind === 'click') {
        if (a === 'stopped') {
          await e(`{const n=${el(name)};n.parentElement.addEventListener('input',e=>e.stopPropagation(),{once:true});n.focus();}`);
          await key(' ', 'Space', 32);
        } else await act(`${el(name)}?.click()`);
      }
      else if (kind === 'pick') { if (await usable(name) && String(await e(`${el(name)}.value`)) !== String(a)) await fire(name, a, ['input', 'change']); }
      else if (kind === 'offer') {
        // The platform reverts an offered choice on Escape; the fixture's select is closed, so the driver does it.
        await e(`(() => { const n = ${el(name)}, before = n.value; n.focus(); n.addEventListener('keydown', (k) => { if (k.key === 'Escape') n.value = before; }, { once: true }); })()`);
        await fire(name, a, ['input']);
      } else if (kind === 'escape') await key('Escape', 'Escape', 27);
      else if (kind === 'change') await fire(name, undefined, ['change']);
      else if ((kind === 'down' || kind === 'move') && !(await usable(name))) { await settle(); continue; }
      else if (kind === 'down' || kind === 'move') {
        await e(`(() => { const n = ${el(name)}, offer = e => { if(e.target!==n)return; document.removeEventListener('input',offer,true);globalThis.offered=n.value; }; document.addEventListener('input',offer,true);globalThis.offered=null; })()`);
        // A mouse drag; a sequence that cancels its drag uses a touch, which the platform can cancel.
        const from = Number(await e(`${el(name)}.value`));
        if (touch) {
          if (kind === 'down') await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [await at(name, from)] });
          await send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [await at(name, a)] });
        } else {
          if (kind === 'down') { if (last) await mouse('mouseReleased'); await mouse('mousePressed', name, from); } // One pointer: an earlier press the page ended is released.
          await mouse('mouseMoved', name, a);
        }
        const offered = await e('globalThis.offered');
        if (from !== a && (offered === null || Number(offered) !== a) && !(walkModel && offered === null && !q.world.controls[name].on?.input && !q.world.controls[name].on?.change)) {
          // A walk may reach a browser whose pointer or control has already diverged.
          if (walkModel && against(q, walkModel, { steps, typing }, steps.length).miss) break;
          throw Error(`the drag offered ${offered}, not ${a}`);
        }
      } else if (kind === 'task' && q.id === 'end-token') await act('queuedCancel.forEach(run=>run())');
      else if (kind === 'up') { if (touch) await send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }); else if (last) { await mouse('mouseReleased'); last = null; } }
      else if (kind === 'cancel') {
        if (q.id === 'end-token') await act(`{
          const later = window.setTimeout;
          window.queuedCancel = [];
          window.setTimeout = (run, delay, ...args) => delay === 0 ? queuedCancel.push(run) : later(run, delay, ...args);
        }`);
        await send('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
      }
      else if (kind === 'compose') {
        if (!(await e(`document.activeElement === ${el(name)}`))) { await settle(); continue; }
        if (!composing[name]) await e(`(() => { const n = ${el(name)}, i = ${b ? `n.value.indexOf(${JSON.stringify(b)})` : 'n.value.length'}; n.setSelectionRange(i, i + ${b ? b.length : 0}); })()`);
        composing[name] = a;
        await send('Input.imeSetComposition', { text: a, selectionStart: a.length, selectionEnd: a.length });
      } else if (kind === 'commit') { if (composing[name]) await send('Input.insertText', { text: composing[name] }); composing[name] = null; }
      else if (kind === 'abandon') { if (composing[name]) await send('Input.imeSetComposition', { text: '', selectionStart: 0, selectionEnd: 0 }); composing[name] = null; }
      else if (kind === 'reset') await act(`(() => { const f = document.getElementById('model-form') ?? document.createElement('form'); f.id = 'model-form'; document.body.append(f);
        for (const id of ${JSON.stringify(Object.entries(q.world.controls).filter(([, c]) => c.form === name).map(([id]) => id))}) document.querySelector('[data-testid="' + id + '"]')?.setAttribute('form', f.id); f.reset(); })()`);
      else if (kind === 'freeze' || kind === 'thaw') await act(`dispatchEvent(new PageTransitionEvent('${kind === 'freeze' ? 'pagehide' : 'pageshow'}', { persisted: true }))`);
      else if (kind === 'windowblur') {
        // The window is minimized, which takes its focus, and then put back.
        const { windowId } = await browser.cdp.send('Browser.getWindowForTarget', { targetId });
        await browser.cdp.send('Browser.setWindowBounds', { windowId, bounds: { windowState: 'minimized' } });
        await new Promise((r) => setTimeout(r, 150));
        await browser.cdp.send('Browser.setWindowBounds', { windowId, bounds: { windowState: 'normal' } });
        await act('document.activeElement?.blur?.()'); // The model's focus left with the window.
        if (last && !touch) await mouse('mouseReleased'); // The browser released the thumb; the protocol's pointer follows.
        last = null;
      } else if (kind === 'return') {
        // A real return through history: the browser makes the document again and restores its controls.
        const document = await e('performance.timeOrigin');
        await send('Page.navigate', { url: server.url.href + 'other' });
        await new Promise((r) => setTimeout(r, 150));
        const h = await send('Page.getNavigationHistory');
        await send('Page.navigateToHistoryEntry', { entryId: h.entries[h.currentIndex - 1].id });
        await new Promise((r) => setTimeout(r, 200));
        await loaded();
        if (await e('performance.timeOrigin') === document) throw Error('the history return kept the old document');
        for (const key of Object.keys(previous)) previous[key] = 0;
      }
      else if (kind !== 'task') throw Error('no driven form of ' + kind);
      await settle();
    }
    const seen = steps.at(-1) ?? read(await evaluate(READ));
    return { host: seen.host, slots: seen.slots, typing, writer: writers(script), ballast, errors: seen.errors, steps };
  } catch (error) { return { error: error.message.split('\n')[0] }; } finally { await browser.cdp.send('Target.closeTarget', { targetId }); }
}

// The four pages a sequence is published as: alone and beside a handled checkbox, in each build.
const PAGES = [['release', false, false], ['development', true, false], ['besideRelease', false, true], ['besideDevelopment', true, true]];

// What the sequence states for the published runtime on a page: the model's values, with the
// keys `main` names replaced. `main.beside` speaks for both builds beside a checkbox.
const pick = (o) => ({ host: { ...(o.host ?? {}) }, slots: { ...(o.slots ?? {}) } });
function statement(q, page, hooks) {
  if (q.main === 'same') return 'same';
  if (hooks && q.main.hooks !== undefined) return q.main.hooks;
  const keyed = ['release', 'development', 'beside'].some((k) => k in q.main);
  return !keyed ? q.main : q.main[page.startsWith('beside') ? 'beside' : page] ?? {};
}
export function stated(q, page, model, hooks) {
  const out = pick(model);
  const m = statement(q, page, hooks);
  if (m === 'same') return out;
  Object.assign(out.host, m.host ?? {});
  Object.assign(out.slots, m.slots ?? {});
  if (m.typing) out.typing = m.typing;
  return out;
}

// The first event after which the page is not the model, as text, or null. Values, then each
// handler's accepted turns and last payload; and where the sequence states that its last event
// costs no read and no write, that the page touched no control during it.
const TURNS = ['turn', 'timer', 'reply', 'route', 'other'];
export function against(q, model, seen, through = q.events.length) {
  let quiet = 0, touched = 0;
  for (let i = 0; i < through; i++) {
    const m = model.steps[i], p = seen.steps[i], at = `after ${i + 1} ${JSON.stringify(q.events[i])}: `;
    if (!p) return { miss: at + 'the page was not read' };
    if (p.errors.length) return { miss: at + p.errors[0] };
    if (TURNS.includes(q.events[i][0]) && m.touches === 0) { if (p.touches || p.scans) touched++; else quiet++; }
    if (q.events[i + 1]?.[0] === 'task') continue; // The page's queued write may have run already.
    const extra = Object.keys(p.host).find((k) => !(k in m.host));
    const ids = [...new Set([...Object.keys(m.ran), ...Object.keys(p.ran)])];
    const ran = ids.find((id) => m.ran[id]?.n !== p.ran[id]?.n || (m.ran[id] && 'v' in m.ran[id] && m.ran[id].v !== p.ran[id].v));
    const miss = unmet({ host: m.host, slots: m.slots }, p) ?? (extra ? `the page shows ${extra}, which the model has removed` : null)
      ?? (ran ? `${ran} ran ${JSON.stringify(p.ran[ran] ?? { n: 0 })}, the model ${JSON.stringify(m.ran[ran] ?? { n: 0 })}` : null);
    if (miss) return { miss: at + miss, quiet, touched };
  }
  const last = seen.steps.at(-1), work = q.model.work;
  const excess = work?.reads === 0 && work.writes === 0 &&
    (last.touches || last.scans || Math.max(0, last.visits - (work.visits ?? 0)));
  return { miss: seen.typing === 'cancelled' ? 'the page cancels typing' : excess ? `the last event exceeded the control work bound by ${excess}` : null, quiet, touched };
}

if (import.meta.main) {
  const start = performance.now(), only = process.env.EXACT_CONTROL_ONLY?.split(',');
  const words = process.env.EXACT_CONTROL_RULE, rule = words ? rules(Object.fromEntries(words.split(',').map((w) => w.split('=')))) : RULE;
  // The driver introduces its own form association. Its native reset changes
  // the browser's defaults without offering a turn to the published app.
  const walkRule = words ? rule : rules({ reset: 'leave' });
  if (words && !candidate) throw Error('another answer to a decision is compared with a candidate only');
  const replyWaiters = [], replyValues = [];
  let replyServed = 0;
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch: (r) => {
      const path = new URL(r.url).pathname;
      if (path === '/other') return new Response('<!doctype html><title>other</title>', { headers: { 'content-type': 'text/html' } });
      if (path === '/control-reply') {
        const index = replyServed++;
        const payload = replyValues[index];
        if (payload) return Response.json(payload);
        return new Promise((resolve) => { replyWaiters[index] = (v) => resolve(Response.json(v)); });
      }
      return new Response(server.html, { headers: { 'content-type': 'text/html' } });
    },
  });
  server.resetReplies = () => {
    for (const w of replyWaiters.splice(0)) w?.({ seq: 0, value: '' });
    replyValues.length = 0;
    replyServed = 0;
  };
  server.releaseReply = async (index, payload) => {
    for (let i = 0; i < 200 && !replyWaiters[index]; i++) await new Promise((r) => setTimeout(r, 5));
    if (replyWaiters[index]) { const sendReply = replyWaiters[index]; replyWaiters[index] = null; sendReply(payload); }
    else replyValues[index] = payload;
  };
  const replyUrl = `${server.url.origin}/control-reply`;
  const ratchet = join(here, 'agree.json'), listed = new Set(existsSync(ratchet) ? JSON.parse(readFileSync(ratchet, 'utf8')).pairs : []);
  const record = [], failures = [], agreeing = [], driven = [];
  let ran = 0, skipped = 0, cancelled = 0, pages = 0, emulated = 0, quiet = 0, touched = 0, walkPairs = 0, walkAgree = 0;
  let browser, bodyError;
  try {
    const walks = resourceReplies ? [] : only && !only.includes('walks')
      ? only.filter(id => /^walk-\d+$/.test(id)).map(id => pageWalk(Number(id.slice(5))))
      : Array.from({ length: walkCount }, (_, seed) => pageWalk(seed));
    browser = await cdpBrowser({ args: ['--disable-back-forward-cache'] });
    const queue = resourceReplies
      ? sequences.filter((q) => !q.emitted && replySpec(q))
      : [...sequences, ...(sliceTwo ? [inputOnly] : []), ...walks];
    for (const q of queue) {
      const walk = q.id.startsWith('walk-');
      if (only && !only.includes(q.id) && !(walk && only.includes('walks'))) continue;
      const work = sliceTwo && workCases.includes(q);
      const extra = sliceTwo && extraCases.includes(q.id);
      if (typeof q.emitted === 'string' && !work && !extra) { skipped++; record.push({ id: q.id, skipped: q.emitted }); continue; }
      const model = outcome(q, walk ? walkRule : rule, rule === RULE);
      const row = { id: q.id, name: q.name, model: pick(model), events: q.events };
      if (!walk) { ran++; if (q.events.some(([kind]) => EMULATED.includes(kind))) { emulated++; row.emulated = true; } }
      for (const [page, development, ballast] of resourceReplies || walk ? PAGES.slice(0, 2) : work || extra ? PAGES.slice(2) : PAGES) {
        const seen = await drive(browser, server, q, development, q === inputOnly ? 'select' : ballast, walk ? model : undefined, resourceReplies ? replyUrl : null);
        row[page] = seen;
        pages++;
        if (seen.refused || seen.error || seen.errors?.length) { failures.push({ id: q.id, page, problem: seen.refused ?? seen.error ?? seen.errors[0] }); continue; }
        const hooks = seen.writer.split('+').includes('hooks');
        const pageModel = q.legacy && !hooks ? outcome(q, rules({...rule,...q.legacy}), false) : model;
        const verdict = against(q, pageModel, seen), pair = `${q.id}@${page}`;
        row[page].model = verdict.miss ?? 'agrees';
        if (work || q.id.startsWith('work-derived-')) {
          const { reads, writes, visits, scans, ms } = seen.steps.at(-1);
          console.info('CONTROL_WORK ' + JSON.stringify({ id: q.id, page, reads, writes, visits, scans, ms }));
        }
        if (q.id.startsWith('work-derived-') && page === 'release' && !seen.writer.split('+').includes('direct')) {
          failures.push({ id: q.id, page, problem: 'the retained-control fixture must select the direct writer' });
        }
        if (q.id.startsWith('work-removal-')) {
          const {moves, focusReads, ms} = seen.steps[q.events.findIndex(([event]) => event === 'remove')];
          console.info('CONTROL_WORK ' + JSON.stringify({ id: q.id, page, moves, focusReads, ms }));
          if (moves !== 0) failures.push({ id: q.id, page, problem: `a sibling removal moved ${moves} retained nodes` });
          if (focusReads > 1) failures.push({ id: q.id, page, problem: `a sibling removal read focus ${focusReads} times` });
        }
        quiet += verdict.quiet ?? 0; touched += verdict.touched ?? 0;
        driven.push(pair);
        if (!verdict.miss) agreeing.push(pair);
        if (walk) { walkPairs++; if (!verdict.miss) walkAgree++; continue; }
        if (sliceTwo && ballast && (work || sliceCases.test(q.id) && !q.id.startsWith('end-reset'))) {
          if (verdict.miss) failures.push({ id: q.id, page, problem: verdict.miss });
          continue;
        }
        if (seen.typing === 'cancelled') cancelled++;
        if (candidate) continue;
        const expected = stated(q, page, pageModel, hooks);
        const miss = unmet(pick(expected), seen) ?? (seen.typing !== (expected.typing ?? 'lands') ? `typing is ${seen.typing}` : null);
        if (miss) failures.push({ id: q.id, page, problem: `the published page: ${miss}` });
        else if (statement(q, page, hooks) === 'same' && verdict.miss) failures.push({ id: q.id, page, problem: `the sequence says the published page is the model: ${verdict.miss}` });
      }
      if (!candidate && !walk && !sliceTwo && !resourceReplies && q.main !== 'same' && PAGES.every(([page]) => row[page].model === 'agrees')) failures.push({ id: q.id, page: 'every page', problem: 'the sequence states a difference and every page agrees with the model at every event' });
      record.push(row);
    }
  } catch (error) {
    bodyError = error;
    throw error;
  } finally {
    try {
      await browser?.close();
      await closeSharedCdpBrowsers();
    } catch (cleanupError) {
      if (bodyError) retainCleanupError(bodyError, cleanupError);
      else throw cleanupError;
    } finally {
      server.stop(true);
    }
  }
  if (process.env.EXACT_CONTROL_RECORD) writeFileSync(process.env.EXACT_CONTROL_RECORD, JSON.stringify(record, null, 1));
  for (const row of record) {
    if (row.skipped) continue;
    const pagesOf = PAGES.filter(([p]) => row[p]);
    const show = (p) => (row[p].refused ? 'not published' : row[p].error ? 'error: ' + row[p].error : row[p].model);
    if (pagesOf.some(([p]) => show(p) !== 'agrees')) console.info([row.id + (row.emulated ? ' (emulated)' : ''), ...pagesOf.map(([p]) => `  ${p.padEnd(18)}${(row[p].writer ?? '').padEnd(14)}${show(p)}`)].join('\n'));
  }
  // The ratchet: a listed pair that was driven must still agree, and the list only grows.
  const lost = driven.filter((pair) => listed.has(pair) && !agreeing.includes(pair)), gained = agreeing.filter((pair) => !listed.has(pair));
  if (!candidate && rule === RULE) for (const pair of lost) failures.push({ id: pair, page: 'ratchet', problem: 'the pair agreed with the model and no longer does' });
  if (process.env.EXACT_CONTROL_RATCHET === 'write' && !candidate && rule === RULE) {
    writeFileSync(ratchet, JSON.stringify({ pairs: [...new Set([...listed, ...agreeing])].sort() }, null, 1) + '\n');
  } else if (gained.length && !candidate) console.info(`${gained.length} pairs newly agree; EXACT_CONTROL_RATCHET=write records them`);
  for (const f of failures) console.error(`FAIL ${f.id} [${f.page}]: ${f.problem}`);
  console.info(JSON.stringify({
    subject: candidate ? 'candidate' : 'main', sequences: ran, emulated, skipped, pages, pairs: driven.length - walkPairs, agree: agreeing.length - walkAgree,
    walks: `${walkAgree}/${walkPairs}`, ratchet: { listed: listed.size, kept: driven.filter((pair) => listed.has(pair)).length - lost.length, lost: lost.length, gained: gained.length },
    unrelatedTurns: { quiet, touched }, typingCancelled: cancelled, failures: failures.length, ms: Math.round(performance.now() - start),
  }));
  process.exit(failures.length ? 1 : 0);
}
