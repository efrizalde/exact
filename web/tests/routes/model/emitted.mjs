// The emitted route session beside its model: `bun web/tests/routes/model/emitted.mjs`.
//
// A fixture app is published for a routes table, in development so the page offers its route
// hook, and its script runs over an in-memory session history. After every event the address, the
// entries, the live router, and each entry's recorded router and kept values are compared with the
// model under TODAY's rules. A dedicated sequence reads the departing entry's focus fields in each form.
// The route check crate publishes all fixtures before the comparison runs.
import assert from 'node:assert/strict';
import vm from 'node:vm';
import { isDeepStrictEqual } from 'node:util';
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { RouteNode, routeCSS, routeMedia } from '../../routes-hostless.mjs';
import { world, apply, run, see, topOf, TODAY, RULE, SAME, GO, FORM, SCALAR_SCHEMA } from './session.mjs';
import { once } from '../../support/differential.mjs';
import { checkedSource, routeSource } from '../../support/route-scripts.mjs';
import { privateDraft, sequences, fragmentOpens, SHOP, TABS, WORDS, TRIPS, AWAY, redoScalar, redoDraft, savedDraft, savedDraftEvents, forwardJumpEvents, draftRepublication, identicalDraft, passwordDraft, legacyDeparture, legacyStamp, legacyValue } from './sequences.mjs';
import { delivery, deliveryFixtures } from './delivery.mjs';

const here = import.meta.dirname, repo = resolve(here, '../../../..');
const ROWS = [['home', '/'], ['other', '/other'], ['a', '/a', 'home'], ['b', '/b', 'home'], ['more', '/a/more', 'a']];
const SCALAR = ROWS.filter((r) => r[0] !== 'other');
const tripSchema = { ...SCALAR_SCHEMA, trip: 'live' };
const wrongTripSchema = { ...SCALAR_SCHEMA, trip: 'wrong-tab' };
const tripMoves = new Map(TRIPS.filter(([op]) => !['link', 'reload', 'traverse'].includes(op))
  .map((event, i) => [JSON.stringify(event), 'trip' + i]));


const awaiting = {
  "swallowed receipt": [
    23,
    "adverse schedule agrees with the route model",
    null
  ],
  "dropped request": [
    24,
    "adverse schedule agrees with the route model",
    null
  ],
  "identical receipt restores once": [
    25,
    "Expected values to be strictly deep-equal:",
    null
  ],
  "receipt before an intermediate refusal": [
    27,
    "adverse schedule agrees with the route model",
    null
  ],
  "throwing fallback": [
    28,
    "adverse schedule agrees with the route model",
    null
  ],
  "a requested Back the browser refuses rewrites the current entry": [
    29,
    [
      "back",
      null,
      "reject"
    ],
    2
  ],
  "refusing the follow-up Back rewrites the intermediate entry": [
    30,
    [
      "reject"
    ],
    6
  ]
};
// First Forward at which URL resolution differs from redoing the entry.
const redoWitnesses = {
  "forward to a pushed visit stays above the leaf it was pushed from": 3,
  "replaying tab returns shows one visit of a screen, not one per entry": 23,
  "forward to a link that returned to a screen returns to it again": 5,
  "forward to an entry an app Back rewrote adds no visit": 7,
  "a second step forward, to a second visit of an address, keeps the step between": 5,
  "forward to a second visit of another tab's address stays in its tab, above the step": 5,
  "each of three pushes keeps its id through Back, Back, Forward, Forward": 6,
  "pushes keep their ids after their tab is deselected and reselected": 8,
  "a document started on a later entry redoes older visits below its counter": 6,
  "Forward after reload redoes the push in the new document": 5,
  "a start in a mixed history leaves the foreign counter out of its scope": 43,
  "Forward to an entry whose visit was replaced to the address beneath it returns that visit, above the one beneath": 6,
  "two steps back and two forward keep the leaf a push was made above": 5,
  "a jump onto a push entry whose address a replaced visit now has: redo loses a screen from app Back": 3,
  "typing after Forward to a second visit of an address is kept only where Forward returned to the first": 5,
  "scalar: two entries of one visit agree on its newest values across a new document": 7,
  "a different toolbar arrival forgets a dropped request": 5,
  "scalar: a turn made while a requested Back is awaited leaves the departing entry its values": 10,
  "expanded: Forward recreates a retired visit with its recorded slot": 4,
  "Forward to a recreated visit moves only that visit's own keys": 5,
  "Forward to a recreated visit returns focus inside the new visit": 5,
};
const comparable = sequences.filter(([, , events]) => !events.some(([kind]) => kind === 'edit'));
const fixtureSchema = (form, schema, options) => schema ??
  (form === 'expanded' && Object.hasOwn(options.ownInitial ?? {}, 'draft') ? redoDraft : SCALAR_SCHEMA);
const scalarWitnesses = sequences.filter((row) => row[5]);
const actionKey = ([kind, a, b]) => kind === 'set' ? kind + ':' + a + ':' + b : kind + ':' + a;
const scalarActions = new Map([...scalarWitnesses.map(([, , events]) => events), privateDraft.events].flatMap((events) => events
  .filter(([kind]) => ['push', 'go', 'set'].includes(kind))
  .map((event) => {
    const [kind, a, b] = event;
    return [actionKey(event), kind === 'set' ? a + ' = ' + JSON.stringify(b) : `nav = ${kind}(nav, ${JSON.stringify(a)})`];
  })));
const scalarButtons = [...scalarActions.keys()];
const scalarWitnessSchema = {...SCALAR_SCHEMA, scalarWitness:true};
const sensitiveDraft = {...redoDraft, privateDraft:true};
const fixtures = new Map();
function fixture(rows, form, schema = SCALAR_SCHEMA, scroll = false) {
  const key = JSON.stringify([rows, form, schema, scroll]);
  if (!fixtures.has(key)) fixtures.set(key, { rows, form, schema, scroll, id: schema.scalarWitness ? 'scalar-witness' : schema.journey === 'scalar' ? 'scalar-route' : schema.trip ? 'trip-' + schema.trip : schema.journey === 'draft' ? 'kept-' + fixtures.size : rows.length === 1 ? 'one-route-' + fixtures.size : String(fixtures.size) });
  return fixtures.get(key);
}
for (const [, options, events] of comparable.filter(sequence => !fragmentOpens.includes(sequence))) {
  const {routes, form = 'expanded', schema} = options;
  fixture(routes, form, fixtureSchema(form, schema, options));
  for (const [kind, rows, published] of events) if (kind === 'publish') fixture(rows, form, published);
}
fixture(ROWS, 'expanded');
for (const schema of [tripSchema, wrongTripSchema]) fixture(WORDS, 'expanded', schema);
fixture(SCALAR, 'scalar');
fixture(SHOP, 'scalar', scalarWitnessSchema);
fixture(SHOP, 'expanded', savedDraft);
fixture(SHOP, 'expanded', sensitiveDraft);
fixture(SHOP, 'expanded', redoDraft);
fixture(SHOP, 'expanded', passwordDraft);
const SINGLE = [['home', '/']];
fixture(SINGLE, 'scalar');
fixture(TABS, 'expanded', undefined, true);
for (const [, options] of fragmentOpens) fixture(options.routes, 'expanded', options.schema);

// ---- A fixture for a table. The expanded form selects tabs and Back; the scalar form has neither.
export function contract(rows, form, schema, scroll) {
  const lines = ['routes nav:'];
  const under = (parent, depth) => {
    for (const [name, pattern, p = null] of rows) {
      if (p !== parent) continue;
      const hasChildren = rows.some(([, , parent]) => parent === name);
      lines.push(`${'  '.repeat(depth)}${parent === null ? 'tab ' : ''}${name} "${pattern}"${hasChildren ? ':' : ''}`);
      under(name, depth + 1);
    }
  };
  under(null, 1);
  const expanded = form !== 'scalar';
  const initialize = {number:'0',string:'""'};
  const {journey, trip, savedJourney} = schema;
  const oneAddress = rows.length === 1;
  const savedActions = savedJourney ? [
    ['saveRoot','savedRoot = nav'], ['saveA','savedA = nav'],
    ['savedPushB','nav = push(savedRoot, "/b")'], ['restoreA','nav = savedA'],
  ] : [];
  const actions = schema.scalarWitness ? [...scalarActions.values()] : [];
  const moves = { pushA: ['push', '/a'], pushB: ['push', '/b'],
    ...(journey === 'scalar' && { pushX: ['push', '/x'], pushC: ['push', '/c'],
      toA: ['go', '/a'], toRoot: ['go', '/'] }) };
  for (const [name, [, path]] of Object.entries(moves))
    if (!rows.some(([, url]) => url === path)) delete moves[name];
  const excluded = (schema.exclusions ?? []).map(i => schema.roots[i][0]);
  return [...lines, '', 'component Fixture:',
    ...schema.roots.map(([name,type]) => `  state ${name} = ${initialize[type]}`),
    ...(savedJourney ? ['  state savedRoot = nav', '  state savedA = nav'] : []),
    ...savedActions.flatMap(([name,body]) => [`  action ${name}:`, `    ${body}`]),
    ...(actions.length ? ['  state secret = ""', '  action editSecret(value: string):', '    secret = value'] : []),
    ...actions.flatMap((body, i) => [`  action witness${i}:`, '    ' + body]),
    ...excluded.flatMap(name => [`  action edit_${name}(value: string):`, `    ${name} = value`]),
    ...(expanded ? ['  action pick(name: string):', '    nav = select(nav, name)'] : []),
    ...(oneAddress ? ['  action sameAddress:', '    nav = push(nav, "/")'] : []),
    '  action bump:', '    count = count + 1', '  action idle:', '    count = count',
    ...(journey ? Object.entries(moves).flatMap(([name, [op, url]]) =>
      [`  action ${name}:`, `    nav = ${op}(nav, "${url}")`]) : []),
    ...(journey === 'scalar' ? ['  action set17:', '    count = 17', '  action set42:', '    count = 42',
      '  action follow(url: string):', '    nav = go(nav, url)'] : []),
    ...(trip ? [...tripMoves].flatMap(([event, name]) => {
      const [op, arg] = JSON.parse(event);
      return [`  action ${name}:`, `    nav = ${op}(nav${arg === undefined ? '' : ', ' + JSON.stringify(arg)})`];
    }) : []),
    '  view:', (actions.length || oneAddress) ? '    main:' : journey === 'scalar' ? '    column navigationKey=`${top(nav).id}` navigate=follow:' : '    main navigationKey=`${top(nav).id}`:',
    ...(trip ? [
      `      text ${trip === 'wrong-tab' ? '"other"' : 'nav.tab'} testId="trip-selected"`,
      '      for visit in stack(nav) key=visit.id:',
      '        text visit.url testId="trip-visit"',
      ...[...tripMoves.values()].flatMap(name => [`      button press=${name} testId="${name}":`, `        text "${name}"`]),
    ] : []),
    ...(journey ? ['      text top(nav).url testId="route"', ...[
      ...Object.keys(moves), ...(journey === 'scalar' ? ['set17', 'set42'] : []),
    ].flatMap(name => [`      button press=${name} testId="${name}":`, `        text "${name}"`])] : []),
    ...savedActions.flatMap(([name]) => [`      button press=${name} testId="${name}":`, `        text "${name}"`]),
    ...(journey === 'scalar' ? ['      link href="/a" testId="linkA":', '        text "Open A"'] : []),
    ...(expanded ? ['      button appearance="none" press=pick("home") testId="tab-home":', '        text "Home"'] : []),
    ...(journey === 'draft' && rows.some(([name, , parent]) => name === 'other' && parent === undefined)
      ? ['      button press=pick("other") testId="tab-other":', '        text "Other"'] : []),
    '      button appearance="none" press=bump testId="bump":', '        text `${count}`', '      button press=idle testId="idle":', '        text "Idle"', '      h1 "Route"',
    ...(schema.query ?? []).map(key => `      text searchParam(top(nav), ${JSON.stringify(key)})`),
    ...(schema.sensitiveField ? ['      input type="password" aria-label="Password" testId="publication-password"'] : []),
    ...(actions.length ? ['      text secret testId="private-model"', '      text top(nav).url testId="route"',
      '      input type="password" value=secret input=editSecret aria-label="Password"'] : []),
    ...actions.flatMap((_, i) => [`      button press=witness${i} testId="witness${i}":`, '        text "Apply"']),
    ...schema.roots.slice(1).map(([name]) => `      text \`${'${'}${name}}\``),
    ...excluded.map(name => `      input type="password" value=${name} input=edit_${name} aria-label="Private draft"`),
    ...(scroll ? ['      column height=40 overflow-y="auto":', '        text "Scroll" height=80'] : []),
    ...(oneAddress ? ['      button press=sameAddress testId="same-address":', '        text "Same address"'] : []),
    '      link href="/" testId="link-home":', '        text "Home"',
    ...(expanded ? ['      for t in nav.tabs key=t.name:', '        for e in t.stack key=e.id:', '          column navigationKey=`${e.id}`:', '            text e.name'] : ['      text top(nav).name']),
    ...(journey === 'draft' ? [
      '            Draft()',
      'component Draft:',
      ...schema.own.map(([name]) => `  state ${name} = ${JSON.stringify(schema.ownInitial[name])}`),
      '  action edit(value: string):',
      '    draft = value',
      ...(schema.privateDraft ? [
        '  state secret = ""', '  state derived = ""',
        '  action editSecret(value: string):', '    secret = value',
        '  action deriveSecret:', '    derived = `copied ${secret}`',
      ] : []),
      '  view:',
      '    input value=draft input=edit aria-label="Draft" testId="draft"',
      ...(schema.privateDraft ? [
        '    input type="password" value=secret input=editSecret aria-label="Private" testId="own-password"',
        '    button press=deriveSecret testId="own-copy":', '      text derived',
      ] : []),
    ] : []), ''].join('\n');
}
function prepare(work, selection) {
  const manifest = readFileSync(join(here, '../history-app.json'));
  for (const { rows, form, schema, scroll, id } of selection === 'orders' ? [] : fixtures.values()) {
    const app = join(work, id);
    mkdirSync(app);
    writeFileSync(join(app, 'app.json'), manifest);
    writeFileSync(join(app, 'app.contract'), contract(rows, form, schema, scroll));
  }
  for (const [id, source] of Object.entries(deliveryFixtures)) {
    if ((selection === 'orders') !== id.startsWith('order-')) continue;
    const app = join(work, 'delivery-' + id);
    mkdirSync(app);
    writeFileSync(join(app, 'app.json'), manifest);
    writeFileSync(join(app, 'app.contract'), source);
  }
}

const sites = new Map();

// NavigationHistoryEntry.getState deserializes into the calling document.
// Use that realm's arrays, including empty slots in malformed test records.
export const recordReader = new vm.Script(`(function copy(value) {
  if (value === null || typeof value !== 'object') return value;
  if (Array.isArray(value)) {
    const result = new Array(value.length);
    value.forEach((v, i) => { result[i] = copy(v); });
    return result;
  }
  return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, copy(v)]));
})`);

export function withoutStampGuard(source) {
  return once(source, /else if\(routeTop\(\)\[2\]!==(?:routeAddress|\(0,\$c\.routeAddress\))\(\)\)return;/, '');
}

// One module registry per document. Preload and activation can request the
// same route while its first import is pending. A seed can affect the
// shared runtime, the route's own receipt handler or both.
function splitScript(out, html, launch) {
  const map = JSON.parse(html.match(/<script type="importmap">([^<]+)<\/script>/)[1]);
  const runtime = routeSource(out, html);
  const sources = new Map([[runtime.path, runtime.source]]);
  return (library, route) => ({runInContext(context) {
    const modules = new Map();
    async function load(path) {
      if (!sources.has(path)) {
        sources.set(path, checkedSource(out, {path, integrity: map.integrity[path], encoding: 'base64url'}));
      }
      const source = sources.get(path), mutate = path === runtime.path ? library : route;
      const module = new vm.SourceTextModule(mutate ? mutate(source) : source,
        {context, identifier: path, importModuleDynamically});
      await module.link(name => { throw Error('Unexpected static import ' + name); });
      await module.evaluate();
      return module.namespace;
    }
    function importModuleDynamically(name) {
      const prefix = Object.keys(map.imports).find(key => name.startsWith(key));
      if (!prefix) throw Error('Unmapped route module ' + name);
      const path = map.imports[prefix] + name.slice(prefix.length);
      if (!modules.has(path)) modules.set(path, load(path));
      return modules.get(path);
    }
    return new vm.Script(launch, {importModuleDynamically}).runInContext(context);
  }});
}

function publication(work, rows, form, schema, scroll, profile = 'site') {
  return site(join(work, fixture(rows, form, schema, scroll).id, profile));
}

export function site(out, prepareScript, variant = '') {
  const key = out + variant;
  if (!sites.has(key)) {
    const table = JSON.parse(readFileSync(join(out, 'routes.json'))), scripts = new Map(), compiled = new Map();
    const script = (path, mutate) => {
      const segments = path.split('/');
      const row = table.find((r) => !r.redirect && r.pattern.split('/').length === segments.length
        && r.pattern.split('/').every((p, i) => (p.startsWith(':') ? !!segments[i] : p === segments[i])));
      if (!row) throw Error('no published document at ' + path);
      if (!scripts.has(row.document)) {
        const html = readFileSync(join(out, row.document), 'utf8');
        const blocks = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map(match => match[1]);
        const activation = blocks.pop();
        if (!activation) throw Error('no activation in ' + row.document);
        if (html.includes('<script type="importmap">')) {
          if (prepareScript) throw Error('Expected inline script for ' + variant);
          scripts.set(row.document, {split: splitScript(out, html, activation)});
        } else {
          scripts.set(row.document, { prefix: blocks.join('\n') + '\n', activation: prepareScript ? prepareScript(activation) : activation });
        }
      }
      const { prefix, activation, split } = scripts.get(row.document);
      const library = typeof mutate === 'function' ? mutate : mutate?.library;
      const route = mutate?.route;
      if (split) return split(library, route);
      if (mutate) {
        const source = library ? library(activation) : activation;
        return new vm.Script(prefix + (route ? route(source) : source));
      }
      if (!compiled.has(row.document)) compiled.set(row.document, new vm.Script(prefix + activation));
      return compiled.get(row.document);
    };
    sites.set(key, { script });
  }
  return sites.get(key);
}

export class Pane extends RouteNode {
  get isConnected() { return true; }
  appendChild(child) {
    this.insertBefore(child, null);
    return child;
  }
  removeEventListener(type, listener) {
    if (this['on' + type] === listener) delete this['on' + type];
  }
  closest() { for (let n = this; n; n = n.parentElement) if (n.inert || n.getAttribute('inert') !== null || n.getAttribute('hidden') !== null) return n; return null; }
  getClientRects() { return this.closest() ? [] : [{}]; }
}

// ---- The emitted session over an in-memory session history.
function emitted(site, seed, mutate, walk = false, trip = false, authored = false) {
  const b = { entries: [], at: -1, keys: 0 }, origin = 'https://routes.invalid';
  const current = () => b.entries[b.at];
  let listeners, windowListeners, root, hook, focusPath, queued, active, dropStamp = false;
  let blockReceipt, failReplace, focusCount, timers, lastReceipt, walkContext, hostWrite, readState;
  const addressMismatches = [];
  let submission, nextSerial = 0, forgotten, settled, turns, publications, entryWrites, historyWork;
  const click = id => {
    const node = root.querySelector('[data-testid='+id+']');
    assert.ok(node, 'authored button ' + id);
    return node.click();
  };
  const raise = () => { throw Error('refused replacement'); };
  const location = {
    origin,
    get hash() { return new URL(current().url, origin).hash; },
    get pathname() { return new URL(current().url, origin).pathname; },
    get search() { return new URL(current().url, origin).search; },
  };
  const view = (e, index) => ({ index, key: e.key, id: e.id, get url() {
    if (historyWork) historyWork.urls++;
    return origin + e.url;
  }, getState() {
    historyWork?.reads.push(e.key);
    return readState(e.record);
  } });
  const fire = (name, event) => {
    let stopped = false;
    const delivered = {...event, stopImmediatePropagation() { stopped = true; }};
    for (const f of listeners[name]) {
      f(delivered);
      if (stopped) break;
    }
  };
  const entryAddress = (url) => { const u = new URL(url, origin + current().url); return u.pathname + u.search + u.hash; };
  const navigation = {
    get currentEntry() { return view(current(), b.at); },
    get transition() { return active?.transition ?? null; },
    entries() {
      if (historyWork) historyWork.scans++;
      return b.entries.map(view);
    },
    updateCurrentEntry({ state }) {
      const top = state.router?.stack.at(-1)?.[2], address = location.pathname + location.search;
      if (!hostWrite && state.scope && top !== undefined && top !== address)
        addressMismatches.push({key:current().key, address, top});
      if (!dropStamp) current().record = structuredClone(state);
      if (walk) entryWrites.push([current().key, current().url, state.router?.stack.at(-1)[0], state.visitState?.[0]]);
      fire('currententrychange', { from: view(current(), b.at) });
    },
    addEventListener(name, f) { listeners[name].push(f); },
    traverseTo(key, options) {
      const result = submission;
      submission = undefined;
      if (result === 'throw') throw Error('refused submission');
      const committed = Promise.withResolvers(), finished = Promise.withResolvers();
      committed.promise.catch(() => {});
      finished.promise.catch(() => {});
      active = { key, options, committed, finished, serial: nextSerial++, transition: { finished: finished.promise } };
      queued.push(active);
      if (result !== 'absent') return {committed: committed.promise, finished: finished.promise};
    },
  };
  const departure = (navigationType, url) => ({ navigationType, canIntercept: false, hashChange: false, downloadRequest: null, sourceElement: null, destination: { url: origin + url }, preventDefault() {}, intercept() {} });
  const history = {
    get state() { return current().state ?? null; },
    pushState(state, _, raw) {
      const url = entryAddress(raw);
      fire('navigate', departure('push', url));
      b.entries.length = ++b.at;
      b.entries.push({ key: 'k' + b.keys++, id: b.keys, url, state });
      fire('currententrychange', { navigationType: 'push' });
    },
    replaceState(state, _, raw) {
      if (failReplace) raise();
      const url = entryAddress(raw);
      fire('navigate', departure('replace', url));
      Object.assign(current(), { url, state, id: 'r' + b.keys++, record: undefined });
      fire('currententrychange', { navigationType: 'replace' });
    },
    go(delta) { traverse(b.at + delta); },
  };
  function arrival(index) {
    if (!b.entries[index]) return;
    if (index === b.at) return;
    const from = view(current(), b.at);
    b.at = index;
    lastReceipt = { navigationType: 'traverse', from };
    fire('currententrychange', lastReceipt);
    blockReceipt = false;
  }
  function traverse(index, request, announce) {
    if (!b.entries[index] || index === b.at) return;
    const destination = b.entries[index];
    fire('navigate', { ...departure('traverse', destination.url), destination: view(destination, index),
      userInitiated: announce?.[5] ?? !request, canIntercept: announce?.[6] ?? false,
      isTrusted: announce?.[7], info: request?.options?.info });
    arrival(index);
  }
  async function replay(trace, toolbarOffset) {
    const starts = trace.filter(([kind]) => kind === 'submit');
    if (queued.length !== starts.length) return null;
    const requests = new Map(starts.map(([,label], i) => [label, queued[i]]));
    const keys = new Map(starts.map(([,label,key]) => [key, requests.get(label).key]));
    if (new Set(queued.map(request => request.key)).size !== keys.size ||
        starts.some(([,label,key]) => keys.get(key) !== requests.get(label).key)) return null;
    const indexFor = key => b.entries.findIndex(entry => entry.key === keys.get(key));
    const toolbar = trace.find(([kind,type,token]) => kind === 'navigate' && type === 'traverse' && token === null);
    if (toolbar) {
      const index = indexFor(starts[0][2]) + toolbarOffset;
      if (!b.entries[index]) return null;
      keys.set(toolbar[3], b.entries[index].key);
    }
    const results = [];
    const terminal = new Set(trace.filter(([type]) => type === 'committed' || type === 'committed rejected')
      .map(([,label]) => requests.get(label)));
    queued = queued.filter(request => !terminal.has(request));
    if (terminal.has(active)) active = null;
    for (const [kind, a, c, d, , userInitiated, canIntercept, isTrusted] of trace) {
      if (kind === 'navigate' && a === 'traverse') {
        const index = indexFor(d), entry = b.entries[index];
        assert.ok(entry, 'recorded navigate target exists');
        fire('navigate', { ...departure('traverse', entry.url), destination: view(entry, index),
          userInitiated, canIntercept, isTrusted, info: requests.get(c)?.options?.info });
      } else if (kind === 'currententrychange' && a === 'traverse') {
        const index = indexFor(c), entry = b.entries[index];
        assert.ok(entry, 'recorded current entry exists');
        assert.notEqual(index, b.at, 'recorded entry change moves the browser');
        const before = turns, address = entry.url;
        arrival(index);
        results.push({ person: toolbar?.[3] === c, turns: turns - before, address,
          top: root.querySelector('[data-testid=top]').textContent });
      } else if (['committed','finished','committed rejected','finished rejected'].includes(kind)) {
        const [phase, rejected] = kind.split(' ');
        const promise = requests.get(a)[phase];
        if (rejected) promise.reject(new DOMException('recorded traversal rejection', c));
        else {
          const index = indexFor(c);
          promise.resolve(view(b.entries[index], index));
        }
        // Promise reactions can run before the next browser dispatch.
        await Promise.resolve();
      }
    }
    return results;
  }
  function reject(request) {
    request.committed.reject(Error('refused traversal'));
    request.finished.reject(Error('refused traversal'));
  }
  function confirm(index = 0, duplicate = false, hold = false) {
    const request = queued[index];
    if (!request) return;
    if (!duplicate) queued.splice(index, 1);
    if (request === active) active = null;
    const at = b.entries.findIndex((e) => e.key === request.key);
    settled = request;
    if (at < 0) reject(request);
    else {
      traverse(at, request);
      if (!hold) { request.committed.resolve(); request.finished.resolve(); }
    }
  }
  async function tick() {
    await Promise.resolve();
    for (const timer of timers.splice(0)) timer();
    await Promise.resolve();
  }
  function boot() {
    if (historyWork) historyWork = { start: performance.now(), scans: 0, urls: 0, reads: [] };
    listeners = { navigate: [], currententrychange: [event => {
      if (blockReceipt && event.navigationType === 'traverse') event.stopImmediatePropagation();
    }] };
    windowListeners = {};
    queued = []; timers = []; active = lastReceipt = settled = null; blockReceipt = failReplace = false; focusCount = [];
    forgotten = []; turns = 0; publications = 0; entryWrites = [];
    if (walk) windowListeners.pageshow = [() => { if (submission) click(submission); submission = undefined; }];
    const document = { head: { insertAdjacentHTML() {} }, createElement(tag) {
      const pane = new Pane(tag, this), focus = pane.focus;
      pane.focus = (...args) => { focusCount.push(location.pathname); focus.apply(pane, args); };
      return pane;
    }, activeElement: null };
    root = document.body = new Pane('body', document);
    document.currentScript = { parentNode: root, parentElement: root, replaceWith() {}, remove() {} };
    const context = vm.createContext({
      document, location, history, navigation, console, crypto, URL, URLSearchParams, AbortController, DOMException, structuredClone, performance, setTimeout: f => timers.push(f), clearTimeout() {},
      Element: RouteNode, CSS: routeCSS, matchMedia: routeMedia,
      requestAnimationFrame() {}, scrollTo() {}, getComputedStyle: () => ({ visibility: 'visible' }), scrollX: 0, scrollY: 0,
      MutationObserver: class { observe() {} disconnect() {} takeRecords() { return []; } },
      addEventListener(name, f) { (windowListeners[name] ??= []).push(f); },
      fetch: () => new Promise(() => {}),
    });
    context.self = context;
    readState = recordReader.runInContext(context);
    if (walk) walkContext = Object.assign(context, {
      countTurn: () => { turns++; }, countPublication: () => { publications++; },
      dropForward: () => { b.entries.length = b.at + 1; },
    });
    const result = site.script(location.pathname, mutate).runInContext(context);
    function ready() {
      hook = root.routeCheck;
      if (!walk && !trip && !authored && !hook?.move) throw Error('the page offers no route hook');
    }
    return result?.then ? result.then(ready) : ready();
  }
  const leave = (kind, url) => { fire('navigate', departure(kind, url)); for (const f of windowListeners.pagehide ?? []) f({ persisted: false }); };
  function event([kind, a, c]) {
    if (kind === 'cold') {
      if (b.at >= 0) leave('push', a);
      b.entries.length = ++b.at;
      b.entries.push({ key: 'k' + b.keys++, id: b.keys, url: a, record: c && {host:c.host,kept:c.kept} });
      return boot();
    } else if (['push', 'replace', 'go', 'open', 'select', 'back'].includes(kind)) {
      // The browser carries out requested traversals in order: `hold` leaves one queued for
      // `confirm`, and `reject` drops it.
      const held = queued.length;
      dropStamp = seed && kind === 'push';
      try {
        if (trip) click(tripMoves.get(JSON.stringify(a === undefined ? [kind] : [kind,a])));
        else if (typeof authored === 'function') click(authored(kind, a));
        else if (authored) click('witness' + scalarButtons.indexOf(actionKey([kind, a])));
        else hook.move(kind, a ?? '');
      } finally { dropStamp = false; }
      if (c === 'reject') {
        if (queued.length > held) {
          const request = queued.pop();
          if (request === active) active = null;
          reject(request);
        }
        return tick();
      }
      else if (!c && !held) while (queued.length) confirm();
    } else if (kind === 'confirm') confirm(a, c === 'duplicate');
    else if (kind === 'reject') {
      const index = a ?? 0, request = c === 'late' ? queued[index] : queued.splice(index, 1)[0];
      if (request === active) active = null;
      if (request) reject(request);
      return tick();
    } else if (kind === 'lost') {
      if (a === 'receipt') { blockReceipt = true; confirm(); }
      else { active = null; return tick(); }
    } else if (kind === 'replace-fails') failReplace = a;
    else if (kind === 'edit-ancestor') {
      const record = current().record;
      if (a === 'missing') delete record.router.stack[0]; else record.router.stack[0] = null;
      navigation.updateCurrentEntry({ state: record });
    }
    else if (kind === 'edit-address') current().url = a;
    else if (kind === 'edit-top-id') {
      const state = current().record;
      state.router.stack.at(-1)[0] = a;
      navigation.updateCurrentEntry({state});
    }
    else if (kind === 'host-state') navigation.updateCurrentEntry({ state: a === 'foreign'
      ? {...current().record, scope:current().record.scope + '-other', kept:{count:42}}
      : {host:true} });
    else if (kind === 'legacy-entry') navigation.updateCurrentEntry({state:{...current().record, ...a}});
    else if (kind === 'tick') return tick();
    else if (kind === 'repeat' && lastReceipt) fire('currententrychange',lastReceipt);
    else if (kind === 'link') {
      const path = entryAddress(a);
      let handler, prevented = false;
      fire('navigate', { ...departure('push', path), canIntercept: true, preventDefault() { prevented = true; }, intercept(options) { handler = options.handler; } });
      if (prevented) return;
      b.entries.length = ++b.at;
      b.entries.push({ key: 'k' + b.keys++, id: b.keys, url: path });
      handler?.();
    } else if (kind === 'traverse' && c === 'new') {
      if (!b.entries[b.at + a]) return;
      leave('traverse', b.entries[b.at + a].url);
      b.at += a;
      return boot();
    } else if (kind === 'traverse') traverse(b.at + a);
    else if (kind === 'publish') site = a;
    else if (kind === 'entry-next') {
      const state = current().record;
      assert.ok(b.entries.slice(b.at + 1).some(entry => entry.record?.router?.next > a));
      navigation.updateCurrentEntry({ state: {...state,router:{...state.router,next:a}} });
    }
    else if (kind === 'reload') { leave('reload', current().url); return boot(); }
    else if (kind === 'away') leave('push', '/elsewhere');
    else if (kind === 'return') {
      if (a === 'evicted') return boot();
      else { active = null; for (const f of windowListeners.pageshow ?? []) f({persisted:true}); }
    }
    else if (kind === 'focus-bump') {
      const bump = root.querySelector('[data-testid=bump]');
      focusPath = [];
      for (let node = bump; node !== root; node = node.parentElement) focusPath.unshift(node.dataset.k);
      bump.focus();
    }
    else if (kind === 'set' && authored) click('witness' + scalarButtons.indexOf(actionKey([kind, a, c])));
    else if (kind === 'set') click('set' + c);
    else if (kind === 'draft') {
      const field = shownDraft();
      assert.ok(field, 'the selected visit has a draft field');
      field.value = a;
      field.dispatchEvent({type:'input'});
    }
    else if (['save-root','save-a','saved-push','restore-a'].includes(kind))
      click({'save-root':'saveRoot','save-a':'saveA','saved-push':'savedPushB','restore-a':'restoreA'}[kind]);
    else if (kind === 'bump' || kind === 'idle') root.querySelector('[data-testid='+kind+']').click();
    else if (!['focus', 'scroll', 'frame', 'overlay'].includes(kind)) throw Error('no emitted form of ' + kind);
  }
  const router = (nav) => nav && { tab: nav.tab ?? nav.stack.at(-1)[3], tabs: (nav.tabs ?? [[nav.stack.at(-1)[3], nav.stack]]).map(([name, stack]) => [name, stack.map((v) => v && [v[0], v[2]])]), next: nav.next };
  const scope = () => current().record?.scope;
  const shownDraft = () => root.querySelectorAll('[data-testid=draft]').find(field => !field.closest('[inert]'));
  return {
    async event(input) {
      hostWrite = ['edit-ancestor', 'edit-top-id', 'entry-next', 'host-state'].includes(input[0]);
      try {
        await event(input);
        assert.deepEqual(addressMismatches, [], "every record is written at its top's address");
      } finally { hostWrite = false; }
    },
    text: id => root.querySelector('[data-testid=' + id + ']').textContent,
    tripRecord: () => router(current().record?.router),
    tripRoute: () => {
      const tab = root.querySelector('[data-testid=trip-selected]').textContent;
      const stack = root.querySelectorAll('[data-testid=trip-visit]').map(row => row.textContent);
      return JSON.stringify([tab, stack]);
    },
    editValue: kind => kind === 'draft' ? shownDraft()?.value ?? null
      : Number(root.querySelector('[data-testid=bump]').textContent),
    async historyWork(eventToRun) {
      historyWork = { start: performance.now(), scans: 0, urls: 0, reads: [] };
      try {
        await event(eventToRun);
        return { scans: historyWork.scans, urls: historyWork.urls, reads: historyWork.reads.length,
          distinct: new Set(historyWork.reads).size, ms: performance.now() - historyWork.start };
      } finally { historyWork = null; }
    },
    async browser([kind, arg, mode]) {
      if (kind === 'action') {
        const waiting = queued.length;
        submission = mode;
        try { click(arg); } finally { submission = undefined; }
        if (mode === 'now' && waiting === 0) confirm();
      } else if (kind === 'pageshow') {
        submission = arg;
        for (const f of windowListeners.pageshow ?? []) f({persisted: true});
      } else if (kind === 'receipt') {
        blockReceipt = mode === 'swallowed';
        confirm(arg, false, mode === 'hold-result');
        blockReceipt = false;
      } else if (kind === 'reject') {
        const request = queued.splice(arg, 1)[0];
        if (request) reject(request);
      } else if (kind === 'reject-delivered') {
        if (settled) reject(settled);
      } else if (kind === 'silent') {
        const [request] = queued.splice(arg, 1);
        if (request) forgotten.push(request.serial);
      } else if (kind === 'person') traverse(b.at + arg, undefined, mode);
      else if (kind === 'fragment') {
        const from = view(current(), b.at), url = location.pathname + location.search + '#fragment';
        fire('navigate', { ...departure('push', url), canIntercept: true, hashChange: true });
        b.entries.length = ++b.at;
        b.entries.push({ key: 'k' + b.keys++, id: b.keys, url });
        fire('currententrychange', { navigationType: 'push', from });
      } else if (kind === 'cache') {
        for (const f of windowListeners.pagehide ?? []) f({persisted:true});
        for (const f of windowListeners.pageshow ?? []) f({persisted:true});
      }
      else await event([kind, arg, mode]);
      await tick();
    },
    replay: async (trace, toolbarOffset) => {
      const result = await replay(trace, toolbarOffset);
      await tick();
      return result;
    },
    details: () => ({
      at: b.at, submitted: nextSerial, forgotten: forgotten.slice(), turns, publications, entryWrites: entryWrites.slice(),
      remembered: walkContext.requestsRemembered(), routeVisits: walkContext.routeVisits(),
      owed: queued.map(({serial, key}) => [serial, key]),
      entries: b.entries.map(({key, url, record}) =>
        ({key, url, top: record?.router?.stack.at(-1)?.slice(0, 3), value: record?.visitState?.[0]})),
      top: root.querySelector('[data-testid=top]').textContent,
      visit: Number(root.querySelector('[data-testid=visit]').textContent),
      value: Number(root.querySelector('[data-testid=count]')?.textContent),
    }),
    effects: () => ({ focus: focusCount, requests: queued.map(r => r.key), host: current().record?.host }),
    focusRecords: () => b.entries.map(({ record }) => record?.focus?.length
      ? { key: record.focus.length === focusPath.length && record.focus.every((key, i) => key === focusPath[i])
        ? 'bump' : record.focus, pane: record.focusFrame, visit: record.focusVisit } : null),
    see: () => ({
      url: current().url, at: b.at, entries: b.entries.map((e) => e.url),
      live: hook ? structuredClone(hook.frame().visits) : router(current().record.router).tabs.flatMap(([, stack])=>stack),
      records: b.entries.map((e) => (e.record?.router ? { mine: e.record.scope === scope(), router: router(e.record.router), kept: e.record.kept, visitState: e.record.visitState } : null)),
    }),
  };
}

// The same reading of a model world.
export function modelled(w) {
  const b = w.browser, scope = b.entries[b.at].rec?.scope;
  const positions = kept => !kept ? kept : Object.fromEntries(Object.entries(kept).map(([id,row]) => [
    id, row && typeof row === 'object' ? Object.values(row) : row,
  ]));
  const router = (nav) => ({ tab: nav.tab, tabs: nav.tabs.map((t) => [t.name, t.stack.map((v) => v && [v.id, v.url])]), next: nav.next });
  return {
    url: b.entries[b.at].url, at: b.at, entries: b.entries.map((e) => e.url), live: w.s.nav.tabs.flatMap((t) => t.stack).map((v) => [v.id, v.url]),
    records: b.entries.map((e) => (e.rec?.router ? { mine: e.rec.scope === scope, router: router(e.rec.router), kept: positions(e.rec.kept), visitState: e.rec.visitState } : null)),
  };
}

// Returns nothing, or the first event after which the emitted session and the model differ. The
// fixture has one slot, so any ordinary turn of a sequence is run as a count.
async function differs(work, rows, form, events, rules = TODAY, seed = false, schema = SCALAR_SCHEMA, mutate = null, modelOptions = {}, profile = 'site') {
  schema = fixtureSchema(form, schema === SCALAR_SCHEMA ? undefined : schema, modelOptions);
  const site = publication(work, rows, form, schema, undefined, profile);
  const authored = profile === 'release' && ((kind, path) => {
    assert.equal(kind, 'push', 'the fixture supplies each authored route action');
    return path === '/a' ? 'pushA' : 'pushB';
  });
  const page = emitted(site, seed, mutate, false, false, authored);
  const {initial} = modelOptions;
  const modelInitial = {count:0, ...initial};
  const w = world({ ...modelOptions, routes:rows, form, rules, schema, initial:modelInitial, captureScroll:false,
    ownInitial:schema.ownInitial });
  const focus = events.some(([kind]) => kind === 'focus-bump');
  for (const [i, given] of events.entries()) {
    const event = !schema.journey && ['set', 'draft'].includes(given[0]) ? ['bump'] : given;
    try {
      await page.event(event[0] === 'publish' ? ['publish', publication(work, event[1], form, event[2], undefined, profile)] : event);
      apply(w, event);
    } catch (error) { return { at: i, event, error: error.message }; }
    const a = page.see(), m = modelled(w);
    if (schema.journey) {
      a.edit = page.editValue(schema.journey);
      m.edit = schema.journey === 'draft' ? see(w).own ?? null : see(w).slots.count;
      a.display = page.text('route');
      m.display = see(w).stack.at(-1);
    }
    if (focus) {
      a.focus = page.focusRecords();
      m.focus = w.browser.entries.map(({ rec }) => rec?.focus ?? null);
    }
    const [actual, expected] = [JSON.stringify(a), JSON.stringify(m)];
    if (actual !== expected) return { at: i, event, emitted: actual, model: expected };
  }
  return null;
}

async function compareOwnerWords(work, failures, length) {
  const alphabet = [['push','/a'], ['push','/b'], ['draft','typed'], ['reload'], ['traverse',-1], ['traverse',1]];
  const initial = [['cold','/']];
  const options = {ownInitial:{draft:''}};
  const seed = source => once(source, 'out.next=Math.max(out.next,id+1);keptLoad(id);', 'out.next=Math.max(out.next,id+1);');
  const forward = [...initial, alphabet[0], alphabet[2], alphabet[4], alphabet[5]];
  let words = 0;
  for (const profile of ['site', 'release']) {
    try {
      async function savedRouter(mutate) {
        const page = emitted(publication(work, SHOP, 'expanded', savedDraft, undefined, profile), false, mutate, false, false,
          () => 'pushA');
        let visit;
        for (const event of savedDraftEvents) {
          await page.event(event);
          if (event[0] === 'saved-push') visit = page.see().live.at(-1);
        }
        return [visit, page.text('route'), page.editValue('draft'), page.see().records.at(-1).router.next];
      }
      const correct = [[2,'/b'],'/a','',3];
      assert.deepEqual(await savedRouter(), correct, 'a saved router cannot mint A’s id for B');
      const seeded = await savedRouter(source => once(source, /Math\.max\(live\.next,(?:\$c\.)?nav\.next\)/, 'live.next'));
      assert.deepEqual(seeded, [[1,'/b'],'/a','B only',2], 'the stale counter leaks B’s edit to A');
      assert.throws(() => assert.deepEqual(seeded, correct, 'a saved router cannot mint A’s id for B'));
      console.info('ROUTE_SEED ' + profile + ' stale router leaked B only and was refused');
    } catch (error) { failures.push({name:'saved router draft/' + profile,error:error.message}); }
    const compare = (events, mutate = null) => differs(work, SHOP, 'expanded', events, TODAY, false, redoDraft, mutate, options, profile);
    const sensitive = await differs(work, SHOP, 'expanded', [...forward, ['reload']], TODAY, false,
      sensitiveDraft, null, {...options, sensitiveField:true}, profile);
    if (sensitive) failures.push({name:`${profile} sensitive page recreates without a draft`, ...sensitive});
    for (const [name, options, events] of [draftRepublication, identicalDraft, legacyDeparture, legacyStamp]) {
      const difference = await differs(work, SHOP, 'expanded', events, TODAY, false, options.schema, null, options, profile);
      if (difference) failures.push({name:`${profile} ${name}`, ...difference});
    }
    const [, cleanup, departure] = legacyDeparture;
    const dirty = await differs(work, SHOP, 'expanded', departure, TODAY, false, cleanup.schema,
      source => once(source, 'delete state.visitState;', `delete state.visitState;if(!fields.router)state.visitState=${JSON.stringify(legacyValue)};`),
      cleanup, profile);
    if (dirty?.at !== departure.length - 1 || !dirty.emitted ||
        !isDeepStrictEqual(JSON.parse(dirty.emitted).records[0].visitState, legacyValue) ||
        JSON.parse(dirty.model).records[0].visitState !== undefined)
      failures.push({name:`${profile} seed puts a legacy value on the departed entry`, ...dirty});
    else console.info(`ROUTE_SEED ${profile} legacy value refused on the departed entry`);
    const jump = await compare(forwardJumpEvents);
    if (jump) failures.push({name:`${profile} Forward jump restores the recorded row`, ...jump});
    else {
      const seeded = await compare(forwardJumpEvents, source =>
        once(source, 'keptLoad(visit[0],saved[0]);', '{}'));
      if (seeded?.at !== forwardJumpEvents.length - 1 || !seeded.emitted ||
          JSON.parse(seeded.emitted).edit !== '' || JSON.parse(seeded.model).edit !== 'jump draft')
        failures.push({name:`${profile} seed drops the reached entry’s row`, ...seeded});
      else console.info(`ROUTE_SEED ${profile} missing fresh visit row refused at Forward jump`);
    }
    const bad = await compare(forward, seed);
    if (bad?.at !== 4 || !bad.emitted || JSON.parse(bad.emitted).edit !== '')
      failures.push({name:`${profile} seed drops Forward kept row`, ...bad});
    else console.info(`ROUTE_SEED ${profile} missing own edit refused at Forward`);
    async function walk(prefix) {
      if (prefix.length) {
        words++;
        const result = await compare([...initial, ...prefix]);
        if (result) failures.push({name:`${profile} kept word ${JSON.stringify(prefix)}`, ...result});
      }
      if (prefix.length < length) for (const event of alphabet) await walk([...prefix, event]);
    }
    await walk([]);
  }
  return words;
}

async function scalarWitness(work, profile, options, events, { event, values }) {
  const page = emitted(publication(work, options.routes, options.form, scalarWitnessSchema, undefined, profile), false, null, false, false, true);
  const rootOptions = { ...options, ownInitial: {}, initial: { ...options.ownInitial, ...options.initial } };
  const today = world({ ...rootOptions, rules: TODAY }), old = world({ ...rootOptions, rules: FORM });
  let edited = false;
  for (const input of events) {
    await page.event(input);
    apply(today, input);
    apply(old, input);
    edited ||= input[0] === 'set';
    assert.equal(Number(page.text('bump')), see(today).slots.count, 'displayed count after ' + JSON.stringify(input));
    if (!edited) assert.deepEqual(see(old).slots, see(today).slots, 'both forms agree before an edit');
  }
  assert.deepEqual(events.at(-1), event, 'the witness ends at its named event');
  const observed = [see(old).slots.count, Number(page.text('bump'))];
  assert.equal(observed[0], values[0], 'former form at ' + JSON.stringify(event));
  console.info('SCALAR observed at ' + JSON.stringify(event) + ': ' + observed.join(' vs '));
}

async function compareHeldDraft(work, profile) {
  const { options, events } = privateDraft;
  const page = emitted(publication(work, options.routes, options.form, scalarWitnessSchema, undefined, profile), false, null, false, false, true);
  const model = world(options);
  for (const event of events) {
    await page.event(event);
    apply(model, event);
    const displayed = [page.text('route'), Number(page.text('bump')), page.text('private-model')];
    const { stack, slots } = see(model);
    assert.deepEqual(displayed, [stack.at(-1), slots.count, slots.secret], 'held draft after ' + JSON.stringify(event));
  }
  assert.deepEqual([page.text('route'), Number(page.text('bump')), page.text('private-model')], ['/a', 11, 'held edit']);
}

// Each adversarial schedule has a direct reading in addition to model agreement.
async function adverse(work) {
  const setup = [['cold','/'],['push','/a'],['push','/b']];
  const back = ['go','/a','hold'];
  const addresses = ['/', '/a', '/b'];
  const top = page => page.see().records[page.see().at]?.router.tabs[0][1].at(-1)[1];
  const cases = [
    ['swallowed receipt', [back,['lost','receipt'],['bump']], page => [top(page),Number(page.text('bump'))], ['/a',1]],
    ['dropped request', [back,['lost'],['bump']], page => [page.see().live.at(-1)[1],Number(page.text('bump'))], ['/b',1]],
    ['identical receipt restores once', [back,['confirm'],['repeat']],
      page => page.effects().focus.filter(path=>path==='/a').length, 1],
    ['cache return abandons the wait', [back,['return','cache'],['bump']],
      page => [page.see().live.at(-1)[1],top(page),Number(page.text('bump'))], ['/a','/b',1]],
    ['reverse and duplicate receipt', [back,['go','/','hold'],['confirm',1],['confirm',0,'duplicate'],['confirm',0],['confirm',0]],
      page => page.see().entries, addresses],
    ['receipt before an intermediate refusal', [back,['go','/','hold'],['confirm',1],['reject',0,'late'],['confirm',0],['confirm',0]],
      page => [page.see().url,page.effects().focus.filter(path=>path==='/').length], ['/',1]],
    ['throwing fallback', [back,['replace-fails',true],['reject'],['replace-fails',false],['bump']],
      page => [top(page),page.see().live.at(-1)[1],Number(page.text('bump'))], ['/b','/b',1]],
    ['destination edit survives push', [back,['bump'],['push','/a/more'],['reject'],['go','/a']],
      page => [page.see().url,Number(page.text('bump'))], ['/a',1]],
    ['same-address replace', [back,['replace','/a'],['bump']],
      page => [page.see().url,top(page),Number(page.text('bump'))], ['/a','/a',1]],
    ['late receipt from a superseded request', [back,['push','/a/more'],['go','/','hold'],['confirm']],
      page => [page.see().url,page.see().live.at(-1)[1]], ['/','/']],
    ['another lineage of this publication', [['host-state','foreign'],['traverse',-1],['traverse',1]],
      page => Number(page.text('bump')), 0],
    ['external update', [['host-state'],['idle']],
      page => [top(page),page.effects().host], ['/b',true]],
  ];
  const failures = [];
  const editAfterRefusal = async (profile, mutate) => {
    const site = publication(work, SHOP, 'scalar', redoScalar, undefined, profile);
    const page = emitted(site, false, mutate, false, false, (kind, path) =>
      kind === 'push' ? 'pushA' : 'toRoot');
    for (const event of [['cold','/'], ['push','/a'], ['go','/','reject'], ['bump']]) await page.event(event);
    await page.event(['reload']);
    await page.event(['bump']);
    await page.event(['go','/']);
    assert.equal(page.see().at, 0, 'the app pop traverses to the original root');
    await page.event(['traverse',1]);
    assert.deepEqual([page.see().at, page.see().url, Number(page.text('bump'))], [1,'/a',1]);
  };
  for (const profile of ['site','release']) {
    try {
      await editAfterRefusal(profile);
      await assert.rejects(() => editAfterRefusal(profile, withoutStampGuard),
      error => error.code === 'ERR_ASSERTION' && error.actual?.[0]?.address === '/a' && error.actual[0].top === '/');
      console.info('ROUTE_SEED ' + profile + ' refused the root record written at /a');
    } catch (error) { failures.push({name:'refused pop, reload and Forward/' + profile,error:error.message}); }
  }
  const site = publication(work, SCALAR, 'scalar');
  for (const [name, events, read, expected] of cases) {
    try {
      const page = emitted(site);
      const model = world({ routes: SCALAR, form: 'scalar', initial: { count: 0 } });
      for (const event of [...setup,...events]) { await page.event(event); apply(model,event); }
      const observed = page.see();
      assert.ok([observed.live, ...observed.live].every(row => Object.getPrototypeOf(row) === Array.prototype),
        'the route observation uses the comparison realm');
      assert.deepEqual(observed, modelled(model), 'adverse schedule agrees with the route model');
      assert.deepEqual(read(page), expected);
      console.info('ADVERSE pass ' + name);
    } catch (error) {
      console.error('ADVERSE fail ' + name + ': ' + error.message);
      failures.push({name,error:error.message});
    }
  }
  const mutations = [
    ['same-address replace',
      '(changed||pending&&prev!==top)&&(published',
      'changed&&(published'],
    ['late receipt from a superseded request',
      'const url=top[2]!==routeAddress()&&top[2];',
      'const url=active&&top[2]!==routeAddress()&&top[2];'],
  ];
  for (const [name, anchor, replacement] of mutations) {
    const [,events,read,expected] = cases.find(([label])=>label===name);
    const page = emitted(site, false, source => once(source,anchor,replacement));
    try {
      for (const event of [...setup,...events]) await page.event(event);
      assert.notDeepEqual(read(page),expected,'mutation changed the schedule outcome');
      console.info('ADVERSE seed refused ' + name);
    } catch (error) {
      if (error.code === 'ERR_ASSERTION' && error.actual?.[0]?.address && error.actual[0].address !== error.actual[0].top)
        console.info('ADVERSE seed refused ' + name + ': ' + JSON.stringify(error.actual[0]));
      else failures.push({name:'seed '+name,error:error.message});
    }
  }
  return failures;
}

const workCases = [
  { rows: SHOP, form: 'expanded', event: i => ['push', '/items/visit-' + i] },
  { rows: SHOP, form: 'scalar', event: i => ['push', '/items/visit-' + i] },
  { rows: SINGLE, form: 'scalar', event: () => ['link', '/'] },
  { rows: TABS, form: 'expanded', scroll: true, event: i => ['push', i%2 ? '/a' : '/item'] },
];

async function checkStartupWork(work, { rows, form, scroll, event }, size, mutate) {
  const page = emitted(publication(work, rows, form, undefined, scroll), false, mutate);
  const cold = await page.historyWork(['cold', '/']);
  assert.deepEqual([cold.scans, cold.reads, cold.distinct], [0, 1, 1], 'cold open checks only its current entry');
  for (let i = 1; i < size; i++) await page.event(event(i));
  assert.equal(page.see().entries.length, size, 'every generated history entry was accepted');
  const boot = await page.historyWork(['traverse', -(size / 2), 'new']);
  const reading = rows.length === 1 ? [0,1,1] : [1,size,size];
  assert.deepEqual([boot.scans, boot.reads, boot.distinct], reading,
    rows.length === 1 ? 'one canonical address needs no counter scan' : 'stamped start reads each entry once');
  const turns = [];
  const actions = [[['idle'], 0], [['bump'], 0], [event(size + 2), 2]];
  for (const [action, limit] of actions) {
    const turn = await page.historyWork(action);
    assert.equal(turn.scans, 0, 'later turns enumerate no startup history');
    assert.ok(turn.reads <= limit, `${action[0]} reads ${turn.reads} entry states, limit ${limit}`);
    turns.push(turn);
  }
  return { form, routes: rows.length, scroll: !!scroll, size, cold, boot, turns };
}

async function startupCounts(work, failures) {
  for (const selection of workCases) for (const size of [8, 64]) {
    try {
      console.info('ROUTE_STARTUP_WORK', JSON.stringify(await checkStartupWork(work, selection, size)));
    } catch (error) {
      failures.push({ name: `startup work/${selection.form}/${selection.rows.length}/${size}`, error: error.message });
    }
  }
  async function oneAddressRelease(size, mutate) {
    const site = publication(work, SINGLE, 'scalar', undefined, undefined, 'release');
    const page = emitted(site, false, mutate, false, false, true);
    await page.event(['cold','/']);
    for (let i = 1; i < size; i++) await page.event(['link','/']);
    const boot = await page.historyWork(['traverse',-size / 2,'new']);
    assert.deepEqual([boot.scans,boot.reads], [0,1], 'one canonical address needs no release counter scan');
    for (const event of [['traverse',-1],['traverse',1]]) await page.event(event);
    assert.deepEqual(page.see().records.map(row => row.router.tabs[0][1]), Array.from({length:size}, () => [[0,'/']]));
    return {size, ...boot};
  }
  try {
    for (const size of [8, 64]) {
      console.info('ROUTE_ONE_ADDRESS ' + JSON.stringify(await oneAddressRelease(size)));
      const open = "if(!nav.stack.length)nav=routeMove('open',nav,d.url,d);";
      await assert.rejects(() => oneAddressRelease(size, source => once(source, open,
        "if(start.scope)navigation.entries();"+open)), error =>
        error.code === 'ERR_ASSERTION' && error.message.startsWith('one canonical address needs no release counter scan') &&
        JSON.stringify(error.actual) === '[1,1]');
      console.info('ROUTE_SEED one canonical address refuses a counter scan at ' + size);
    }
  } catch (error) { failures.push({name:'one canonical address/release',error:error.message}); }
  try {
    const site = publication(work, SHOP, 'scalar', redoScalar, undefined, 'release');
    const page = emitted(site, false, source => {
      for (const support of ['Math.max(live.next,nav.next)', 'keptCopy(', 'routeOwn=', 'keptWidth=', 'of resources.entries()'])
        assert.ok(!source.includes(support), 'a page using only the live router and root slots ships no ' + support);
      return source;
    }, false, false, (kind, path) => kind === 'push' ? 'pushA' : 'toRoot');
    for (const event of [['cold','/'],['push','/a'],['go','/'],['traverse',1]]) await page.event(event);
    assert.deepEqual(page.see().records[1].router.tabs[0][1], [[0,'/'],[1,'/a']]);
  } catch (error) { failures.push({name:'live router and root slots/release', error:error.message}); }
  const twice = source => once(source, 'for(const entry of navigation.entries())',
    'for(const entry of navigation.entries().flatMap(entry=>[entry,entry]))');
  try {
    await assert.rejects(() => checkStartupWork(work, workCases[1], 8, twice), error =>
      error.code === 'ERR_ASSERTION' && error.message.startsWith('stamped start reads each entry once') &&
      JSON.stringify(error.actual) === JSON.stringify([1, 15, 8]));
    console.info('ROUTE_SEED repeated startup reads refused at 15 reads for 8 entries');
  } catch (error) { failures.push({ name: 'seed: repeated startup reads', error: error.message }); }
  const reread = source => once(source, 'function writeRecord(fields){',
    'function writeRecord(fields){if(published){readRecord();readRecord();}');
  try {
    await assert.rejects(() => checkStartupWork(work, workCases[1], 8, reread), error =>
      error.code === 'ERR_ASSERTION' && error.message === 'push reads 3 entry states, limit 2');
    console.info('ROUTE_SEED repeated live read refused at three reads for one push');
  } catch (error) { failures.push({ name: 'seed: repeated live read', error: error.message }); }
}

async function fragmentBackWork(work, profile, size, mutate) {
  const site = publication(work, WORDS, 'expanded', tripSchema, undefined, profile);
  const page = emitted(site, false, mutate, false, true);
  await page.event(['cold','/#x']);
  for (let i = 1; i < size; i++) await page.event(['link','/a']);
  assert.equal(page.see().entries.length, size, 'each link adds one accepted entry');
  const reading = await page.historyWork(['back']);
  assert.deepEqual([reading.scans, reading.urls], [1, size - 1],
    'Back examines each earlier entry address at most once');
  assert.ok(reading.reads <= 3, 'Back reads at most three copies of the reached record');
  assert.equal(page.see().at, 0);
  assert.equal(page.see().url, '/#x');
  await page.event(['traverse',1]);
  assert.equal(page.see().url, '/a');
  return reading;
}

// Replay exactly the model's shared, reachable states through the publication. A trip must end
// on the same tab and stack of addresses. Comparing every trip also identifies regressions that
// a lower total could hide.
async function compareTrips(work, failures, profile) {
  const site = publication(work, WORDS, 'expanded', tripSchema, undefined, profile);
  const counts = { taken: 0, go: 0, emitted: 0, worseSingle: 0 };
  let different = 0, witness;
  const shape = w => JSON.stringify([see(w).tab, see(w).stack]);
  const recorded = page => {
    const { tab, tabs } = page.tripRecord();
    return JSON.stringify([tab, tabs.find(([name]) => name === tab)[1].map(([, url]) => url)]);
  };
  const wrongSite = publication(work, WORDS, 'expanded', wrongTripSchema, undefined, profile);
  const wrong = emitted(wrongSite, false, null, false, true);
  await wrong.event(['cold', '/']);
  const endpoint = page => [page.tripRoute(), recorded(page)];
  const seed = endpoint(wrong);
  if (seed[0] !== '["other",["/"]]' || seed[1] !== '["home",["/"]]')
    failures.push({name:'seed: route trip observes a wrong live tab/' + profile, error:JSON.stringify(seed)});
  else console.info('ROUTE_SEED ' + profile + ' live tab other disagrees with recorded home');
  let disagreements = 0, recordWitness;
  async function walk(prefix) {
    if (prefix.length) {
      const events = [['cold', '/'], ...prefix];
      const state = rules => run(world({ routes: WORDS, rules }), events);
      const [go, redo, same] = [GO, TODAY, SAME].map(state);
      const before = shape(go);
      if (before === shape(redo) && before === shape(same)) {
        for (const steps of AWAY) {
          let at = go.browser.at;
          if (!steps.every(step => go.browser.entries[at += step])) continue;
          counts.taken++;
          const trip = steps.map(step => ['traverse', step]);
          const afterGo = shape(run(state(GO), trip));
          const afterRedo = shape(run(state(TODAY), trip));
          const page = emitted(site, false, null, false, true);
          for (const event of events) await page.event(event);
          const [start, beforeRecord] = endpoint(page);
          for (const event of trip) await page.event(event);
          const [end, afterRecord] = endpoint(page);
          if (start !== beforeRecord || end !== afterRecord) {
            disagreements++;
            if (!recordWitness || prefix.length < recordWitness.depth)
              recordWitness = { depth: prefix.length, name: profile + ' round-trip record ' + JSON.stringify([prefix, steps]),
                emitted: JSON.stringify([beforeRecord, afterRecord]), model: JSON.stringify([start, end]) };
          }
          if (before !== afterGo) counts.go++;
          if (start !== end) counts.emitted++;
          if (steps.length === 2 && Math.abs(steps[0]) === 1 && before === afterGo && start !== end)
            counts.worseSingle++;
          if (start !== before || end !== afterRedo) {
            different++;
            if (!witness || prefix.length < witness.depth)
              witness = { depth: prefix.length, name: profile + ' round trip ' + JSON.stringify([prefix, steps]),
                emitted: JSON.stringify([start, end]), model: JSON.stringify([before, afterRedo]) };
          }
        }
      }
    }
    if (prefix.length < 3) for (const event of TRIPS) await walk([...prefix, event]);
  }
  await walk([]);
  if (witness) failures.push({ ...witness, name: witness.name + ` (${different} differences)` });
  if (recordWitness) failures.push({ ...recordWitness, name: recordWitness.name + ` (${disagreements} differences from the live route)` });
  if (counts.taken !== 8837 || counts.go !== 1997 || counts.emitted >= counts.go || counts.worseSingle)
    failures.push({ name: profile + ' round-trip law', error: JSON.stringify(counts) });
  return counts;
}

async function compare(work) {
  const rawLength = process.env.EXACT_ROUTE_MODEL_LENGTH;
  if (rawLength !== undefined && (!rawLength.trim() || !Number.isSafeInteger(Number(rawLength)) || Number(rawLength) < 1)) {
    throw new RangeError(`EXACT_ROUTE_MODEL_LENGTH must be a positive integer, got ${JSON.stringify(rawLength)}`);
  }
  const length = rawLength === undefined ? 2 : Number(rawLength);
  const start = performance.now(), failures = await adverse(work);
  await startupCounts(work, failures);
  let words = 0;
  const injected = process.env.EXACT_ROUTE_EMITTED_SEED === '1';
  for (const [name, options, events, outcome, expected] of comparable) {
    const d = await differs(work, options.routes, options.form ?? 'expanded', events, TODAY, injected, options.schema, null, options);
    if (d) failures.push({ name, ...d });
    else if (options.schema?.journey && expected?.rule) {
      const today = outcome(run(world({ ...options, rules: TODAY }), events));
      const rule = outcome(run(world({ ...options, rules: RULE }), events));
      if (JSON.stringify([today, rule]) !== JSON.stringify([expected.rule, expected.rule]))
        failures.push({ name, error: 'redo ownership result differs: ' + JSON.stringify([today, rule]) });
      else console.info('ROUTE_KEPT ' + JSON.stringify({ name, today, rule }));
    }
  }
  const foreign = comparable.find(([name]) => name === 'a stamped entry opens cold with route added');
  const [, { routes, form }, events] = foreign;
  const leaked = await differs(work, routes, form, events, TODAY, false, undefined,
    source => once(source, "typeof state.scope==='string'&&state.scope.startsWith(scopeKey)", 'true'));
  if (leaked?.at !== events.length - 1 || !leaked.emitted ||
      JSON.parse(leaked.emitted).live.length !== 3) {
    failures.push({ name: 'seed: foreign record adopted', ...leaked });
  } else console.info('ROUTE_SEED foreign record adopted retained the old stack');
  const unstamped = ['cold','/',{host:true,kept:{0:['other publication']}}];
  const rejected = await differs(work, SHOP, 'expanded', [unstamped], TODAY, false, redoDraft,
    source => once(once(source, "typeof state.scope==='string'&&state.scope.startsWith(scopeKey)", '!state.scope'),
      'if(nav===start.router)for', 'if(true)for'), {ownInitial:{draft:''}});
  if (rejected?.at !== 0 || !rejected.emitted || JSON.parse(rejected.emitted).records[0].kept[0][0] !== 'other publication') {
    failures.push({ name: 'seed: unstamped kept value restored', ...rejected });
  } else console.info('ROUTE_SEED unstamped kept value refused at cold open');
  for (const [name, event, replacement, next] of [
    ['a new document on an older entry reuses no id', ['traverse', -4, 'new'], '', 1],
    ['a start in a mixed history', ['traverse', -1, 'new'],
      'if(state?.router)nav.next=Math.max(nav.next,state.router.next);', 22],
  ]) {
    const [, { routes, form = 'expanded' }, events] = comparable.find(([label]) => label.startsWith(name));
    const difference = await differs(work, routes, form, events, TODAY, false, undefined, source => {
      const compact = 'const next=state?.router?.next;if(state?.scope===routeScope&&next>nav.next)nav.next=next;';
      const dynamic = 'if(state?.scope===routeScope&&state.router?.next>nav.next){nav.next=state.router.next;}';
      return once(source, source.includes(compact) ? compact : dynamic, replacement);
    });
    const actual = difference?.emitted && JSON.parse(difference.emitted);
    if (!actual || JSON.stringify(difference.event) !== JSON.stringify(event) ||
        actual.records[actual.at].router.next !== next) {
      failures.push({ name: 'seed: ' + name, error: difference?.error ?? 'the wrong counter was not observed' });
    } else console.info('ROUTE_SEED wrong startup counter refused at ' + next);
  }
  const witness = [['cold', '/'], ['push', '/a']];
  for (const form of ['expanded', 'scalar']) {
    const name = form + ' captures focus on the departing entry';
    const d = await differs(work, form === 'scalar' ? SCALAR : ROWS, form,
      [['cold', '/'], ['focus-bump'], ['push', '/a']]);
    if (d) failures.push({ name, ...d });
  }
  const seeded = await differs(work, ROWS, 'expanded', witness, TODAY, true);
  if (seeded?.at !== 1 || JSON.parse(seeded.emitted).records[1] !== null)
    failures.push({ name: 'seed: dropped push record', error: 'comparison accepted the missing record' });
  // Seeds: where the LLP's rule differs from the emitted session, the comparison must say so.
  let seeds = 0;
  for (const [name, options, events, , expected, witness] of sequences) {
    if (witness) {
      seeds++;
      for (const profile of ['site', 'release']) {
        try { await scalarWitness(work, profile, options, events, witness); }
        catch (error) { failures.push({ name: `seed: ${name} [${profile}]`, error: error.message }); }
      }
      continue;
    }
    if (options.form === 'scalar' || !expected?.today || JSON.stringify(expected.today) === JSON.stringify(expected.rule)) continue;
    if (events.some((e) => ['edit', 'scroll', 'draft'].includes(e[0]) || e[2] === 'reject')) continue; // Not observed here.
    seeds++;
    if (!(await differs(work, options.routes, options.form ?? 'expanded', events, RULE, false, options.schema, null, options))?.emitted)
      failures.push({ name: 'seed: ' + name, error: 'the rule passed as the emitted session' });
  }
  for (const profile of ['site', 'release']) {
    if (profile === 'release') for (const [name, options, events] of fragmentOpens) {
      const d = await differs(work, options.routes, 'expanded', events, TODAY, false, options.schema ?? tripSchema, null, options, profile);
      if (d) failures.push({name:profile + ' ' + name, ...d});
    }
    try {
      for (const size of [8, 64])
        console.info('ROUTE_FRAGMENT_BACK_WORK', profile, size, JSON.stringify(await fragmentBackWork(work, profile, size)));
      await assert.rejects(() => fragmentBackWork(work, profile, 8, source =>
        once(source, 'navigation.entries().findLast(e=>{', 'navigation.entries().flatMap(e=>[e,e]).findLast(e=>{')),
      error => error.code === 'ERR_ASSERTION' && error.message.startsWith('Back examines each earlier entry address') &&
        isDeepStrictEqual(error.actual, [1,13]));
      console.info('ROUTE_SEED', profile, 'fragment Back refused thirteen address reads for seven earlier entries');
    } catch (error) { failures.push({name:profile+' fragment Back work', error:error.message}); }
    try { await compareHeldDraft(work, profile); }
    catch (error) { failures.push({ name: 'held private draft [' + profile + ']', error: error.message }); }
  }
  const redoGuard = 'if(id!=null&&index<0&&saved.length===stack.length+1';
  const resolveByURL = source => once(source, redoGuard, redoGuard.replace('if(', 'if(false&&'));
  for (const [name, at] of Object.entries(redoWitnesses)) {
    const [, options, events] = comparable.find(([label]) => label === name);
    const {routes, form = 'expanded', schema} = options;
    const d = await differs(work, routes, form, events, TODAY, false, schema, resolveByURL, options);
    if (d?.at !== at || !d.emitted || JSON.stringify(d.event) !== '["traverse",1]')
      failures.push({ name: 'seed: ' + name, error: 'URL-only resolution did not fail at Forward', ...d });
  }
  console.info('ROUTE_SEED URL-only resolution differs at Forward in ' + Object.keys(redoWitnesses).length + ' sequences');
  for (const [name, at, anchor, replacement] of [
    ['Forward to an entry of another lineage uses its URL', 4, '&&current().scope===routeScope', ''],
    ['Forward cannot give a recorded id to a second tab', 7, '&&!out.tabs.some(([,rows])=>rows.some(visit=>visit[0]===id))', ''],
    ['a document started on a later entry redoes older visits below its counter', 6, 'out.next=Math.max(out.next,id+1);', 'out.next=id+1;'],
  ]) {
    const [, {routes, form = 'expanded'}, events] = comparable.find(([label]) => label === name);
    const d = await differs(work, routes, form, events, TODAY, false, undefined, source => once(source, anchor, replacement));
    if (d?.at !== at || !d.emitted || JSON.stringify(d.event) !== '["traverse",1]')
      failures.push({ name: 'seed: ' + name, error: 'the wrong identity passed Forward', ...d });
    else console.info('ROUTE_SEED wrong identity refused at Forward: ' + name);
  }
  const [lateName, lateOptions, lateEvents] = comparable.find(([name]) =>
    name === 'a mismatched record cannot lend the recorded top id to another address');
  const borrowed = await differs(work, lateOptions.routes, lateOptions.form, lateEvents, TODAY, false,
    lateOptions.schema, source => once(source, '&&top[2]===raw', ''));
  const unguarded = borrowed?.emitted && JSON.parse(borrowed.emitted);
  if (borrowed?.at !== lateEvents.length - 1 || unguarded?.url !== '/b' ||
    JSON.stringify(unguarded.live) !== '[[0,"/"],[1,"/b"]]')
    failures.push({ ...borrowed, name: 'seed: ' + lateName, error: 'the comparison accepted the id belonging at /a on the /b entry' });
  else console.info('ROUTE_SEED a mismatched visit id is refused at Forward');
  const keptWords = await compareOwnerWords(work, failures, length);
  let trips;
  if (length >= 3) trips = {
    development: await compareTrips(work, failures, 'site'),
    release: await compareTrips(work, failures, 'release'),
  };
  const alphabets = {
    expanded: [['push', '/a'], ['push', '/b'], ['replace', '/b'], ['go', '/'], ['go', '/a'], ['open', '/a/more'], ['back'], ['link', '/'],
      ['traverse', -1], ['traverse', 1], ['traverse', -2], ['reload'], ['select', 'other'], ['select', 'home'], ['bump'], ['back', undefined, 'hold'], ['confirm']],
    scalar: [['push', '/a'], ['push', '/b'], ['replace', '/b'], ['go', '/'], ['go', '/a'], ['open', '/a/more'], ['link', '/'],
      ['traverse', -1], ['traverse', 1], ['traverse', -2], ['reload'], ['bump'], ['go', '/', 'hold'], ['confirm']],
  };
  for (const [form, alphabet] of Object.entries(alphabets)) {
    const rows = form === 'scalar' ? SCALAR : ROWS, seen = new Set();
    const walk = async (prefix) => {
      if (prefix.length) {
        words++;
        const d = await differs(work, rows, form, [['cold', '/'], ...prefix], TODAY, injected);
        // Report a difference once, by the shortest word that shows it.
        if (d && !seen.has(JSON.stringify(d.event) + d.at)) { seen.add(JSON.stringify(d.event) + d.at); failures.push({ name: `${form} ${JSON.stringify(prefix)}`, ...d }); }
      }
      if (prefix.length < length) for (const event of alphabet) await walk([...prefix, event]);
    };
    await walk([]);
  }
  const found = new Set();
  const unexpected = failures.filter(failure => {
    const entry = awaiting[failure.name];
    if (!entry) return true;
    const [id, witness, at] = entry;
    const matches = at===null ? failure.error?.split('\n',1)[0]===witness
      : failure.at===at && JSON.stringify(failure.event)===JSON.stringify(witness);
    if (!matches) return true;
    found.add(failure.name);
    console.info('ROUTE_AWAITED '+id+' '+failure.name);
    return false;
  });
  for (const name of Object.keys(awaiting)) if (!found.has(name))
    unexpected.push({name,error:'the route check passed or its awaited witness changed'});
  for (const f of unexpected) console.error(`DIFFERS ${f.name}\n  after ${f.at}: ${JSON.stringify(f.event)}\n  emitted ${f.emitted ?? f.error}\n  model   ${f.model ?? ''}`);
  console.info(JSON.stringify({ sequences: comparable.length, skipped: sequences.length - comparable.length, publications: fixtures.size, focusSequences: 2, seeds: seeds + 16 + (trips ? 2 : 0) + Object.keys(redoWitnesses).length, words, keptWords, trips, differences: unexpected.length, awaited: found.size, ms: Math.round(performance.now() - start) }));
  process.exit(unexpected.length ? 1 : 0);
}

if (import.meta.main) {
  const [, , step, work] = process.argv;
  if (step === '--prepare') prepare(work, 'existing');
  else if (step === '--prepare-orders') prepare(work, 'orders');
  else if (step === '--compare') {
    await delivery((id, profile, variant, script) => emitted(site(join(work, 'delivery-' + id, profile), script, variant), false, null, true));
    await compare(work);
  }
  else execFileSync('cargo', ['test', '-p', 'exact-web-routes-check', '--release',
    'publish_model::route_model_emitted', '--', '--ignored', '--exact', '--nocapture'], { cwd: repo, stdio: 'inherit' });
}
