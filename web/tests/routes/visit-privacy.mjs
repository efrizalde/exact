import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';

export async function privacyHistoryPage(engine, source) {
  const {suiteBrowser}=await import('../../../tools/browser/launch.mjs');
  const browser=await suiteBrowser(engine);
  const context=await browser.newContext({viewport:{width:375,height:800}});
  const errors=[];
  let page;
  try {
    page=await context.newPage();
    page.on('pageerror',error=>errors.push(error.message));
    await page.addInitScript({content:source});
  } catch(error) {
    await context.close();
    throw error;
  }
  return {
    evaluate:expression=>page.evaluate(expression),
    navigate:url=>page.goto(url), reload:()=>page.reload(), close:()=>context.close(),
    travel:delta=>delta===-1?page.goBack():page.goForward(), errors:()=>errors,
    call(method, params) {
      if(method==='Input.insertText')return page.keyboard.insertText(params.text);
      if(method==='Page.addScriptToEvaluateOnNewDocument')return page.addInitScript({content:params.source});
      throw Error(`Use an input or init script for ${engine}: ${method}`);
    },
  };
}

const fields = [
  ['password', 'draft', ''],
  ['second-writer', 'draft', ''],
  ['code', 'code', 'initial code'],
  ['card', 'card', ''],
  ['replacement', 'replacement', ''],
  ['current', 'current', ''],
  ['private', 'private', ''],
];
const model = (page, id) => page.evaluate(`matrix.text('${id}-model')`);
const inputValue = (page, id) => page.evaluate(`matrix.node('${id}').value`);
const scalarOptions = {fixture:'scalar-password', path:'/items/a'};
const graphOptions = {...scalarOptions, fixture:'visit-write-graph'};
const push = page => page.evaluate("void matrix.node('next').click()");
const click = (page, id) => page.evaluate(`void matrix.node('${id}').click()`);
const display = page => page.evaluate("matrix.text('display')");

async function type(page, field, text) {
  await page.evaluate(`void matrix.node('${field}').select()`);
  await page.call('Input.insertText', {text});
  assert.equal(await inputValue(page, field), text, 'the browser delivers real text input');
}

function historyRecords() {
  return {
    entry: navigation.currentEntry.getState(),
    history: history.state,
    entries: navigation.entries().map(entry => entry.getState()),
    session: {...sessionStorage},
    local: {...localStorage},
  };
}

const contains = async (page, text) =>
  (await page.evaluate(`JSON.stringify((${historyRecords})())`)).includes(text);

async function observeDeparture(page, text) {
  await page.evaluate(`addEventListener('pagehide', () => {
    const stored = JSON.stringify((${historyRecords})()).includes(${JSON.stringify(text)});
    sessionStorage.setItem('test-departure', String(stored));
  }, {once:true})`);
}

async function assertDeparture(page, phase) {
  const stored = await page.evaluate(`(() => {
    const stored = sessionStorage.getItem('test-departure');
    sessionStorage.removeItem('test-departure');
    return stored;
  })()`);
  assert.equal(stored, 'false', phase);
}

function scalar(field, slot, initial) {
  return async ({page, frame, toolbar}) => {
    const value = `typed-${field}-fixture`;
    assert.equal(await model(page, slot), initial, 'the initial model is shown on activation');
    const cold = await page.evaluate(`fetch(location.href).then(r=>r.text()).then(html=>
      new DOMParser().parseFromString(html,'text/html').querySelector('[data-testid="${field}"]').value)`);
    assert.equal(cold, initial, 'cold markup and activation show the same initial input');
    await type(page, field, value);
    assert.equal(await model(page, slot), value, 'the field writes the authored slot');
    assert.equal(await contains(page, value), false, `typing ${field} leaves no value in history`);
    await type(page, 'ordinary', 'first visit');
    await observeDeparture(page, value);
    await page.reload();
    await frame(page);
    await assertDeparture(page, 'pagehide leaves no excluded value in history');
    assert.equal(await inputValue(page, field), initial, 'reload restores the initial value of the excluded input');
    assert.equal(await inputValue(page, 'ordinary'), '', 'reload initializes the ordinary root slot');
    await type(page, field, value);
    await push(page);
    assert.equal(await model(page, slot), value, 'a new visit shares the live root slot');
    assert.equal(await contains(page, value), false, 'push leaves no value in either entry');
    await type(page, 'ordinary', 'second visit');
    await page.reload();
    await frame(page);
    assert.equal(await inputValue(page, 'ordinary'), '', 'reload initializes the ordinary root slot');
    await toolbar(page, -1);
    assert.equal(await inputValue(page, field), initial, 'Back restores the initial value of the excluded input');
    assert.equal(await inputValue(page, 'ordinary'), '', 'Back shares the new document’s root slot');
    assert.equal(await contains(page, value), false, 'Back leaves no value in history');
    await toolbar(page, 1);
    assert.equal(await inputValue(page, 'ordinary'), '', 'Forward shares the new document’s root slot');
    assert.deepEqual(page.errors(), [], 'the browser reports no page errors');
  };
}

async function legacy({page, frame, toolbar}) {
  const legacyValue = 'legacy-password-fixture';
  const inject = () => page.evaluate(`(() => {
    const state = navigation.currentEntry.getState();
    state.visitState = [ ${JSON.stringify(legacyValue)}];
    state.kept = {0: ['old kept row']};
    navigation.updateCurrentEntry({state});
  })()`);
  await type(page, 'ordinary', 'kept alongside legacy value');
  await inject();
  await page.reload();
  await frame(page);
  assert.equal(await model(page, 'draft'), '', 'startup ignores the legacy password slot');
  assert.equal(await contains(page, legacyValue), false, 'startup replaces the legacy current stamp');
  assert.equal(await inputValue(page, 'ordinary'), '', 'the ordinary root slot also starts from its declaration');
  const departing = await page.evaluate('navigation.currentEntry.key');
  await page.evaluate("void matrix.node('ordinary').focus()");
  await inject();
  await push(page);
  const departed = await page.evaluate(`navigation.entries().find(entry=>entry.key===${JSON.stringify(departing)}).getState()`);
  assert.notEqual(await page.evaluate('navigation.currentEntry.key'), departing, 'the push leaves the original entry');
  assert.ok(departed.focus?.length, 'the departed entry recorded focus');
  assert.deepEqual(['visitState', 'kept'].filter(field => field in departed), [],
    'departure capture removes old value fields');
  await toolbar(page, -1);
  assert.equal(await model(page, 'draft'), '', 'traversal ignores the legacy password slot');
  assert.equal(await contains(page, legacyValue), false, 'traversal replaces the legacy current stamp');
}

async function key(page, field, value) {
  await page.evaluate(`void matrix.node('${field}').focus()`);
  await page.call('Input.dispatchKeyEvent', {type:'keyDown', key:value, text:value});
  await page.call('Input.dispatchKeyEvent', {type:'keyUp', key:value});
}

async function writeGraph({page, frame, toolbar}) {
  await key(page, 'password', 'x');
  assert.equal(await model(page, 'typed'), 'key:x', 'the password key handler receives the key');
  assert.equal(await model(page, 'released'), 'keyup:x', 'the password keyup handler receives the key');
  await key(page, 'capture', 'y');
  assert.equal(await model(page, 'captured'), 'capture:y', 'the password capture handler receives the key');
  const keeps = (slot, expected) => contains(page, JSON.stringify(expected))
    .then(found => assert.equal(found, false, `history excludes ${slot}`));
  await keeps('key', 'key:x');
  await keeps('keyup', 'keyup:x');
  await keeps('keycapture', 'capture:y');
  await type(page, 'password', 'private-graph-value');
  await type(page, 'ordinary', 'ordinary-graph-value');
  await type(page, 'computed', 'computed-graph-value');
  assert.equal(await page.evaluate("matrix.node('computed').autocomplete"), 'name');
  await click(page, 'save');
  await keeps('saved', 'private-graph-value');
  await click(page, 'copy');
  assert.equal(await model(page, 'saved'), 'private-graph-value');
  assert.equal(await model(page, 'copied'), 'private-graph-value');
  assert.equal(await model(page, 'error'), 'Error: private-graph-value');
  assert.equal(await model(page, 'confirmed'), 'change:private-graph-value');
  await keeps('change', 'change:private-graph-value');
  await keeps('error', 'Error: private-graph-value');
  assert.equal(await contains(page, 'private-graph-value'), false,
    'sensitive copies stay out of history');
  assert.equal(await contains(page, 'computed-graph-value'), false, 'computed autocomplete opts out before it resolves');
  await push(page);
  await toolbar(page, -1);
  assert.equal(await model(page, 'unrelated'), 'public', 'the document keeps the independent root write across Back');
  await page.reload();
  await frame(page);
  for (const slot of ['saved','copied','error','typed','released','captured','confirmed']) {
    assert.equal(await model(page, slot), '', `history restores the initial ${slot}`);
  }
  assert.equal(await model(page, 'unrelated'), '', 'the independent root slot starts again on reload');
  assert.equal(await model(page, 'draft'), 'initial');
  assert.equal(await inputValue(page, 'computed'), '');
  assert.equal(await display(page), ':7', 'a root slot only read by a derive starts from its declaration');
  assert.deepEqual(page.errors(), []);
}

async function computedType({page, frame}) {
  assert.equal(await page.evaluate("matrix.node('password').type"), 'text');
  await type(page, 'password', 'computed-type-value');
  assert.equal(await model(page, 'draft'), 'computed-type-value');
  assert.equal(await contains(page, 'computed-type-value'), false, 'computed type opts out before it resolves');
  await click(page, 'refuse');
  assert.equal(await page.evaluate("matrix.node('password').type"), 'password');
  await page.reload();
  await frame(page);
  assert.equal(await inputValue(page, 'password'), '');
}

function keyedPath(record) {
  return async ({page, frame}) => {
    await type(page, 'password', 'row-key-value');
    await page.evaluate("matrix.node('row-open').focus();matrix.node('scroll').scrollTo(0,140)");
    await frame(page);
    assert.equal(await page.evaluate("matrix.node('scroll').scrollTop"), 140, 'the keyed pane reaches its requested offset');
    await click(page, 'row-open');
    assert.equal(await page.evaluate('location.pathname'), '/detail');
    const saved = await page.evaluate(`navigation.entries()[0].getState().${record}`);
    assert.equal(JSON.stringify(saved).includes('row-key-value'), false, `sensitive row keys stay out of ${record} paths`);
    if (record === 'focus') assert.deepEqual(saved,[],'the entry clears the private focus path');
    else assert.ok(saved.nodes.every(row=>row[2]!==140),'the entry excludes the keyed pane and its offset');
  };
}

// LLP 1172.007.000 D5.
const rowKeyValue = 'RowKeyProbe-N7q4';
const holding = ({url, state}) => [
  ...Object.entries(state).flatMap(([field, value]) => value && typeof value === 'object' && !Array.isArray(value)
    ? Object.entries(value).map(([inner, held]) => [`${field}.${inner}`, held]) : [[field, value]])
    .filter(([, held]) => JSON.stringify(held).includes(rowKeyValue)).map(([field]) => field),
  ...(url.includes(rowKeyValue) ? ['address'] : []),
];

function privateRow(kind) {
  return async ({page, frame, toolbar, wait}) => {
    const entry = () => page.evaluate(`(entry => ({key:entry.key, url:entry.url, state:entry.getState()}))(navigation.currentEntry)`);
    const departing = (await entry()).key;
    await type(page, 'password', rowKeyValue);
    if (kind === 'change-value') {
      await page.evaluate("matrix.node('password').blur()");
      assert.equal(await wait(page, `matrix.text('carried')===${JSON.stringify(rowKeyValue)}`), true,
        'the ancestor change listener stores the carried value');
    }
    if (kind === 'scroll-key') {
      await frame(page);
      await page.evaluate("matrix.node('source-list').scrollTo(0,170)");
      assert.equal(await wait(page, `matrix.text('carried').startsWith(${JSON.stringify(rowKeyValue+'-')})`), true,
        'the scroll handler stores the first visible row key');
    }
    assert.equal(await wait(page, "!!matrix.node('strip')"), true, 'the keyed row mounts');
    await page.evaluate("matrix.node('strip').scrollTo(70,0);matrix.node('inside').focus()");
    await frame(page);
    assert.deepEqual(await page.evaluate("[matrix.node('strip').scrollLeft,document.activeElement.dataset.testid]"), [70,'inside'],
      'the row scroller is moved and the row button is focused at departure');
    await click(page, 'inside');
    assert.equal(await wait(page, "location.pathname==='/detail' && !!matrix.node('detail')"), true, 'the row button opens Detail');
    const departed = await page.evaluate(`(entry => ({url:entry.url, state:entry.getState()}))(
      navigation.entries().find(entry=>entry.key===${JSON.stringify(departing)}))`);
    assert.ok(departed.state?.router, 'the departing entry holds its application record');
    assert.deepEqual(holding(departed), [],
      'a recorded focus or scroll path stops at a row keyed by a private value; the departing entry holds the typed value');
    await toolbar(page, -1);
    const returned = await entry();
    assert.equal(returned.key, departing, 'Back makes the departing entry current');
    assert.deepEqual(holding(returned), [],
      'a recorded focus or scroll path stops at a row keyed by a private value; the entry holds the typed value after Back');
    assert.deepEqual(page.errors(), [], 'the browser reports no page errors');
  };
}

const rowPosition = "[document.activeElement.dataset.testid,matrix.node('strip').scrollLeft,scrollY]";
async function placeRow(page,frame){
  await page.evaluate("matrix.node('inside').focus({preventScroll:true});matrix.node('strip').scrollLeft=70");
  await frame(page);
  await page.evaluate("scrollTo({left:0,top:260,behavior:'instant'})");
  await frame(page);
}

async function excludesPaths(page, phase) {
  assert.equal(await contains(page,rowKeyValue),false, `recorded paths exclude the typed key ${phase}`);
  assert.equal(await page.evaluate(`location.href.includes(${JSON.stringify(rowKeyValue)})`),false,
    `the address excludes the typed key ${phase}`);
}

async function typedRow({page, frame, wait, server}, kind) {
  if (kind==='fetched') await page.evaluate(`{
    const fetchNative=window.fetch;
    window.fetch=(url, options)=>fetchNative.call(window,new URL(url).pathname,options);
  }`);
  assert.equal(await page.evaluate("matrix.text('path-marker')"),'/*private-paths{*/','activation keeps authored text intact');
  await type(page,'password',rowKeyValue);
  assert.ok(await wait(page, `matrix.node('inside')?.dataset.k.includes(${JSON.stringify(rowKeyValue)})`),
    'the typed row is mounted');
  if (kind==='fetched') assert.equal(server.rowData,1,'one real fetch provides the row key');
  await placeRow(page,frame);
  assert.deepEqual(await page.evaluate(rowPosition),['inside',70,260],'the departing row focus and offset are live');
}

async function recordedPaths(context, kind) {
  const {page, frame, toolbar} = context;
  await typedRow(context,kind);
  if (kind==='clear') {
    await page.evaluate("matrix.node('public').focus({preventScroll:true});matrix.node('strip').scrollLeft=0");
    await click(page,'public');
    assert.ok(await page.evaluate('navigation.entries()[0].getState().focus.length'),'the first departure records public focus');
    await toolbar(page,-1);
    assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'public','Back restores public focus');
    await placeRow(page,frame);
  }
  if (kind==='stack' || kind==='tabs') {
    await page.evaluate("matrix.node('public-scroll').scrollTop=83");
    await frame(page);
  }
  await click(page,'inside');
  assert.equal(await page.evaluate('location.pathname'),'/detail','the row opens Detail');
  if (kind==='clear') assert.equal(await page.evaluate('navigation.entries()[0].getState().focus?.length'),0,
    'a second departure explicitly clears the earlier public focus path');
  await excludesPaths(page,'after departure');
  await toolbar(page,-1);
  const [focus,left,top] = await page.evaluate(rowPosition);
  if (kind!=='scroll') assert.equal(focus,'inside','same-document Back restores row focus');
  if (kind!=='focus') assert.equal(left,70,'same-document Back restores the row scroller');
  assert.equal(top,260,'same-document Back restores the window offset');
  await excludesPaths(page,'after Back');
  await toolbar(page,1);
  await excludesPaths(page,'after Forward');
  await toolbar(page,-1);
  await page.reload();
  await frame(page);
  assert.equal(await page.evaluate("matrix.node('strip').scrollLeft"),0,'reload starts a row scroller at its origin');
  assert.notEqual(await page.evaluate('document.activeElement.dataset.testid'),'inside','reload does not restore row focus');
  assert.equal(await page.evaluate('scrollY'),260,'reload restores the window offset');
  if (kind==='stack' || kind==='tabs') {
    assert.ok(await page.evaluate('navigation.currentEntry.getState().scroll.nodes.some(([path,,top])=>path.length&&top===83)'),
      'the visit scroller path is persisted');
    assert.equal(await page.evaluate("matrix.node('public-scroll').scrollTop"),83,'reload restores the visit scroller');
  }
  await excludesPaths(page,'after reload');
  assert.deepEqual(page.errors(),[]);
}

// The old and ordinary publications have the same route layout and no kept slots.
function scopeFrom(root, mode, fixture, file='index.html') {
  const source=readFileSync(join(root,mode,fixture,file),'utf8');
  const keys=[...new Set(Array.from(source.matchAll(/const scopeKey="([0-9a-f]{16})";/g),match=>match[1]))];
  assert.equal(keys.length,1,'the publication carries one scope fingerprint');
  return keys[0];
}

function observeRowOffsets() {
  const values=window.rowOffsets=[], stamps=window.pathStamps=[];
  const update=navigation.updateCurrentEntry;
  const staged=sessionStorage.getItem('test-path-record');
  if(staged!==null) {
    sessionStorage.removeItem('test-path-record');
    update.call(navigation,{state:JSON.parse(staged)});
  }
  navigation.updateCurrentEntry=function(options){
    const result=update.call(this,options);
    stamps.push({key:navigation.currentEntry.key,state:structuredClone(options.state)});
    return result;
  };
  const left=Object.getOwnPropertyDescriptor(Element.prototype,'scrollLeft');
  Object.defineProperty(Element.prototype,'scrollLeft',{...left,set(value){
    if(this.dataset.testid==='strip')values.push(value);
    left.set.call(this,value);
  }});
  const scrollTo=Element.prototype.scrollTo;
  Element.prototype.scrollTo=function(left,...rest){
    if(this.dataset.testid==='strip')values.push(typeof left==='object'?left.left:left);
    return scrollTo.call(this,left,...rest);
  };
}

function legacyPresentation() {
  const path = node => {
    const keys = [];
    for (;node?.dataset.k;node=node.parentElement) keys.unshift(node.dataset.k);
    return keys;
  };
  const state = navigation.currentEntry.getState();
  const visit = state.router.stack.at(-1)[0];
  return {...state, focus:path(matrix.node('inside')), focusVisit:visit, focusFrame:null,
    scroll:{visit,window:[0,0],nodes:[[path(matrix.node('strip')),49,0,null]]}};
}

const routeFields=['focus','focusVisit','focusFrame','scroll'];
const arrival = page => page.evaluate(`({
  address:location.pathname+location.search, key:navigation.currentEntry.key,
  state:navigation.currentEntry.getState(), focus:document.activeElement.dataset.testid??null,
  offset:matrix.node('strip')?.scrollLeft??null, writes:rowOffsets, token:matrix.token,
})`);

async function assertFirstStamp(page, entry, earlier, key) {
  const state=await page.evaluate(`pathStamps.find(write=>write.key===${JSON.stringify(entry)})?.state`);
  assert.ok(state,'the current publication stamps the entry');
  assertNewScope(state,earlier,key);
}

function assertNewScope(state, earlier, key) {
  assert.equal(JSON.stringify(state).includes(rowKeyValue),false,'the first stamp drops the earlier typed key');
  assert.equal(state.scope?.slice(0,16),key,'the entry is stamped by the current publication');
  assert.notEqual(state.scope,earlier.scope,'the earlier scope is foreign');
  for(const field of routeFields)
    assert.equal(Object.hasOwn(state,field),false,`the first stamp drops the earlier ${field} field`);
}

async function oldRecordedPaths({page,frame,toolbar,origin,wait,root,mode}, leg, seed=false) {
  const key=scopeFrom(root,mode,'private-paths-legacy');
  const unversioned=scopeFrom(root,mode,'private-paths-ordinary');
  const original=await arrival(page);
  await type(page,'password','before returning to the typed row');
  await type(page,'password',rowKeyValue);
  await page.evaluate('document.activeElement.blur()');
  const earlier=await page.evaluate(`(${legacyPresentation})()`);
  earlier.scope=(seed?key:unversioned)+earlier.scope.slice(16);
  assert.ok(earlier.focus.some(part=>part.includes(rowKeyValue)),'the earlier focus path reaches the typed row');
  assert.ok(earlier.scroll.nodes[0][0].some(part=>part.includes(rowKeyValue)),'the earlier scroller path reaches the typed row');
  const write=`navigation.updateCurrentEntry({state:${JSON.stringify(earlier)}});`;
  if(leg==='reload') {
    await stagePathOnReload(page,earlier);
    await page.reload();
  } else {
    // Write after the capture listener has run, as a separate entry writer.
    await page.evaluate(`{
      const save=()=>{${write}rowOffsets.length=pathStamps.length=0;};
      save();
      navigation.addEventListener('navigate',save,{once:true});
      addEventListener('pagehide',()=>navigation.removeEventListener('navigate',save),{once:true});
    }`);
    if(leg==='Back')await click(page,'public');
    else await page.navigate(origin+'/__outside');
    const departing=await page.evaluate(`navigation.entries().find(entry=>entry.key===${JSON.stringify(original.key)}).getState()`);
    assert.equal(departing.scope,earlier.scope,'the departing entry still has the earlier scope');
    assert.deepEqual(departing.focus,earlier.focus,'the departing entry still has the earlier focus');
    assert.deepEqual(departing.scroll,earlier.scroll,'the departing entry still has the earlier offset');
    await toolbar(page,-1);
  }
  await frame(page);
  if(leg==='cache') {
    assert.ok(await wait(page,'matrix.returns.includes(true)'),'the earlier entry returns from the cache');
    assert.equal((await arrival(page)).token,original.token,'the cached document resumes');
  } else {
    assert.equal((await arrival(page)).token===original.token,leg==='Back','the requested document transition ran');
  }
  const restored=await arrival(page);
  assert.ok(restored.writes.every(value=>value!==49),'the earlier scroller offset is never written');
  assert.equal(restored.offset,0,'the earlier scroller stays at its origin');
  assert.equal(restored.focus,leg==='Back'?'heading':original.focus,'focus lands as it does for a foreign entry');
  assert.deepEqual([restored.key,restored.address],[original.key,original.address],'the earlier entry opens at its own address');
  if(leg==='cache') {
    assert.equal(restored.state.scope,earlier.scope,'cache return leaves the record until the first stamp');
    // Returning the document does not itself stamp an entry. Depart with neither focus nor
    // changed route to capture, so the first stamp can be inspected before taking another path.
    await page.evaluate("document.activeElement.blur();matrix.node('password').value='after return';matrix.node('password').dispatchEvent(new InputEvent('input',{bubbles:true}));");
  }
  await assertFirstStamp(page,original.key,earlier,key);
  assertNewScope((await arrival(page)).state,earlier,key);
  assert.deepEqual(page.errors(),[]);
}

function stagePathOnReload(page, record) {
  return page.evaluate(`sessionStorage.setItem('test-path-record',${JSON.stringify(JSON.stringify(record))})`);
}

async function scalarLegacyPaths({page,frame,root,mode}, seed=false) {
  const key=scopeFrom(root,mode,'scalar-password');
  const unversioned=scopeFrom(root,mode,'scalar-password-ordinary');
  const original=await arrival(page);
  const earlier={...original.state,scope:(seed?key:unversioned)+original.state.scope.slice(16),
    focus:[rowKeyValue],focusVisit:0,focusFrame:null,scroll:{visit:0,window:[0,0],nodes:[]}};
  await stagePathOnReload(page,earlier);
  await page.reload();
  await frame(page);
  const renewed=await arrival(page);
  assert.deepEqual([renewed.address,renewed.focus],[original.address,original.focus],'the scalar entry opens fresh at its address');
  await assertFirstStamp(page,original.key,earlier,key);
  assertNewScope(renewed.state,earlier,key);
  assert.deepEqual(page.errors(),[]);
}

async function secondCaptureWriter(context) {
  const {page, toolbar}=context;
  await typedRow(context,'focus');
  await page.evaluate(`{
    const nativeUpdate=navigation.updateCurrentEntry;
    navigation.addEventListener('currententrychange',event=>{
      if(event.navigationType)return;
      const keys=[];
      for(let n=matrix.node('public');n?.dataset.k;n=n.parentElement)keys.unshift(n.dataset.k);
      const state=navigation.currentEntry.getState();
      nativeUpdate.call(navigation,{state:{...state,focus:keys,focusVisit:state.router.stack.at(-1)[0],focusFrame:null}});
      matrix.secondCaptureWrite=true;
    },{once:true});
  }`);
  await click(page,'inside');
  assert.equal(await page.evaluate('matrix.secondCaptureWrite'),true,'the second writer runs inside the capture event');
  assert.equal(await page.evaluate('location.pathname'),'/detail','the authored push commits');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'public','Back restores the second writer’s public focus');
  assert.deepEqual(page.errors(),[]);
}

async function standaloneTabs({page, frame, toolbar}) {
  await page.evaluate("matrix.node('tab-scroll').scrollTop=83;matrix.node('tab-opener').focus({preventScroll:true})");
  await frame(page);
  assert.deepEqual(await page.evaluate("[matrix.node('tab-scroll').scrollTop,document.activeElement.dataset.testid]"),
    [83,'tab-opener'],'the standalone tab scroller and opener are live');
  await click(page,'tab-opener');
  const saved=await page.evaluate(`navigation.entries()[0].getState().focus?.at(-1)===matrix.node('tab-opener').dataset.k`);
  await toolbar(page,-1);
  await page.reload();
  await frame(page);
  assert.deepEqual([saved,await page.evaluate("matrix.node('tab-scroll').scrollTop")],[true,83],
    'standalone router tabs persist the opener and scroller');
  assert.deepEqual(page.errors(),[]);
}

async function externalPresentation({page, toolbar}, replace) {
  await page.evaluate("matrix.node('public').focus({preventScroll:true})");
  await click(page,'public');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'public',
    'the previous capture restores the original opener');
  await page.evaluate(`(async()=>{
    const entry=navigation.currentEntry,state=entry.getState(),focus=[];
    for(let node=matrix.node('password');node?.dataset.k;node=node.parentElement)focus.unshift(node.dataset.k);
    if(${replace})await navigation.navigate('#other-writer',{history:'replace',state:{...state,focus}}).finished;
    else navigation.updateCurrentEntry({state:{...state,focus}});
    document.activeElement.blur();
  })()`);
  assert.equal(await page.evaluate("document.activeElement===document.body"),true,'the second departure does not capture focus');
  await click(page,'public');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'password',
    'Back restores the focus another writer saved');
  assert.deepEqual(page.errors(),[]);
}

async function replacementPresentation(context, kind) {
  const {page, frame, toolbar}=context;
  const changesVisit=kind!=='same';
  if(kind==='saved') {
    await page.evaluate("navigation.navigate('/?q=remember').finished.then(()=>true)");
    await click(page,'remember');
    await toolbar(page,-1);
    await page.evaluate("navigation.navigate('/?q=working').finished.then(()=>true)");
    await frame(page);
    await type(page,'password',rowKeyValue);
    await page.evaluate("matrix.node('inside').focus({preventScroll:true})");
  } else {
    await typedRow(context,'stack');
  }
  await click(page,'inside');
  await toolbar(page,-1);
  const entry=()=>page.evaluate(`(()=>{
    const {key}=navigation.currentEntry,{router,focus}=navigation.currentEntry.getState();
    return {key,visit:router.stack.at(-1)[0],focus:focus?.length>0};
  })()`);
  const before=await entry();
  await page.evaluate('document.activeElement.blur()');
  if(kind==='same') await page.evaluate("navigation.navigate('#details',{history:'replace',state:navigation.currentEntry.getState()}).finished.then(()=>true)");
  else if(kind==='link') await page.evaluate("navigation.navigate('/?q=next',{history:'replace'}).finished.then(()=>true)");
  else await click(page,kind==='saved'?'replace-saved':'replace');
  await frame(page);
  const after=await entry();
  assert.deepEqual([after.key,after.visit!==before.visit,await page.evaluate('location.search||location.hash')],
    [before.key,changesVisit,kind==='same'?'#details':'?q=next'],'the replacement keeps the entry and has the intended visit');
  console.info('HISTORY_PATH_REPLACEMENT',JSON.stringify({kind,before,after}));
  await page.evaluate('document.activeElement.blur()');
  await click(page,'public');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),kind==='same'?'inside':'heading',
    kind==='same'?'a same-visit replacement keeps its recorded opener':'a replacement without paths falls back to the heading');
  assert.deepEqual(page.errors(),[]);
}

const replacedEntry = "another writer's replacement of an entry";

async function publicationWriter(context, archived, seed) {
  const {page, frame, toolbar, server, site, root, mode}=context;
  const sensitive=site(root);
  const original=await arrival(page);
  const key=scopeFrom(root,mode,'private-paths-earlier');
  const unversioned=scopeFrom(root,mode,'private-paths-ordinary');
  server.site=archived ? join(archived,mode,'private-paths-stack') : join(root,mode,'private-paths-ordinary');
  await page.reload();
  await frame(page);
  const written=await arrival(page);
  assert.equal(await page.evaluate("matrix.node('password').type"),archived?'password':'text');
  assert.equal(written.state.scope.slice(0,16),unversioned,'the earlier writer stamps its own publication scope');
  await typedRow(context,'focus');
  await click(page,'inside');
  assert.equal(await page.evaluate('location.pathname'),'/detail','the earlier writer departs through the keyed row');
  await toolbar(page,-1);
  const raw=await arrival(page);
  assert.equal(raw.key,original.key,'the writers visit the same browser entry');
  assert.ok(JSON.stringify(raw.state.focus).includes(rowKeyValue),'the earlier writer captures the typed focus path');
  assert.ok(JSON.stringify(raw.state.scroll).includes(rowKeyValue),'the earlier writer captures the typed scroller path');
  server.site=sensitive;
  if(seed)server.seed=html=>seed(html,raw.state,unversioned);
  await page.reload();
  await frame(page);
  const restored=await arrival(page);
  assert.equal(await inputValue(page,'password'),rowKeyValue,'the initial row resolves the earlier typed key');
  assert.equal(restored.offset,0,'the versioned publication starts the row scroller at its origin');
  assert.ok(restored.writes.every(value=>value!==70),'the versioned publication never places the old offset');
  assertNewScope(restored.state,raw.state,key);
  await assertFirstStamp(page,original.key,raw.state,key);
  assert.deepEqual(page.errors(),[]);
}

function attachProbeForScope(html, prefix) {
  const scope=/const scopeKey="[0-9a-f]{16}";/g;
  assert.equal([...html.matchAll(scope)].length,1,'the scope seed has one fingerprint');
  return html.replace(scope,`const scopeKey="${prefix}";`);
}

async function unversionedReload({page, frame, toolbar, server, root, mode}, {seed, archived}={}) {
  await click(page,'public');
  await toolbar(page,-1);
  await click(page,'public');
  const original=await arrival(page);
  assert.equal(original.state.router.stack.length,2,'the versioned entry has a saved root and detail');
  assert.ok(original.state.router.next>2,'the previous visit advances the saved counter past a fresh open');
  server.site=archived ? join(archived,mode,'private-paths-stack') : join(root,mode,'private-paths-ordinary');
  if(seed)server.seed=html=>attachProbeForScope(html,scopeFrom(root,mode,'private-paths-stack'));
  await page.reload();
  await frame(page);
  const opened=await arrival(page);
  assert.deepEqual([opened.key,opened.address],[original.key,original.address],'the writer opens the requested entry');
  assert.notEqual(opened.state.router.next,original.state.router.next,'the unversioned writer does not adopt the saved router');
  assert.notEqual(opened.state.scope,original.state.scope,'the versioned scope is foreign to the earlier writer');
  const earlier=archived ? scopeFrom(archived,mode,'private-paths-stack') : scopeFrom(root,mode,'private-paths-ordinary');
  assert.equal(opened.state.scope.slice(0,16),earlier,
    'the earlier publication stamps its own scope');
  assert.deepEqual(page.errors(),[]);
}

async function oldColdContinuation({page, wait, root, mode, server}) {
  const manifest=JSON.parse(readFileSync(join(root,mode,'split','matrix-regions.json'),'utf8'));
  const prefix=scopeFrom(root,mode,'split',manifest.continuation);
  const old={
    hostToken:crypto.randomUUID(),scope:prefix+crypto.randomUUID(),
    router:{stack:[[60,'home','/','home',[],'']],next:61},
    focus:[rowKeyValue],focusVisit:60,focusFrame:null,
    visitState:[rowKeyValue],kept:{0:[rowKeyValue]},
  };
  const key=await page.evaluate(`(()=>{
    navigation.updateCurrentEntry({state:${JSON.stringify(old)}});
    return navigation.currentEntry.key;
  })()`);
  assert.deepEqual(await page.evaluate(`[location.pathname,document.activeElement===document.body,
    document.querySelector('exact-scroll,[data-testid=scroll]')===null,
    performance.getEntriesByType('resource').map(e=>new URL(e.name).pathname).filter(p=>p.startsWith('/regions/'))]`),
  ['/',true,true,[server.press]],'the cold entry has body focus, no scroller and only the press module');
  assert.equal(await contains(page,rowKeyValue),true,'the cold document receives the unversioned record');
  await click(page,'detail');
  assert.equal(await wait(page,"location.pathname==='/detail' && matrix.text('route')==='Detail'"),true,
    'the first cold link commits Detail');
  const departed=await page.evaluate(`navigation.entries().find(entry=>entry.key===${JSON.stringify(key)}).getState()`);
  const destination=await page.evaluate('navigation.currentEntry.getState()');
  assert.equal(JSON.stringify(departed).includes(rowKeyValue),false,'the cold link clears the old typed fields on departure');
  assert.equal(typeof destination?.scope,'string','the destination has a scope stamp');
  assert.equal(departed?.scope,destination.scope,'the departed entry has the destination’s full scope');
  assert.equal(departed.hostToken,old.hostToken,'the departed entry retains host fields');
  assert.notEqual(departed.scope,old.scope,'the continuation stamps its own scope on the departed entry');
  assert.equal(departed.router?.stack.at(-1)?.[1],'home','the departed entry records Home');
  assert.deepEqual(page.errors(),[]);
}

async function focusOnlyPaths({page,toolbar}) {
  assert.equal(await page.evaluate("matrix.text('path-marker')"),'/*private-rows{*/','the optional template leaves authored text intact');
  assert.equal(await page.evaluate("matrix.node('strip').tagName"),'DIV','the focus-only publication has no declared scroller');
  await type(page,'password',rowKeyValue);
  await page.evaluate("matrix.node('inside').focus({preventScroll:true})");
  await click(page,'inside');
  await excludesPaths(page,'after a focus-only departure');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'inside','the focus-only capture restores in memory');
  assert.deepEqual(page.errors(),[]);
}

async function refusedCapture(context, prior, retained) {
  const {page,frame,toolbar}=context;
  await type(page,'password',rowKeyValue);
  if(prior) {
    await page.evaluate("matrix.node('inside').focus({preventScroll:true})");
    await click(page,'inside');
    await toolbar(page,-1);
    assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'inside','the earlier capture is in memory');
  }
  const entry=()=>page.evaluate('({key:navigation.currentEntry.key,state:navigation.currentEntry.getState()})');
  const before=await entry();
  const {key}=before;
  if(retained)await page.evaluate(`matrix.countCapture(${retained})`);
  const refusal=await page.evaluate(`(()=>{
    const update=navigation.updateCurrentEntry;
    let failure;
    navigation.updateCurrentEntry=function() {
      navigation.updateCurrentEntry=update;
      try { update.call(this,{state:{uncloneable:()=>{}}}); }
      catch(error) { failure=error.name; throw error; }
    };
    matrix.node('public').focus({preventScroll:true});
    matrix.node('public').click();
    return {failure,key:navigation.currentEntry.key,address:location.pathname};
  })()`);
  assert.deepEqual(refusal,{failure:'DataCloneError',key,address:'/'},'the browser rejects the capture write');
  assert.deepEqual(await entry(),before,'the refused write leaves the browser entry untouched');
  if(retained) {
    const work=await page.evaluate('matrix.captureWork()');
    console.info('HISTORY_CAPTURE_REFUSAL_WORK',JSON.stringify({prior,retained,...work}));
    assert.deepEqual(work.counts,{
      get:1,set:prior?2:1,delete:prior?0:1,keys:0,values:0,entries:0,forEach:0,has:0,iteration:0,
    },'capture refusal does only the write and its rollback');
  }
  await page.evaluate('document.activeElement.blur()');
  await click(page,'public');
  assert.equal(await page.evaluate('location.pathname'),'/detail','the next write and departure succeed');
  await toolbar(page,-1);
  await frame(page);
  assert.equal(await page.evaluate('navigation.currentEntry.key'),key,'Back returns to the same entry after the refusal');
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),prior?'inside':'heading',
    prior?'a refused capture keeps the earlier focus':'a refused first capture leaves no new opener');
  assert.deepEqual(page.errors(),[],'the browser reports no page errors after the refusal');
  assert.deepEqual(await page.evaluate('matrix.errors'),[],'the page reports no errors after the refusal');
}

function countCapture(attachProbe, html) {
  return attachProbe(html,'const captures=new Map();',`
    matrix.countCapture=size=>{
      for(let i=0;i<size;i++)captures.set('retained:'+i,{});
      const methods={get:'get',set:'set',delete:'delete',keys:'keys',values:'values',
        entries:'entries',forEach:'forEach',has:'has',iteration:Symbol.iterator};
      const counts={},start=performance.now();
      for(const [name,method] of Object.entries(methods)){
        counts[name]=0;
        captures[method]=function(...args){
          counts[name]++;
          return Map.prototype[method].apply(this,args);
        };
      }
      matrix.captureWork=()=>{
        for(const method of Object.values(methods))delete captures[method];
        return {counts,ms:performance.now()-start};
      };
    };
  `);
}

async function replacedCapture(context) {
  const {page, frame, toolbar}=context;
  await typedRow(context,'focus');
  await click(page,'inside');
  await toolbar(page,-1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'inside','Back restores the first capture');
  const entry=await page.evaluate('navigation.currentEntry.key');
  await page.evaluate(`(async()=>{
    matrix.node('refuse').focus({preventScroll:true});
    await navigation.navigate('#kept',{history:'replace',state:navigation.currentEntry.getState()}).finished;
    document.activeElement.blur();
  })()`);
  assert.deepEqual(await page.evaluate("[navigation.currentEntry.key,location.hash,document.activeElement===document.body]"),
    [entry,'#kept',true],'the replacement keeps the entry and departure starts with body focus');
  await click(page,'public');
  await toolbar(page,-1);
  await frame(page);
  assert.deepEqual(page.errors(),[]);
  assert.equal(await page.evaluate('navigation.currentEntry.key'),entry,'Back returns to the replaced entry');
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'inside',replacedEntry);
}

async function compactRowPath({page, frame, toolbar}) {
  await type(page,'password',rowKeyValue);
  for(const prefix of ['n12','m12-0','f12','b12','c12']) {
    await page.evaluate(`{
      const button=matrix.node('public');
      button.dataset.k=${JSON.stringify(prefix+'r999:'+rowKeyValue)};
      button.focus({preventScroll:true});
    }`);
    await click(page,'public');
    await excludesPaths(page,'after a compact row path departs '+prefix);
    await toolbar(page,-1);
  }
  await toolbar(page,1);
  await excludesPaths(page,'after compact Forward');
  await page.reload();
  await frame(page);
  await excludesPaths(page,'after compact reload');
}

async function bracketRecordedPath({page}) {
  await type(page,'password',rowKeyValue);
  await page.evaluate(`{
    const edit=(id,text)=>{
      const node=matrix.node(id), at=node.dataset.k.indexOf('['), pairs=JSON.parse(node.dataset.k.slice(at));
      pairs[0][1]+=text;
      node.dataset.k=node.dataset.k.slice(0,at)+JSON.stringify(pairs);
      return pairs;
    };
    const [[router]]=edit('public','[999,'+matrix.node('password').value);
    const strip=edit('strip','['+router+',');
    if(!strip.some(([region])=>region!==router))throw Error('expected a real non-router pair');
    matrix.node('public').focus({preventScroll:true});
  }`);
  await click(page,'public');
  assert.equal(await page.evaluate('location.pathname'),'/detail','the bracket-text departure commits');
  await excludesPaths(page,'after a router key with bracket text departs');
  assert.deepEqual(await page.evaluate('navigation.entries()[0].getState().focus'),[],'pair-shaped text stops the router key');
  assert.deepEqual(page.errors(),[]);
}

async function recapturedPaths(context) {
  const {page, toolbar}=context;
  await typedRow(context,'stack');
  await click(page,'inside');
  await toolbar(page,-1);
  assert.ok((await page.evaluate('matrix.savedPaths()?.focus'))?.some(key=>key.includes(rowKeyValue)),
    'the entry remembers the first private focus');
  await page.evaluate("matrix.node('public').focus({preventScroll:true});matrix.node('public').click()");
  const saved=await page.evaluate('navigation.entries()[0].getState().focus');
  assert.ok(saved.length,'the second departure saves a public path');
  await toolbar(page,-1);
  assert.deepEqual(await page.evaluate('matrix.savedPaths()?.focus'),saved,'a second capture keeps the public path in memory and state');
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'),'public','Back restores the second focus');
  await excludesPaths(page,'after recapture');
  assert.deepEqual(page.errors(),[]);
}

async function refusedRecordedPaths(context) {
  const {page, frame, toolbar, wait} = context;
  await typedRow(context,'stack');
  await click(page,'refuse');
  assert.equal(await page.evaluate('location.pathname'),'/','the refused action keeps Home current');
  await excludesPaths(page,'after a refused route action');
  await click(page,'inside');
  await toolbar(page,-1);
  assert.deepEqual(await page.evaluate(rowPosition),['inside',70,260],'Back after refusal restores focus and scroll');
  await page.evaluate("matrix.node('strip').scrollLeft=53;scrollTo(0,350);matrix.holdBack();void(matrix.abortPath=navigation.forward().committed.catch(error=>error.message));");
  assert.ok(await wait(page,'matrix.held?.started'),'the browser holds a real traversal');
  await page.evaluate("matrix.held.release('aborted presentation capture')");
  assert.equal(await page.evaluate('matrix.abortPath'),'aborted presentation capture');
  assert.equal(await page.evaluate('location.pathname'),'/','the aborted traversal keeps Home current');
  await excludesPaths(page,'after an aborted traversal');
  await toolbar(page,1);
  await toolbar(page,-1);
  assert.deepEqual(await page.evaluate(rowPosition),['inside',53,350],'Back after abort restores focus and scroll');
  assert.deepEqual(page.errors(),[]);
}

async function cachedRecordedPaths(context) {
  const {page, frame, toolbar, origin, wait} = context;
  await typedRow(context,'stack');
  await click(page,'inside');
  await excludesPaths(page,'before a cached Back');
  await toolbar(page,-1);
  const token=await page.evaluate('matrix.token');
  await placeRow(page,frame);
  await page.navigate(origin+'/__outside');
  await toolbar(page,-1);
  assert.ok(await wait(page,'matrix.returns.includes(true)'),'the same document returns from cache');
  assert.equal(await page.evaluate('matrix.token'),token,'the cached entry retains its document');
  assert.deepEqual(await page.evaluate("[matrix.node('strip').scrollLeft, scrollY]"),[70,260],
    'cache return restores the row scroller and the window');
  await excludesPaths(page,'after a cache return');
  assert.deepEqual(page.errors(),[]);
}

async function olderEntry({page, frame, server, site, root}) {
  const departure = await page.evaluate('navigation.currentEntry.key');
  const departed = () => page.evaluate(`navigation.entries().find(entry=>entry.key===${JSON.stringify(departure)}).getState()`);
  await type(page, 'password', 'unvisited-legacy-value');
  assert.equal(await contains(page, 'unvisited-legacy-value'), true, 'the legacy entry contains the seeded value');
  await push(page);
  const old = await departed();
  assert.ok(old.visitState?.includes('unvisited-legacy-value'), 'the earlier publication carries the seeded value at departure');
  server.site = site(root);
  server.seed = false;
  await page.reload();
  await frame(page);
  assert.equal(await page.evaluate('location.pathname'), '/items/b');
  assert.deepEqual(await departed(), old, 'an unvisited entry is never rewritten');
}

function releaseSwitch(direction) {
  return async ({page, frame, server, site, root}) => {
    const password = 'release-switch-value';
    const checkEntry = async () => {
      const fields = await page.evaluate('Object.keys(navigation.currentEntry.getState())');
      assert.deepEqual(fields.filter(field => field === 'visitState' || field === 'kept'), [],
        'both releases keep slot values out of the entry');
    };
    await type(page, 'password', password);
    await type(page, 'ordinary', 'before publication switch');
    assert.equal(await display(page), `before publication switch:${password.length}`);
    await checkEntry();
    const main = process.env.EXACT_VISIT_MAIN_CASES;
    assert.ok(main, 'set EXACT_VISIT_MAIN_CASES to the main history matrix');
    server.site = site(direction === 'rollback' ? main : root);
    server.seed = false;
    await page.reload();
    await frame(page);
    assert.equal(await display(page), ':7', 'both releases initialize the root slots on reload');
    assert.equal(await page.evaluate('location.pathname'), '/items/a');
    await checkEntry();
    assert.equal(await inputValue(page, 'password'), 'initial');
    assert.deepEqual(page.errors(), [], 'activation succeeds across releases');
  };
}

async function refusalAndAbort({page, frame, wait}) {
  await push(page);
  await type(page, 'ordinary', 'accepted input');
  await type(page, 'password', 'live-only draft');
  const visits = () => page.evaluate('navigation.entries().map(entry=>entry.getState().kept)');
  const before = await visits();
  await page.evaluate("void matrix.node('refuse').click()");
  assert.equal(await model(page, 'draft'), 'live-only draft', 'a refused turn preserves the draft');
  assert.deepEqual(await visits(), before, 'a refused write leaves the visit records intact');
  await page.evaluate("matrix.holdBack(); void (matrix.abortResult=navigation.back().committed.catch(error=>error.message));");
  assert.equal(await wait(page, 'matrix.held?.started'), true, 'the browser holds a real traversal');
  await page.evaluate("matrix.held.release('aborted privacy traversal')");
  assert.equal(await page.evaluate('matrix.abortResult'), 'aborted privacy traversal');
  await frame(page);
  assert.equal(await inputValue(page, 'ordinary'), 'accepted input');
  assert.equal(await inputValue(page, 'password'), 'live-only draft');
  assert.deepEqual(await visits(), before, 'an aborted traversal leaves the visit records intact');
}

async function resource({page, wait}) {
  assert.equal(await page.evaluate("matrix.text('visit-marker')"), '/*private-visit{*/');
  await page.evaluate(`(() => {
    const fetchNative = window.fetch;
    window.fetch = (url, options) => {
      const {pathname, search} = new URL(url);
      return fetchNative.call(window, pathname + search, options);
    };
  })()`);
  const value = 'resource-password-fixture';
  const argument = `argument-${value}`;
  await type(page, 'password', value);
  assert.equal(await wait(page, `matrix.text('answer')===${JSON.stringify(argument)}`), true,
    'a real resource response confirms the derived argument was used');
  assert.deepEqual(page.errors(), [], 'the browser reports no page errors');
  assert.equal(await contains(page, value), false, 'resource arguments and replies stay outside browser history');
}

async function expanded({page, origin, frame, toolbar, wait}) {
  const value = 'expanded-password-fixture';
  await page.evaluate("void matrix.node('choice').click()");
  assert.equal(await model(page, 'choice'), 'true', 'the native control commits its model');
  await type(page, 'password', value);
  await page.evaluate("matrix.node('scroll').scrollTo(90,140);scrollTo(0,300);");
  await frame(page);
  assert.equal(await contains(page, value), false, 'expanded input leaves no value in history or storage');
  await page.evaluate("void matrix.node('next').click()");
  assert.equal(await page.evaluate('location.pathname'), '/detail');
  const [prior, current] = await page.evaluate('navigation.entries().map(entry=>entry.getState())');
  assert.ok(prior.focus.length, 'the source has a focus opener record');
  assert.deepEqual(prior.scroll.window, [0,300], 'the source has a window record');
  assert.deepEqual(prior.scroll.nodes.map(node=>node.slice(1,3)), [[90,140]], 'the source has an element record');
  assert.equal(current.router.stack.at(-1)[2], '/detail', 'the destination has a router stamp');
  assert.equal(await contains(page, value), false, 'expanded push leaves no value in any entry');
  await toolbar(page, -1);
  assert.equal(await page.evaluate('document.activeElement.dataset.testid'), 'password', 'Back restores the focused control');
  assert.deepEqual(await page.evaluate("[matrix.node('scroll').scrollLeft,matrix.node('scroll').scrollTop]"), [90,140], 'Back restores the scroller');
  const token = await page.evaluate("matrix.node('choice').checked=false; matrix.token");
  await observeDeparture(page, value);
  await page.navigate(origin+'/__outside');
  await assertDeparture(page, 'expanded pagehide leaves no value in any browser record');
  await toolbar(page, -1);
  assert.equal(await wait(page, 'matrix.returns.includes(true)'), true, 'the form returns from the back-forward cache');
  assert.equal(await page.evaluate('matrix.token'), token, 'the same form returns');
  assert.deepEqual(await page.evaluate("[matrix.node('choice').checked,matrix.text('choice-model')]"), [false,'true'], 'a kept checkbox retains its live and accepted values');
  assert.equal(await model(page, 'draft'), value, 'the frozen form carried its live draft in memory');
  assert.equal(await contains(page, value), false, 'cache return keeps the live draft out of browser history');
  assert.deepEqual(page.errors(), [], 'the browser reports no page errors');
}

async function coldHandoff({page, frame, wait, server}, derived = false) {
  const value = 'typed-handoff-value';
  assert.equal(await inputValue(page, 'draft'), 'declared private');
  await type(page, 'draft', value);
  if (derived) {
    await click(page, 'copy');
    const records = () => page.evaluate('matrix.records()');
    for (const host of [false, true]) {
      if (host) await page.evaluate("navigation.updateCurrentEntry({state:{hostToken:'existing',nested:[1,2]}})");
      const before = await records();
      await page.evaluate(`(() => {
        matrix.holdNavigation('push');
        const result = navigation.navigate('/detail');
        result.committed.catch(()=>{});
        matrix.coldAttempt = result.finished.then(()=>'finished', error=>error.name);
      })()`);
      assert.ok(await wait(page, 'matrix.held?.started'), 'the outside listener holds the cold link before commit');
      await page.evaluate("matrix.held.release(new DOMException('aborted cold navigation', 'AbortError'))");
      assert.equal(await page.evaluate('matrix.coldAttempt'), 'AbortError');
      assert.deepEqual(await records(), before, 'an aborted cold handoff preserves each entry record');
      assert.equal(await inputValue(page, 'draft'), value, 'the source edit survives the abort');
    }
    server.hold = true;
  }
  await click(page, 'detail');
  if (derived) {
    for (let i=0; i<100 && !server.requests.includes(server.regions.continuation); i++) await Bun.sleep(10);
    assert.ok(server.requests.includes(server.regions.continuation), 'the browser requested the held cold continuation');
    assert.equal(await inputValue(page, 'draft'), value, 'the edit stays live until the continuation arrives');
    server.release();
  }
  assert.equal(await wait(page, "matrix.text('live')!==null"), true, 'the continuation mounts the detail');
  assert.equal(await page.evaluate('navigation.currentEntry.sameDocument'), true, 'the link stays in the same document');
  assert.equal(await page.evaluate("matrix.text('live')"), value, 'the continuation receives the live edit');
  if (derived) assert.equal(await page.evaluate("matrix.text('copy-model')"), value, 'the continuation receives the derived copy');
  const check = async phase => {
    assert.equal(await contains(page, value), false, `cold handoff excludes the typed value ${phase}`);
    assert.equal(await page.evaluate('Object.hasOwn(navigation.currentEntry.getState(), "kept")'), false,
      `a scalar entry holds no kept values ${phase}`);
  };
  await check('on arrival');
  await click(page, 'update');
  assert.equal(await page.evaluate("matrix.text('ordinary')"), 'updated public');
  await check('on a later stamp');
  await page.reload();
  await frame(page);
  assert.equal(await page.evaluate("matrix.text('live')"), 'declared private');
  if (derived) assert.equal(await page.evaluate("matrix.text('copy-model')"), 'declared copy');
  await check('after reload');
  assert.deepEqual(page.errors(), []);
}

function draftReload(replacement) {
  return async ({page, frame, wait}) => {
    const original = 'first draft';
    const saved = () => page.evaluate('navigation.currentEntry.getState()?.kept');
    await type(page, 'draft', original);
    await click(page, 'detail');
    assert.equal(await wait(page, "location.pathname==='/detail' && Boolean(matrix.node('other'))"), true,
      'the ordinary draft reaches Detail');
    assert.equal(await saved(), undefined, 'Detail records no root values');
    await page.reload();
    await frame(page);
    assert.equal(await saved(), undefined, 'the reloaded entry records no root values');
    if (replacement !== undefined) await type(page, 'draft', replacement);
    await click(page, 'other');
    assert.equal(await wait(page, "location.pathname==='/other' && matrix.text('live')!==null"), true,
      'the reloaded Detail link opens Other');
    const expected = replacement ?? 'declared draft';
    assert.equal(await page.evaluate("matrix.text('live')"), expected,
      replacement === undefined ? 'an untouched reload shows the declared draft' : 'the draft typed since reload survives the handoff');
    assert.equal(await saved(), undefined, 'Other records no root values');
    assert.deepEqual(page.errors(), []);
  };
}

export function visitPrivacyTests(test, run, record, attachProbe, deadline) {
  for(const engine of ['firefox',...(process.platform==='darwin'?['webkit']:[])]) {
    test(`history commits private paths adapter closes its context/${engine}`,async()=>{
      const {suiteBrowser}=await import('../../../tools/browser/launch.mjs');
      const {browser}=await suiteBrowser(engine);
      const before=browser.contexts().length;
      const page=await privacyHistoryPage(engine,'');
      try { assert.equal(browser.contexts().length,before+1); }
      finally { await page.close(); }
      assert.equal(browser.contexts().length,before,'the adapter closes its browser context');
    },deadline);
  }

  for (const kind of ['password','off','off-case','off-padded','off-mixed','off-token','off-last','code','current','new','card','currency','amount','computed-type','computed-autocomplete']) {
    const fixture = 'split-visit-'+kind;
    record(coldHandoff, 'release', {fixture}, `cold handoff excludes ${kind}/release`);
    record(async ({page, wait}) => {
      const value = 'typed-development-input';
      await type(page, 'draft', value);
      assert.equal(await contains(page, value), false, 'the development entry keeps the typed value private');
      await click(page, 'detail');
      assert.equal(await wait(page, "location.pathname==='/detail' && matrix.text('live')!==null"), true);
      assert.equal(await contains(page, value), false, 'the development link keeps the typed value private');
      assert.deepEqual(page.errors(), []);
    }, 'dev', {fixture}, `cold handoff excludes ${kind}/dev`);
  }
  for (const mode of ['dev','release']) {
    record(async ({page, wait}) => {
      const value = 'ordinary-username';
      await type(page, 'draft', value);
      await click(page, 'detail');
      assert.ok(await wait(page, "location.pathname==='/detail' && matrix.text('live')!==null"));
      assert.equal(await page.evaluate("matrix.text('live')"), value);
      assert.equal(await contains(page, value), false, 'ordinary root text also stays out of history');
      assert.deepEqual(page.errors(), []);
    }, mode, {fixture:'split-visit-username'}, `username webauthn keeps ordinary text/${mode}`);
  }
  for (const mode of ['dev','release']) {
    for (const [variant, replacement] of [
      ['untouched',undefined], ['edited','second draft'], ['declaration entered','declared draft'],
    ]) {
      record(draftReload(replacement), mode, {fixture:'entry-visit-reload'}, `reloaded draft ${variant}/${mode}`);
    }
  }
  record(context=>coldHandoff(context, true), 'release', {fixture:'split-visit-derived'},
    'cold handoff excludes a transitive copy/release');
  test('history commits cold handoff rejects a live-value stamp seed', async () => {
    const chunkSeed = {
      name: 'cold handoff live-value stamp seed', anchor: 'writing=true;', code: 'state.kept=read();',
    };
    await assert.rejects(() => run(coldHandoff, 'release', {fixture:'split-visit-password', chunkSeed}), error => {
      const message = error.message.split('\n',1)[0];
      if (error.code !== 'ERR_ASSERTION' || message !== 'cold handoff excludes the typed value on arrival') return false;
      console.info(`${chunkSeed.name} refused: ${message}`);
      return true;
    });
  }, deadline);
  const stamp = (html, code) => attachProbe(html, 'published=nav;}finally',
    `const v=[];${code}navigation.updateCurrentEntry({state:{...current(),visitState:v}});`, true);
  for (const mode of ['dev','release']) {
    for (const [field, slot, initial, index] of fields.map((row, i) => [...row, Math.max(0,i-1)])) {
      const check = scalar(field, slot, initial);
      record(check, mode, scalarOptions, `scalar-${field}-history/${mode}`);
      test(`history commits sensitive stamp seed ${field}/${mode}`, async () => {
        const seed = html => stamp(html, `v[${index}]=read()[${index}];`);
        await assert.rejects(() => run(check, mode, {...scalarOptions, seed}),
          error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]===`typing ${field} leaves no value in history`);
      }, deadline);
    }
    test(`history commits legacy sensitive stamp/${mode}`, () => run(legacy, mode, scalarOptions), deadline);
    for (const field of ['visitState', 'kept']) {
      test(`history commits legacy sensitive stamp departure seed ${field}/${mode}`, async () => {
        const seed = html => attachProbe(html, 'writing=true;',
          `if(!fields.router)state.${field}=old.${field};`, true);
        await assert.rejects(() => run(legacy, mode, {...scalarOptions, seed}),
          error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='departure capture removes old value fields'
            && error.actual?.length===1 && error.actual[0]===field);
      }, deadline);
    }
    test(`history commits sensitive restore seed/${mode}`, async () => {
      const seed = html => attachProbe(html, 'adopt(r,view());',
        'if(start.visitState){const slots=read();slots[0]=start.visitState[0];restore(slots);}', true);
      await assert.rejects(() => run(legacy, mode, {...scalarOptions, seed}),
        error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='startup ignores the legacy password slot');
    }, deadline);
    test(`history commits sensitive refusal and abort/${mode}`, () => run(refusalAndAbort, mode, scalarOptions), deadline);
    test(`history commits sensitive resource argument/${mode}`, () => run(resource, mode, {...scalarOptions,fixture:'scalar-password-resource-body'}), deadline);
    test(`history commits expanded-password-records/${mode}`, () => run(expanded, mode, {fixture:'expanded-password',cache:true}), deadline);
    record(writeGraph, mode, graphOptions, `sensitive write graph/${mode}`);
    record(computedType, mode, {...scalarOptions, fixture:'visit-computed-type'}, `sensitive computed type/${mode}`);
    for (const [slot, index, assertion] of [
      ['saved',1,'history excludes saved'],
      ['copied',2,'sensitive copies stay out of history'],
      ['error',3,'history excludes error'],
      ['key',4,'history excludes key'],
      ['keyup',5,'history excludes keyup'],
      ['keycapture',6,'history excludes keycapture'],
      ['change',7,'history excludes change'],
      ['autocomplete',10,'computed autocomplete opts out before it resolves'],
    ]) {
      test(`history commits sensitive write graph seed ${slot}/${mode}`, async () => {
        await assert.rejects(() => run(writeGraph, mode, {...graphOptions, seed:html=>stamp(html, `v[${index}]=read()[${index}];`)}),
          error=>error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]===assertion);
      }, deadline);
    }
    test(`history commits sensitive computed type seed/${mode}`, async () => {
      await assert.rejects(() => run(computedType, mode, {...scalarOptions, fixture:'visit-computed-type',
        seed:html=>stamp(html, 'v[0]=read()[0];')}),
        error=>error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='computed type opts out before it resolves');
    }, deadline);
    for (const kind of ['focus','scroll']) {
      record(keyedPath(kind), mode, {fixture:'visit-keyed-records'}, `sensitive keyed ${kind}/${mode}`);
    }
    for (const kind of ['windowed','ordinary','scroll-key','change-value']) {
      const options = {fixture:`private-${kind}-row`}, key = `private row key ${kind}/${mode}`;
      record(privateRow(kind), mode, options, key);
      test(`history commits private row key leak seed ${kind}/${mode}`, async () => {
        const seed=html=>attachProbe(html,'function publicPath(path){','return true;');
        await assert.rejects(()=>run(privateRow(kind),mode,{...options,seed}), error=>{
          const assertion=error.message.split('\n',1)[0];
          if (error.code!=='ERR_ASSERTION'||assertion!=='a recorded focus or scroll path stops at a row keyed by a private value; the departing entry holds the typed value')return false;
          console.info('HISTORY_SEED', JSON.stringify({seed:'leaking-path',key,outcome:'refused',fields:error.actual}));
          return true;
        });
      }, deadline);
    }
    const pathJourneys = [
      ...[
        ['a','focus','stack'], ['b','scroll','stack'], ['c','fetched','fetched'], ['d','reload','windowed'],
        ['e','clear','stack'], ['g','stack','stack'], ['g','tabs','tabs'],
      ].map(([letter,kind,fixture])=>[`${letter} ${kind}`,fixture,context=>recordedPaths(context,kind)]),
      ['h compact','stack',compactRowPath],
    ];
    const engines = [undefined, 'firefox', ...(process.platform==='darwin'?['webkit']:[])];
    const scopeOptions={fixture:'private-paths-legacy',init:observeRowOffsets};
    for(const leg of ['reload','Back','new document','cache']) {
      const options={...scopeOptions,cache:leg==='cache'};
      record(context=>oldRecordedPaths(context,leg),mode,options,`saved path scope earlier ${leg}/${mode}`);
    }
    test(`history commits saved path scope earlier Back seed/${mode}`,()=>assert.rejects(
      ()=>run(context=>oldRecordedPaths(context,'Back',true),mode,scopeOptions),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='the earlier scroller offset is never written'),deadline);
    const scalarScope={...scalarOptions,init:observeRowOffsets};
    record(scalarLegacyPaths,mode,scalarScope,`saved path scope scalar/${mode}`);
    test(`history commits saved path scope scalar seed/${mode}`,()=>assert.rejects(
      ()=>run(context=>scalarLegacyPaths(context,true),mode,scalarScope),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='the first stamp drops the earlier typed key'),deadline);
    record(secondCaptureWriter,mode,{fixture:'private-paths-stack'},`presentation record nested writer/${mode}`);
    record(focusOnlyPaths,mode,{fixture:'private-paths-focus'},`recorded private paths focus only/${mode}`);
    record(standaloneTabs,mode,{fixture:'private-paths-standalone-tabs'},`standalone router tabs presentation/${mode}`);
    test(`history commits standalone router tabs seed/${mode}`,async()=>{
      const seed=html=>attachProbe(html,'function publicPath(path){',
        "if(path.some(key=>key.includes('[')))return false;");
      await assert.rejects(()=>run(standaloneTabs,mode,{fixture:'private-paths-standalone-tabs',seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='standalone router tabs persist the opener and scroller');
    },deadline);
    if (process.env.EXACT_PATH_MAIN_CASES) record(standaloneTabs,mode,
      {fixture:'private-paths-standalone-tabs',root:process.env.EXACT_PATH_MAIN_CASES},`standalone router tabs main/${mode}`);
    for (const [name,caseOf] of [
      ['external write',context=>externalPresentation(context,false)],
      ['external replace',context=>externalPresentation(context,true)],
      ['same visit',context=>replacementPresentation(context,'same')],
      ['new visit',context=>replacementPresentation(context,'link')],
    ]) {
      const options={fixture:'private-paths-replacement'};
      record(caseOf,mode,options,`presentation record writer ${name}/${mode}`);
      if (process.env.EXACT_PATH_MAIN_CASES) record(caseOf,mode,{...options,root:process.env.EXACT_PATH_MAIN_CASES},
        `presentation record writer ${name}/main/${mode}`);
    }
    for (const [name,journey,code,assertion] of [
      ['external write',context=>externalPresentation(context,false),"if(!navigationType)return;",
        'Back restores the focus another writer saved'],
      ['same visit',context=>replacementPresentation(context,'same'),"if(navigationType==='replace')captures.delete(historyEntry().key);",
        'a same-visit replacement keeps its recorded opener'],
    ]) test(`history commits presentation record writer ${name} seed/${mode}`,async()=>{
      const seed=html=>attachProbe(html,"if(!navigationType||navigationType==='replace'){",code);
      await assert.rejects(()=>run(journey,mode,{fixture:'private-paths-replacement',seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===assertion);
    },deadline);
    const writerOptions={fixture:'private-paths-earlier',init:observeRowOffsets};
    const archived=process.env.EXACT_PATH_EARLIER_CASES;
    const compatibleSeed=(html,_,prefix)=>attachProbeForScope(html,prefix);
    const writer=(label,archive,options)=>{
      record(context=>publicationWriter(context,archive),mode,options,`saved path scope ${label}/${mode}`);
      test(`history commits saved path scope ${label} compatible seed/${mode}`,()=>assert.rejects(
        ()=>run(context=>publicationWriter(context,archive,compatibleSeed),mode,options),
        error=>error.code==='ERR_ASSERTION'&&error.actual===70
          &&error.message.split('\n',1)[0]==='the versioned publication starts the row scroller at its origin'),deadline);
    };
    writer('unversioned writer',undefined,writerOptions);
    if(archived) writer('archived writer',archived,writerOptions);
    else console.info('HISTORY_ARCHIVED_WRITER not run',mode);
    const badFirst=(html,state)=>attachProbe(html,'writeRecord({scope:routeScope,router:nav});',
      `navigation.updateCurrentEntry({state:${JSON.stringify(state)}});`,true);
    test(`history commits saved path scope first stamp seed/${mode}`,()=>assert.rejects(
      ()=>run(context=>publicationWriter(context,undefined,badFirst),mode,writerOptions),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='the first stamp drops the earlier typed key'),deadline);
    for(const engine of engines.slice(1)) {
      record(context=>publicationWriter(context),mode,{...writerOptions,engine},`saved path scope unversioned writer/${engine}/${mode}`);
    }
    if(mode==='release') {
      const options={fixture:'split-sensitive'};
      for(const engine of engines) record(oldColdContinuation,mode,{...options,engine},
        `saved path scope earlier cold continuation/${engine??'chromium'}`);
      const stamp={module:'press',anchor:'navigation.updateCurrentEntry({state:record});'};
      const chunkSeed={...stamp,name:'old value on cold stamp',
        code:`navigation.updateCurrentEntry({state:{...record,visitState:[${JSON.stringify(rowKeyValue)}]}});`};
      test('history commits saved path scope earlier cold continuation seed',()=>assert.rejects(
        ()=>run(oldColdContinuation,mode,{...options,chunkSeed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='the cold link clears the old typed fields on departure'),deadline);
      const emptyRecord={...stamp,name:'empty departed record',
        code:'navigation.updateCurrentEntry({state:{}});'};
      test('history commits saved path scope earlier cold continuation empty record seed',()=>assert.rejects(
        ()=>run(oldColdContinuation,mode,{...options,chunkSeed:emptyRecord}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='the departed entry has the destination’s full scope'),deadline);
    }
    record(unversionedReload,mode,writerOptions,`saved path scope unversioned reader/${mode}`);
    if(archived) record(context=>unversionedReload(context,{archived}),mode,writerOptions,
      `saved path scope archived reader/${mode}`);
    else console.info('HISTORY_ARCHIVED_READER not run',mode);
    test(`history commits saved path scope unversioned reader seed/${mode}`,()=>assert.rejects(
      ()=>run(context=>unversionedReload(context,{seed:true}),mode,writerOptions),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='the unversioned writer does not adopt the saved router'),deadline);
    const replacedOptions={fixture:'private-paths-stack'};
    record(replacedCapture,mode,replacedOptions,`presentation record replacement without capture/${mode}`);
    test(`history commits presentation record replacement without capture seed/${mode}`,()=>assert.rejects(
      ()=>run(replacedCapture,mode,{...replacedOptions,
        seed:html=>html.replace("if(e.navigationType!=='replace'||!e.destination.sameDocument)routeCapture(e);","routeCapture(e);"),
      }),error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===replacedEntry),deadline);
    const refusalOptions={fixture:'private-paths-focus'};
    for(const [prior,label,assertion] of [
      [true,'refused capture','a refused capture keeps the earlier focus'],
      [false,'refused first capture','a refused first capture leaves no new opener'],
    ]) {
      const journey=context=>refusedCapture(context,prior);
      record(journey,mode,refusalOptions,`recorded private paths ${label}/${mode}`);
      const seed=html=>attachProbe(html,'if(prior)captures.set(key,prior);else captures.delete(key);','throw error;',true);
      test(`history commits recorded private paths ${label} seed/${mode}`,()=>assert.rejects(
        ()=>run(journey,mode,{...refusalOptions,seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===assertion),deadline);
    }
    if(mode==='dev') {
      const count=html=>countCapture(attachProbe,html);
      for(const prior of [true,false])for(const size of [8,64])test(`history commits refused capture work ${prior?'replacement':'first'} ${size}`,
        ()=>run(context=>refusedCapture(context,prior,size),mode,{...refusalOptions,seed:count}),deadline);
      const seed=html=>attachProbe(count(html),'if(prior)captures.set(key,prior);',
        'for(const value of captures.values())void value;',true);
      test('history commits refused capture excess work seed',()=>assert.rejects(
        ()=>run(context=>refusedCapture(context,true,64),mode,{...refusalOptions,seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='capture refusal does only the write and its rollback'),deadline);
    }
    const replacedVisit=context=>replacementPresentation(context,'saved');
    const changedVisitOptions={fixture:'private-paths-changed-visit'};
    record(replacedVisit,mode,changedVisitOptions,`authored replacement changes the visit/${mode}`);
    const mainReplacedCases=process.env.EXACT_CHANGED_VISIT_MAIN_CASES;
    if(mainReplacedCases) record(replacedVisit,mode,{...changedVisitOptions,root:mainReplacedCases},
      `authored replacement changes the visit/main/${mode}`);
    for (const [label,fixture,journey,options] of pathJourneys) for (const engine of engines) {
      record(journey,mode,{fixture:`private-paths-${fixture}`,engine,...options},`recorded private paths ${[label,engine,mode].filter(Boolean).join('/')}`);
    }
    const pathsProbe = html => attachProbe(html,'const captures=new Map();',
      'matrix.savedPaths=()=>captures.get(historyEntry().key);');
    const checkPath=(label,journey,fixture,seed,assertion,options={})=>test(`history commits recorded private paths ${label}/${mode}`,()=>{
      const attempt=()=>run(journey,mode,{fixture:`private-paths-${fixture}`,seed,...options});
      return assertion ? assert.rejects(attempt,error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===assertion) : attempt();
    },deadline);
    for (const [label, journey, fixture, probe, seed, assertion] of [
      ['bracket text',bracketRecordedPath,'stack',undefined,
        html=>attachProbe(html,'function publicPath(path){',
          String.raw`if(Array.isArray(path))path=path.map(key=>typeof key==='string'?key.replace(/"(?:[^"\\]|\\.)*"/g,'""'):key);`),
        'recorded paths exclude the typed key after a router key with bracket text departs'],
      ['second capture',recapturedPaths,'stack',pathsProbe,
        html=>attachProbe(html,'captures.set(key,{...prior,...fields});',
          'if(fields.focus&&publicPath(fields.focus))delete captures.get(key).focus;'),
        'a second capture keeps the public path in memory and state'],
    ]) {
      checkPath(`new ${label}`,journey,fixture,probe);
      checkPath(`${label} seed`,journey,fixture,html=>seed(probe?probe(html):html),assertion);
    }
    record(refusedRecordedPaths,mode,{fixture:'private-paths-stack'},`recorded private paths refusal and abort/${mode}`);
    record(cachedRecordedPaths,mode,{fixture:'private-paths-stack',cache:true},`recorded private paths cache/${mode}`);
    checkPath('no memory seed',context=>recordedPaths(context,'focus'),'stack',
      html=>attachProbe(html,'const entryPaths=()=>','current()||'),'same-document Back restores row focus');
    const barePrefix=html=>{
      const parts=html.split(String.raw`^[\w-]*r`);
      assert.equal(parts.length,2,'one emitted compact path prefix');
      return parts.join('^r');
    };
    checkPath('bare compact prefix seed',compactRowPath,'stack',barePrefix,
      'recorded paths exclude the typed key after a compact row path departs n12');
    const main = process.env.EXACT_VISIT_MAIN_CASES;
    const legacyStamp = html => attachProbe(stamp(html,'v[0]=read()[0];'),'writing=true;',
      'if(!fields.router&&"visitState"in old)state.visitState=old.visitState;',true);
    record(olderEntry, mode, {...scalarOptions, root:main, seed:legacyStamp},
      `sensitive unvisited stamp/${mode}`);
    if (process.env.EXACT_VISIT_MAIN_CASES) {
      test(`history commits sensitive rollback/${mode}`, () => run(releaseSwitch('rollback'), mode, graphOptions), deadline);
      test(`history commits sensitive upgrade/${mode}`, () => run(releaseSwitch('upgrade'), mode, {...graphOptions, root:process.env.EXACT_VISIT_MAIN_CASES}), deadline);
      test(`history commits sensitive value-bearing rollback seed/${mode}`, async () => {
        await assert.rejects(
          () => run(releaseSwitch('rollback'), mode, {...graphOptions, seed:html=>stamp(html, 'v[0]=read()[0];')}),
          error=>error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='both releases keep slot values out of the entry');
      }, deadline);
    }
  }
}
