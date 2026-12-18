import {afterAll,beforeAll,expect,test} from 'bun:test';
import {mkdtempSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
const root=resolve(import.meta.dir,'../..');
let browser,server,temp,data,html,requests=0,sourcePage=true;
function replaceOnce(source,from,to){
  if(source.split(from).length!==2)throw Error(`event seed needs exactly one ${JSON.stringify(from)} hook`);
  return source.replace(from,to);
}
beforeAll(async()=>{
  temp=mkdtempSync(resolve(tmpdir(),'exact-events-'));
  const out=resolve(temp,'cases.json');
  const p=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','events','events_browser_cases'],{cwd:root,env:{...process.env,EXACT_EVENTS_CASES:out},stdout:'inherit',stderr:'inherit'});
  expect(await p.exited).toBe(0);
  data=JSON.parse(readFileSync(out,'utf8'));
  expect(data.accepted_kinds).toBe(12);
  expect(data.awaited_kinds).toEqual(['navigate','submit']);
  const pages = new Map([['/toggle', data.toggle_html], ['/wheel', data.wheel_html]]);
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(req){
    const {pathname} = new URL(req.url);
    if (pages.has(pathname)) return new Response(pages.get(pathname), {headers:{'content-type':'text/html'}});
    if(pathname==='/rows'){requests++;return Response.json([]);}
    return new Response(sourcePage?(expect(html).toContain('https://events.example'),html.replaceAll('https://events.example',server.url.origin)):html,{headers:{'content-type':'text/html'}});
  }});
  browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true});});
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
async function openPage() {
  const {targetId, sessionId} = await browser.page();
  const call = (method, params) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const {result, exceptionDetails} = await call('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
    if (exceptionDetails) throw Error(JSON.stringify(exceptionDetails));
    return result.value;
  };
  return {sessionId, call, evaluate, close: () => browser.cdp.send('Target.closeTarget', {targetId})};
}

async function compare(mutate=s=>s,active=false,retire=false){
  sourcePage=!active;const expectedRequests=active?0:1;html=mutate(active?data.active_html:data.html);requests=0;
  const {sessionId, call, evaluate, close} = await openPage();
  const errors=[];
  const listener=m=>{if(m.sessionId===sessionId&&m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails);};
  browser.cdp.listeners.push(listener);
  const find=id=>`document.querySelector('[data-testid="${id}"]')`;
  const capture=()=>evaluate("document.querySelector('[data-testid=state]').textContent");
  const states=[];
  const keys=async(id,key,code)=>{await evaluate(`${find(id)}.focus()`);for(const type of ['keyDown','keyUp'])await call('Input.dispatchKeyEvent',{type,key,code,windowsVirtualKeyCode:key==='Enter'?13:key==='Escape'?27:9});};
  try{
    await call('Page.enable');await call('Runtime.enable');await call('Page.navigate',{url:server.url.href});
    for(let i=0;i<200&&!(requests===expectedRequests&&await evaluate("!!document.querySelector('[data-testid=focus]')?._eventAttached"));i++)await sleep(10);
    expect(requests).toBe(expectedRequests);
    states.push(await capture());
    await evaluate(`${find('press')}.click()`);states.push(await capture());
    if(!active){await evaluate(`${find('input')}.focus()`);await call('Input.insertText',{text:'typed'});states.push(await capture());}
    await evaluate(`${find('focus')}.focus()`);states.push(await capture());
    await evaluate(`${find('blur')}.focus();${find('blur')}.blur()`);states.push(await capture());
    await keys('key','Enter','Enter');states.push(await capture());
    await keys('keyup','Escape','Escape');states.push(await capture());
    await keys('keycapture','Tab','Tab');states.push(await capture());
    await evaluate(`${find('change')}.focus()`);await call('Input.insertText',{text:'committed'});await evaluate(`${find('change')}.blur()`);states.push(await capture());
    await evaluate(`${find('focusin')}.focus()`);states.push(await capture());
    await evaluate(`${find('focusout')}.focus();${find('focusout')}.blur()`);states.push(await capture());
    if(!active){await evaluate(`new Promise(done=>requestAnimationFrame(()=>{const n=${find('scroll')};n.scrollLeft=30;n.scrollTop=80;for(let i=0;i<3;i++)n.dispatchEvent(new Event('scroll'));requestAnimationFrame(()=>requestAnimationFrame(done));}))`);states.push(await capture());}
    expect(errors).toEqual([]);
    expect(requests).toBe(expectedRequests);
    expect(states).toEqual(active?data.active_states:data.states);
    if(retire){const result=await evaluate(`new Promise(done=>{const state=${find('state')},before=state.textContent;${find('scroll')}.dispatchEvent(new Event('scroll'));document.body.remove();requestAnimationFrame(()=>done({before,after:state.textContent}));})`);expect(result.after).toBe(result.before);}
    return states.length;
  }finally{browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener),1);await close();}
}
test('page listeners and native frames match eleven runner inputs without injected timers',async()=>{
  expect(await compare()).toBe(12);
  console.info('events: 11 accepted kinds, 12 observations, one real source request, no exceptions');
},30000);
test('comparison refuses duplicate frame delivery and a wrong carried key',async()=>{
  const seeds=[
    ['scroll more than once per frame','if(pending)return;',''],
    ['beforeinput cancels typing','n.onbeforeinput=()=>{n._ending=false;};','n.onbeforeinput=()=>n._ending=false;'],
    ['wrong carried value','const p0=e.key;write(4,p0);','const p0="wrong";write(4,p0);'],
  ];
  for(const [name,from,to]of seeds){
    await expect(compare(s=>replaceOnce(s,from,to)),name).rejects.toThrow();
    console.info('events seed refused: '+name);
  }
},60000);
test('seed hooks refuse absent and duplicate anchors',()=>{
  expect(()=>replaceOnce('absent','hook','attached')).toThrow();
  expect(()=>replaceOnce('hook hook','hook','attached')).toThrow();
});

test('scalar activation listeners match the runner and reject a wrong key',async()=>{
  expect(await compare(s=>s,true)).toBe(10);
  const from='value:raw.key},stopPropagation:()=>raw.stopPropagation()};e.stopPropagation();s4=';
  await expect(compare(s=>replaceOnce(s,from,from.replace('raw.key','"wrong"')),true)).rejects.toThrow();
  console.info('events active: 9 inputs, 10 observations, zero requests; wrong key refused');
},30000);

test('queued frame drops after its mount is detached',async()=>{
  expect(await compare(s=>s,false,true)).toBe(12);
  await expect(compare(s=>replaceOnce(s,'r.isConnected&&',''),false,true)).rejects.toThrow();
  console.info('events seed refused: detached mount delivers a queued frame');
},30000);

test('a plain toggle button exposes each pressed state to Chrome', async () => {
  expect(data.toggle_html).toContain('aria-pressed="false"');
  const {call, evaluate, close} = await openPage();
  try {
    await call('Page.navigate', {url:new URL('/toggle', server.url).href});
    await fixtureReady({evaluate}, 'toggle button', "document.readyState === 'complete' && !!document.querySelector('button')");
    for (const [presses, expected] of ['false', 'true', 'false'].entries()) {
      if (presses) await evaluate("document.querySelector('button').click()");
      expect(await evaluate("document.querySelector('button').ariaPressed")).toBe(expected);
      const {nodes} = await call('Accessibility.getFullAXTree');
      const button = nodes.find(n => n.role?.value === 'button' && n.name?.value === 'Mute');
      expect(button?.properties.find(p => p.name === 'pressed')?.value.value).toBe(expected);
    }
  } finally {
    await close();
  }
}, 30000);

test('wheel actions preserve units and cancel only handled zooms', async () => {
  const {call, evaluate, close} = await openPage();
  try {
    await call('Page.navigate', {url:new URL('/wheel', server.url).href});
    const point = await evaluate(`new Promise(resolve => {
      function ready() {
        const track = document.querySelector('[data-testid=track]');
        if (!track || document.readyState !== 'complete') return requestAnimationFrame(ready);
        const box = track.getBoundingClientRect();
        resolve({x: box.left + 32, y: box.top + 17});
      }
      ready();
    })`);
    const send = async options => evaluate(`(() => {
      const event = new WheelEvent('wheel', {bubbles:true, cancelable:true, clientX:${point.x},
        clientY:${point.y}, deltaX:-0.5, deltaY:1.25, ...${JSON.stringify(options)}});
      document.querySelector('[data-testid=label]').dispatchEvent(event);
      return [event.defaultPrevented, document.querySelector('[data-testid=sample]').textContent,
        document.querySelector('[data-testid=zoom]').textContent];
    })()`);
    expect(await send({deltaMode:1, shiftKey:true, altKey:true})).toEqual(
      [false, '32 17 -0.5 1.25 1 true false true false', '0 1']);
    expect(await send({deltaMode:2, ctrlKey:true})).toEqual(
      [true, '32 17 -0.5 1.25 2 false true false false', '-32 2']);
    expect(await send({deltaMode:0, metaKey:true})).toEqual(
      [true, '32 17 -0.5 1.25 0 false false false true', '-96 4']);
    // A refused turn rolls back its zoom and its request to consume the event.
    expect(await send({deltaY:0, ctrlKey:true})).toEqual(
      [false, '32 17 -0.5 1.25 0 false false false true', '-96 4']);
    const scale = await evaluate('visualViewport.scale');
    await evaluate(`window.handledWheel = new Promise(resolve => {
      document.querySelector('[data-testid=track]').addEventListener('wheel',
        event => resolve([event.isTrusted, event.defaultPrevented]), {once:true});
    }); void 0`);
    await call('Input.dispatchMouseEvent', {type:'mouseWheel', ...point, modifiers:2, deltaX:0, deltaY:-60});
    expect(await evaluate('handledWheel')).toEqual([true, true]);
    expect(await evaluate("[scrollY, visualViewport.scale, document.querySelector('[data-testid=zoom]').textContent]"))
      .toEqual([0, scale, '-224 8']);
    await call('Input.dispatchMouseEvent', {type:'mouseWheel', ...point, deltaX:0, deltaY:60});
    await evaluate('new Promise(done => { function moved(){if(scrollY>0)done();else requestAnimationFrame(moved)}moved() })');
    expect(await evaluate("document.querySelector('[data-testid=zoom]').textContent")).toBe('-224 8');
  } finally {
    await close();
  }
}, 15000);
