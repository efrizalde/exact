import {afterAll, beforeAll, expect, test} from 'bun:test';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {observedBrowser as suiteBrowser} from './observed-browser.mjs';
import {published as bytes, referencePublisher} from './sequences/reference.mjs';
import {changeRead, kinds, publications, site} from './sites.mjs';

const actions = ['type', 'twice', 'press', 'select', 'none'];
const turns = ['accepted', 'refused', 'recovery', 'nested'];
let published;
const browsers = new Map();
beforeAll(() => { published = publications(); }, 120000);
afterAll(async () => {
  for (const browser of browsers.values()) await browser.close();
  published?.close();
});

async function browserFor(engine, history) {
  const cached = history === 'cached', key = engine + cached;
  if (!browsers.has(key)) {
    const options = engine === 'firefox' ? {firefoxUserPrefs:{'browser.sessionhistory.max_total_viewers':cached ? 8 : 0,'fission.bfcacheInParent':cached}}
      : cached ? {needs:['bfcache'], ignoreDefaultArgs:['--disable-back-forward-cache']} : {};
    browsers.set(key, await suiteBrowser(engine, options));
  }
  return browsers.get(key);
}

function rows(kind, mode) {
  const chunk = ['split','deferred'].includes(kind) && mode === 'release';
  const stamp = kind !== 'plain' && !chunk;
  const result = [];
  for (const time of ['script','handoff','chunk','reply','after-refusal']) {
    if (time === 'chunk' && !chunk || time === 'reply' && kind !== 'resource' ||
        time === 'handoff' && (chunk || kind === 'plain') || time === 'after-refusal' && !stamp) continue;
    for (const turn of turns) {
      if (time === 'after-refusal' && turn !== 'recovery') continue;
      if (!stamp && (time !== 'chunk' || turn === 'nested') && turn !== 'accepted') continue;
      if (['reply','handoff'].includes(time) && turn !== 'accepted') continue;
      for (const action of actions) for (const history of ['none','cached','recreated']) {
        result.push({kind, mode, time, turn, action, history});
      }
    }
  }
  return result;
}

function observe({time, turn, history}) {
  const by = id => document.querySelector('[data-testid="'+id+'"]');
  // A reader only stores its argument, so a delivery is a change of its slot's rendered
  // text. The mutation records keep every value in order, also within one task. A document
  // returned from the cache keeps its count when this script runs in it again.
  let slot, parts = [], rendered, delivered = 0;
  const values = new Map();
  function deliver(records) {
    const after = (node, k) => {
      for (let j=k+1;j<records.length;j++) if (records[j].type==='characterData' && records[j].target===node) return records[j].oldValue;
      return node.textContent;
    };
    records.forEach((record, k) => {
      if (record.type === 'characterData') {
        if (values.has(record.target)) values.set(record.target, after(record.target, k));
      } else {
        for (const node of record.addedNodes) {
          const found = node.nodeType===1 && (node.dataset.testid==='accepted-bound' ? node : node.querySelector('[data-testid=accepted-bound]'));
          if (found && found !== slot) { slot = found; parts = []; }
        }
        if (record.target === slot) parts = parts.filter(n => ![...record.removedNodes].includes(n));
        if (slot) for (const n of slot.contains(record.target) ? record.addedNodes : []) if (n.parentNode === slot && !parts.includes(n)) parts.push(n);
        for (const n of parts) if (!values.has(n)) values.set(n, after(n, k));
      }
      if (!slot) return;
      const text = parts.map(n => values.get(n)).join('');
      // The parsed text is the document's own; every later text is a delivery.
      if (rendered === undefined) { if (text) rendered = text; }
      else if (text !== rendered) { rendered = text; delivered++; }
    });
  }
  if (!window.deliveries) {
    const renders = new MutationObserver(deliver);
    renders.observe(document, {subtree:true, childList:true, characterData:true, characterDataOldValue:true});
    window.deliveries = () => { deliver(renders.takeRecords()); return delivered; };
  }
  window.frame = () => {
    const n = by('bound');
    return {value:n.value, model:by('accepted-bound').textContent, edits:deliveries(),
      presses:Number(by('presses').textContent), pressed:by('pressed').textContent, focus:n===document.activeElement,
      selection:[n.selectionStart,n.selectionEnd,n.selectionDirection]};
  };
  if (time === 'handoff') {
    const intercept = NavigateEvent.prototype.intercept;
    NavigateEvent.prototype.intercept = function(options) {
      if (!options.handler || new URL(this.destination.url).pathname !== '/home') return intercept.call(this,options);
      return intercept.call(this,{...options,handler:async (...args)=>{
        await new Promise(resolve=>window.enterDestination=resolve);
        return options.handler(...args);
      }});
    };
  }
  window.shown = [];
  addEventListener('pageshow', e => {
    shown.push(e.persisted);
    if (!by('bound')) return;
    window.restoredFrame = frame();
    if (history === 'cached' && sessionStorage.returning) setTimeout(()=>navigator.sendBeacon('/returned',
      JSON.stringify({cached:!!window.left && e.persisted,frame:frame()})),0);
  });
  // A recreated document starts a fresh transaction. This verdict belongs to the opening entry.
  if (sessionStorage.returning || time !== 'script' && time !== 'after-refusal' || turn === 'accepted') return;
  const update = Navigation.prototype.updateCurrentEntry;
  window.attempts = 0;
  Navigation.prototype.updateCurrentEntry = function(options) {
    if (++attempts === 1) {
      if (turn === 'nested') by('refuse').click();
      else return update.call(this, {state:{cannotClone() {}}});
    }
    return update.call(this, options);
  };
}

async function perform(page, action) {
  const field = page.getByTestId('bound');
  if (action === 'press') await page.getByTestId('revise').click();
  if (['type','twice','select'].includes(action)) {
    await field.focus();
    await field.evaluate(n => n.select());
    if (action !== 'select') await page.keyboard.insertText('x');
    if (action === 'twice') await page.keyboard.insertText('y');
    await field.evaluate(n => n.setSelectionRange(0,1,'backward'));
  }
}

function editSource(needle, replacement) {
  let hits = 0;
  return {apply(source) {
    if (!source.includes(needle)) return source;
    expect(source.split(needle).length).toBe(2);
    hits++;
    return source.replace(needle, replacement);
  }, hits:()=>hits};
}

async function run(engine, row, mutate) {
  // A cache row needs a persisted document. An eviction is a different history input.
  for (let attempt=0;;attempt++) {
    const failures=await runOnce(engine,row,mutate);
    const evicted=failures.some(({name})=>name==='cached document');
    if (!evicted || mutate || attempt===2 || failures.some(({name})=>name!=='cached document'&&!name.startsWith('Back '))) return failures;
  }
}

async function runOnce(engine, row, mutate) {
  const {kind,mode,time,turn,action,history} = row;
  const origin = site(published.dirs.get(kind+'/'+mode), time, mutate);
  const browser = await browserFor(engine, history);
  const page = await browser.newPage();
  page.setDefaultTimeout(4500);
  const get = id => page.getByTestId(id);
  const click = id => get(id).evaluate(n => n.click());
  const read = () => page.evaluate(() => frame());
  const entered = action === 'type' ? 'x' : action === 'twice' ? 'xy' : 'a';
  const typing = ['type','twice'].includes(action);
  try {
    await page.addInitScript(observe, row);
    await page.goto(origin.url, {waitUntil:time === 'script' ? 'commit' : 'load'});
    if (time !== 'script') await page.waitForFunction(() => !!document.querySelector('[data-testid=revise]')?.onclick);
    if (time === 'chunk') {
      if (turn !== 'accepted') await click('reject');
      await click('home');
    }
    if (time === 'handoff') {
      await click('home');
      await page.waitForFunction(()=>typeof window.enterDestination==='function');
    }
    if (['script','chunk','reply'].includes(time)) await origin.requested;
    if (time === 'after-refusal') expect(await page.evaluate(() => attempts)).toBe(1);
    await perform(page, action);
    const before = await read();
    if (typing) expect(before.value, 'native value before the boundary').toBe(entered);
    if (time === 'handoff') await page.evaluate(()=>enterDestination());
    origin.release();
    await page.waitForLoadState();
    if (time === 'chunk' || time === 'handoff') {
      await page.waitForFunction(wanted => !navigation.transition &&
        location.pathname==='/home' && document.querySelector('[data-testid=route]')?.textContent===wanted,
        turn === 'accepted' ? 'home' : 'start');
      if (time === 'chunk') {
        expect(origin.counts().chunks).toBeGreaterThan(1);
        if (turn !== 'accepted') {
          expect(await page.evaluate(() => navigation.currentEntry.getState() ?? null)).toBeNull();
        }
      }
    } else if (time === 'reply') {
      await page.waitForFunction(() => document.querySelector('[data-testid=rows]').textContent==='2');
      expect(origin.counts().chunks).toBe(0);
    }
    const refusedBoot = time === 'script' && ['refused','recovery'].includes(turn);
    const attempts = await page.evaluate(() => window.attempts);
    if (turn === 'recovery') await click('revise');
    const after = await read();
    const expected = {value:entered, model:refusedBoot ? 'a' : entered,
      edits:!typing || refusedBoot ? 0 : action === 'type' ? 1 : 2,
      pressed:(action==='press' && !(time==='script' && refusedBoot)) || turn==='recovery' ? 'b' : 'a',
      presses:Number(action==='press' && !refusedBoot) + Number(turn==='recovery'),
      focus:before.focus, selection:before.selection};
    const failures = [];
    const check = (name, seen, want) => {
      if (JSON.stringify(seen)!==JSON.stringify(want)) failures.push({name,seen,want});
    };
    for (const key of Object.keys(expected)) check(key, after[key], expected[key]);
    if (row.nestedTurns) check('nested turns', await page.evaluate(()=>window.nestedTurns), row.nestedTurns);
    if (time === 'script' && typing && refusedBoot) {
      const model = await get('bound').evaluate(n => n.model);
      check('adopted model', model, 'a');
    }
    if (refusedBoot) check('stamp attempts', attempts, 1);
    if (history !== 'none') {
      await page.evaluate(() => { window.left = true; sessionStorage.returning = '1'; });
      await page.goto(origin.url+'outside');
      if (history === 'cached') {
        // A cached traversal fires pageshow without an automation navigation commit.
        await page.evaluate(()=>setTimeout(()=>history.back(),0));
        const returned = await origin.returned;
        check('cached document', returned.cached, true);
        for (const key of Object.keys(expected)) check('Back '+key, returned.frame[key], expected[key]);
      } else {
        await page.goBack({waitUntil:'commit'});
        await page.waitForFunction(() => location.pathname !== '/outside' && window.shown?.length);
        check('cached document', await page.evaluate(() => !!window.left && shown.at(-1)), false);
        const back = await read();
        // On a fresh document D2 reconciles the browser-restored value exactly once.
        const restored = await page.evaluate(()=>restoredFrame);
        for (const key of ['value','focus','selection']) check('Back '+key, back[key], restored[key]);
        check('Back model', back.model, restored.value);
        check('Back deliveries', back.edits, restored.value === 'a' ? 0 : 1);
        check('Back presses', back.presses, 0);
      }
    }
    return failures;
  } finally {
    await page.context().close().finally(origin.close);
  }
}

for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  for (const kind of Object.keys(kinds)) {
    for (const row of rows(kind, mode)) {
      const id = [engine,mode,kind,row.time,row.turn,row.action,row.history].join('/');
      test(id, async () => {
        const failures = await run(engine,row);
        if (failures.length) console.info('ADOPTION '+id+' '+JSON.stringify(failures));
        expect(failures).toEqual([]);
      }, 12000);
    }
  }
}

// The source already owns these three editors when the first destination is requested.
for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  for (const outcome of mode==='release'?['accepted','refused','seed']:['accepted','refused']) {
    const refused=outcome==='refused', seeded=outcome==='seed';
    test([engine, mode, 'first destination', outcome].join('/'), async () => {
      const bind = 'controlEarly=null;source=null;';
      // The repeated delivery carries a mark, which the rendered slot shows.
      const replay = "for(const n of r.querySelectorAll('input'))if(n._input&&n.value!==n.defaultValue)controlRun(n,{type:'input',stopPropagation(){}},n._input,{value:n.value+'!'});";
      const edit = editSource(bind,bind+replay);
      const origin = site(published.dirs.get('split/'+mode), 'chunk',seeded?edit.apply:undefined);
      const page = await (await browserFor(engine, 'none')).newPage();
      const get = id => page.getByTestId(id);
      const click = id => get(id).evaluate(n => n.click());
      try {
        await page.goto(origin.url);
        await click('revise');
        if (refused) await click('reject');
        if (mode === 'release') { await click('home'); await origin.requested; }
        const value = refused ? 'x' : 'c';
        for (const [id, text] of [['other','k'], ['bound','k'], ['delayed',value]]) {
          await get(id).selectText();
          await page.keyboard.insertText(text);
        }
        await get('delayed').evaluate(n => n.setSelectionRange(0,1,'backward'));
        const snapshot = () => page.evaluate(() => {
          const by = id => document.querySelector('[data-testid="'+id+'"]');
          const n = by('delayed');
          return [n.value, by('accepted-delayed').textContent, by('accepted-other').textContent,
            by('accepted-bound').textContent, by('pressed').textContent,n===document.activeElement,n.selectionStart,n.selectionEnd,n.selectionDirection];
        });
        // Each of the three is read at input, so its slot already holds the typed text.
        const wanted = [value,value,'k','k','b',true,0,1,'backward'];
        expect(await snapshot()).toEqual(wanted);
        origin.release();
        if (mode === 'development') await click('home');
        await page.waitForFunction(refused => location.pathname==='/home' && !navigation.transition &&
          document.querySelector('[data-testid=route]').textContent===(refused?'start':'home'), refused);
        const arrival = await snapshot();
        await get('delayed').blur();
        expect(edit.hits()).toBe(Number(seeded));
        // The replay appends its mark after the selected text, preserving the backward range.
        const model=seeded?'k!':'k', third=seeded?value+'!':value;
        expect([arrival, (await snapshot()).slice(0,5)]).toEqual([
          [third,third,model,model,'b',true,0,1,'backward'],[third,third,model,model,'b']]);

      } finally { await page.context().close().finally(origin.close); }
    }, 10000);
  }
}

for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  for (const shape of ['members','group']) test([engine,mode,shape,'later chunk draft'].join('/'), async () => {
    const origin = site(published.dirs.get(shape+'/'+mode));
    const page = await (await browserFor(engine,'none')).newPage();
    const get = id => page.getByTestId(id);
    const click = id => get(id).evaluate(n => n.click());
    async function go(name) {
      await click(name);
      await page.waitForFunction(name => document.querySelector('[data-testid=route]').textContent===name,name);
    }
    try {
      await page.goto(origin.url);
      await go('home');
      await go('away');
      await get('draft').fill('k');
      const frames = [[await get('draft').inputValue(),await get('edited').textContent()]];
      await click('toggle');
      if (mode === 'release') {
        origin.holdTemplate();
        await click('detail');
        await origin.requested;
      }
      await get('draft').fill('m');
      frames.push([await get('draft').inputValue(),await get('edited').textContent()]);
      origin.release();
      if (mode === 'development') await go('detail');
      else await page.waitForFunction(() => document.querySelector('[data-testid=route]').textContent==='detail');
      await go('away');
      frames.push([await get('draft').inputValue(),await get('edited').textContent()]);
      expect(frames).toEqual([['k','k'],['m','m'],['m','m']]);
    } finally { await page.context().close().finally(origin.close); }
  });
}

for (const engine of ['chromium','firefox']) for (const seeded of [false,true]) test(engine+(seeded?'/seed/source adoption':'/refused destination keeps a readerless source binding'), async () => {
  const edit = editSource('for(const [n,v]of controlEarly)n.model=v;', '');
  const origin = site(published.dirs.get('unread/release'),'chunk',seeded?edit.apply:undefined);
  const page = await (await browserFor(engine,'none')).newPage();
  const field = page.getByTestId('bound');
  try {
    await page.goto(origin.url);
    await page.getByTestId('reject').evaluate(n => n.click());
    await page.getByTestId('home').evaluate(n => n.click());
    await origin.requested;
    await field.fill('x');
    const frame = () => field.evaluate(n => [n.value, Object.hasOwn(n,'model'),n.model??null,
      n===document.activeElement,n.selectionStart,n.selectionEnd,!!n._hold]);
    const source = await frame();
    expect(source.slice(0,3)).toEqual(['x',false,null]);
    origin.release();
    await page.waitForFunction(() => location.pathname==='/home' && !navigation.transition &&
      document.querySelector('[data-testid=route]').textContent==='start');
    if (seeded) {
      expect(edit.hits()).toBe(1);
      expect(await frame()).toEqual(source);
    } else expect(await frame()).toEqual(['x',true,'a',...source.slice(3)]);
  } finally { await page.context().close().finally(origin.close); }
});

for (const engine of ['chromium','firefox']) for (const mode of ['development','release']) {
  test([engine,mode,'viewport rollback stamps once'].join('/'), async () => {
    const row = {kind:'viewport',mode,time:'script',turn:'refused',action:'type',history:'none'};
    expect(await run(engine,row)).toEqual([]);
  });
}

for (const engine of ['chromium','firefox']) for (const mode of ['development','release']) {
  for (const word of ['pxp','ppx','seed']) test([engine,mode,'ordered presses and edit',word].join('/'), async () => {
    const seeded=word==='seed', sequence=seeded?'pxp':word;
    const edit=editSource("seen.set(n,v);q.push([n,v]);","seen.set(n,v);");
    const origin=site(published.dirs.get('ordered/'+mode),'script',seeded?edit.apply:undefined);
    const page = await (await browserFor(engine,'none')).newPage();
    try {
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      for (const event of sequence) {
        if (event==='p') await page.getByTestId('revise').click();
        else await page.getByTestId('bound').fill('x');
      }
      origin.release();
      await page.waitForLoadState();
      // Each press read the field as it stood at that press.
      const calls=await page.getByTestId('calls').textContent(), ordered={pxp:'pa;px;',ppx:'pa;pa;'}[sequence];
      if(seeded)expect(calls).not.toBe(ordered);else expect(calls).toBe(ordered);
      if(!seeded)expect(await page.getByTestId('accepted-bound').textContent()).toBe('x');
      expect(edit.hits()).toBe(Number(seeded));
    } finally { await page.context().close().finally(origin.close); }
  });
}

const activationSeeds = [
  ['keep the launch script during adoption','accepted','launchScript.remove();','queueMicrotask(()=>launchScript.remove());','resource'],
  ['discard accepted input','accepted',"drain(verdict!=='Accepted');",'drain(true);'],
  ['deliver refused input','refused',"drain(verdict!=='Accepted');",'drain(false);'],
];
for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  for (const [name,turn,needle,replacement,kind='routed'] of activationSeeds) test([engine,mode,'seed',name].join('/'), async () => {
    const edit = editSource(needle, replacement);
    const failures = await run(engine,{kind,mode,time:'script',action:'type',turn,history:'none'},edit.apply);
    expect(edit.hits()).toBe(1);
    const expected = turn === 'refused' ? 0 : 1;
    expect(failures.find(f=>f.name==='edits')).toEqual({name:'edits',seen:1-expected,want:expected});
    if (engine === 'firefox' && name === 'deliver refused input') console.info(`seed refused: deliver refused input :: edits were delivered after refusal (${mode})`);
  });

  test([engine,mode,'seed','discard another turn'].join('/'), async () => {
    for (const seeded of [false,true]) {
      const edit = editSource('if(cacheUndo){queueMicrotask(()=>turn(body));return;}',
        `if(cacheUndo){${seeded ? 'drain(true);' : ''}queueMicrotask(()=>{
          (window.nestedTurns ??= []).push({attempts:window.attempts,edits:window.deliveries(),verdict:turn(body)});
        });return;}`);
      const row = {kind:'routed',mode,time:'script',action:'type',turn:'nested',history:'none',
        nestedTurns:[{attempts:1,edits:seeded ? 0 : 1,verdict:'CommitRefused'}]};
      const failures = await run(engine,row,edit.apply);
      expect(edit.hits()).toBe(1);
      expect(failures).toEqual(seeded ? [
        {name:'model',seen:'a',want:'x'},
        {name:'edits',seen:0,want:1},
      ] : []);
    }
  }, 12000);

  test([engine,mode,'seed','unbind an adopted field'].join('/'), async () => {
    for (const seeded of [false,true]) {
    const edit = editSource('function controlAdopt(n,value,shape){n.model=value;', 'function controlAdopt(n,value,shape){');
    const adoption = editSource('adopt(r,view());', "adopt(r,view());window.boundAtAdoption=document.querySelector('[data-testid=bound]').model;");
    const origin = site(published.dirs.get('routed/'+mode),'script',s=>adoption.apply(seeded?edit.apply(s):s));
    const page = await (await browserFor(engine,'none')).newPage();
    try {
      await page.goto(origin.url,{waitUntil:'commit'});
      await page.getByTestId('bound').fill('x');
      origin.release();
      await page.waitForLoadState();
      expect([adoption.hits(),edit.hits()]).toEqual([1,Number(seeded)]);
      expect(await page.evaluate(()=>boundAtAdoption)).toBe(seeded?undefined:'a');
    } finally { await page.context().close().finally(origin.close); }
    }
  });
}

for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  test([engine,mode,'cold press retains editor focus and selection'].join('/'), async () => {
    const origin=site(published.dirs.get('retained/'+mode),'script'), page=await (await browserFor(engine,'none')).newPage();
    const field=page.getByTestId('bound');
    try {
      await page.goto(origin.url,{waitUntil:'commit'});
      await field.fill('abc');
      await field.evaluate(n=>n.setSelectionRange(0,2,'backward'));
      await page.getByTestId('revise').click();
      origin.release();
      await page.waitForLoadState();
      expect(await field.evaluate(n=>[n.value,n.model,n===document.activeElement,n.selectionStart,n.selectionEnd,n.selectionDirection]))
        .toEqual(['abc','abc',true,0,2,'backward']);
      expect(await page.getByTestId('presses').textContent()).toBe('1');
      expect(await page.getByTestId('accepted-bound').textContent()).toBe('abc');
    } finally { await page.context().close().finally(origin.close); }
  });
}

for (const mode of ['release','development']) {
  test(['firefox',mode,'seed','release hold during cached departure'].join('/'), async () => {
    const edit=editSource("if(!document.hidden)controlRelease(n);","controlRelease(n);");
    const row={kind:'routed',mode,time:'script',turn:'refused',action:'type',history:'cached'};
    const failures=await run('firefox',row,edit.apply);
    expect(edit.hits()).toBe(1);
    expect(failures.find(f=>f.name==='Back value')).toEqual({name:'Back value',seen:'a',want:'x'});
    console.info(`seed refused: release hold during cached departure :: Back restored a instead of x (${mode})`);
  });
}

for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  const buttons = Object.keys(kinds).map(kind => [kind+'-buttons',kind+'/buttons without editors']);
  buttons.push(['buttonListeners','button with two listeners'], ['mixedListeners','button with two listeners beside a field']);
  buttons.push(['buttonListeners','seed/button property guard',true], ['mixedListeners','seed/mixed button property guard',true]);
  for (const [fixture, label, seeded = false] of buttons) test([engine, mode, label].join('/'), async () => {
    const condition = fixture==='mixedListeners'?'action.call(n,e);':'action?.call(n,e);';
    const edit = editSource(condition, 'if(n.onclick)'+condition);
    const origin=site(published.dirs.get(fixture+'/'+mode),'script',seeded ? edit.apply : undefined);
    const page=await (await browserFor(engine,'none')).newPage();
    try {
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const button=page.getByTestId('revise'), count=page.getByTestId('presses');
      await button.click();
      await button.click();
      expect(await count.textContent()).toBe('0');
      origin.release();
      await page.waitForLoadState();
      expect(await count.textContent()).toBe(seeded ? '0' : '2');
      await button.click();
      expect(await count.textContent()).toBe(seeded ? '1' : '3');
      expect(edit.hits()).toBe(Number(seeded));
    } finally { await page.context().close().finally(origin.close); }
  });
}

for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  const refreshCases = [
    ['resource refresh before activation', ['default','abort','reload','abort','reload']],
    ['seed/discard the second refresh', ['default','abort','reload'],
      'forced.add(0);', 'if(!window.refreshed){window.refreshed=true;forced.add(0);}'],
    ['seed/delay cancellation until after reload', ['default','reload','reload','abort','abort'],
      'entry.controller.abort();}for(const entry of wanted)',
      'queueMicrotask(()=>entry.controller.abort());}for(const entry of wanted)'],
  ];
  for (const [name,sequence,needle,replacement] of refreshCases) {
    test([engine,mode,name].join('/'), async () => {
      const edit = needle && editSource(needle, replacement);
      const origin = site(published.dirs.get('feed/'+mode),'script',edit?.apply);
      const page = await (await browserFor(engine,'none')).newPage();
      try {
        // A refresh can abort the previous request before it reaches the server.
        await page.addInitScript(() => {
          const send = window.fetch;
          window.requests = [];
          window.fetch = function (url, options) {
            const {cache, signal} = options ?? {};
            requests.push({url, cache, aborted:signal?.aborted});
            signal?.addEventListener('abort', () => requests.push('abort'), {once:true});
            return send.call(this, url, options);
          };
        });
        await page.goto(origin.url,{waitUntil:'commit'});
        await origin.requested;
        const refresh = page.getByTestId('refresh');
        await refresh.click();
        await refresh.click();
        expect(origin.counts().resources).toBe(0);
        expect(await page.evaluate(()=>requests)).toEqual([]);
        origin.release();
        await page.waitForLoadState();
        if (edit) expect(edit.hits()).toBe(1);
        const expected = sequence.map(event => event === 'abort'
          ? event : {url:origin.url + 'list/feed', cache:event, aborted:false});
        expect(await page.evaluate(()=>requests)).toEqual(expected);
      } finally { await page.context().close().finally(origin.close); }
    }, 12000);
  }
}

// A text field read only by `change` keeps its document outside admission: an open change
// offer is retired at a persisted pagehide without delivery, so an admitted page could lose
// that draft across a kept history entry. The document is the reference publisher's, byte
// for byte, in both modes: this tree's publisher built without the admitted writer.
test('a text field read only by change keeps its document outside admission', () => {
  const reference = publications({changeRead}, referencePublisher().publisher);
  const refused = publications({changeRead});
  try {
    for (const mode of ['release','development']) {
      const dir = refused.dirs.get('changeRead/'+mode);
      const verdict = JSON.parse(readFileSync(join(dir,'early-control.json'),'utf8'));
      expect([mode,verdict.class,verdict.clause,verdict.awaited.split(':')[0]])
        .toEqual([mode,'change-only-text',"a text field's only reader is change",'early-control-interference']);
      expect([mode,bytes(dir)]).toEqual([mode,bytes(reference.dirs.get('changeRead/'+mode))]);
    }
  } finally { refused.close(); reference.close(); referencePublisher().close(); }
// The time covers building the reference publisher and this tree's own again.
}, 600000);

// The row pages read that field at input as well, so they are admitted. The same schedule
// there keeps the draft: type before activation, leave after it, return to the kept
// document and blur.
for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  test([engine,mode,'kept entry keeps a draft read at input and change'].join('/'), async () => {
    for (let attempt=0;;attempt++) {
      const origin=site(published.dirs.get('routed/'+mode),'script');
      const page=await (await browserFor(engine,'cached')).newPage();
      try {
        await page.addInitScript(()=>{
          addEventListener('pageshow',e=>{
            if (!sessionStorage.returning || location.pathname==='/outside') return;
            const n=document.querySelector('[data-testid=delayed]');
            const slot=()=>document.querySelector('[data-testid=accepted-delayed]').textContent;
            setTimeout(()=>{
              const frame=[n.value,slot(),n===document.activeElement,n.selectionStart,n.selectionEnd];
              n.blur();
              navigator.sendBeacon('/returned',JSON.stringify({cached:e.persisted && !!window.left,frame,settled:[n.value,slot()]}));
            },0);
          });
        });
        await page.goto(origin.url,{waitUntil:'commit'});
        await origin.requested;
        const field=page.getByTestId('delayed');
        await field.fill('xy');
        await field.evaluate(n=>n.setSelectionRange(0,1));
        origin.release(); await page.waitForLoadState();
        expect([await field.inputValue(),await page.getByTestId('accepted-delayed').textContent()]).toEqual(['xy','xy']);
        await page.evaluate(()=>{window.left=true;sessionStorage.returning='1';});
        await page.goto(origin.url+'outside');
        await page.evaluate(()=>setTimeout(()=>history.back(),0));
        const back=await origin.returned;
        if (!back.cached && attempt<2) continue;
        expect(back).toEqual({cached:true,frame:['xy','xy',true,0,1],settled:['xy','xy']});
        break;
      } finally { await page.context().close().finally(origin.close); }
    }
  },15000);
}

for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
  for (const seeded of mode === 'release' ? [false,true] : [false]) test(
    [engine,mode,seeded ? 'seed/literal window drain' : 'literal window button'].join('/'), async () => {
    const edit = editSource('if(e instanceof Event&&e.isTrusted&&target===n)', 'if(false)');
    const counted = mode==='release' ? editSource('if(e instanceof Event&&e.isTrusted&&target===n)press(e)', 'if(e instanceof Event&&e.isTrusted&&target===n){window.delivered++;press(e)}') : editSource('action?.call(n,e);', 'if(action)window.delivered++;action?.call(n,e);');
    const origin = site(published.dirs.get('literalMode/'+mode),'script',html=>seeded ? edit.apply(counted.apply(html)) : counted.apply(html));
    const page = await (await browserFor(engine,'none')).newPage();
    try {
      await page.goto(origin.url,{waitUntil:'commit'});
      await origin.requested;
      const button = page.getByTestId('roomy');
      const tuple = () => page.locator('body').getAttribute('data-exact-mode');
      await page.evaluate(() => {
        window.delivered = 0;
        window.nativeActivations = 0;
        document.addEventListener('click', () => window.nativeActivations++, true);
      });
      await button.evaluate(n=>{
        for(let root=n;root;root=root.parentElement)if(root._log){
          root._log.push([n,{isTrusted:true,stopPropagation(){}}]);
          break;
        }
      });
      await button.click();
      await button.click();
      expect(await tuple()).toBe('density=compact');
      origin.release();
      await page.waitForLoadState();
      expect(await tuple()).toBe(seeded ? 'density=compact' : 'density=roomy');
      expect(await page.evaluate(() => [window.delivered,window.nativeActivations])).toEqual([seeded ? 0 : 2,2]);
      expect(edit.hits()).toBe(Number(seeded));
    } finally { await page.context().close().finally(origin.close); }
  });
}
