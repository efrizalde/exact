import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { once } from '../support/differential.mjs';
import { site } from '../routed-turn-differential/browser.mjs';
import { runner } from '../routed-turn-differential/run.mjs';
import { tabs } from './forward-fallback.mjs';
import { contract } from './model/emitted.mjs';
import { SHOP, TABS, redoScalar, redoDraft, savedDraft, passwordDraft } from './model/sequences.mjs';

const settled = page => page.evaluate(() =>
  new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
const control = (page, name) => page.getByTestId(name);
const press = (page, name) => control(page, name).evaluate(node => node.click());
const read = page => page.evaluate(() => {
  const entry = navigation.currentEntry;
  const {router} = entry.getState();
  return {
    address: location.pathname, index: entry.index, tab: router.tab,
    stack: router.stack.map(visit => [visit[0], visit[2]]),
    view: (document.querySelector('[data-testid="route"]') ??
      document.querySelector('[data-testid="name"]')).textContent,
    product: document.querySelector('[data-testid="product-id"]')?.textContent ?? null,
    draft: document.querySelector('[data-testid="quantity"]')?.value ?? null,
    focus: document.activeElement?.dataset.testid ?? null,
  };
});
async function traverse(page, delta, index) {
  await page.evaluate(delta => history.go(delta), delta);
  await page.waitForFunction(index => navigation.currentEntry.index === index, index);
  await settled(page);
  return read(page);
}
const stack = (ids, paths) => ids.map((id, i) => [id, paths[i]]);

async function shopTrip(page) {
  await control(page, 'quantity').waitFor();
  await press(page, 'product');
  await press(page, 'other');
  await control(page, 'quantity').fill('27');
  assert.equal(await control(page, 'accepted').textContent(), '27', 'the shop accepts the draft');
  await press(page, 'product');
  await control(page, 'product').focus();
  await settled(page);
  const path = '/products/0';
  const pushed = await read(page);
  assert.deepEqual(pushed.stack, stack([0, 3, 4, 5], ['/', path, '/other', path]));
  const actual = [];
  for (const [delta, index] of [[-1, 2], [-1, 1], [1, 2], [1, 3]]) {
    actual.push(await traverse(page, delta, index));
  }
  const item = [path, 'product', '0'];
  const other = ['/other', 'other', null];
  const expected = [
    [2, other, [0, 3, 4], ['/', path, '/other'], 'quantity'],
    [1, item, [0, 3], ['/', path], null],
    [2, other, [0, 3, 4], ['/', path, '/other'], 'quantity'],
    [3, item, [0, 3, 4, 5], ['/', path, '/other', path], 'product'],
  ].map(([index, [address, view, product], ids, paths, focus]) =>
    ({address, index, tab:'home', view, product, stack:stack(ids, paths), draft:'27', focus}));
  assert.deepEqual(actual, expected, 'the shop restores the visit ids, draft and focus on both steps');
  await page.reload();
  await control(page, 'quantity').waitFor();
  const rebuilt = await read(page);
  for (const key of ['address', 'index', 'tab', 'view', 'product', 'stack'])
    assert.deepEqual(rebuilt[key], expected.at(-1)[key], 'reload reconstructs the settled ' + key);
  assert.equal(rebuilt.draft, '1', 'the shop root slot starts again in the new document');
  return actual;
}

async function knownCost(page) {
  await press(page, 'pushOther');
  await traverse(page, -1, 0);
  const redone = await traverse(page, 1, 1);
  assert.deepEqual([redone.address, redone.view, redone.tab, redone.stack],
    ['/other', 'other', 'home', stack([0, 2, 3], ['/', '/a', '/other'])]);
  await control(page, 'linkA').click();
  await page.waitForFunction(() => navigation.currentEntry.index === 2 && location.pathname === '/a');
  await press(page, 'replaceOther');
  const replaced = stack([0, 4], ['/', '/other']);
  assert.deepEqual((await read(page)).stack, replaced, 'replacing A with a different route mints a visit');
  await press(page, 'pushDraft');
  await traverse(page, -3, 0);
  const jump = await traverse(page, 1, 1);
  assert.deepEqual([jump.address, jump.view, jump.tab, jump.stack],
    ['/other', 'other', 'home', replaced]);
  await traverse(page, -1, 0);
  await press(page, 'back');
  await page.waitForFunction(() => location.pathname === '/other');
  await settled(page);
  const back = await read(page);
  assert.deepEqual([back.address, back.view, back.tab, back.stack, back.index],
    ['/other', 'other', 'home', replaced, 0]);
  return {redone, jump, back};
}

async function scalarEdit(page) {
  await press(page, 'pushA');
  await press(page, 'pushB');
  await control(page, 'linkA').click();
  await page.waitForFunction(() => navigation.currentEntry.index === 3 && location.pathname === '/a');
  await press(page, 'set17');
  assert.equal(await control(page, 'bump').textContent(), '17');
  await traverse(page, -3, 0);
  await traverse(page, 1, 1);
  await press(page, 'set42');
  assert.equal(await control(page, 'bump').textContent(), '42');
  await traverse(page, 1, 2);
  await press(page, 'toA');
  await page.waitForFunction(() => navigation.currentEntry.index === 1 && location.pathname === '/a');
  await settled(page);
  const actual = await page.evaluate(() => [
    +document.querySelector('[data-testid=bump]').textContent,
    navigation.entries().every(entry => {
      const record = entry.getState();
      return !Object.hasOwn(record, 'kept') && !Object.hasOwn(record, 'visitState');
    }),
  ]);
  assert.deepEqual(actual, [42, true], 'app pop preserves the live scalar edit');
  await page.reload();
  await control(page, 'bump').waitFor();
  assert.equal(await control(page, 'bump').textContent(), '0', 'reload starts the root slot from its declaration');
  return {actual, rebuilt:0};
}

async function visitEdit(page, expected = 'typed') {
  for (const action of ['pushA', 'pushB', 'pushA']) await press(page, action);
  await traverse(page, -1, 2);
  await traverse(page, 1, 3);
  const field = page.locator('[data-testid=draft]:not([inert] [data-testid=draft])');
  await field.fill('typed');
  assert.equal(await field.inputValue(), expected);
  await field.focus();
  const departed = await page.evaluate(() => {
    const entry = navigation.currentEntry, state = entry.getState();
    const root = state.router.stack[0][0], previous = state.kept[root];
    const kept = {...state.kept, [root]:['departing row fixture']};
    navigation.updateCurrentEntry({state:{...state, kept, visitState:['old value']}});
    return {key:entry.key, kept, previous, root};
  });
  assert.ok(Array.isArray(departed.previous), 'the entry already held a root visit row');
  assert.notDeepEqual(departed.previous, departed.kept[departed.root]);
  await traverse(page, -1, 2);
  const record = await page.evaluate(key => navigation.entries().find(entry => entry.key === key).getState(), departed.key);
  assert.ok(record.focus?.length, 'the departed entry recorded focus');
  assert.deepEqual(record.kept, departed.kept, 'departure capture preserves the current kept rows');
  assert.equal('visitState' in record, false, 'departure capture removes legacy visitState');
  const visible = await traverse(page, 1, 3);
  assert.deepEqual(visible.stack.map(([,path]) => path), ['/', '/a', '/b', '/a']);
  const recreated = await field.inputValue();
  assert.equal(recreated, expected, 'a recreated visit preserves its own draft');
  return {recreated};
}

const shownDraft = page => page.locator('[data-testid=draft]:not([inert] [data-testid=draft])');

const draftSource = contract(SHOP, 'expanded', redoDraft);
const draftMount = '            Draft()';
const withAutocomplete = expression => draftSource +
  `    input autocomplete=${expression} aria-label="Another field" testId="autocomplete-field"\n`;
const loopSource = once(once(draftSource,
  '  action bump:\n', '  action stepBack:\n    nav = back(nav)\n  action bump:\n'),
  '      h1 "Route"\n', '      button press=stepBack testId="back":\n        text "Back"\n      h1 "Route"\n');
const inAutocompleteLoop = (items, expression) => once(loopSource,
  '    input value=draft input=edit aria-label="Draft" testId="draft"\n',
  '    column:\n      input value=draft input=edit aria-label="Draft" testId="draft"\n' +
  `      for token in ${items} key=token:\n        input autocomplete=${expression} aria-label="Another field" testId="autocomplete-field"\n`);
const autocompleteLoops = [
  ['choice', '["email", "name"]', '(token == "email" ? "email" : "name")'],
  ['item', '["email", "name"]', 'token'],
  ['unbounded', '["name", draft]', 'token'],
];
const autocompleteCases = [
  ['ordinary', '(draft == "" ? "email" : "name")', 'email', 'name', true],
  ['password-arm', '(draft == "" ? "email" : "current-password")', 'email', 'current-password', false],
  ['unbounded', 'draft', '', 'edited draft', false],
];
const selectCases = ['off', 'name'];
const withSelect = token => draftSource +
  `    select autocomplete="${token}" aria-label="Choice" testId="autocomplete-select":\n      option "Option"\n`;
const fieldSelection = (id, before, after, keeps) => async page => {
  const field = control(page, id).last();
  assert.equal(await field.getAttribute('autocomplete'), before, 'the browser shows the declared field');
  const source = await page.evaluate(async () => {
    const scripts = performance.getEntriesByType('resource').map(entry => new URL(entry.name))
      .filter(url => url.origin === location.origin && url.pathname.startsWith('/regions/'));
    const bodies = await Promise.all([location.href, ...scripts].map(url => fetch(url).then(reply => reply.text())));
    return bodies.join('\n');
  });
  for (const helper of ['function keptCopy()', 'function keptLoad('])
    assert.equal(source.includes(helper), keeps, 'the publication selects ' + helper);
  await shownDraft(page).fill('edited draft');
  assert.equal(await field.getAttribute('autocomplete'), after, 'the live field shows the new token');
  const entry = await page.evaluate(() => navigation.currentEntry.getState());
  assert.deepEqual(entry.kept, keeps ? {[entry.router.stack.at(-1)[0]]:['edited draft']} : undefined,
    'the edited entry keeps only its eligible row');
  await page.reload();
  assert.equal(await shownDraft(page).inputValue(), keeps ? 'edited draft' : '', 'reload uses the selected row policy');
  return {keeps, before, after};
};
const visitMount = [
  '      for t in nav.tabs key=t.name:',
  '        for e in t.stack key=e.id:',
  '          column navigationKey=`${e.id}`:',
  '            text e.name',
  draftMount,
].join('\n');
const sensitiveTabs = contract(TABS, 'expanded', passwordDraft);
const sensitiveSelectedTab = once(sensitiveTabs, visitMount, [
  '      for e in stack(nav) key=e.id:',
  '        column navigationKey=`${e.id}`:',
  '          text e.name',
  '          Draft()',
].join('\n'));
const sensitiveTabDraft = mounted => async page => {
  const home = (await read(page)).stack.at(-1);
  await shownDraft(page).fill('tab draft');
  await press(page, 'tab-other');
  assert.equal((await read(page)).tab, 'other', 'the other tab opens');
  await press(page, 'tab-home');
  assert.deepEqual((await read(page)).stack.at(-1), home, 'Home returns to the same visit');
  const draft = await shownDraft(page).inputValue();
  assert.equal(draft, mounted ? 'tab draft' : '', 'the draft follows its mounted instance');
  await assertValueFree(page, ['tab draft'], false);
  return {mounted,draft};
};
const betweenPanels = once(draftSource, visitMount, visitMount.split('\n').map((line, i) =>
  i === 0 ? line + '\n        for panel in ["left", "right"] key=panel:' : '  ' + line).join('\n'));
const insidePanels = once(draftSource, draftMount,
  '            for panel in ["left", "right"] key=panel:\n  ' + draftMount);
const guardedStack = once(once(draftSource, 'component Fixture:\n',
  'component Fixture:\n  state showEditor = true\n'), visitMount, [
    '      if showEditor:',
    '        for e in stack(nav) key=e.id:',
    ...visitMount.split('\n').slice(2),
  ].join('\n'));
const renumbered = once(draftSource, visitMount,
  '      if count == 0:\n        text "New decoration"\n' + visitMount);
const renumberedState = once(renumbered, '        text "New decoration"', '        Decoration()') +
  'component Decoration:\n  state decoration = "New decoration"\n  view:\n    text decoration\n';
const movedDraft = once(draftSource, draftMount,
  '            if e.name == "b":\n  ' + draftMount);

async function repeatedEditors(page) {
  await press(page, 'pushA');
  const first = shownDraft(page).nth(0), second = shownDraft(page).nth(1);
  await first.fill('left draft');
  await second.fill('right draft');
  await press(page, 'idle');
  const values = [await first.inputValue(), await second.inputValue()];
  assert.deepEqual(values, ['left draft','right draft'], 'repeated editors have separate instance values');
  assert.equal(await page.evaluate(() => Object.hasOwn(navigation.currentEntry.getState(), 'kept')), false,
    'repeated editors have no history row');
  return {values};
}

async function visitGuardedStack(page) {
  await press(page, 'pushA');
  await shownDraft(page).fill('conditional draft');
  assert.equal(await shownDraft(page).inputValue(), 'conditional draft');
  await page.reload();
  assert.equal(await shownDraft(page).inputValue(), 'conditional draft', 'a conditional stack restores its draft');
  return {draft:'conditional draft'};
}

const republishDraft = (fixture, compatible) => async (page, _, publication) => {
  const scope = () => page.evaluate(() => navigation.currentEntry.getState().scope);
  await press(page, 'pushA');
  await press(page, 'pushB');
  await shownDraft(page).fill('saved in B');
  const before = await scope();
  publication.publish(fixture);
  await page.reload();
  await page.waitForFunction(() => !!navigation.currentEntry.getState()?.router);
  const {stack} = await read(page);
  const paths = stack.map(([, path]) => path);
  const draft = await shownDraft(page).inputValue();
  if (compatible) {
    assert.deepEqual([paths, draft], [['/','/a','/b'], 'saved in B'], 'an unrelated region keeps the stack and the draft');
    assert.equal(await scope(), before, 'a compatible publication keeps its scope');
  } else {
    assert.deepEqual([paths, draft], [['/','/b'], ''], 'a changed kept layout starts the visit cold');
    assert.notEqual(await scope(), before, 'a changed kept layout starts a new scope');
  }
  return {paths, draft};
};

const republishAutocomplete = fixture => async (page, outside, publication) => {
  const result = await republishDraft(fixture, true)(page, outside, publication);
  await press(page, 'back');
  await page.waitForFunction(() => location.pathname === '/a');
  assert.equal((await read(page)).index, 1, 'app Back returns to the original A entry');
  assert.equal((await traverse(page, 1, 2)).address, '/b', 'Forward returns to the preserved B entry');
  return result;
};

const discardOldRow = html => once(html, 'const state=historyEntry().getState();',
  'const state=historyEntry().getState();if(state?.kept)void state.kept[state.router.stack.at(-1)[0]]?.[0];');
const dirtyFirstStamp = source => once(source, /try\{((?:\$c\.)?navigation)\.updateCurrentEntry\(\{state\}\);/,
  `try{if(fields.router&&state.kept===undefined&&historyEntry().getState()?.kept){
    $1.addEventListener('currententrychange',()=>$1.updateCurrentEntry({state}),{once:true});
    $1.updateCurrentEntry({state:{...state,visitState:['first write fixture']}});
  }else $1.updateCurrentEntry({state});`);

async function publishPassword(page, _, publication) {
  const entries = () => page.evaluate(() => navigation.entries().map(entry => ({key:entry.key,state:entry.getState()})));
  await press(page, 'pushA');
  await shownDraft(page).fill('previous entry');
  await press(page, 'pushB');
  await shownDraft(page).fill('current entry');
  const [, earlier, current] = await entries();
  assert.deepEqual(current.state.kept[current.state.router.stack.at(-1)[0]], ['current entry']);
  assert.deepEqual(earlier.state.kept[earlier.state.router.stack.at(-1)[0]], ['previous entry']);
  publication.publish('sensitive-republication');
  await page.addInitScript(() => {
    const write = navigation.updateCurrentEntry.bind(navigation);
    window.routeWrites = [];
    navigation.updateCurrentEntry = update => {
      const submitted = {key:navigation.currentEntry.key, state:structuredClone(update.state)};
      window.routeWrites.push(submitted);
      const result = write(update);
      submitted.committed = true;
      return result;
    };
    const read = NavigationHistoryEntry.prototype.getState;
    window.oldRowReads = 0;
    NavigationHistoryEntry.prototype.getState = function () {
      const state = read.call(this);
      for (const row of Object.values(state?.kept ?? {})) {
        if (!Array.isArray(row)) continue;
        for (const [slot, value] of row.entries()) Object.defineProperty(row, slot, {
          get() { window.oldRowReads++; return value; },
        });
      }
      return state;
    };
  });
  await page.reload();
  assert.equal(await control(page, 'publication-password').getAttribute('type'), 'password');
  assert.equal(await shownDraft(page).inputValue(), '', 'the sensitive publication does not restore the recorded draft');
  assert.equal(await page.evaluate(() => window.oldRowReads), 0, 'the sensitive publication never reads an old row');
  const first = await page.evaluate(() => window.routeWrites[0]);
  assert.equal(first?.committed, true, 'the first submitted write succeeds');
  assert.equal(first.key, current.key, 'the first write cleans the current entry');
  assert.equal(first.state.kept, undefined, 'the first write removes the old rows');
  assert.equal(first.state.visitState, undefined, 'the first write has no legacy values');
  assert.notEqual(first.state.scope, current.state.scope, 'removing the kept layout changes the fingerprint');
  assert.deepEqual(first.state.router.stack.map(visit => visit[2]), ['/','/b'], 'the new scope constructs the cold route chain');
  assert.deepEqual((await entries())[1], earlier, 'the unvisited entry retains its original record');
  return {draft:'', router:['/','/b'], firstWrite:first.key === current.key};
}

async function visitJump(page, depth = 2) {
  for (let i=0; i<depth; i++) await press(page, i%2 ? 'pushB' : 'pushA');
  await shownDraft(page).fill('jump draft');
  const source = await read(page);
  await traverse(page, -depth, 0);
  const before = await keptReads(page);
  const started = performance.now();
  const destination = await traverse(page, depth, depth);
  const id = destination.stack.at(-1)[0];
  assert.deepEqual(destination.stack, [[0,'/'], [depth+1,'/b']], 'the jump creates a fresh visit');
  const draft = await shownDraft(page).inputValue();
  assert.equal(draft, 'jump draft', 'a Forward jump restores the reached entry’s draft');
  const reads = await keptReads(page) - before;
  assert.equal(reads, 1, 'a Forward jump reads one kept row');
  const row = await page.evaluate(id => navigation.currentEntry.getState().kept[id], id);
  assert.deepEqual(row, [draft], 'the arriving draft is stamped under the fresh id');
  return {source:source.stack, destination:destination.stack, draft, reads, ms:performance.now()-started};
}

async function savedRouterDraft(page) {
  for (const action of ['saveRoot','pushA','saveA']) await press(page, action);
  await control(page, 'link-home').click();
  await page.waitForFunction(() => navigation.currentEntry.index === 2 && location.pathname === '/');
  await press(page, 'savedPushB');
  const b = (await read(page)).stack.at(-1);
  await traverse(page, -1, 2);
  await traverse(page, 1, 3);
  await shownDraft(page).fill('B only');
  await press(page, 'restoreA');
  const a = await read(page);
  assert.deepEqual([b,a.stack.at(-1),await shownDraft(page).inputValue()],
    [[2,'/b'],[1,'/a'],''], 'a saved router cannot give A’s draft identity to B');
  return {b, a:a.stack.at(-1)};
}

async function visitReload(page) {
  const field = shownDraft(page);
  await press(page, 'pushA');
  await field.fill('lower');
  const lower = (await read(page)).stack.at(-1)[0];
  await press(page, 'tab-other');
  await field.fill('other');
  const other = (await read(page)).stack.at(-1)[0];
  await press(page, 'tab-home');
  await press(page, 'pushB');
  await field.fill('upper');
  const upper = (await read(page)).stack.at(-1)[0];
  const kept = await page.evaluate(() => navigation.currentEntry.getState().kept);
  await page.reload();
  await field.waitFor();
  const top = await field.inputValue();
  await traverse(page, -1, 3);
  const beneath = await field.inputValue();
  await press(page, 'tab-other');
  const inactive = await field.inputValue();
  assert.deepEqual({top, beneath, inactive}, {top:'upper', beneath:'lower', inactive:'other'},
    'reload restores the top, lower visit and inactive tab');
  assert.deepEqual([kept[lower], kept[upper], kept[other]],
    [['lower'], ['upper'], ['other']], 'entry records positional own slots keyed by visit id');
  return {top, beneath, inactive, kept};
}

const countKeptReads = html => once(html, 'function keptLoad(id,from=id){',
  'window.keptReadCount=0;function keptLoad(id,from=id){window.keptReadCount++;');
const exposeKeptRows = source => {
  const rows = source.includes('$c.keptRows') ? '$c.keptRows' : 'keptRows';
  return once(source, 'function keptBegin(){', `function keptBegin(){window.keptProbeRows=${rows};`);
};
const keptReads = page => page.evaluate(() => window.keptReadCount);

async function recreateDraft(page) {
  await press(page, 'pushA');
  await traverse(page, -1, 0);
  const previous = await keptReads(page);
  await traverse(page, 1, 1);
  assert.equal(await keptReads(page) - previous, 1, 'a recreated visit reads one kept row');
  return shownDraft(page);
}

async function visitLive(page) {
  const field = await recreateDraft(page);
  await field.fill('home');
  await press(page, 'tab-other');
  await field.fill('old other');
  await press(page, 'tab-home');
  await field.fill('new home');
  await press(page, 'tab-other');
  await field.fill('new other');
  const before = await keptReads(page);
  const values = [];
  for (const [delta, index] of [[-1, 3], [-1, 2], [1, 3], [1, 4]]) {
    await traverse(page, delta, index);
    values.push(await field.inputValue());
  }
  assert.deepEqual(values, ['new home', 'new other', 'new home', 'new other']);
  const reads = await keptReads(page) - before;
  assert.equal(reads, 0, 'Back and Forward read no kept rows for live visits');
  return {values, reads};
}

async function visitMismatched(page) {
  const field = await recreateDraft(page);
  await field.fill('wrong address');
  await press(page, 'pushB');
  const wrong = () => page.evaluate(() => {
    const state = navigation.entries()[1].getState();
    navigation.updateCurrentEntry({state});
    return state.router.stack.at(-1)[0];
  });
  const foreignID = await wrong();
  await traverse(page, -1, 1);
  const before = await keptReads(page);
  const forward = await traverse(page, 1, 2);
  assert.notEqual(forward.stack.at(-1)[0], foreignID);
  assert.equal(await field.inputValue(), '');
  assert.equal(await keptReads(page) - before, 0);
  await wrong();
  await page.reload();
  await field.waitFor();
  const rebuilt = await read(page);
  assert.notEqual(rebuilt.stack.at(-1)[0], foreignID);
  assert.equal(await field.inputValue(), '');
  assert.equal(await keptReads(page), 0);
  return {forward, rebuilt};
}

async function visitAcrossDocument(page, outside, evicted, requiresCache) {
  const field = await recreateDraft(page);
  await field.fill('lower');
  await press(page, 'pushB');
  await field.fill('upper');
  const previous = await page.evaluate(evicted => {
    if (evicted) addEventListener('unload', () => {});
    window.keptDocument = crypto.randomUUID();
    addEventListener('pageshow', event => { window.keptPersisted = event.persisted; });
    return window.keptDocument;
  }, evicted);
  const before = await keptReads(page);
  const address = page.url();
  await page.goto(outside);
  await page.evaluate(() => history.back());
  await page.waitForURL(address, {waitUntil:'commit'});
  await field.waitFor();
  await settled(page);
  const observed = await page.evaluate(() => [window.keptDocument ?? null, window.keptPersisted ?? false]);
  assert.equal(await field.inputValue(), 'upper', 'return restores the top edit');
  const reads = await keptReads(page);
  if (!evicted && observed[1]) {
    assert.deepEqual(observed, [previous, true]);
    assert.equal(reads, before, 'a cache return reads no kept rows');
  } else {
    assert.ok(evicted || !requiresCache, 'the cache-capable carrier resumed the document');
    assert.deepEqual(observed, [null, false]);
    if (!evicted) {
      await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pageshow', {persisted:true})));
      assert.equal(await keptReads(page), reads, 'the persisted event reads no kept rows');
      assert.equal(await field.inputValue(), 'upper');
    }
  }
  await traverse(page, -1, 1);
  assert.equal(await field.inputValue(), 'lower', 'return restores the lower edit');
  return {evicted:!observed[1], persisted:observed[1], reads};
}

const positional = once(once(contract(SHOP, 'expanded', redoDraft), '  state draft = ""',
  '  state draft = ""\n  state annotation = ""\n  action annotate(value: string):\n    annotation = value'),
  '    input value=draft input=edit aria-label="Draft" testId="draft"',
  '    column:\n      input value=draft input=edit aria-label="Draft" testId="draft"\n      input value=annotation input=annotate aria-label="Annotation" testId="annotation"');

async function positionalSlots(page) {
  await press(page, 'pushA');
  const field = shownDraft(page);
  const annotation = page.locator('[data-testid=annotation]:not([inert] [data-testid=annotation])');
  await field.fill('first position');
  await annotation.fill('second position');
  const row = await page.evaluate(() => {
    const {router, kept} = navigation.currentEntry.getState();
    return kept[router.stack.at(-1)[0]];
  });
  assert.deepEqual(row, ['second position','first position'], 'entry uses the declared slot order');
  await page.reload();
  assert.deepEqual([await annotation.inputValue(),await field.inputValue()], row,
    'reload restores both positional values in the DOM');
  return {row};
}

export function ancestorPassword(event, fieldHandler, owner = 'visit', multiple = false) {
  const source = contract([['home', '/'], ['a', '/a', 'home']], owner === 'visit' ? 'expanded' : 'scalar',
    owner === 'visit' ? redoDraft : redoScalar, true);
  const component = `  state captured = ""
  action remember(value: string):
    captured = captured + "${event}:" + value
  action ownInput(value: string):
    count = count + value.length
` + (multiple ? '  action ignore:\n    captured = captured\n' : '');
  const field = `    column ${event === 'composition' ? 'input' : event}=remember${multiple ? ' focus=ignore' : ''}:
      input type="password"${fieldHandler ? ' input=ownInput' : ''} aria-label="Password" testId="nested-password"
      text captured testId="captured"
`;
  if (owner === 'root') return once(once(source, '  action bump:\n',
    component + '  action bump:\n'), '      h1 "Route"\n', '      h1 "Route"\n' +
    field.split('\n').filter(Boolean).map(line => '  ' + line + '\n').join(''));
  return once(source, '  view:\n    input value=draft input=edit aria-label="Draft" testId="draft"\n',
    component.replace('    count = count + value.length', '    draft = value') + '  view:\n' + field);
}

async function assertValueFree(page, values, departure = true) {
  const entries = await page.evaluate(() => ({
    entries: navigation.entries().map(entry => ({key:entry.key,url:new URL(entry.url).pathname,record:entry.getState()})),
    current: navigation.currentEntry.key,
    history: history.state,
  }));
  for (const {record} of entries.entries) {
    assert.ok(record.router?.stack.length, 'the entry keeps its router');
    assert.equal(typeof record.scope, 'string');
    const {scope, router, focus, focusFrame, focusVisit, scroll, ...other} = record;
    assert.deepEqual(other, {}, 'entry keeps only routing and presentation');
  }
  if (departure) assert.ok(entries.entries.some(({record}) => record.focus?.length && record.scroll),
    'the departing entry keeps the captured focus and scroll');
  for (const value of values) assert.ok(!JSON.stringify(entries).includes(value), 'entry excludes ' + value);
  return entries;
}

const ancestorCases = [
  ['keydown', true, 'x'], ['keydown', false, 'y'], ['keyup', false, 'z'], ['keycapture', false, 'w'],
  ['input', false, 'nested-input'], ['change', false, 'nested-change'],
  ['composition', false, 'nested-composition'],
  ['input', false, 'multi-input', true], ['composition', false, 'multi-composition', true],
];
const ancestorId = (event, handler, multiple) =>
  `sensitive-ancestor-${event}-${handler ? 'with' : 'without'}-input${multiple ? '-multiple-handlers' : ''}`;
const eligibleSeed = html => once(once(html,
  'data-testid="nested-password" type="text"', 'data-testid="nested-password" type="password"'),
  'type:"text",\'aria-label\':"Password"', 'type:"password",\'aria-label\':"Password"');
export const ancestorJourney = (event, value, {controlOnly = false, multiple = false} = {}) => async page => {
  const field = control(page, 'nested-password');
  assert.equal(await field.getAttribute('type'), 'password');
  if (event.startsWith('key')) await field.press(value);
  else if (event === 'composition') {
    await field.focus();
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Input.imeSetComposition', {text:value, selectionStart:value.length, selectionEnd:value.length});
    await cdp.send('Input.insertText', {text:value});
    await cdp.detach();
  }
  else {
    await field.fill(value);
    if (event === 'change') await field.blur();
  }
  const observed = await control(page, 'captured').textContent();
  assert.equal(await field.inputValue(), value, 'the password field receives the edit');
  assert.equal(observed, !multiple && ['input','composition'].includes(event) ? '' : event + ':' + value,
    'the browser delivers the authored payload');
  const values = [event + ':' + value, ...(value.length > 1 ? [value] : [])];
  const before = controlOnly ? null : await assertValueFree(page, values, false);
  await field.focus();
  await press(page, 'pushA');
  if (controlOnly || process.env.EXACT_PRIVACY_TRACE) {
    const entries = await page.evaluate(() => navigation.entries().map(entry => entry.getState()));
    console.info(JSON.stringify({event, observed, entries}));
  }
  if (before) {
    const after = await assertValueFree(page, values);
    assert.notEqual(after.current, before.current, 'the push reaches a distinct destination entry');
    const addresses = snapshot => snapshot.entries.map(({key,url,record}) => [key,url,record.router.stack.at(-1)[2]]);
    assert.deepEqual(addresses(before), [[before.current,'/','/']], 'the edited entry still names Home');
    assert.deepEqual(addresses(after), [[before.current,'/','/'], [after.current,'/a','/a']],
      'the original and destination entries name their router tops');
    assert.ok(after.entries[0].record.focus?.length && after.entries[0].record.scroll,
      'the original entry holds the departure capture');
  }
  return {event, observed};
};

async function visitPrivacy(page) {
  const secret = 'private field fixture', derived = 'copied ' + secret;
  const within = id => page.locator(`[data-testid=${id}]:not([inert] [data-testid=${id}])`);
  await press(page, 'pushA');
  await within('own-password').fill(secret);
  await within('own-copy').evaluate(node => node.click());
  assert.equal(await within('own-copy').textContent(), derived);
  const ordinary = 'ordinary visit edit';
  await shownDraft(page).fill(ordinary);
  await press(page, 'pushB');
  await assertValueFree(page, [ordinary, secret, derived]);
  await traverse(page, -1, 1);
  assert.equal(await shownDraft(page).inputValue(), ordinary, 'a live visit keeps its draft');
  await traverse(page, -1, 0);
  await traverse(page, 1, 1);
  assert.deepEqual([await shownDraft(page).inputValue(), await within('own-password').inputValue(),
    await within('own-copy').textContent()], ['', '', ''], 'a recreated visit starts from its declarations');
  await page.evaluate(() => {
    const state = navigation.currentEntry.getState();
    const id = state.router.stack.at(-1)[0];
    navigation.updateCurrentEntry({state:{...state, kept:{[id]:['forged draft']}}});
  });
  await page.reload();
  assert.equal(await shownDraft(page).inputValue(), '', 'a new document ignores the forged row');
  assert.equal(await page.evaluate(() => Object.hasOwn(navigation.currentEntry.getState(), 'kept')), false);
  return {records:3, restored:''};
}

function privateInitializer(url) {
  const source = contract(SHOP, 'expanded', redoDraft, true);
  return once(once(source, 'component Fixture:\n', `type Answer = { value: string }
source read() -> Answer:
  url "${url}"
component Fixture:
  state password = ""
  action enter(value: string):
    password = value
  resource answer = read() when password != "" as shape Answer else empty()
`), `            Draft()
component Draft:
  state draft = ""
  action edit(value: string):
    draft = value
  view:
    input value=draft input=edit aria-label="Draft" testId="draft"
`, `            if e.name == "a":
              Draft(seed=password, reply=answer.value)
      input type="password" value=password input=enter aria-label="Password" testId="root-password"
      text answer.value testId="reply"
component Draft:
  props:
    seed: string
    reply: string
  state draft = seed
  state fromOwn = "own:" + draft
  state fromReply = reply
  state ordinary = "public"
  view:
    column:
      input value=draft aria-label="Draft" testId="draft"
      text fromOwn testId="from-own"
      text fromReply testId="from-reply"
      text ordinary testId="ordinary"
`);
}

const privateValues = {
  draft: 'private initializer fixture',
  'from-own': 'own:private initializer fixture',
  'from-reply': 'private resource fixture',
};

const privateInitialization = id => async page => {
  await control(page, 'root-password').fill(privateValues.draft);
  await page.waitForFunction(value => document.querySelector('[data-testid="reply"]').textContent === value,
    privateValues['from-reply']);
  await press(page, 'pushA');
  const field = control(page, id);
  assert.equal(id === 'draft' ? await field.inputValue() : await field.textContent(), privateValues[id]);
  assert.equal(await control(page, 'ordinary').textContent(), 'public');
  await control(page, 'draft').focus();
  await press(page, 'pushB');
  await assertValueFree(page, Object.values(privateValues));
  return {initialized:id};
};

async function visitRefusal(page) {
  const records = () => page.evaluate(() => navigation.entries().map(entry => entry.getState()));
  await press(page, 'pushA');
  await shownDraft(page).fill('accepted draft');
  const before = await records();
  await page.evaluate(() => {
    const native = navigation.updateCurrentEntry;
    window.keptWriteRefused = false;
    navigation.updateCurrentEntry = function({state}) {
      if (Object.values(state.kept ?? {}).some(row => row[0] === 'refused draft')) {
        window.keptWriteRefused = true;
        // Refusing every write would also hide a stale draft on the next turn.
        navigation.updateCurrentEntry = native;
        return native.call(this, {state:{...state, uncloneable:Symbol()}});
      }
      return native.call(this, {state});
    };
  });
  await shownDraft(page).fill('refused draft');
  assert.equal(await page.evaluate(() => window.keptWriteRefused), true, 'the edited row reached the refusing writer');
  assert.deepEqual(await records(), before, 'a refused write preserves every entry');
  await press(page, 'idle');
  assert.equal(await shownDraft(page).inputValue(), 'accepted draft', 'a refused write restores the field');
  const state = await page.evaluate(() => navigation.currentEntry.getState());
  assert.equal(state.kept[state.router.stack.at(-1)[0]][0], 'accepted draft', 'a refused write restores the live own value');
  await page.reload();
  assert.equal(await shownDraft(page).inputValue(), 'accepted draft', 'a refused value cannot return after reload');
  return {refused:true, restored:'accepted draft'};
}

async function keptWork(page, visits, development) {
  await recreateDraft(page);
  await traverse(page, -1, 0);
  const roots = await page.evaluate(() => navigation.currentEntry.getState().router.tabs.length);
  for (let i = roots; i < visits; i++) await press(page, i % 2 ? 'pushA' : 'pushB');
  if (visits === roots) await press(page, 'tab-other');
  const start = await page.evaluate(() => {
    const getState = NavigationHistoryEntry.prototype.getState;
    const write = navigation.updateCurrentEntry;
    const clone = globalThis.structuredClone;
    let other = 0, writes = 0, snapshots = 0;
    NavigationHistoryEntry.prototype.getState = function() {
      if (this.key !== navigation.currentEntry.key) other++;
      return getState.call(this);
    };
    navigation.updateCurrentEntry = function(change) { writes++; return write.call(this, change); };
    globalThis.structuredClone = function(value, options) {
      const rows = window.keptProbeRows;
      if (value === rows) snapshots += Object.keys(rows).length;
      else if (Array.isArray(value) && Object.values(rows).includes(value)) snapshots++;
      return clone(value, options);
    };
    window.keptCounts = () => {
      const {keptRows = 0, keptSlots = 0, keptExamined = 0, keptEdits = 0} = document.body.turnWork ?? {};
      return [other, writes, window.keptReadCount, keptRows, keptSlots, snapshots, keptExamined, keptEdits];
    };
    return window.keptCounts();
  });
  let previous = start;
  async function measure(name, perform, expected) {
    const start = performance.now();
    await perform();
    const now = await page.evaluate(() => window.keptCounts());
    const changed = now.map((count, i) => count - previous[i]);
    previous = now;
    const ms = Number((performance.now() - start).toFixed(3));
    if (expected) assert.deepEqual(changed, expected, name);
    return {changed, ms};
  }
  const idle = await measure('idle does no kept work', () => press(page, 'idle'), [0,0,0,0,0,0,0,0]);
  const root = await measure('root edit does no kept work', () => press(page, 'bump'), [0,0,0,0,0,0,0,0]);
  const own = await measure('stamp copies only the current entry’s eligible own slots',
    () => shownDraft(page).fill('owned edit'), [0,1,0,development ? visits : 0,development ? visits : 0,0,development ? visits : 0,development ? 1 : 0]);
  const observation = await page.evaluate(() => {
    const {router, kept} = navigation.currentEntry.getState();
    return [Object.keys(kept).length, kept[router.stack.at(-1)[0]][0], Object.values(kept).map(Object.keys)];
  });
  assert.deepEqual(observation, [visits, 'owned edit', Array.from({length:visits}, () => ['0'])]);
  const index = (await read(page)).index;
  const pop = await measure('pop to a live visit', () => traverse(page, -1, index - 1));
  assert.equal(pop.changed[2], 0, 'pop to a live visit reads no kept rows');
  assert.equal(pop.changed[5], 0, 'pop to a live visit clones no kept rows for rollback');
  assert.ok(pop.changed[6] <= visits, 'retirement examines at most the previous live rows');
  assert.equal(await shownDraft(page).inputValue(), '');
  return {visits, roots, idle, root, own, pop};
}

async function foreignTop(page) {
  await press(page, 'pushX');
  await control(page, 'link-home').click();
  await page.waitForFunction(() => navigation.currentEntry.index === 2 && location.pathname === '/');
  await press(page, 'pushB');
  await page.evaluate(() => {
    const native = navigation.traverseTo.bind(navigation);
    window.backRequests = 0;
    navigation.traverseTo = (key, options) => {
      window.backRequests++;
      const committed = Promise.withResolvers(), finished = Promise.withResolvers();
      window.deliverBack = async () => {
        delete navigation.traverseTo;
        const receipt = native(key, options);
        receipt.committed.then(committed.resolve, committed.reject);
        receipt.finished.then(finished.resolve, finished.reject);
        await receipt.committed;
        await receipt.finished.catch(error => { if (error.name !== 'AbortError') throw error; });
      };
      return {committed:committed.promise, finished:finished.promise};
    };
  });
  await press(page, 'toRoot');
  assert.equal(await page.evaluate(() => window.backRequests), 1, 'app Back sends one held request');
  await press(page, 'pushC');
  const pushed = await read(page);
  assert.deepEqual([pushed.index,pushed.address,pushed.view], [4,'/c','/c']);
  await page.evaluate(() => window.deliverBack());
  const late = await read(page);
  assert.deepEqual([late.index, late.address, late.view, late.stack], [3,'/c','/c',pushed.stack],
    'the real late receipt keeps the address and accepted visit aligned');
  const root = await traverse(page, -3, 0);
  const forward = await traverse(page, 2, 2);
  assert.deepEqual([forward.index, forward.address, forward.view, forward.stack],
    [2, '/', '/', root.stack], 'the root entry cannot reuse the recorded C visit id');
  const c = await page.evaluate(() => navigation.entries()[3].getState().router.stack.at(-1).slice(0,3));
  assert.deepEqual([c[0], c[2]], pushed.stack.at(-1), 'the C entry still records its own visit');
  return {late, forward};
}

async function refusedPopReload(page) {
  await press(page, 'pushA');
  await page.evaluate(() => {
    const refuse = event => {
      if (event.navigationType === 'traverse') {
        event.preventDefault();
        navigation.removeEventListener('navigate', refuse);
      }
    };
    navigation.addEventListener('navigate', refuse);
  });
  await press(page, 'toRoot');
  await settled(page);
  assert.deepEqual(await page.evaluate(() => [
    location.pathname, document.querySelector('[data-testid=route]').textContent,
  ]), ['/a','/'], 'the browser refused the traversal and the view accepted the root');
  await press(page, 'bump');
  const entry = await read(page);
  await page.reload();
  await page.waitForFunction(() => !!navigation.currentEntry.getState()?.router);
  await press(page, 'set42');
  await press(page, 'toRoot');
  await page.waitForFunction(() => location.pathname === '/');
  const root = await read(page);
  assert.equal(root.index, 0, 'the app pop traverses to the original root');
  const forward = await traverse(page, 1, 1);
  assert.deepEqual([entry.address, entry.stack.at(-1)[1], forward.view, await control(page, 'bump').textContent()],
    ['/a','/a','/a','42'], 'the refused pop leaves the destination available on Forward with the live edit');
  return {entry:entry.stack, root:root.index, forward:forward.view};
}

async function eviction(page) {
  await press(page, 'pushA');
  const original = await read(page);
  await press(page, 'pushB');
  await control(page, 'linkA').click();
  await page.waitForFunction(() => navigation.currentEntry.index === 3 && location.pathname === '/a');
  assert.deepEqual((await read(page)).stack, original.stack);
  const started = await page.evaluate(() => {
    addEventListener('unload', () => {});
    return performance.timeOrigin;
  });
  const outside = new URL('/__outside', page.url()).href;
  await page.route(outside, route => route.fulfill({contentType:'text/html', body:'<p>Outside</p>'}));
  await page.goto(outside);
  await page.evaluate(() => { history.go(-4); });
  await page.waitForFunction(started => location.pathname === '/' && performance.timeOrigin !== started &&
    navigation.currentEntry.index === 0 && !!navigation.currentEntry.getState()?.router, started);
  const recreated = await traverse(page, 3, 3);
  await traverse(page, -1, 2);
  await press(page, 'bump');
  assert.equal(await control(page, 'bump').textContent(), '1');
  await press(page, 'toA');
  await page.waitForFunction(() => navigation.currentEntry.index === 1 && location.pathname === '/a');
  const forward = await traverse(page, 1, 2);
  const value = await control(page, 'bump').textContent();
  assert.deepEqual([recreated.stack, forward.address, forward.view, value],
    [original.stack, '/b', '/b', '1'], 'eviction keeps the first A and the edited Forward entry');
  return {recreated, forward, value};
}

export function redoBrowserTests({test, afterAll}) {
  let root, host, data, ready;
  const engines = new Map(), requests = new Map();
  async function publish() {
    root = await mkdtemp(join(tmpdir(), 'exact-route-redo-'));
    data = Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
      const origin = request.headers.get('origin');
      if (new URL(request.url).pathname === '/private-reply' && origin)
        return Response.json({value:privateValues['from-reply']}, {headers:{'access-control-allow-origin':origin}});
      if (new URL(request.url).pathname === '/__outside')
        return new Response('<p>Outside</p>', {headers:{'content-type':'text/html'}});
      if (request.method !== 'GET' || new URL(request.url).pathname !== '/products' || !origin)
        return new Response(null, {status:404});
      requests.set(origin, (requests.get(origin) ?? 0) + 1);
      return Response.json([{id:0, price:'2.00'}], {headers:{'access-control-allow-origin':origin}});
    }});
    const shop = once(await readFile(new URL('../../../apps/web-fixture/turn-shop/app.contract', import.meta.url), 'utf8'),
      'https://turn.example/products', data.url.origin + '/products');
    const cost = once(once(once(tabs,
      '    b "/b"\n', '    b "/b"\n    a "/a"\n'),
      '  action pushDraft:\n', '  action replaceOther:\n    nav = replace(nav, "/other")\n  action pushDraft:\n'),
      '      for tab in nav.tabs key=tab.name:', `      button press=replaceOther testId="replaceOther":
        text "Replace"
      link href="/a" testId="linkA":
        text "Open A"
      for tab in nav.tabs key=tab.name:`);
    await runner(root, [
      {id:'shop', source:shop, entries:['/', '/other', '/products/0']},
      {id:'known-cost', source:cost, entries:['/', '/a', '/other', '/draft']},
      {id:'scalar-edit', source:contract(SHOP, 'scalar', redoScalar), entries:['/', '/a', '/b', '/x', '/c']},
      {id:'visit-positional', source:positional, entries:['/', '/a']},
      {id:'visit-edit', source:contract(SHOP, 'expanded', redoDraft), entries:['/', '/a', '/b']},
      ...autocompleteLoops.map(([name, items, expression]) =>
        ({id:'autocomplete-loop-' + name, source:inAutocompleteLoop(items, expression), entries:['/', '/a', '/b']})),
      ...autocompleteCases.map(([name, expression]) =>
        ({id:'autocomplete-' + name, source:withAutocomplete(expression), entries:['/']})),
      ...selectCases.map(token => ({id:'autocomplete-select-' + token, source:withSelect(token), entries:['/']})),
      {id:'repeat-panels', source:betweenPanels, entries:['/', '/a']},
      {id:'repeat-editors', source:insidePanels, entries:['/', '/a']},
      {id:'guarded-stack', source:guardedStack, entries:['/', '/a']},
      {id:'visit-renumbered', source:renumbered, entries:['/', '/a', '/b']},
      {id:'visit-renumbered-state', source:renumberedState, entries:['/', '/a', '/b']},
      {id:'visit-moved-draft', source:movedDraft, entries:['/', '/a', '/b']},
      {id:'visit-new-slot', source:positional, entries:['/', '/a', '/b']},
      {id:'saved-router-draft', source:contract(SHOP, 'expanded', savedDraft), entries:['/', '/a', '/b']},
      {id:'visit-marker', source:once(contract(SHOP, 'expanded', redoDraft), '    draft = value',
        '    draft = value + "/*owner-kept{*/"'), entries:['/', '/a', '/b']},
      {id:'visit-privacy', source:contract(SHOP, 'expanded', {...redoDraft,privateDraft:true}, true), entries:['/', '/a']},
      {id:'sensitive-republication', source:contract(SHOP, 'expanded', passwordDraft), entries:['/', '/a', '/b']},
      {id:'sensitive-tabs-mounted', source:sensitiveTabs, entries:['/']},
      {id:'sensitive-tabs-unmounted', source:sensitiveSelectedTab, entries:['/']},
      {id:'private-initializer', source:privateInitializer(data.url.origin + '/private-reply'), entries:['/', '/a']},
      {id:'visit-reload', source:contract([...TABS, ['b', '/b', 'home']], 'expanded', redoDraft), entries:['/', '/a', '/b', '/other']},
      {id:'visit-scroller', source:contract([...TABS, ['b', '/b', 'home']], 'expanded', redoDraft, true), entries:['/', '/a', '/b', '/other']},
      ...ancestorCases.map(([event, handler, , multiple]) =>
        ({id:ancestorId(event, handler, multiple), source:ancestorPassword(event, handler, 'visit', multiple), entries:['/']})),
      {id:'sensitive-ancestor-eligible-seed',
        source:once(ancestorPassword('keydown', false), 'type="password"', 'type="text"'), entries:['/']},
    ]);
    host = site(root);
  }
  afterAll(async () => {
    for (const engine of engines.values()) await (await engine.catch(() => null))?.close();
    host?.close();
    data?.stop(true);
    if (root) await rm(root, {recursive:true, force:true});
  });
  for (const engine of ['chromium', 'firefox', 'webkit']) for (const mode of ['release', 'development']) {
    const counts = size => (page => keptWork(page, size, mode === 'development'));
    const seedOtherRead = html => once(html, 'function keptCopy(){',
      'function keptCopy(){navigation.entries().find(entry=>entry.key!==historyEntry().key)?.getState();');
    const work = engine === 'chromium' ? [
      ...['visit-edit','visit-reload','visit-scroller'].flatMap(fixture => [2,16].map(size =>
        [fixture, '/', counts(size), `${fixture}-work-${size}`])),
      ['visit-reload', '/', visitLive, 'visit-live-read-seed', html => once(html,
        'if(index>=0&&stack[index][2]===raw){', 'if(index>=0&&stack[index][2]===raw){keptLoad(-1);'),
        'Back and Forward read no kept rows for live visits'],
      ['visit-edit', '/', page => visitJump(page,16), 'visit-jump-read-seed', html => once(html,
        'keptLoad(visit[0],saved[0]);', '{keptLoad(-1);keptLoad(visit[0],saved[0]);}'),
        'a Forward jump reads one kept row'],
      ['visit-positional', '/', positionalSlots, 'visit-positional-seed',
        html => once(html, 'kept[id]=row;', 'kept[id]=row.slice().reverse();'),
        'entry uses the declared slot order'],
      ['visit-edit', '/', counts(16), 'visit-work-seed', seedOtherRead,
        'stamp copies only the current entry’s eligible own slots'],
      ['visit-edit', '/', counts(16), 'visit-copy-seed', html => once(html, 'function keptBegin(){',
        'function keptBegin(){structuredClone(window.keptProbeRows);'), 'idle does no kept work'],
      ['visit-edit', '/', counts(16), 'visit-row-copy-seed', html => once(html, 'function keptBegin(){',
        'function keptBegin(){structuredClone(Object.values(window.keptProbeRows)[0]);'), 'idle does no kept work'],
      ['visit-edit', '/', page => visitEdit(page), 'visit-capture-kept-seed', html => once(html,
        'writing=true;', 'if(!fields.router)state.kept=keptCopy();writing=true;'),
        'departure capture preserves the current kept rows'],
      ['repeat-panels', '/', repeatedEditors, 'repeat-panels-seed',
        html => once(html, 'slice(0,routeDepth[slot])', 'slice(0,routeDepth[slot]).filter((_,i)=>i!==1)'),
        'repeated editors have separate instance values'],
      ['guarded-stack', '/', visitGuardedStack, 'guarded-stack-seed',
        html => once(html, 'kept[id]=row;', 'kept[id]=[];'), 'a conditional stack restores its draft'],
      ['visit-edit', '/', republishDraft('visit-new-slot',true), 'scope-renumbered-seed',
        undefined, 'an unrelated region keeps the stack and the draft'],
      ['visit-edit', '/', visitRefusal, 'visit-refusal-seed', html => once(html,
        'for(let i=undo.length;i--;)undo[i]();', ''), 'a refused write restores the live own value'],
      ['sensitive-ancestor-eligible-seed', '/', ancestorJourney('keydown', 's'), 'sensitive-ancestor-eligible-seed',
        eligibleSeed, 'entry keeps only routing and presentation'],
      [ancestorId('keydown', false), '/', ancestorJourney('keydown', 'y'), 'sensitive-ancestor-refused-push',
        html => once(html, 'routeCapture();const out=',
          'routeCapture();if(raw==="/a")throw Error("refused push fixture");const out='),
        'the push reaches a distinct destination entry'],
      ['autocomplete-select-name', '/', fieldSelection('autocomplete-select', 'off', 'off', false),
        'autocomplete-skipped-select-seed', source => once(source, 'autocomplete:"name"', 'autocomplete:"off"'),
        'the publication selects function keptCopy()', html => once(html, 'autocomplete="name"', 'autocomplete="off"')],
    ] : [];
    for (const [fixture, entry, journey, label = fixture, mutate, refusal, editDocument] of [['shop', '/', shopTrip], ['known-cost', '/a', knownCost],
      ['scalar-edit', '/', scalarEdit], ['visit-edit', '/', page => visitEdit(page)],
      ['visit-marker', '/', page => visitEdit(page, 'typed/*owner-kept{*/')],
      ['scalar-edit', '/', eviction, 'eviction'],
      ...(engine === 'chromium' ? [['scalar-edit', '/', refusedPopReload, 'refused-pop-reload'],
        ['autocomplete-loop-choice', '/', republishAutocomplete('autocomplete-loop-item'), 'autocomplete-loop-republication'],
        ['autocomplete-loop-choice', '/', republishAutocomplete('autocomplete-loop-unbounded'), 'autocomplete-loop-republication-seed',
          undefined, 'an unrelated region keeps the stack and the draft'],
        ['autocomplete-loop-unbounded', '/', fieldSelection('autocomplete-field', '', 'edited draft', false)],
        ...autocompleteCases.map(([name, , before, after, keeps]) =>
          ['autocomplete-' + name, '/', fieldSelection('autocomplete-field', before, after, keeps)]),
        ...selectCases.map(token => ['autocomplete-select-' + token, '/', fieldSelection('autocomplete-select', token, token, token === 'name')]),
        ['visit-edit', '/', publishPassword, 'sensitive-republication'],
        ['visit-edit', '/', publishPassword, 'sensitive-read-and-discard-seed', discardOldRow,
          'the sensitive publication never reads an old row'],
        ['visit-edit', '/', publishPassword, 'sensitive-dirty-first-write-seed', dirtyFirstStamp,
          'the first write has no legacy values'],
        ['sensitive-tabs-mounted', '/', sensitiveTabDraft(true)],
        ['sensitive-tabs-unmounted', '/', sensitiveTabDraft(false)],
        ['saved-router-draft', '/', savedRouterDraft], ['visit-positional', '/', positionalSlots],
        ...[2,16].map(depth => ['visit-edit', '/', page => visitJump(page,depth), 'visit-jump-'+depth]),
        ['repeat-panels', '/', repeatedEditors], ['repeat-editors', '/', repeatedEditors],
        ['guarded-stack', '/', visitGuardedStack],
        ['visit-edit', '/', republishDraft('visit-renumbered',true), 'scope-renumbered'],
        ['visit-edit', '/', republishDraft('visit-renumbered-state',true), 'scope-renumbered-state'],
        ['visit-edit', '/', republishDraft('visit-moved-draft',false), 'scope-changed-owner'],
        ['visit-edit', '/', republishDraft('visit-new-slot',false), 'scope-added-slot']] : []),
      ['scalar-edit', '/', foreignTop, 'foreign-top'], ['visit-reload', '/', visitReload],
      ['visit-reload', '/', visitLive, 'visit-live'], ['visit-edit', '/', visitMismatched, 'visit-mismatched'],
      ['visit-privacy', '/', visitPrivacy], ['visit-edit', '/', visitRefusal, 'visit-refused'],
      ...(engine === 'chromium' ? ancestorCases.map(([event, handler, value, multiple]) =>
        [ancestorId(event, handler, multiple), '/', ancestorJourney(event, value, {multiple})]) : []),
      ...(engine === 'chromium' ? Object.keys(privateValues).map(id =>
        ['private-initializer', '/', privateInitialization(id), 'private-initializer-' + id]) : []),
      ['visit-edit', '/', (page, outside) => visitAcrossDocument(page, outside, true), 'visit-evicted'],
      ['visit-edit', '/', (page, outside) => visitAcrossDocument(page, outside, false, engine === 'chromium'), 'visit-cache'], ...work]) {
      test(`route redo ${engine}/${mode}/${label}`, async () => {
        await (ready ??= publish());
        const cache = engine === 'chromium' && label === 'visit-cache';
        const carrier = cache ? 'chromium-cache' : engine;
        if (!engines.has(carrier)) engines.set(carrier, suiteBrowser(engine, cache
          ? {needs:['bfcache'], ignoreDefaultArgs:['--disable-back-forward-cache']} : {}));
        const browser = await engines.get(carrier), page = await browser.newPage();
        const copies = {'visit-copy-seed':16, 'visit-row-copy-seed':1}[label];
        const observeCopies = label.includes('-work-') || copies;
        const observeReads = observeCopies || label.startsWith('visit-jump-') ||
          ['visit-live','visit-live-read-seed','visit-mismatched','visit-cache','visit-evicted'].includes(label);
        const probe = observeReads ? html => {
          const counted = countKeptReads(mutate ? mutate(html) : html);
          return observeCopies ? exposeKeptRows(counted) : counted;
        } : mutate;
        const job = host.open({fixture, mode, entry, mutate:probe, editDocument, fault:probe && label});
        const errors = [], firstFailure = host.failures.length;
        page.on('pageerror', error => errors.push(error.message));
        try {
          let outside = data.url.origin + '/__outside';
          if (engine !== 'chromium' && ['visit-cache', 'visit-evicted'].includes(label)) {
            outside = new URL('/__outside', job.url).href;
            await page.route(outside, route => route.fulfill({contentType:'text/html', body:'<p>Outside</p>'}));
          }
          const response = await page.goto(job.url);
          assert.ok(response.ok(), host.failures.at(-1) ?? 'the route fixture loads');
          await page.waitForFunction(() => !!navigation.currentEntry.getState()?.router);
          if (refusal) {
            await assert.rejects(() => journey(page, outside, job), error =>
              error.code === 'ERR_ASSERTION' && error.message.split('\n',1)[0] === refusal &&
              (!copies || error.actual[5] === copies) &&
              (label !== 'visit-refusal-seed' || (error.actual === 'refused draft' && error.expected === 'accepted draft')));
            assert.deepEqual([...errors, ...host.failures.slice(firstFailure)], []);
            console.info('ROUTE_KEPT_SEED', JSON.stringify({mode, label, refusal, copies}));
            return;
          }
          const observed = await journey(page, outside, job);
          if (fixture === 'shop') {
            assert.equal(requests.get(new URL(job.url).origin), 2, 'initial document and reload each load products once');
            const cold = await browser.newContext({javaScriptEnabled:false});
            try {
              const noActivation = await cold.newPage();
              for (const state of [observed[0], observed[1]]) {
                const document = host.open({fixture, mode, entry:state.address});
                try {
                  await noActivation.goto(document.url);
                  assert.equal(await control(noActivation, 'route').textContent(), state.view, 'cold document shows the same route');
                  const product = control(noActivation, 'product-id');
                  assert.equal(await product.count() ? await product.textContent() : null, state.product);
                } finally { document.close(); }
              }
            } finally { await cold.close(); }
          }
          assert.deepEqual([...errors, ...host.failures.slice(firstFailure)], []);
          if (observed.reason) {
            if (JSON.stringify(observed.actual) !== JSON.stringify(observed.decided))
              assert.deepEqual(observed.actual, observed.current, 'the pending D1 witness has its recorded loss');
            assert.deepEqual(observed.actual, observed.decided, observed.reason);
          }
          console.info('ROUTE_REDO_BROWSER', JSON.stringify({engine, version:browser.browser.version(), mode, fixture, observed}));
        } finally {
          await page.context().close();
          job.close();
        }
      }, 180_000);
    }
  }
}
