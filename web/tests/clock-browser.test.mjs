import {test,expect} from 'bun:test';
import {mkdtempSync,readFileSync,rmSync,mkdirSync,writeFileSync,copyFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser,suiteBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady,webPublisher} from './support/browser.mjs';
const root=resolve(import.meta.dir,'../..');

async function command(args){const p=Bun.spawn(args,{cwd:root,stdout:'pipe',stderr:'inherit'}),out=await new Response(p.stdout).text();expect(await p.exited,out).toBe(0);return out;}
const injected=`addEventListener('error', e => { self.clockError ??= e.error; });
let now=0,serial=0;const queue=new Map(),stale=[];globalThis.exactClock={now:()=>now,set:(f,delay)=>{const id=++serial;queue.set(id,{f,at:now+delay});return id;},clear:id=>{if(queue.has(id))stale.push(queue.get(id));queue.delete(id);}};globalThis.advance=at=>{for(;;){const next=[...queue].filter(([,x])=>x.at<=at).sort((a,b)=>a[1].at-b[1].at||a[0]-b[0])[0];if(!next)break;now=next[1].at;queue.delete(next[0]);next[1].f();}now=at;};globalThis.staleFire=()=>{for(const x of stale.splice(0))x.f();};const nativeFetch=fetch;globalThis.barrier=()=>nativeFetch('/barrier');globalThis.fetch=(url,options)=>nativeFetch('/record/'+new URL(url).pathname.split('/').at(-1),options);`;

for(const tabs of [false,true])test(`clock ${tabs?'tabs visit':'single root'} browser deadlines match the runner and refuse behavioral seeds`,async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-clock-'));let browser,server;
  try {
    let app='apps/web-fixture/clock';
    if(tabs){app=resolve(dir,'app');mkdirSync(app);writeFileSync(resolve(app,'app.contract'),readFileSync(resolve(root,'web/tests/clock-tabs.contract')));copyFileSync(resolve(root,'apps/web-fixture/clock/app.json'),resolve(app,'app.json'));}
    await command(['cargo','run','-q','-p','exact-cli','--bin','exact','--','--static-web','build',app,'--out',resolve(dir,'site'),'--json']);
    const original=readFileSync(resolve(dir,'site/index.html'),'utf8');let html=original,requests=[];
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(req){const path=new URL(req.url).pathname;if(path.startsWith('/record/')){requests.push({at:null,text:decodeURIComponent(path.slice(8))});return Response.json(tabs?{title:''}:[]);}return new Response(html,{headers:{'content-type':'text/html'}});}});
    browser=await cdpBrowser();
    async function compare(mutate=s=>s,retirement='route'){html=mutate(original);requests=[];const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId);
      const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression:'if(self.clockError) throw self.clockError; '+expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
      const snapshots=[];const capture=async()=>{await evaluate("barrier()");snapshots.push(requests.map(r=>r.text));};
      try{await call('Page.enable');await call('Page.addScriptToEvaluateOnNewDocument',{source:injected});await call('Page.navigate',{url:server.url.href});
        if(tabs){await fixtureReady({evaluate}, 'clock tabs entry', "!!document.querySelector('[data-testid=enter]')?.onclick");expect(await evaluate('queue.size')).toBe(0);await evaluate("document.querySelector('[data-testid=enter]').click()");}
        await fixtureReady({evaluate}, "clock", "!!document.querySelector('[data-testid=search]')?.oninput");
        expect(await evaluate("document.querySelector('[data-testid=literal]').textContent")).toBe('const session= prepared=view(); hidden=true;');
        await evaluate("document.querySelector('[data-testid=search]').focus()");
        const type=async text=>{await call('Input.insertText',{text});expect(await evaluate('queue.size')).toBe(1);};
        await type('a');await evaluate('advance(50)');await type('b');await evaluate('advance(100)');await type('c');await evaluate('advance(399)');await capture();
        await evaluate('advance(400)');await capture();
        await evaluate('advance(500)');await type('d');await evaluate('advance(700)');await type('e');await evaluate('advance(800);staleFire()');await capture();
        await evaluate('advance(1000)');await capture();
        await evaluate('advance(1100)');await type('f');await evaluate((retirement==='route'?"document.querySelector('[data-testid=leave]').click();":retirement==='page'?"dispatchEvent(new PageTransitionEvent('pagehide'));":"document.body.remove();")+"advance(100000);staleFire()");await capture();
        expect(snapshots).toEqual([[],['abc'],['abc'],['abc','abcde'],['abc','abcde']]);
        return snapshots;
      }finally{await browser.cdp.send('Target.closeTarget',{targetId});}
    }
    const actual=await compare();
    await compare(s=>s,'page');await compare(s=>s,'mount');
    const trace=await command(['cargo','test','-q','-p','exact-static-web','--test','clock',tabs?'clock_tabs_runner_trace':'clock_runner_trace','--','--nocapture']);
    expect(actual).toEqual(JSON.parse(/CLOCK_TRACE=(.*)/.exec(trace)[1]));
    const seeds=[
      ['fires every keystroke',s=>s.replace('n+t.d','n')],
      ['fires after retirement',s=>s.replace('if(k!==t.k)', 'if(k!==null&&k!==t.k)')],
      ['never cancels on rearm',s=>s.replace('c.clear(h);','')],
      ['admits without helper',s=>s.replace(/const T=[\s\S]*?const session=/,'const session='), 'route', /ReferenceError/],
      ['detached owner',s=>s.replace('if(s!==z||hidden||!r.isConnected)', 'if(s!==z||hidden)'), 'mount'],
    ];
    for(const [name,mutate,retirement,error] of seeds){
      expect(mutate(original),name+' must mutate emitted code').not.toBe(original);
      const failure=expect(compare(mutate,retirement),name).rejects;
      if(error) await failure.toThrow(error);
      else await failure.toThrow();
      console.info('clock seed refused: '+name);
    }
    console.info(`clock ${tabs?'tabs visit':'single root'} web/runner: `+JSON.stringify(actual));
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

// Real time, no injected clock: the default clock is the page's own setTimeout and clearTimeout. The
// instrument counts setTimeout calls with `this` passed through (so a mis-bound call still throws),
// stamps each input, intercepts the source's requests, and pauses on every exception, caught or not,
// so a turn the runtime refuses is seen as well as one that escapes.
const instrument=`const native=setTimeout;globalThis.timers=0;globalThis.setTimeout=function(...a){timers++;return native.apply(this,a);};addEventListener('input',()=>globalThis.typed=performance.now(),true);`;
const throwingSet=`globalThis.exactClock={now:()=>performance.now(),set(){throw Error('seeded set failure');},clear(){}};`;
const sleep=ms=>new Promise(r=>setTimeout(r,ms));

test('clock on real time: no turn throws, one request after its delay, a closed gate stays still',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-clock-real-'));let browser,server,html;
  try {
    const fixture=resolve(root,'apps/web-fixture/clock'),source=readFileSync(resolve(fixture,'app.contract'),'utf8');
    async function build(name,edit=s=>s){const app=resolve(dir,name);mkdirSync(app);writeFileSync(resolve(app,'app.json'),readFileSync(resolve(fixture,'app.json')));const text=edit(source);expect(text===source,name).toBe(name==='debounce');writeFileSync(resolve(app,'app.contract'),text);
      await command(['cargo','run','-q','-p','exact-cli','--bin','exact','--','--static-web','build',app,'--out',resolve(app,'site'),'--json']);return readFileSync(resolve(app,'site/index.html'),'utf8');}
    const pages={
      debounce:await build('debounce'),
      // The resource reads at mount and the timer's gate stays closed.
      closed:await build('closed',s=>s.replace('when query != ""','when query == ""')),
      // The resource reads at mount and the timer arms at mount, in one turn.
      armed:await build('armed',s=>s.replace('when query != ""','when query == ""').replace('state draft = ""','state draft = "x"')),
    };
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
    browser=await cdpBrowser();
    async function open(page,inject=''){html=page;const {targetId,sessionId}=await browser.page(),call=(m,p)=>browser.cdp.send(m,p,sessionId),requests=[],exceptions=[];
      const listener=m=>{if(m.sessionId!==sessionId)return;
        if(m.method==='Runtime.exceptionThrown')exceptions.push(m.params.exceptionDetails.exception?.description??m.params.exceptionDetails.text);
        else if(m.method==='Debugger.paused'){exceptions.push(m.params.data?.description??m.params.reason);call('Debugger.resume').catch(()=>{});}
        else if(m.method==='Fetch.requestPaused'){requests.push(decodeURIComponent(new URL(m.params.request.url).pathname.split('/').at(-1)));
          call('Fetch.fulfillRequest',{requestId:m.params.requestId,responseCode:200,responseHeaders:[{name:'content-type',value:'application/json'},{name:'access-control-allow-origin',value:'*'}],body:btoa('[]')}).catch(()=>{});}};
      browser.cdp.listeners.push(listener);
      const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
      const close=async()=>{browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener),1);await browser.cdp.send('Target.closeTarget',{targetId});};
      try{await call('Page.enable');await call('Runtime.enable');await call('Debugger.enable');await call('Debugger.setPauseOnExceptions',{state:'all'});
        await call('Fetch.enable',{patterns:[{urlPattern:'https://clock.example/*'}]});
        await call('Page.addScriptToEvaluateOnNewDocument',{source:instrument+inject});await call('Page.navigate',{url:server.url.href});
        await fixtureReady({evaluate}, "real clock", "!!document.querySelector('[data-testid=search]')?.oninput");
      }catch(error){await close();throw error;}
      return {call,evaluate,requests,exceptions,close};}
    const summary=p=>`${p.requests.length} requests, ${p.exceptions.length} exceptions${p.exceptions.length?' (first: '+String(p.exceptions[0]).split('\n')[0]+')':''}`;

    // Each leg returns every way it failed, so one run reports them all.
    const want=(failures,label,actual,expected)=>{if(JSON.stringify(actual)!==JSON.stringify(expected))failures.push(`${label}: ${JSON.stringify(actual)}, expected ${JSON.stringify(expected)}`);};
    // The debounced request leaves once, after its real 300 ms, and not before.
    async function debounce(page){const p=await open(page),f=[];
      try{await sleep(100);want(f,'mount',summary(p),'0 requests, 0 exceptions');
        await p.evaluate("document.querySelector('[data-testid=search]').focus()");
        for(const text of 'abc'){await p.call('Input.insertText',{text});await sleep(50);}
        await sleep(150);want(f,'before the delay',p.requests,[]);
        for(let n=0;n<200&&!p.requests.length;n++)await sleep(10);await sleep(300);
        want(f,'after the delay',summary(p),'1 requests, 0 exceptions');want(f,'request',p.requests.slice(0,3),['abc']);
        const [starts,typed]=await p.evaluate("[performance.getEntriesByType('resource').filter(e=>e.name.startsWith('https://clock.example/')).map(e=>e.startTime),typed]");
        want(f,'request after its 300 ms delay',starts.length===1&&starts[0]-typed>=299,true);
        await p.evaluate("document.querySelector('[data-testid=leave]').click()");const timers=await p.evaluate('timers');await sleep(300);
        want(f,'after leaving',summary(p),'1 requests, 0 exceptions');want(f,'timers after leaving',await p.evaluate('timers')-timers,0);
        return f;
      }finally{await p.close();}}
    // A page whose timer's gate is closed reads once at mount and then nothing, over 600 ms.
    async function closed(page){const p=await open(page),f=[];
      try{await sleep(600);want(f,'closed gate over 600 ms',summary(p),'1 requests, 0 exceptions');want(f,'timers scheduled',await p.evaluate('timers'),0);return f;}finally{await p.close();}}
    // A clock whose set throws refuses the turn that armed it once, before any request leaves.
    async function refused(page){const p=await open(page,throwingSet),f=[];
      try{await sleep(600);want(f,'set throws, over 600 ms',summary(p),'0 requests, 1 exceptions (first: Error: seeded set failure)');return f;}finally{await p.close();}}

    const failures=[];
    for(const [leg,page]of [[debounce,pages.debounce],[closed,pages.closed],[refused,pages.armed]])failures.push(...(await leg(page)).map(x=>leg.name+': '+x));
    expect(failures.join('\n')).toBe('');
    const seeds=[
      ['unbound default clock',s=>s.replace(/set:[^}]*\}/,'set:setTimeout,clear:clearTimeout}'),[[debounce,pages.debounce],[closed,pages.closed]]],
      ['request before the timer arms',s=>s.replace('tick(timing);release();','release();tick(timing);'),[[refused,pages.armed]]],
    ];
    for(const [name,mutate,legs]of seeds)for(const [leg,page]of legs){expect(mutate(page),name+' must mutate emitted code').not.toBe(page);
      const refusal=await leg(mutate(page));expect(refusal.length,`${name} must be refused by ${leg.name}`).toBeGreaterThan(0);
      console.info(`clock real seed refused: ${name} (${leg.name}): ${refusal.join('; ')}`);}
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('clock chunks delays around signed 32-bit timer max (2147483647 ms) on real browser timers',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-clock-long-'));let browser,server,html;
  try {
    const appJson=readFileSync(resolve(root,'apps/web-fixture/clock/app.json'));
    const buildLong=async (name,delayMs)=>{
      const app=resolve(dir,name);mkdirSync(app);writeFileSync(resolve(app,'app.json'),appJson);
      writeFileSync(resolve(app,'app.contract'),`component App\n  state n = 0\n  action inc\n    n = n + 1\n  task later when n == 0\n    after(${delayMs}, inc)\n  view\n    text \`counter-\${n}\` testId="out"\n`);
      await command(['cargo','run','-q','-p','exact-cli','--bin','exact','--','--static-web','build',app,'--out',resolve(app,'site'),'--json']);
      return readFileSync(resolve(app,'site/index.html'),'utf8');
    };
    const pages={
      below:await buildLong('below',2147483647),
      above:await buildLong('above',2147483648),
      month:await buildLong('month',2592000000),
    };
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
    browser=await cdpBrowser();
    for(const [label,pageHtml] of Object.entries(pages)){
      html=pageHtml;
      const {targetId,sessionId}=await browser.page(),call=(m,p)=>browser.cdp.send(m,p,sessionId);
      const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
      try{
        await call('Page.enable');
        await call('Page.navigate',{url:server.url.href});
        await fixtureReady({evaluate},`long clock ${label}`,"!!document.querySelector('[data-testid=out]')");
        await sleep(200);
        expect(await evaluate("document.querySelector('[data-testid=out]').textContent"),label).toBe('counter-0');
      }finally{await browser.cdp.send('Target.closeTarget',{targetId});}
    }
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('a frame task fires once per visible frame and releases its callback when retired', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-frame-task-'));
  let browser, server;
  try {
    copyFileSync(resolve(root, 'apps/web-fixture/clock/app.json'), resolve(dir, 'app.json'));
    copyFileSync(resolve(root, 'web/tests/clock-frame.contract'), resolve(dir, 'app.contract'));
    await command(['cargo', 'run', '-q', '-p', 'exact-cli', '--bin', 'exact', '--', '--static-web',
      'build', dir, '--out', resolve(dir, 'site'), '--json']);
    const html = readFileSync(resolve(dir, 'site/index.html'), 'utf8');
    server = Bun.serve({ hostname: '127.0.0.1', port: 0,
      fetch: () => new Response(html, { headers: { 'content-type': 'text/html' } }) });
    browser = await cdpBrowser();
    const { sessionId } = await browser.page();
    const call = (method, params) => browser.cdp.send(method, params, sessionId);
    const evaluate = async expression => {
      const reply = await call('Runtime.evaluate', { expression, returnByValue: true });
      if (reply.exceptionDetails) throw Error(JSON.stringify(reply.exceptionDetails));
      return reply.result.value;
    };
    await call('Page.enable');
    await call('Page.addScriptToEvaluateOnNewDocument', { source: `
      let at = 50, serial = 0, asleep = false;
      const frames = new Map(), cancelled = [];
      globalThis.exactClock = { now: () => at, clear: clearTimeout.bind(), set: setTimeout.bind() };
      globalThis.requestAnimationFrame = f => { frames.set(++serial, f); return serial; };
      globalThis.cancelAnimationFrame = id => { if (frames.has(id)) cancelled.push(frames.get(id)); frames.delete(id); };
      Object.defineProperty(document, 'hidden', { get: () => asleep });
      globalThis.visible = value => { asleep = !value; document.dispatchEvent(new Event('visibilitychange')); };
      globalThis.present = time => { at = time; const callbacks = [...frames.values()]; frames.clear(); for (const f of callbacks) f(at); };
      globalThis.late = () => { for (const f of cancelled.splice(0)) f(at); };
      globalThis.result = () => ['frames', 'time'].map(id => Number(document.querySelector('[data-testid='+id+']').textContent)).concat(frames.size);
      globalThis.toggle = () => document.querySelector('[data-testid=toggle]').click();
    ` });
    await call('Page.navigate', { url: server.url.href });
    await fixtureReady({ evaluate }, 'frame task', 'typeof result==="function" && !!document.querySelector("[data-testid=toggle]")?.onclick');
    expect(await evaluate('result()')).toEqual([0, 0, 1]);
    expect(await evaluate('present(66); result()')).toEqual([1, 16, 1]);
    expect(await evaluate('visible(false); present(8000); late(); result()')).toEqual([1, 16, 0]);
    expect(await evaluate('visible(true); present(9000); result()')).toEqual([2, 8950, 1]);
    expect(await evaluate('toggle(); late(); result()')).toEqual([2, 8950, 0]);
    expect(await evaluate('toggle(); present(9016); result()')).toEqual([3, 8966, 1]);
    expect(await evaluate('dispatchEvent(new PageTransitionEvent("pagehide")); late(); visible(true); result()')).toEqual([3, 8966, 0]);
  } finally {
    if (browser) await browser.close();
    server?.stop(true);
    rmSync(dir, { recursive: true, force: true });
  }
}, 180000);

async function withClockPage(fixture, options, check) {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-wall-clock-'));
  let browser, server, site;
  try {
    copyFileSync(resolve(root, 'apps/hello/app.json'), resolve(app, 'app.json'));
    copyFileSync(resolve(root, 'web/tests/fixtures', fixture), resolve(app, 'app.contract'));
    server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(site, path === '/' ? 'index.html' : path.slice(1))));
    }});
    browser = await suiteBrowser();
    for (const development of [false, true]) {
      site = resolve(app, development ? 'development' : 'release');
      await command([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site,
        ...(development ? ['--dev'] : [])]);
      const context = await browser.newContext(options);
      try {
        await check(await context.newPage(), server.url.href, site);
      } finally { await context.close(); }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(app, {recursive: true, force: true});
  }
}

test('the document samples wall time and viewport on the same session clock', async () => {
  await withClockPage('wall-clock.contract', {
    locale: 'fr-CA', timezoneId: 'America/New_York', colorScheme: 'dark', viewport: {width: 700, height: 500},
  }, async (page, url) => {
    const start = Date.UTC(2026, 2, 8, 6, 59);
    await page.clock.install({time: new Date(start)});
    await page.clock.pauseAt(new Date(start + 2000));
    await page.goto(url);
    const value = async id => Number(await page.getByTestId(id).textContent());
    await page.waitForFunction(() => document.querySelector('[data-testid="width"]')?.textContent === '700');
    expect(await page.getByTestId('scheme').textContent()).toBe('dark');
    await page.emulateMedia({colorScheme: 'light'});
    await page.clock.runFor(32);
    expect(await page.getByTestId('scheme').textContent()).toBe('light');
    const epoch = await value('epoch');
    expect(epoch).toBe(start + 2000);
    expect(await value('also')).toBe(epoch);
    expect(await value('offset')).toBe(-300);
    expect(await page.getByTestId('locale').textContent()).toBe('fr-CA');
    expect(await page.getByTestId('format').textContent()).toBe(await page.evaluate(() => Intl.DateTimeFormat().resolvedOptions().locale));
    expect(await page.getByTestId('zone').textContent()).toBe('America/New_York');
    expect(await page.getByTestId('resolved').textContent()).toBe('');
    const seed = await value('seed');
    expect(seed >>> 0).toBe(seed);
    const click = name => page.getByRole('button', {name, exact:true}).dispatchEvent('click');
    await page.clock.fastForward(61000);
    expect(await value('offset')).toBe(-240);
    await click('Refresh');
    await click('Sample');
    expect(await value('elapsed')).toBe(61032);
    expect(await value('epoch')).toBe(epoch);
    expect(await value('offset')).toBe(-240);
    expect(await value('seed')).toBe(seed);
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide')));
    await page.clock.setSystemTime(new Date(Date.UTC(2026, 11, 1)));
    await page.emulateMedia({colorScheme: 'dark'});
    await page.evaluate(() => dispatchEvent(new Event('focus')));
    await page.clock.fastForward(120000);
    expect(await value('epoch')).toBe(epoch);
    expect(await value('offset')).toBe(-240);
    expect(await page.getByTestId('scheme').textContent()).toBe('light');
  });
}, 30000);

test('an ordinary action without timers samples elapsed time once per turn', async () => {
  await withClockPage('action-clock.contract', {}, async (page, url, site) => {
    await page.addInitScript(() => { globalThis.exactClock = {now: () => 100}; });
    await page.goto(url);
    const sample = page.getByRole('button', {name: 'Sample'});
    await page.waitForFunction(() => !!document.querySelector('button')?.onclick);
    await page.evaluate(() => {
      let tick = 150;
      globalThis.exactClock.now = () => tick++;
    });
    for (const elapsed of [50, 51]) {
      await sample.dispatchEvent('click');
      expect(await page.getByTestId('first').textContent()).toBe(String(elapsed));
      expect(await page.getByTestId('second').textContent()).toBe(String(elapsed));
    }
    expect(readFileSync(resolve(site, 'index.html'), 'utf8')).not.toContain('function wallFacts');
  });
}, 30000);
