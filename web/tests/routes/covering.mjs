import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { contract, fixtures, modes } from '../routed-turn-differential/generate.mjs';
import { runner } from '../routed-turn-differential/run.mjs';
import { once } from '../support/differential.mjs';
import { fixtureReady } from '../support/browser.mjs';
import { publicationStyle, styleDifferences } from '../support/publication-style.mjs';
import { documentFor } from '../routes-publication.mjs';
import { summarize } from '../bar-driver.mjs';
import { scriptText, seedPublication, withoutDevelopmentHost } from './declared-split-bytes.mjs';
import { coveringDescendantFixtures, coveringDescendantTests } from './covering-descendants.mjs';

const entry = '/detail/a/more';
const marker = '@layer{:where([data-route-pane=""][inert]){visibility:hidden}[data-route-pane]{transition-behavior:normal!important}[data-route-pane=""][inert]{clip-path:polygon(0 0)!important}}';
const baselineFile = new URL('./covering-main.json', import.meta.url);
const digest = value => createHash('sha256').update(value).digest('hex');
const node = id => `document.querySelector('[data-testid="${id}"]')`;
const panes = `[...document.querySelectorAll('[data-testid^="visit-"]')].filter(n=>!n.matches('[data-testid="visit-label"],[data-testid="visit-field"]'))`;
const visible = `${panes}.filter(n=>getComputedStyle(n).visibility==='visible'&&getComputedStyle(n).display!=='none').map(n=>n.dataset.testid)`;
const paneStyles = `Object.fromEntries(${panes}.map(n=>
  [n.dataset.testid,(${publicationStyle})(n,['display','visibility'])]))`;
const flags = `${panes}.map(n=>[n.dataset.testid,!!n.inert,n.hasAttribute('inert')])`;
const rules = `[...document.head.querySelectorAll('style')].filter(n=>n.textContent.includes(${JSON.stringify(marker)})).length`;
const scriptCount = 'document.scripts.length';
const settle = 'new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))';
const measure = value => [Buffer.byteLength(value), brotliCompressSync(value, { params: {
  [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22,
} }).length];
function assertScriptBytes(actual, limit, key) {
  assert.ok(actual.every((n,i)=>n<=limit[i]),key+' script bytes');
}

function publicationText(html, mode, seed) {
  if (seed) html = seedPublication(html, seed);
  return mode === 'development' ? withoutDevelopmentHost(html) : html;
}

function stackFixture(f) {
  return once(contract(f, 'https://covering.invalid'), '      text total testId="state-cart-label"',
    `      text ${JSON.stringify(marker)} id="covering-marker" testId="covering-marker"
      text total testId="state-cart-label"`);
}

function pair({navigate = false, split = false, scalar = false} = {}) {
  return [
    'routes nav:', `  ${split ? 'tab ' : ''}home "/" render=build:`,
    `    detail "/detail" render=${navigate ? 'request' : 'build'}`,
    ...(split ? ['  tab other "/other" render=request'] : []),
    'component App:',
    ...(split && !scalar ? ['  state spare = 0'] : []),
    ...(scalar ? ['  state count = 0', '  action add:', '    count = 1 - count'] : []),
    ...(navigate ? ['  action follow(url: string):', '    nav = go(nav, url)'] : []),
    '  view:',
    '    main navigationKey=`${top(nav).id}`' + (navigate ? ' navigate=follow:' : ':'),
    '      link href="/" testId="home-link":',
    '        text "Home"',
    '      link href="/detail" testId="detail-link":',
    '        text "Detail"',
    ...(split ? ['      link href="/other" testId="other-link":', '        text "Other"'] : []),
    '      column navigationKey="0" testId="visit-home"' +
      (navigate && !split ? ' display=(top(nav).name == "home" ? "flex" : "none"):' : ':'),
    '        input aria-label="Home control" testId="home-control"',
    '      column navigationKey=(top(nav).name == "detail" ? `${top(nav).id}` : "detail") testId="visit-detail"' +
      (navigate && !split ? ' display=(top(nav).name == "detail" ? "flex" : "none"):' : ':'),
    '        text "Detail pane"',
    ...(scalar ? [
      '      button press=add testId="add":', '        text "Add"', '      text `${count}` testId="count"',
    ] : []),
  ].join('\n') + '\n';
}

const literalResources = `routes nav:
  home "/" render=build:
    detail "/detail" render=build
type Item = { label: string }
source items() -> Item[]:
  url "https://covering.invalid/items"
source item() -> Item:
  url "https://covering.invalid/item"
source save() -> Item:
  url "https://covering.invalid/save"
  method "POST"
component App:
  state count = 0
  resource rows = items() when count == -1 as shape Item[] else empty()
  resource detail = item() when count == -1 as shape Item else empty()
  mutation saved as shape Item
  action add:
    count = 1 - count
  action store:
    send saved = save()
  view:
    main navigationKey="1":
      column navigationKey="0" testId="visit-home":
        text \`\${rows.length}\`
      column navigationKey="1" testId="visit-detail":
        text detail.label
      button press=add testId="add":
        text "Add"
      button press=store:
        text "Save"
      text \`\${count}\` testId="count"
`;

function assertSeed(check, message) {
  return assert.rejects(check, error => error.code === 'ERR_ASSERTION' && error.message.startsWith(message));
}

function sameStyles(actual, expected, label) {
  assert.deepEqual(Object.keys(actual), Object.keys(expected), label+' elements');
  const differences = Object.keys(expected).flatMap(element => styleDifferences(actual[element],expected[element])
    .map(change => ({element,...change})));
  assert.deepEqual(differences,[],label+' properties');
}

function changeDeclaration(element, property, from, to) {
  return async page => {
    const previous = await page.evaluate(`(()=>{
      const style=${node(element)}.style, name=${JSON.stringify(property)};
      const before=style.getPropertyValue(name);
      style.setProperty(name,${JSON.stringify(to)});
      return before;
    })()`);
    assert.equal(previous,from,element+' '+property+' seed has a published declaration');
  };
}

async function assertStyleSeed(check, label, change) {
  await assert.rejects(check,error=>{
    assert.equal(error.code,'ERR_ASSERTION');
    assert.ok(error.message.startsWith(label+' properties'),error.message);
    assert.deepEqual(error.actual,[change]);
    return true;
  });
  console.info('COVERING_STYLE_SEED',JSON.stringify({label,...change}));
}

export function coveringTests({ test, tab, afterAll }) {
  let root, ready;
  let styleMismatch = false;
  const recording = process.env.EXACT_COVERING_MAIN;
  const baseline = JSON.parse(readFileSync(baselineFile));
  const recorded = {...baseline};
  async function publish() {
    root = await mkdtemp(join(tmpdir(), 'exact-covering-'));
    const bases = (await fixtures()).filter(f => [0, 2].includes(f.tabs) && f.rows === 8 && !f.retired);
    assert.equal(bases.length, 2);
    const sources = bases.map(f => ({...f,id:'stack-'+f.tabs,source:stackFixture(f)}));
    const html = sources[0].source;
    const pushOnly = once(once(html, '  action back:\n    nav = back(nav)\n', ''),
      '      button press=back testId="back":\n        text "Back"\n', '');
    sources.push({...sources[0],id:'push-only',source:pushOnly});
    sources.push({id:'push-depth',entries:['/','/detail'],source:`routes nav:
  home "/":
    detail "/detail"
component App:
  state count = 0
  action open:
    nav = push(nav, top(nav).name == "home" ? "/detail" : "/")
  view:
    main:
      button press=open testId="push":
        text "Push"
      text top(nav).url testId="address"
      text \`\${count}\`
`});
    const privateVisit = readFileSync(new URL('./history-commits-private.contract',import.meta.url),'utf8');
    sources.push({id:'private-visit',entries:['/','/items/a'],source:privateVisit});
    const scalarVisit = readFileSync(new URL('./history-commits-scalar.contract',import.meta.url),'utf8');
    sources.push({id:'scalar-visit',entries:['/','/items/a','/items/b','/items/c'],source:scalarVisit});
    sources.push({id:'slot-free',entries:['/','/detail','/other'],source:`routes nav:
  tab home "/":
    detail "/detail"
  tab other "/other"
component SlotFree:
  action pushDetail:
    nav = push(nav, "/detail")
  action previous:
    nav = back(nav)
  view:
    column:
      text top(nav).url testId="slot-free-url"
      button press=pushDetail testId="slot-free-push":
        text "Detail"
      button press=previous testId="slot-free-back":
        text "Back"
`});
    const anchor = '        column navigationKey=`${entry.id}` testId=`visit-${entry.name}`:';
    const parts = html.split(anchor);
    assert.equal(parts.length, 2);
    const end = parts[1].indexOf('\n\ncomponent Visit:');
    assert.ok(end > 0);
    const body = parts[1].slice(0,end).replaceAll('\n','\n  ');
    const svg = parts[0] + '        if entry.name == "home":\n' +
      '          svg navigationKey=`${entry.id}` testId="visit-home" width=32 height=32:\n' +
      '            rect width=32 height=32 fill="blue"\n' +
      '        else:\n  ' + anchor + body + parts[1].slice(end);
    sources.push({...sources[0],id:'svg',source:svg});
    const tabs = sources[1];
    const loop = '        for entry in t.stack key=entry.id:';
    const [beforePanel, bodyWithComponent, ...extra] = tabs.source.split(loop);
    assert.equal(extra.length,0);
    const endOfPanes = bodyWithComponent.indexOf('\n\ncomponent Visit:');
    assert.ok(endOfPanes > 0);
    const bodyInPanel = bodyWithComponent.slice(0,endOfPanes).replaceAll('\n','\n  ');
    const tabButtons = '      button press=pick("home")';
    const [beforeTabs, buttons, ...more] = beforePanel.split(tabButtons);
    assert.equal(more.length,0);
    const linked = ['home','other'].reduce((html,name)=>once(html,`testId="tab-${name}"`,
      `aria-controls="panel-${name}" testId="tab-${name}"`),tabButtons+buttons.split('      for t in nav.tabs key=t.name:')[0]);
    const prefix = beforeTabs + '      row role="tablist":\n' + linked.trimEnd().split('\n')
      .map(line=>'  '+line).join('\n') + '\n      for t in nav.tabs key=t.name:\n';
    const panels = prefix + '        column role="tabpanel" id=`panel-${t.name}` height=64 background-color="#345678" testId=`panel-${t.name}`:\n  '
      + loop + bodyInPanel + bodyWithComponent.slice(endOfPanes);
    const preview = '              Visit(name=entry.name, param=entry.params.id)';
    sources.push({...tabs,id:'awaited',source:once(panels,preview,`${preview}
              if entry.name == "homeMore":
                column inert=true testId="authored-inert":
                  text "Preview"`)});
    for (const [id, options] of [
      ['literal',{}], ['navigate',{navigate:true}],
      ['empty',{navigate:true,split:true}], ['scalar',{navigate:true,split:true,scalar:true}],
    ]) sources.push({id,source:pair(options),entries:['/','/detail',...(options.split?['/other']:[])]});
    const label = '      text total testId="state-cart-label"';
    const prefixed = once(html,'for entry in stack(nav) key=entry.id',
      'for entry in stack(nav) key=`visit-${entry.id}`');
    sources.push({...sources[0],id:'prefixed-pattern',source:prefixed});
    sources.push({...tabs,id:'switched-pattern',source:once(tabs.source,label,`${label}
      column navigationKey=(top(nav).params.id == "live" ? "alternate" : \`\${top(nav).id}\`) testId="pattern-sample"
        text "Sample pane"
      column navigationKey=(top(nav).params.id == "live" ? \`\${top(nav).id}\` : "alternate") testId="pattern-live"
        text "Requested pane"
      column navigationKey="preview" testId="pattern-preview"
        text "Preview pane"`)});
    const querySource = once(tabs.source,'  notfound','    otherLiteral "/literal"\n  notfound');
    sources.push({...tabs,id:'switched-query',entries:[...tabs.entries,'/literal'],source:once(querySource,label,`${label}
      column navigationKey=(searchParam(top(nav), "pane") == "second" ? "first" : \`\${top(nav).id}\`) testId="query-first"
        text "First"
      column navigationKey=(searchParam(top(nav), "pane") == "second" ? \`\${top(nav).id}\` : "second") testId="query-second"
        text "Second"`)});
    const outletKey = '    main navigationKey=`${top(nav).id}`';
    const outlet = once(tabs.source,outletKey,`    main navigationKey=top(nav).url`);
    sources.push({...tabs,id:'request-outlet',source:once(outlet,label,`${label}
      column navigationKey=top(nav).url testId="outlet-equal"
        text "The outlet's current pane"
      column navigationKey="preview" testId="outlet-preview"
        text "Preview"`)});
    const rowPane = '          column navigationKey=`${entry.id}` testId=`visit-${entry.name}`';
    sources.push({...tabs,id:'row-key',source:once(tabs.source,rowPane,`          column navigationKey=(entry.params.id == "live" ? "preview" : \`\${entry.id}\`) testId=\`row-sample-\${entry.name}\`
            text "Sample"
          column navigationKey=(entry.params.id == "live" ? \`\${entry.id}\` : "preview") testId=\`row-live-\${entry.name}\`
            text "Requested"
${rowPane}`)});
    sources.push({id:'literal-resources',source:literalResources,entries:['/','/detail']});
    const nativeCold = readFileSync(new URL('./history-commits-native-cold.contract',import.meta.url),'utf8');
    sources.push({id:'native-cold',source:nativeCold,entries:['/','/other']});
    sources.push(...coveringDescendantFixtures);
    const scalar = sources.find(source => source.id === 'scalar');
    assert.ok(scalar, 'the comparison has a scalar route fixture');
    await runner(root,[...sources.map(source => ({...source,entry_policy:'deferred'})),
      {...scalar,id:'scalar-full',entry_policy:'full'}]);
  }
  afterAll(async () => {
    if (root) await rm(root,{recursive:true,force:true});
    if (recording && !styleMismatch) await writeFile(recording,JSON.stringify(recorded,null,2)+'\n');
  });

  function location(dir, path) {
    const table = join(dir,'routes.json');
    if (existsSync(table)) return documentFor(JSON.parse(readFileSync(table)),path);
    const name = path.split(/[?#]/)[0];
    const document = name === '/' ? 'index.html' : name.slice(1)+'/index.html';
    return existsSync(join(dir,document)) ? {document} : {document:'404.html',status:404};
  }
  async function observe(fixture, mode, path, {cold, mutate, check, prepare, beforeScript} = {}) {
    const control = fixture==='prefixed-pattern' && process.env.EXACT_COVERING_PREFIX_CASES;
    if (!control) await (ready ??= publish());
    const dir = control ? join(control,mode==='development'?'dev':mode,'prefix') : join(root,'sites',fixture,mode);
    const permit = Promise.withResolvers();
    let inlineScript;
    const server = Bun.serve({hostname:'127.0.0.1',port:0,async fetch(request) {
      const url = new URL(request.url);
      if (url.pathname === '/favicon.ico') return new Response(null,{status:204});
      if (url.pathname.startsWith('/regions/')) return new Response(readFileSync(join(dir,url.pathname)),
        {headers:{'content-type':'text/javascript'}});
      if (url.pathname === '/__activate') {
        assert.ok(inlineScript,'the document supplies its activation script');
        await permit.promise;
        return new Response(inlineScript,{headers:{'content-type':'text/javascript'}});
      }
      const row = location(dir,url.pathname+url.search);
      if (row.redirect) return Response.redirect(new URL(row.redirect,url),row.status);
      let html = readFileSync(join(dir,row.document),'utf8');
      if (mutate) html = mutate(html);
      if (beforeScript) {
        const scripts = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)];
        assert.ok(scripts.length,'the delayed fixture publishes an activation script');
        const [element, source] = scripts.at(-1);
        inlineScript = source;
        html = once(html,element,'<script src="/__activate"></script>');
      }
      return new Response(html,{status:row.status??200,headers:{
        'content-type':'text/html', 'cache-control':'no-store',
        ...(cold ? {'content-security-policy':"script-src 'none'"} : {}),
      }});
    }});
    const page = await tab();
    try {
      await prepare?.(page);
      const loaded = page.navigate(server.url.origin+path);
      if (beforeScript) {
        try {
          await fixtureReady(page,'the blocked script and its preceding markup',
            `!!${node('visit-homeMore')}&&!!document.querySelector('script[src="/__activate"]')`);
          await beforeScript(page);
        } finally {
          permit.resolve();
          await loaded;
        }
      } else {
        await loaded;
      }
      await page.evaluate(settle);
      assert.deepEqual(page.errors(),[]);
      const result = await check?.(page);
      assert.deepEqual(page.errors(),[]);
      return result;
    } finally {
      await page.close();
      server.stop(true);
    }
  }
  function checkBaselineStyles(actual, expected, label) {
    try {
      sameStyles(actual,expected,label);
    } catch (error) {
      styleMismatch = true;
      throw error;
    }
  }
  function sameDocument(fixture, mode, path, seed) {
    const dir = join(root,'sites',fixture,mode);
    const html = readFileSync(join(dir,location(dir,path).document),'utf8');
    const key = [fixture,mode,path].join(' ');
    const current = digest(publicationText(html,mode,seed));
    const previous = baseline[key];
    if (recording) recorded[key] = typeof previous === 'string' ? current : {...previous,digest:current};
    else assert.equal(current,typeof previous === 'string' ? previous : previous.digest,key+' document bytes');
  }
  function documentSeeds(fixture, mode, path) {
    assert.throws(()=>sameDocument(fixture,mode,path,'route'),error=>error.code==='ERR_ASSERTION' &&
      error.message.startsWith([fixture,mode,path,'document bytes'].join(' ')));
    if (mode==='development') sameDocument(fixture,mode,path,'host');
  }
  async function shown(page, selected, all, label) {
    assert.deepEqual(await page.evaluate(visible),[selected],label+' visible pane');
    assert.deepEqual(await page.evaluate(flags),all.map(id=>[id,id!==selected,id!==selected]),label+' inert pane');
  }
  async function clickControl(page, id) {
    const button = `${node(id)}.querySelector('[data-testid="touch"]')`;
    const state = `${node(id)}.querySelector('[data-testid="state-own"]').textContent`;
    const before = await page.evaluate(state);
    assert.equal(await page.evaluate(`(${button}.focus(),document.activeElement===${button})`),true,id+' takes focus');
    await page.evaluate(settle);
    let point;
    await fixtureReady({evaluate: async signal => (point = await page.evaluate(signal))},
      id+' can receive a native click',`(()=>{
        const button=${button};
        button.scrollIntoView({block:'center',behavior:'instant'});
        const {left,top,width,height}=button.getBoundingClientRect();
        const x=left+width/2,y=top+height/2;
        return button.contains(document.elementFromPoint(x,y))?{x,y}:null;
      })()`);
    for (const type of ['mousePressed','mouseReleased'])
      await page.call('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount:1});
    const value = before==='0'?'1':'0';
    await fixtureReady(page,id+' accepts a click',`${state}===${JSON.stringify(value)}`);
  }

  const readCold = async page => ({
    flags:await page.evaluate(flags), visible:await page.evaluate(visible), rules:await page.evaluate(rules),
  });
  function markHome(html) {
    const matches = html.match(/<[^<>]+data-testid="visit-home"[^<>]*>/g);
    assert.equal(matches?.length,1,'one Home pane to seed');
    const [tag] = matches;
    return once(once(html,tag,tag.slice(0,-1)+' data-route-pane inert>'),'</head>',`<style>${marker}</style></head>`);
  }
  for (const fixture of ['empty','scalar']) test(`covering split first paint agrees (${fixture})`,async()=>{
    const read = (mode, mutate) => observe(fixture,mode,'/detail',{cold:true,check:readCold,mutate});
    const release = await read('release');
    const agreement = async mutate => assert.deepEqual(await read('development',mutate),release,
      'split builds paint the same cold panes');
    await agreement();
    await assertSeed(()=>agreement(markHome),'split builds paint the same cold panes');
  },180_000);

  for (const mode of modes) test(`covering lifts on the first Other selection (${mode})`,async()=>{
    const home = ['visit-home','visit-homeDetail','visit-homeMore'];
    const other = ['visit-other','visit-otherDetail','visit-otherMore'];
    const walk = async page => {
      await shown(page,home[2],[...home,other[0]],'starts on the Home deep link');
      const step = async (action,path,pane,mounted,label) => {
        await page.evaluate(action);
        await fixtureReady(page,label,`location.pathname===${JSON.stringify(path)}`);
        await page.evaluate(settle);
        await shown(page,pane,[...home,...mounted],label);
        await clickControl(page,pane);
      };
      await step(node('tab-other')+'.click()','/other',other[0],other.slice(0,1),'first Other selection');
      await step(node('open')+'.click()','/other/detail/b',other[1],other.slice(0,2),'open Other detail');
      await step(node('open')+'.click()','/other/detail/b/more',other[2],other,'open Other leaf');
      await step('navigation.back().finished','/other/detail/b',other[1],other.slice(0,2),'Back to Other detail');
      await step('navigation.back().finished','/other',other[0],other.slice(0,1),'Back to Other root');
    };
    await observe('stack-2',mode,entry,{check:walk});
    const noLift = html => once(html,'node.inert=inert;',
      "if(!node.dataset.testid?.startsWith('visit-other')||inert||!node.inert)node.inert=inert;");
    await assertSeed(()=>observe('stack-2',mode,entry,{check:walk,mutate:noLift}),'first Other selection visible pane');
  },180_000);

  for (const mode of modes) test(`covering paints prefixed visit keys in a pattern document (${mode})`,async()=>{
    const path = '/detail/live/more';
    const all = ['visit-home','visit-homeDetail','visit-homeMore'];
    const check = page => shown(page,'visit-homeMore',all,'prefixed pattern');
    const cold = mutate => observe('prefixed-pattern',mode,path,{cold:true,check,mutate});
    await cold();
    await observe('prefixed-pattern',mode,path,{check});
    const uncover = html => {
      const tag = [...html.matchAll(/<[^<>]+data-testid="visit-home"[^<>]*>/g)];
      assert.equal(tag.length,1,'one covered home pane');
      return once(html,tag[0][0],once(tag[0][0],/ inert(?=[ >])/,''));
    };
    await assertSeed(()=>cold(uncover),'prefixed pattern visible pane');
  },180_000);

  const panePaint = ids => ids.map(id =>
    `[${node(id)}.inert,${node(id)}.hasAttribute('inert'),getComputedStyle(${node(id)}).visibility]`);
  const opened = [false,false,'visible'], covered = [true,true,'hidden'];
  const readPanes = (page, ids) => page.evaluate(`[${panePaint(ids).join(',')}]`);
  function expose(html, id) {
    const tags = html.match(new RegExp(`<[^<>]+data-testid="${RegExp.escape(id)}"[^<>]*>`, 'g'));
    assert.equal(tags?.length,1,'one pane to expose');
    return once(html,tags[0],once(tags[0],/ inert(?=[ >])/,''));
  }
  const requestCases = [
    {fixture:'switched-pattern',path:'/detail/live',ids:['pattern-sample','pattern-live','pattern-preview'],
      cold:[covered,covered,covered],active:[covered,opened,covered],seed:'pattern-sample'},
    {fixture:'switched-query',path:'/literal?pane=second',ids:['query-first','query-second'],
      cold:[covered,covered],active:[covered,opened],seed:'query-first'},
    {fixture:'request-outlet',path:'/detail/live',ids:['outlet-equal','outlet-preview'],
      cold:[opened,covered],active:[opened,covered],seed:'outlet-preview'},
    {fixture:'row-key',path:'/detail/live/more',ids:['row-sample-homeMore','row-live-homeMore'],
      cold:[covered,covered],active:[covered,opened],seed:'row-sample-homeMore'},
  ];
  for (const mode of modes) for (const spec of requestCases) {
    const {fixture,path,ids,cold,active,seed} = spec;
    test(`covering refines ${fixture} per pane (${mode})`,async()=>{
      const message = fixture+' cold cover';
      const coldCheck = async page => assert.deepEqual(await readPanes(page,ids),cold,message);
      await observe(fixture,mode,path,{cold:true,check:coldCheck});
      await assertSeed(()=>observe(fixture,mode,path,{cold:true,check:coldCheck,mutate:html=>expose(html,seed)}),message);
      await observe(fixture,mode,path,{check:async page=>{
        assert.deepEqual(await readPanes(page,ids),active,fixture+' cover after activation');
      }});
      if (fixture==='switched-pattern') {
        await observe(fixture,mode,'/detail/a',{cold:true,check:async page=>{
          assert.deepEqual(await readPanes(page,ids),[opened,covered,covered],
            'a concrete document paints its proven pane');
        }});
      }
    },180_000);
  }

  if (process.env.EXACT_COVER_WEB_BAR) test('covering measures both cold policies on the web bar',async()=>{
    const readings = [];
    const observation = `
      self.paint = {lcp:0,cls:0};
      new PerformanceObserver(list=>{for(const e of list.getEntries())paint.lcp=e.startTime})
        .observe({type:'largest-contentful-paint',buffered:true});
      new PerformanceObserver(list=>{for(const e of list.getEntries())if(!e.hadRecentInput)paint.cls+=e.value})
        .observe({type:'layout-shift',buffered:true});
    `;
    for (const {fixture,path,ids} of requestCases.slice(0,2)) for (const mode of modes) {
      for (const mobile of [false,true]) {
        const before = async page => {
          await page.call('Emulation.setCPUThrottlingRate',{rate:mobile?4:1});
          if (mobile) await page.call('Network.emulateNetworkConditions',
            {offline:false,latency:150,downloadThroughput:200000,uploadThroughput:93750,connectionType:'cellular3g'});
          await page.call('Emulation.setDeviceMetricsOverride',
            {width:mobile?390:1280,height:mobile?844:900,deviceScaleFactor:1,mobile});
          await page.call('Page.addScriptToEvaluateOnNewDocument',{source:observation});
        };
        const samples = {shown:[],covered:[]};
        for (let repeat=0;repeat<5;repeat++) for (const policy of Object.keys(samples)) {
          const mutate = policy==='shown' ? html=>ids.slice(0,2).reduce(expose,html) : undefined;
          samples[policy].push(await observe(fixture,mode,path,{prepare:before,mutate,check:async page=>{
            await page.evaluate('Promise.all([...document.images].filter(i=>i.loading!=="lazy"||i.getBoundingClientRect().top<innerHeight).map(i=>i.decode()))');
            await page.evaluate(settle);
            await Bun.sleep(100);
            return page.evaluate('paint');
          }}));
        }
        for (const [policy,values] of Object.entries(samples)) {
          assert.ok(values.every(v=>v.lcp>0),fixture+' returns five largest paints');
          readings.push({fixture,mode,profile:mobile?'mobile_lab':'unthrottled',policy,
            lcp:summarize(values.map(v=>v.lcp)),cls:summarize(values.map(v=>v.cls))});
        }
      }
    }
    console.info('ROUTE_COLD_BAR '+JSON.stringify(readings));
    const misses = readings.filter(row=>row.policy==='covered'&&(row.lcp.median>2500||row.cls.median>0.1));
    assert.deepEqual(misses,[],'covered panes meet the LCP and CLS bar');
  },180_000);

  test('covering agrees on the native literal document',async()=>{
    const fixture = 'native-cold';
    await observe(fixture,'release','/',{check:async page=>{
      assert.equal(await page.evaluate(scriptCount),0,'release proves this document native');
    }});
    await observe(fixture,'release','/other',{check:async page=>{
      assert.equal(await page.evaluate(node('back')+'.disabled'),false,'Other keeps its active Back control');
    }});
    const read = mode => observe(fixture,mode,'/',{cold:true,check:readCold});
    const release = await read('release');
    assert.deepEqual(await read('development'),release,'native literal panes have the same cold cover');
  },180_000);

  test('covering leaves literal panes open without a release route session',async()=>{
    const fixture = 'literal-resources', path = '/detail';
    const check = async page => assert.deepEqual(await readCold(page),{
      flags:[['visit-home',false,false],['visit-detail',false,false]],
      visible:['visit-home','visit-detail'],rules:0,
    },'the cold document has no writer to lift its pane attributes');
    await observe(fixture,'release',path,{check:async page=>{
      assert.equal(await page.evaluate('!!navigation.currentEntry.getState()?.router'),false,'release has no route session');
      await page.evaluate(node('add')+'.click()');
      assert.equal(await page.evaluate(node('count')+'.textContent'),'1','its ordinary action works');
    }});
    await observe(fixture,'release',path,{cold:true,check});
    await observe(fixture,'development',path,{cold:true,check});
    await assertSeed(()=>observe(fixture,'release',path,{cold:true,check,mutate:markHome}),
      'the cold document has no writer to lift its pane attributes');
  },180_000);

  test('a push-only route leaves traversal submission to the browser', async () => {
    async function check(fixture) {
      const dir = join(root,'sites',fixture,'release');
      const html = readFileSync(join(dir,location(dir,entry).document),'utf8');
      assert.ok(!html.includes('navigation.traverseTo('),'push-only page ships no authored traversal');
    }
    await (ready ??= publish());
    await check('push-only');
    await assert.rejects(()=>check('stack-0'),
      error=>error.code==='ERR_ASSERTION'&&error.message==='push-only page ships no authored traversal');
    await observe('push-only','release','/',{check:async page=>{
      await page.evaluate(node('open')+'.click()');
      await fixtureReady(page,'push detail',"location.pathname==='/detail/a'");
      await page.evaluate('navigation.back().finished');
      await shown(page,'visit-home',['visit-home'],'browser Back');
      await page.evaluate('navigation.forward().finished');
      await shown(page,'visit-homeDetail',['visit-home','visit-homeDetail'],'browser Forward');
    }});
  },180_000);

  test('a push-only route reads a fixed number of entries at commit', async () => {
    const growth = 'old.length<now.length';
    function instrument(html, seed) {
      if (seed) html = once(html,growth,growth+'&&old.every((e,i)=>e[0]===now[i][0])');
      html = once(html,'function routeCommit(){',`function routeCommit(){
        const count = stack => new Proxy(stack,{get(target,key,receiver){
          if(typeof key==='string' && /^[0-9]+$/.test(key))window.pushCommitReads++;
          return Reflect.get(target,key,receiver);
        }});`);
      html = once(html,'published.stack.at(-1)!==routeTop()',
        'count(published.stack).at(-1)!==count(nav.stack).at(-1)');
      return once(html,'const old=published?.stack||[],now=nav.stack,',
        'const old=count(published?.stack||[]),now=count(nav.stack),');
    }
    const journey = async (mode, mutate) => observe('push-depth',mode,'/',{mutate,check:async page=>{
      const readings = await page.evaluate(`(()=>{
        const samples=[];
        for(let depth=1;depth<=64;depth++){
          window.pushCommitReads=0;
          const start=performance.now();
          ${node('push')}.click();
          const record=navigation.currentEntry.getState();
          if(record.router.stack.length!==depth+1 || record.router.stack.at(-1)[2]!==location.pathname ||
              ${node('address')}.textContent!==location.pathname)throw Error('push did not publish depth '+depth);
          if(depth===8||depth===64)samples.push([depth,window.pushCommitReads,performance.now()-start]);
        }
        return samples;
      })()`);
      await page.evaluate('navigation.back().finished');
      await fixtureReady(page,'Back restores depth 64',`location.pathname==='/detail'&&${node('address')}.textContent==='/detail'`);
      await page.evaluate('navigation.forward().finished');
      await fixtureReady(page,'Forward restores depth 65',`location.pathname==='/'&&${node('address')}.textContent==='/'`);
      return readings;
    }});
    const checkBound = readings => {
      assert.deepEqual(readings.map(([depth])=>depth),[8,64]);
      const excess = readings.filter(([,reads])=>reads>4).map(([depth,reads])=>[depth,reads]);
      assert.deepEqual(excess,[],'push commit entry reads');
    };
    await (ready ??= publish());
    for (const [fixture, keepsGuard] of [['push-depth',false],['stack-0',true]]) {
      const dir = join(root,'sites',fixture,'release');
      const script = scriptText(readFileSync(join(dir,location(dir,'/').document),'utf8'));
      assert.equal(script.includes("op==='open'||!stack.length"),keepsGuard,fixture+' empty stack guard');
    }
    const actual = await journey('release',html=>instrument(html,false));
    console.info('ROUTE_PUSH_COMMIT',JSON.stringify(actual));
    checkBound(actual);
    const seeded = await journey('release',html=>instrument(html,true));
    console.info('ROUTE_PUSH_COMMIT_SEED',JSON.stringify(seeded));
    assert.throws(()=>checkBound(seeded),error=>error.code==='ERR_ASSERTION' &&
      error.message.startsWith('push commit entry reads') &&
      JSON.stringify(error.actual)===JSON.stringify([[8,20],[64,132]]));
    await journey('release');
    await journey('development');
  },180_000);

  test('a private-only route carries no visit values', async () => {
    const noValues = async page => assert.equal(await page.evaluate(`navigation.entries().every(entry=>{
      const record=entry.getState();
      return !record||(!Object.hasOwn(record,'kept')&&!Object.hasOwn(record,'visitState'));
    })`),true,'browser entries contain no slot values');
    await (ready ??= publish());
    for (const fixture of ['private-visit','scalar-visit']) {
      const dir = join(root,'sites',fixture,'release');
      const html = readFileSync(join(dir,location(dir,'/items/a').document),'utf8');
      assert.ok(html.includes('navigation.traverseTo('),'the fixture submits authored traversal');
      assert.ok(!html.includes('function keptCopy('),fixture+' ships no kept-row writer');
      assert.ok(!html.includes('visitState:'),fixture+' ships no scalar history writer');
    }
    await observe('scalar-visit','release','/items/a',{check:async page=>{
      await page.evaluate(node('increment')+'.click()');
      assert.equal(await page.evaluate(node('value')+'.textContent'),'1');
      await page.evaluate(node('next')+'.click()');
      await fixtureReady(page,'open scalar detail',"location.pathname==='/items/b'");
      await noValues(page);
    }});
    await assertSeed(()=>observe('stack-0','release',entry,{check:noValues}),
      'browser entries contain no slot values');
    await observe('private-visit','release','/',{check:async page=>{
      await page.evaluate(node('private-field')+'.focus()');
      await page.call('Input.insertText',{text:'secret'});
      assert.equal(await page.evaluate(node('private-field')+'.value'),'secret');
      await page.evaluate(node('private-next')+'.click()');
      await fixtureReady(page,'open private detail',"location.pathname==='/items/a'");
      await page.evaluate(node('private-back')+'.click()');
      await fixtureReady(page,'return to private root',"location.pathname==='/'");
      assert.equal(await page.evaluate(node('private-field')+'.value'),'secret','the live root slot survives Back');
      await noValues(page);
      await page.reload();
      assert.equal(await page.evaluate(node('private-field')+'.value'),'','reload starts the root slot from its declaration');
      await noValues(page);
    }});
  },180_000);

  test('the stamp skip ships with draft or kept state', async () => {
    await (ready ??= publish());
    const check = fixture => {
      const dir = join(root,'sites',fixture,'release');
      const html = readFileSync(join(dir,'index.html'),'utf8');
      assert.ok(html.includes('function stamp('),'the fixture has a live router');
      assert.ok(!html.includes('if(!url&&published&&record?.router===nav'),'a slot-free route ships no stamp comparison');
    };
    check('slot-free');
    assert.throws(()=>check('private-visit'),
      error=>error.code==='ERR_ASSERTION'&&error.message==='a slot-free route ships no stamp comparison');
    await observe('slot-free','release','/',{check:async page=>{
      await page.evaluate(node('slot-free-push')+'.click()');
      await fixtureReady(page,'slot-free push',"location.pathname==='/detail'");
      await page.evaluate(node('slot-free-back')+'.click()');
      await fixtureReady(page,'slot-free Back',"location.pathname==='/'&&"+node('slot-free-url')+".textContent==='/'");
    }});
  },180_000);

  for (const mode of modes) for (const tabs of [0,2]) {
    const fixture = 'stack-'+tabs;
    const all = ['visit-home','visit-homeDetail','visit-homeMore',...(tabs?['visit-other']:[])];
    test(`document covers panes before activation (${tabs} tabs, ${mode})`, async () => {
      const check = async page => {
        assert.equal(await page.evaluate(node('covering-marker')+'.textContent'),marker);
        await shown(page,'visit-homeMore',all,'cold');
        assert.equal(await page.evaluate(rules),1);
      };
      const readActivated = seed => observe(fixture,mode,entry,{
        prepare:page=>page.call('Emulation.setDeviceMetricsOverride',{
          width:800,height:600,deviceScaleFactor:1,mobile:false,
        }),
        check:async page=>{
          await seed?.(page);
          await shown(page,'visit-homeMore',all,'activated');
          assert.equal(await page.evaluate(rules),1);
          return page.evaluate(paneStyles);
        },
      });
      const activated = await readActivated();
      const dir = join(root,'sites',fixture,mode);
      const deep = readFileSync(join(dir,location(dir,entry).document),'utf8');
      const measureScript = seed => measure(scriptText(publicationText(deep,mode,seed)));
      const script = measureScript();
      const key = [fixture,mode,entry].join(' ');
      const main = baseline[key];
      const label = key+' activated style';
      checkBaselineStyles(activated,main.style,label);
      const displaySeed = changeDeclaration('visit-homeMore','display','flex','grid');
      await assertStyleSeed(async()=>sameStyles(await readActivated(displaySeed),main.style,label),
        label,{element:'visit-homeMore',property:'display',expected:'flex',actual:'grid'});
      if (recording) {
        recorded[key] = {...main,script};
        if (!tabs) sameDocument(fixture,mode,'/');
        return;
      }
      assertScriptBytes(script,main.script,key);
      console.info('COVERING_BYTES',JSON.stringify({key,main:main.script,script}));
      const routeSeed = measureScript('route');
      assert.equal(routeSeed[0],script[0]+1,'the route seed adds one measured script byte');
      assert.throws(()=>assertScriptBytes(routeSeed,script,key),
        {code:'ERR_ASSERTION',message:key+' script bytes'});
      if (mode==='development') assert.deepEqual(measureScript('host'),script,'the host seed preserves script bytes');
      await observe(fixture,mode,entry,{cold:true,check});
      await observe(fixture,mode,entry+'#covering-marker',{cold:true,check:async page=>{
        await check(page);
        assert.equal(await page.evaluate('location.hash'),'#covering-marker');
      }});
      const shell = '/detail/unlisted/more';
      assert.match(location(dir,shell).document,/^routes\/\d+\.html$/);
      await observe(fixture,mode,shell,{cold:true,check});
      await observe(fixture,mode,entry,{beforeScript:check,check:async page=>{
        await shown(page,'visit-homeMore',all,'after releasing the script');
        for (const [path,id] of [['/detail/a',all[1]],['/',all[0]]]) {
          await page.evaluate(node('back')+'.click()');
          await fixtureReady(page,'cold entry Back '+path,`location.pathname===${JSON.stringify(path)}`);
          const mounted = all.filter(name=>name!==all[2] && (path!=='/' || name!==all[1]));
          await shown(page,id,mounted,'cold entry Back '+path);
          await clickControl(page,id);
        }
      }});
      if (!tabs) {
        sameDocument(fixture,mode,'/');
        documentSeeds(fixture,mode,'/');
      }
      const reverse = html => {
        for (const id of all) {
          const anchor = new RegExp(`<[^<>]*data-testid="${RegExp.escape(id)}"[^<>]*>`);
          const tags = [...html.matchAll(new RegExp(anchor.source, 'g'))];
          if (tags.length !== 1) throw Error(`cold visible pane seed needs one ${anchor}, found ${tags.length}`);
          const [tag] = tags[0];
          html = once(html,tag,id === 'visit-home' ? once(tag,/ inert(?=[ >])/,'')
            : tag.includes(' inert') ? tag
            : tag.includes(' data-route-pane="0"') ? once(tag,' data-route-pane="0"',' data-route-pane inert')
            : tag.slice(0,-1)+' data-route-pane inert>');
        }
        return html;
      };
      await assertSeed(()=>observe(fixture,mode,entry,{cold:true,check,mutate:reverse}),'cold visible pane');
    },180_000);

    test(`covering lifts and returns on traversal (${tabs} tabs, ${mode})`,async()=>{
      const walk = async page => {
        const press = async id => {
          await page.evaluate(node(id)+'.click()');
          await page.evaluate(settle);
        };
        if (!tabs) assert.equal(await page.evaluate(rules),1,'uncovered start installs the fallback');
        await press('open');
        await press('open');
        assert.equal(await page.evaluate('location.pathname'),entry);
        await shown(page,all[2],all,'before Back');
        for (const [path,id] of [['/detail/a',all[1]],['/',all[0]]]) {
          await page.evaluate('navigation.back().finished');
          await fixtureReady(page,'Back '+path,`location.pathname===${JSON.stringify(path)}`);
          await page.evaluate(settle);
          const mounted = all.filter(name=>name!==all[2] && (path!=='/' || name!==all[1]));
          await shown(page,id,mounted,'Back '+path);
          await clickControl(page,id);
        }
        for (const [path,id] of [['/detail/a',all[1]],[entry,all[2]]]) {
          await page.evaluate('navigation.forward().finished');
          await fixtureReady(page,'Forward '+path,`location.pathname===${JSON.stringify(path)}`);
          await page.evaluate(settle);
          await shown(page,id,path===entry?all:all.filter(n=>n!==all[2]),'Forward '+path);
        }
      };
      await observe(fixture,mode,'/',{check:walk});
      const noLift = html => once(html,'node.inert=inert;','if(inert||!node.inert)node.inert=inert;');
      await assertSeed(()=>observe(fixture,mode,'/',{check:walk,mutate:noLift}),'Back /detail/a visible pane');
    },180_000);
  }

  for (const mode of modes) for (const fixture of ['literal','navigate','empty','scalar']) {
    test(`covering preserves ${fixture} documents (${mode})`,async()=>{
      const split = ['empty','scalar'].includes(fixture);
      const joined = split && mode==='development';
      const cold = async page => {
        assert.equal(await page.evaluate(rules),0,'cold document has no covering rule');
        const native = fixture === 'literal' && mode === 'release';
        const mounted = native ? ['visit-detail'] : ['visit-home','visit-detail'];
        assert.deepEqual(await page.evaluate(flags), mounted.map(name=>[name,false,false]));
        assert.deepEqual(await page.evaluate(visible),fixture==='navigate'?['visit-detail']:mounted);
      };
      if (recording) {
        await (ready ??= publish());
        if (!joined) sameDocument(fixture,mode,'/detail');
        if (fixture==='literal' && mode==='release') sameDocument(fixture,mode,'/missing');
        return;
      }
      const prepare = split && mode==='release' ? page=>page.call('Page.addScriptToEvaluateOnNewDocument',{
        source:"history.replaceState(null,'','/');history.pushState(null,'','/detail');",
      }) : undefined;
      await observe(fixture,mode,'/detail',{prepare,check:async page=>{
        if (fixture==='literal' && mode==='release') assert.equal(await page.evaluate(scriptCount),0);
        if (fixture==='scalar') {
          await page.evaluate(node('add')+'.click()');
          assert.equal(await page.evaluate(node('count')+'.textContent'),'1');
        }
        if (split && mode==='release') {
          assert.equal(await page.evaluate('!!navigation.currentEntry.getState()?.router'),false,'cold split has no joined session');
          if (fixture==='empty') assert.equal(await page.evaluate(scriptCount),0);
          await page.evaluate("navigation.back().finished");
          assert.equal(await page.evaluate('location.pathname'),'/');
          assert.ok((await page.evaluate(visible)).includes('visit-home'),'browser Back leaves Home visible in the split shell');
          assert.equal(await page.evaluate(node('visit-home')+".hasAttribute('inert')"),false);

        }
        if (fixture==='navigate') {
          await page.evaluate(node('home-link')+'.click()');
          await fixtureReady(page,'Home selected','location.pathname==="/"');
          assert.deepEqual(await page.evaluate(visible),['visit-home'],'home becomes visible');
          assert.equal(await page.evaluate(node('visit-home')+".hasAttribute('inert')"),false);
          assert.equal(await page.evaluate(`(${node('home-control')}.focus(),document.activeElement===${node('home-control')})`),true);
        }
      }});
      if (!joined) {
        await observe(fixture,mode,'/detail',{cold:true,check:cold});
        sameDocument(fixture,mode,'/detail');
        if (mode==='development') documentSeeds(fixture,mode,'/detail');
        const mark = html=>once(html,'</head>',`<style>${marker}</style></head>`);
        await assertSeed(()=>observe(fixture,mode,'/detail',{cold:true,check:cold,mutate:mark}),'cold document has no covering rule');
      }
      if (fixture==='literal') {
        await observe(fixture,mode,'/missing',{cold:true,check:async page=>{
          assert.equal(await page.evaluate('document.title'),'Not found');
          assert.equal(await page.evaluate(rules),0);
        }});
        if (mode==='release') sameDocument(fixture,mode,'/missing');
      }
    },180_000);
  }

  for (const mode of modes) test(`covering installs one stylesheet across region activation (${mode})`, async()=>{
    const check = (link, path) => async page => {
      const before = await page.evaluate(rules);
      await page.evaluate(node(link)+'.click()');
      await fixtureReady(page,'joined region activated',
        `location.pathname===${JSON.stringify(path)}&&!!navigation.currentEntry.getState()?.router`);
      await page.evaluate(settle);
      assert.deepEqual([before,await page.evaluate(rules)],mode==='development'?[1,1]:[0,1],
        'one covering rule across activation');
      if (mode==='release') {
        const departed = await page.evaluate('navigation.entries().at(-2).getState().router.stack');
        const stack = [[0,'home','/','home',[],'']];
        if (link==='home-link') stack.push([2,'detail','/detail','home',[],'']);
        assert.deepEqual(departed,stack,'the source records its settled visits before the first link');
      }
    };
    await observe('scalar',mode,'/detail',{check:check('home-link','/')});
    await observe('scalar',mode,'/',{check:check('detail-link','/detail')});
    const duplicate = html=>once(html,'</head>',`<style>${marker}</style></head>`);
    await assertSeed(()=>observe('scalar',mode,'/detail',{check:check('home-link','/'),mutate:duplicate}),
      'one covering rule across activation');
  },180_000);

  for (const mode of modes) test(`covering keeps the full scalar entry and one stylesheet (${mode})`, async()=>{
    await observe('scalar-full',mode,'/detail',{check:async page=>{
      assert.ok(await page.evaluate('navigation.currentEntry.getState()?.router'));
      assert.equal(await page.evaluate(rules),1);
      await page.evaluate(node('home-link')+'.click()');
      await fixtureReady(page,'full scalar Home',"location.pathname==='/'");
      assert.deepEqual(await page.evaluate(visible),['visit-home']);
      assert.equal(await page.evaluate(rules),1);
    }});
  },180_000);

  for (const mode of modes) {
    test(`covering preserves a retained SVG pane (${mode})`, async()=>{
      await observe('svg',mode,entry,{cold:true,check:async page=>{
        const svg = node('visit-home');
        assert.equal(await page.evaluate(svg+'.namespaceURI'),'http://www.w3.org/2000/svg');
        assert.equal(await page.evaluate(svg+".hasAttribute('inert')"),false,'cold SVG has no literal inert attribute');
        assert.equal(await page.evaluate('getComputedStyle('+svg+').visibility'),'visible','cold SVG keeps its exposure');
      }});
      const back = async page => {
        const svg = node('visit-home');
        await page.evaluate('self.retained='+svg);
        for (const path of ['/detail/a','/']) {
          await page.evaluate(node('back')+'.click()');
          await fixtureReady(page,'SVG Back '+path,`location.pathname===${JSON.stringify(path)}`);
        }
        assert.equal(await page.evaluate(svg+'===self.retained'),true,'same SVG survives Back');
        assert.equal(await page.evaluate(svg+".hasAttribute('inert')"),false,'Back clears SVG inert');
        assert.equal(await page.evaluate('getComputedStyle('+svg+').visibility'),'visible');
      };
      await observe('svg',mode,entry,{check:back});
      const markSvg = html=>once(html,'data-testid="visit-home"','data-testid="visit-home" inert');
      await assertSeed(()=>observe('svg',mode,entry,{check:back,mutate:markSvg}),'Back clears SVG inert');
    },180_000);
  }

  for (const mode of modes) test(`covering awaited author and tab panel paint (${mode})`,async()=>{
    const check = page=>page.evaluate(`(()=>{
      const preview=${node('authored-inert')},panel=${node('panel-other')},style=${publicationStyle};
      return {inert:preview.inert,height:panel.getBoundingClientRect().height,
        styles:{'authored-inert':style(preview,['visibility']),'panel-other':style(panel,['visibility'])}};
    })()`);
    const cold = await observe('awaited',mode,entry,{cold:true,check});
    const active = await observe('awaited',mode,entry,{check});
    const main = baseline[['awaited',mode,entry].join(' ')];
    for (const [phase, actual] of Object.entries({cold,active})) {
      const expected = main[phase];
      const label = mode+' '+phase+' author and panel styles';
      checkBaselineStyles(actual.styles,expected.styles,label);
      assert.equal(actual.inert,expected.inert,phase+' author inert');
      assert.equal(actual.height,expected.height,phase+' panel height');
      const mutate = changeDeclaration('panel-other','background-color','rgb(52, 86, 120)','#654321');
      await assertStyleSeed(async()=>{
        const seeded = await observe('awaited',mode,entry,{cold:phase==='cold',check:async page=>{
          await mutate(page);
          return check(page);
        }});
        sameStyles(seeded.styles,expected.styles,label);
      },label,{element:'panel-other',property:'background-color',expected:'rgb(52, 86, 120)',actual:'rgb(101, 67, 33)'});
    }
    const panelReason = 'awaiting a cold projection of the tab panel itself';
    assert.throws(()=>assert.equal(cold.styles['panel-other'].visibility,main.active.styles['panel-other'].visibility,panelReason),
      error=>error.code==='ERR_ASSERTION' && error.message.startsWith(panelReason));
    assert.deepEqual([cold.inert,cold.styles['authored-inert'].visibility],[true,'visible'],
      'cold authored inert content stays inert and visibly painted');
    assert.deepEqual([active.inert,active.styles['authored-inert'].visibility],[true,'visible'],
      'active authored inert content stays inert and visibly painted');
  },180_000);

  coveringDescendantTests({ test, tab, modes, marker, node, settle, observe });
}
