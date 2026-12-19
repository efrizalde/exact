import {test, expect} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser, suiteBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
import {countDoors, seedChunk} from './route-loading/literal-browser.mjs';

const root=resolve(import.meta.dir,'../..');
function dataSources(site){return JSON.parse(readFileSync(resolve(site,'reading.json'),'utf8')).files.filter(f=>/\.(html|js)$/.test(f.file)).map(f=>readFileSync(resolve(site,f.file),'utf8')).join('\n');}
test('finite CSS alternatives follow runner states and row frames in Chrome',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-styles-'));
  let browser,server,html;
  try {
    const path=resolve(dir,'styles.json');
    const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root','root_style_choices','--','--nocapture'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_STYLES:path},stdout:'pipe',stderr:'inherit'});
    const output=await new Response(child.stdout).text();
    expect(await child.exited,output).toBe(0);
    const data=JSON.parse(readFileSync(path,'utf8'));
    expect(data.states.length).toBe(3);
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
    browser=await cdpBrowser();
    async function compare(mutate=s=>s){
      html=mutate(data.html);
      const {targetId,sessionId}=await browser.page();
      const call=(m,p)=>browser.cdp.send(m,p,sessionId);
      const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
      try {
        await call('Page.enable');await call('Page.navigate',{url:server.url.href});
        await fixtureReady({evaluate},'style choices',"!!document.querySelector('[data-testid=next]')?.onclick");
        for(const [step,state] of data.states.entries()){
          const actual=await evaluate(`Object.fromEntries(${JSON.stringify(Object.keys(state))}.map(id=>{const e=document.querySelector('[data-testid="'+id+'"]'),s=getComputedStyle(e);const c=s.color.match(/[0-9.]+/g).slice(0,3).map(Number);return [id,{color:'#'+c.map(x=>x.toString(16).padStart(2,'0')).join('')+'ff',width:e.style.width}]}))`);
          const effects = await evaluate(`(() => {const s=getComputedStyle(document.querySelector('[data-testid=effects]'));return [s.rotate,s.filter]})()`);
          expect(effects).toEqual([['none','none'],['y 30deg','contrast(1.5) blur(2px)'],['0deg','none']][step]);
          for(const [id,s] of Object.entries(state)){
            expect(actual[id].color,id+' color').toBe(s.color);
            expect(actual[id].width,id+' width').toBe(s.width==='Auto'?'':Number(/Points\((.*)\)/.exec(s.width)[1])+'px');
          }
          await evaluate("document.querySelector('[data-testid=next]').click()");
        }
      } finally {await browser.cdp.send('Target.closeTarget',{targetId});}
    }
    await compare();
    for(const [name,from,to]of [
      ['wrong alternative','color:unset;','color:#ff0000ff;'],
      ['wrong row frame','(v===0)?"color:','(v!==0)?"color:'],
      ['missing CSS unit','width:40px;','width:40;'],
    ]){
      const mutate=s=>s.replace(from,to);
      expect(mutate(data.html),name+' applies').not.toBe(data.html);
      await expect(compare(mutate),name+' is refused').rejects.toThrow();
      console.info('style choice seed refused: '+name);
    }
    console.info('style choices: 3 runner states, 9 node comparisons; no helper bytes');
  } finally {await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('root font commands resize rem lengths on accepted turns', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-root-font-'));
  let browser, server;
  try {
    const fixture = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'root', 'root_font_command_publishes_only'], {
      cwd: root, env: {...process.env, EXACT_ROOT_FONT_SITE: dir}, stdout: 'inherit', stderr: 'inherit',
    });
    expect(await fixture.exited).toBe(0);
    browser = await suiteBrowser();
    for (const mode of ['dev', 'release']) {
      let html = readFileSync(resolve(dir, mode, 'index.html'), 'utf8');
      server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: () => new Response(html, {headers: {'content-type': 'text/html'}})});
      const page = await browser.newPage();
      try {
        await page.goto(server.url.href);
        const sample = page.getByTestId('sample');
        const width = () => sample.evaluate(node => node.getBoundingClientRect().width);
        const settings = await page.context().newCDPSession(page);
        const setDefault = standard => settings.send('Page.setFontSizes', {fontSizes: {standard}});
        await setDefault(20);
        expect(await width()).toBe(40);
        await page.getByRole('button', {name: 'Relative'}).click();
        expect(await width()).toBe(54);
        await setDefault(24);
        expect(Math.abs(await width() - 64.8)).toBeLessThan(1 / 32);
        for (const [label, expected] of [['Fixed', 42], ['Refuse', 42], ['Invalid', 42], ['Reset', 48]]) {
          await page.getByRole('button', {name: label, exact: true}).click();
          expect(Math.abs(await width() - expected), label).toBeLessThan(1 / 32);
        }
        expect(await sample.textContent()).toBe('0');
        if (mode === 'release') {
          const queued = 'browserCommands.push([setRootFontSize,30]);';
          expect(html.split(queued)).toHaveLength(2);
          html = html.replace(queued, 'setRootFontSize(30);');
          await page.reload();
          await page.getByRole('button', {name: 'Refuse'}).click();
          expect(await width()).toBe(60);
          expect(await sample.textContent()).toBe('0');
        }
      } finally {
        await page.close();
        server.stop(true);
      }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(dir, {recursive: true, force: true});
  }
}, 120000);

test('document head follows runner depth, order, navigation and removal in Chrome',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-head-'));
  let browser,server,data,embedding=false,mutate=s=>s;
  try{
    const path=resolve(dir,'heads.json');
    const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root','root_document_head_cases','--','--nocapture'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_HEAD:path},stdout:'inherit',stderr:'inherit'});
    expect(await child.exited).toBe(0);data=JSON.parse(readFileSync(path,'utf8'));
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:req=>new Response(mutate((embedding?'<title>Host</title><meta name="description" content="Host description"><body><main id="embed">'+data.embedded+'</main>':data.pages[new URL(req.url).pathname]??data.pages['/missing'])),{headers:{'content-type':'text/html'}})});
    browser=await cdpBrowser();
    async function page(run){
      const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId);
      const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
      try{await call('Page.enable');await run({call,evaluate});}finally{await browser.cdp.send('Target.closeTarget',{targetId});}
    }
    async function compare(change=s=>s){
      mutate=change;
      await page(async p=>{
        await p.call('Page.navigate',{url:server.url.href});
        await fixtureReady(p,'document head',"!!document.querySelector('[data-route-navigate]')?._navigateRun");
        await p.evaluate("self.headDocument='retained'");
        for(const [i,f]of data.frames.entries()){
          if(i){if(f.press)await p.evaluate("document.querySelector('[data-testid=change]').click()");else await p.evaluate(`navigation.navigate(${JSON.stringify(f.url)});true`);}
          await fixtureReady(p,'head movement',`location.pathname===${JSON.stringify(f.url)}`);
          await p.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');
          expect(await p.evaluate('self.headDocument'),'same document').toBe('retained');
          const actual=await p.evaluate(`({title:document.title,description:document.head.querySelector('meta[name="description"]')?.content??null})`);
          expect(actual).toEqual({title:f.title??'Hello',description:f.description});
        }
      });
    }
    expect(data.frames.length).toBe(6);
    await compare();
    for(const [name,from,to]of [
      ['head depth','d>=best[k][0]','d<=best[k][0]'],
      ['head removal','else m?.remove();','else void 0;'],
      ['head update','best.title?.[1]??headDefault','headDefault'],
    ]){
      const seed=s=>s.replace(from,to);expect(seed(data.pages['/']),name+' applies exactly once').not.toBe(data.pages['/']);
      await expect(compare(seed),name+' is refused').rejects.toThrow();console.info('head seed refused: '+name);
    }
    mutate=s=>s;
    for(const [url,expected]of [['/','Home & room'],['/detail','Deep <title>'],['/empty','Hello'],['/missing','Missing']])await page(async p=>{
      await p.call('Emulation.setScriptExecutionDisabled',{value:true});await p.call('Page.navigate',{url:new URL(url,server.url).href});
      await fixtureReady(p,'cold head',`document.title===${JSON.stringify(expected)}`);
      expect(await p.evaluate('document.title')).toBe(expected);
    });
    embedding=true;
    await page(async p=>{
      await p.call('Page.navigate',{url:server.url.href});
      await fixtureReady(p,'embedded head',"!!document.querySelector('[data-route-navigate]')?._navigateRun");
      await p.evaluate("document.querySelector('[data-testid=change]').click()");
      expect(await p.evaluate('document.title')).toBe('Host');
      expect(await p.evaluate('document.head.querySelector(\'meta[name="description"]\').content')).toBe('Host description');
    });
    console.info('head: 6 runner checkpoints, 4 cold documents; embedded mounts own no head');
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('constant Markdown rows match the existing browser reader without a parser in the page',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-markup-'));let browser,server,data,html;
  try{
    const path=resolve(dir,'markup.json');
    const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root-markup','--','--nocapture'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_MARKUP:path},stdout:'inherit',stderr:'inherit'});
    expect(await child.exited).toBe(0);data=JSON.parse(readFileSync(path,'utf8'));
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:req=>{
      const path=new URL(req.url).pathname;
      if(path==='/reference.js'||path==='/urls.js')return new Response(Bun.file(resolve(root,'web/tests/fixtures',path==='/reference.js'?'reference-markup.js':'urls.js')),{headers:{'content-type':'text/javascript'}});
      return new Response(html,{headers:{'content-type':'text/html'}});
    }});browser=await cdpBrowser();
    async function compare(source){
      html=source;const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId);
      const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
      try{
        await call('Page.enable');await call('Page.navigate',{url:server.url.href});await fixtureReady({evaluate},'constant markup',"document.readyState==='complete'&&!!document.querySelector('[data-testid=markup] span')");
        return await evaluate(`(async()=>{
          const actual=document.querySelector('[data-testid=markup]'),ref=document.createElement('div');ref.id='reference';ref.style.cssText=actual.style.cssText;actual.style.width=ref.style.width='400px';actual.after(ref);
          const {renderMarkup}=await import('/reference.js');renderMarkup(ref,JSON.stringify(${JSON.stringify(data.pieces)}));
          const read=e=>{const origin=e.getBoundingClientRect(),nodes=[],walker=document.createTreeWalker(e,NodeFilter.SHOW_TEXT);let n;while(n=walker.nextNode()){const s=getComputedStyle(n.parentElement),range=document.createRange();range.selectNode(n);const b=range.getBoundingClientRect();nodes.push([n.textContent,s.fontSize,s.fontWeight,s.fontStyle,s.fontFamily,s.textDecorationLine,s.opacity,...[b.x-origin.x,b.y-origin.y,b.width,b.height].map(n=>Math.round(n*10)/10)]);}return [nodes,e.querySelectorAll('br').length,[...e.querySelectorAll('a')].map(a=>[a.getAttribute('href'),a.target,a.rel])];};return [read(actual),read(ref)];})()`);
      }finally{await browser.cdp.send('Target.closeTarget',{targetId});}
    }
    expect(data.pieces.length).toBeGreaterThanOrEqual(12);
    for(const mode of ['static','live']){
      const pair=await compare(data[mode]);expect(pair[0],mode).toEqual(pair[1]);
      for(const [name,mutate]of [
        ['mono',s=>s.replaceAll('font-family:ui-monospace,monospace;','font-family:serif;')],
        ['line break',s=>s.replace(/<br[^>]*>/g,'').replaceAll('tag:"br"','tag:"wbr"')],
        ['escaped text',s=>s.replaceAll('&lt;safe&gt;','WRONG').replaceAll('\\u003csafe>','WRONG')],
      ]){
        const seeded=mutate(data[mode]);expect(seeded,name+' applies').not.toBe(data[mode]);const pair=await compare(seeded);expect(pair[0],name+' is refused').not.toEqual(pair[1]);
      }
    }
    console.info('markup: static and live rows match the shared parser and browser reader; zero helper bytes');
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('repeating timers follow runner deadline order, rekeying and retirement on virtual and real clocks',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-repeat-'));let browser,server,data,html;
  const virtual=`let now=0,serial=0;const queue=new Map(),stale=[];self.exactClock={now:()=>now,set:(f,d)=>{const id=++serial;queue.set(id,{f,at:now+d});return id},clear:id=>{if(queue.has(id))stale.push(queue.get(id));queue.delete(id)}};self.advance=at=>{let n=0;for(;;){if(n++>1000)throw Error('deadline loop');const next=[...queue].filter(([,x])=>x.at<=at).sort((a,b)=>a[1].at-b[1].at||a[0]-b[0])[0];if(!next)break;now=next[1].at;queue.delete(next[0]);next[1].f()}now=at};self.staleFire=()=>{for(const t of stale.splice(0))t.f()};`;
  try{
    const path=resolve(dir,'repeat.json');const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root-repeat','--','--nocapture'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_REPEAT:path},stdout:'inherit',stderr:'inherit'});
    expect(await child.exited).toBe(0);data=JSON.parse(readFileSync(path,'utf8'));server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});browser=await cdpBrowser();
    async function page(injected,run){const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId),evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};try{await call('Page.enable');if(injected)await call('Page.addScriptToEvaluateOnNewDocument',{source:injected});await call('Page.navigate',{url:server.url.href});await run({call,evaluate});}finally{await browser.cdp.send('Target.closeTarget',{targetId});}}
    async function compare(mutate=s=>s,detach=false){html=mutate(data.html);await page(virtual,async p=>{
      await fixtureReady(p,'repeating timer',"!!document.querySelector('[data-testid=rekey]')?.onclick");
      for(const f of data.frames){await p.evaluate(`advance(${f.at});${f.press?`document.querySelector('[data-testid=${f.press}]').click();`:''}staleFire()`);expect(await p.evaluate("document.querySelector('[data-testid=trace]').textContent")).toBe(f.trace);}
      if(detach){const before=await p.evaluate("self.retired=document.querySelector('[data-testid=trace]');retired.textContent");await p.evaluate('document.body.remove();advance(10000);staleFire()');expect(await p.evaluate('retired.textContent')).toBe(before);}
    });}
    expect(data.frames.length).toBe(12);await compare();await compare(s=>s,true);
    for(const [name,from,to,detach]of [
      ['interval stays spent','t.repeat?at+t.d:Infinity','Infinity',false],
      ['wrong tie order','b.at<a.at','b.at<=a.at',false],
      ['lost phase','at+t.d','at+t.d+1',false],
      ['unmounted interval','||!r.isConnected','',true],
    ]){const seed=s=>s.replace(from,to);expect(seed(data.html),name+' applies').not.toBe(data.html);await expect(compare(seed,detach),name+' is refused').rejects.toThrow();console.info('repeating seed refused: '+name);}
    html=data.real;
    await page('self.errors=[];addEventListener("error",e=>errors.push(e.message));',async p=>{
      await fixtureReady(p,'real interval',"document.querySelector('[data-testid=count]')?.textContent==='3'");
      await p.evaluate('new Promise(r=>setTimeout(r,80))');
      expect(await p.evaluate("document.querySelector('[data-testid=count]').textContent")).toBe('3');expect(await p.evaluate('errors')).toEqual([]);
    });
    console.info('repeating: 12 runner checkpoints; real default clock stops at exactly 3 effects without throwing');
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('independent route roots carry shared state without requiring a resource',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-routes-'));let browser,server,data,html;
  try{
    const path=resolve(dir,'routes.json');const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root-route','--','--nocapture'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_ROUTES:path},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0);data=JSON.parse(readFileSync(path,'utf8'));server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});browser=await cdpBrowser();
    async function compare(document){html=document;const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId),evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};try{
      await call('Page.enable');await call('Page.navigate',{url:server.url.href});await fixtureReady({evaluate},'independent route roots',"!!document.querySelector('[data-route-navigate]')?._navigateRun");await evaluate('self.rootDocument="retained"');
      for(const f of data.frames){
        let navigationError=null;
        if(f.op==='press')await evaluate(`document.querySelector('[data-testid=${f.arg}]').click()`);
        else if(f.op==='navigate')navigationError=await evaluate(`navigation.navigate(${JSON.stringify(f.arg)}).finished.then(()=>null,error=>String(error))`);
        expect(await evaluate('self.rootDocument')).toBe('retained');
        const actual=await evaluate(`Object.fromEntries(['route','count','calls'].map(id=>[id,document.querySelector('[data-testid='+id+']').textContent]))`);
        expect(actual,`runner checkpoint ${f.op} ${f.arg}`).toEqual({route:f.route,count:f.count,calls:f.calls});
        expect(navigationError,`runner checkpoint ${f.op} ${f.arg} settled`).toBeNull();
      }
    }finally{await browser.cdp.send('Target.closeTarget',{targetId});}}
    expect(data.frames.length).toBe(7);
    for(const mode of ['release','development']){
      const document=data.pages[mode];
      await compare(document);
      for(const [name,from,to]of [
        ['selected root','routeTab(this.tabs,this.tab)?.[1]','this.tabs[0]?.[1]'],
        ['navigate argument','e.location',"'/'"],
        ['state write','s0+1','s0'],
      ]){
        expect(document.split(from),`${mode} ${name} has one anchor`).toHaveLength(2);
        const seeded=document.replace(from,to);
        await expect(compare(seeded),`${mode} ${name} is refused`).rejects.toThrow('runner checkpoint');
        console.info(`root projection seed refused: ${mode} ${name}`);
      }
    }
    console.info('resource-independent roots: 7 runner checkpoints per publication');
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('table captions use the platform caption element without script',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-caption-'));let browser,server,html;
  try{const path=resolve(dir,'caption.html'),child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root','root_table_caption_is_native_markup'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_CAPTION:path},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0);const original=readFileSync(path,'utf8');html=original;server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});browser=await cdpBrowser();
    async function compare(){const{targetId,sessionId}=await browser.page();try{await browser.cdp.send('Page.enable',{},sessionId);await browser.cdp.send('Page.navigate',{url:server.url.href},sessionId);const evaluate=async expression=>(await browser.cdp.send('Runtime.evaluate',{expression,returnByValue:true},sessionId)).result.value;await fixtureReady({evaluate},'table caption',"document.readyState==='complete'");expect(await evaluate("[document.querySelector('table')?.caption?.constructor.name,document.querySelector('table')?.caption?.textContent,document.scripts.length]")).toEqual(['HTMLTableCaptionElement','Table caption',0]);}finally{await browser.cdp.send('Target.closeTarget',{targetId});}}
    await compare();expect(original.split('<caption').length).toBe(2);html=original.replace('<caption','<div').replace('</caption>','</div>');await expect(compare()).rejects.toThrow();
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('multiple native events keep their separate listeners through repeated renders',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-multi-'));let browser,server,data,html;
  try{const path=resolve(dir,'multi.json'),child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root-multi','--','--nocapture'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_MULTI:path},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0);data=JSON.parse(readFileSync(path,'utf8'));server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});browser=await cdpBrowser();
    async function compare(mutate=s=>s,source=data.html){html=mutate(source);const{targetId,sessionId}=await browser.page(),call=(m,p)=>browser.cdp.send(m,p,sessionId),evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};try{
      await call('Page.enable');await call('Page.navigate',{url:server.url.href});await fixtureReady({evaluate},'multiple native events',"!!document.querySelector('[data-testid=field]')?._events");
      let frame=0;const capture=async()=>expect(await evaluate(`Object.fromEntries(['trace','value'].map(id=>[id,document.querySelector('[data-testid='+id+']').textContent]))`)).toEqual(data.frames[frame++]);const tab=async modifiers=>{for(const type of ['keyDown','keyUp'])await call('Input.dispatchKeyEvent',{type,key:'Tab',code:'Tab',windowsVirtualKeyCode:9,modifiers});};
      await capture();await tab(0);await capture();await call('Input.insertText',{text:'a'});await capture();await call('Input.insertText',{text:'b'});await capture();await tab(0);await capture();await tab(8);await capture();await call('Input.insertText',{text:'c'});await capture();expect(frame).toBe(7);
    }finally{await browser.cdp.send('Target.closeTarget',{targetId});}}
    expect(data.frames.length).toBe(7);expect(typeof data.routed).toBe('string');await compare();await compare(s=>s,data.routed);
    for(const[name,mutate]of [['shared handler slot',s=>s.replaceAll('n._events[id]','n._events.first')],['duplicate listeners',s=>s.replace('if((n._eventAttached??=new Set()).has(id))return;','n._eventAttached??=new Set();')]]){const seed=mutate(data.html);expect(seed,name+' applies').not.toBe(data.html);await expect(compare(mutate),name+' is refused').rejects.toThrow();console.info('multiple-event seed refused: '+name);}
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('Enter and requestSubmit deliver the native form submit event exactly once',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-submit-'));let browser,server,data,html,documents=0;
  try{const path=resolve(dir,'submit.json'),child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root-submit','--','--nocapture'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_SUBMIT:path},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0);data=JSON.parse(readFileSync(path,'utf8'));server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>{documents++;return new Response(html,{headers:{'content-type':'text/html'}})}});browser=await cdpBrowser();
    async function compare(mutate=s=>s){html=mutate(data.html);const{targetId,sessionId}=await browser.page(),call=(m,p)=>browser.cdp.send(m,p,sessionId),evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};try{
      await call('Page.enable');await call('Page.navigate',{url:server.url.href});await fixtureReady({evaluate},'native form submit',"!!document.querySelector('[data-testid=field]')?._submitRun");const count=documents;await evaluate('self.submitDocument="retained";self.submits=[];document.addEventListener("submit",e=>submits.push(e),true)');
      expect(await evaluate("document.querySelector('[data-testid=field]').form?.constructor.name")).toBe('HTMLFormElement');
      let frame=0;const capture=async()=>expect(await evaluate(`Object.fromEntries(['trace','value'].map(id=>[id,document.querySelector('[data-testid='+id+']').textContent]))`)).toEqual(data.frames[frame++]);const enter=async()=>{for(const type of ['keyDown','keyUp'])await call('Input.dispatchKeyEvent',{type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13,...(type==='keyDown'?{text:'\r',unmodifiedText:'\r'}:{})});};
      await capture();await evaluate("document.querySelector('[data-testid=field]').focus()");await call('Input.insertText',{text:'invalid'});await capture();expect(await evaluate("document.querySelector('[data-testid=field]').validity.typeMismatch")).toBe(true);await enter();await capture();await evaluate("document.querySelector('[data-testid=field]').select()");await call('Input.insertText',{text:'valid@example.invalid'});await capture();await enter();await capture();await evaluate("document.querySelector('[data-testid=field]').form.requestSubmit()");await capture();
      expect(await evaluate('self.submitDocument')).toBe('retained');expect(documents).toBe(count);expect(await evaluate('submits.map(e=>[e.isTrusted,e.defaultPrevented,e.target.localName])')).toEqual([[true,true,'form'],[true,true,'form'],[true,true,'form']]);expect(frame).toBe(6);
    }finally{await browser.cdp.send('Target.closeTarget',{targetId});}}
    expect(data.frames.length).toBe(6);await compare();
    for(const[name,mutate]of [['native form owner',s=>s.replaceAll("tag:'form'","tag:'div'").replaceAll('<form','<div').replaceAll('</form>','</div>')],['submit cancellation',s=>s.replace(/e\.preventDefault\(\);(?=n\._submitRun\(e\)|run\.call\(n,e\))/,'')]]){const seed=mutate(data.html);expect(seed,name+' applies').not.toBe(data.html);await expect(compare(mutate),name+' is refused').rejects.toThrow();console.info('submit seed refused: '+name);}
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

// A changed module and the documents that name it must describe the same test build.
function seededPublication(site, edit) {
  if (!edit) return content => content;
  const {files} = JSON.parse(readFileSync(resolve(site, 'reading.json'), 'utf8'));
  const chunks = new Map();
  for (const {file} of files) {
    if (!file.endsWith('.js')) continue;
    const source = readFileSync(resolve(site, file), 'utf8');
    if (edit(source) !== source) chunks.set('/' + file, seedChunk(site, '/' + file, edit));
  }
  return (content, path) => {
    if (chunks.has(path)) return chunks.get(path).body;
    let result = edit(content);
    if (path.endsWith('.html')) for (const chunk of chunks.values()) result = chunk.seal(result);
    return result;
  };
}

test('product links and departing visits use the opening query', async () => {
  const {buildPublication, servePublication} = await import('./bar-driver.mjs');
  const build = await buildPublication();
  let browser, server;
  try {
    ({server} = servePublication(build.site));
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.addInitScript(countDoors);
    for (const query of ['storage', 'absent']) {
      const entry = '/products/fold-box?category=' + query;
      const list = '/products?category=' + query;
      await page.goto(new URL(entry, server.url).href);
      await page.waitForFunction(() => self.doors > 0, null, {timeout: 5000});
      const link = page.getByTestId('product-return');
      expect(await link.getAttribute('href')).toBe(list);
      await page.getByTestId('cart-add').click();
      await link.click();
      await page.getByTestId('product-list').waitFor({state: 'attached', timeout: 5000});
      expect(page.url()).toBe(new URL(list, server.url).href);
      expect(await page.getByTestId('cart-badge').textContent()).toBe('Cart: 1');
      const departure = await page.evaluate(() => navigation.entries().at(-2).getState().router.stack.at(-1));
      expect(departure[2]).toBe(entry);
      await page.goBack();
      await page.getByTestId('product-detail').waitFor({timeout: 5000});
      expect(page.url()).toBe(new URL(entry, server.url).href);
      expect(await link.getAttribute('href')).toBe(list);
    }
    // Hold the first navigation until Back interrupts it. Forward must
    // finish that same visit with the original cart.
    const fresh = await browser.newPage();
    await fresh.addInitScript(countDoors);
    await fresh.goto(new URL('/products/fold-box?category=storage', server.url).href);
    await fresh.waitForFunction(() => self.doors > 0, null, {timeout: 5000});
    await fresh.getByTestId('cart-add').click();
    const held = Promise.withResolvers();
    await fresh.route('**/regions/*.js', async route => {
      await held.promise;
      await route.continue();
    });
    try {
      await fresh.evaluate(async () => {
        const link = document.querySelector('[data-testid=product-return]');
        await navigation.navigate(link.href).committed;
        await navigation.back().finished;
      });
      expect(await fresh.getByTestId('product-detail').count()).toBe(1);
      await fresh.evaluate(() => { navigation.forward(); });
    } finally {
      held.resolve();
    }
    await fresh.getByTestId('product-list').waitFor({state: 'attached', timeout: 5000});
    expect(await fresh.getByTestId('cart-badge').textContent()).toBe('Cart: 1');
  } finally {
    await browser?.close();
    server?.stop(true);
    build.close();
  }
}, 120000);

test('routed href fragments retain native anchor scrolling in the same document',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-fragments-'));let browser,server,mutate=s=>s;
  try{const site=resolve(dir,'site'),child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root-full'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_SITE:site},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0);const table=JSON.parse(readFileSync(resolve(site,'routes.json'),'utf8'));const{documentFor}=await import('./routes-publication.mjs');
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:req=>{const u=new URL(req.url),row=(u.pathname.startsWith('/assets/')||u.pathname.endsWith('.js'))?{document:u.pathname.slice(1)}:documentFor(table,u.pathname+u.search);const content=readFileSync(resolve(site,row.document),'utf8');return new Response(/\.(html|js)$/.test(row.document)?mutate(content,'/'+row.document):content,{status:row.status??200,headers:{'cache-control':'no-store','content-type':row.document.endsWith('.svg')?'image/svg+xml':row.document.endsWith('.js')?'application/javascript':'text/html'}})}});browser=await cdpBrowser();
    async function compare(change){mutate=seededPublication(site,change);const{targetId,sessionId}=await browser.page(),call=(m,p)=>browser.cdp.send(m,p,sessionId),evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};try{
      await call('Page.enable');await call('Page.addScriptToEvaluateOnNewDocument',{source:'('+countDoors.toString()+')();self.failures=[];addEventListener("error",e=>failures.push(e.message));'});await call('Page.navigate',{url:new URL('/counter',server.url).href});await fixtureReady({evaluate},'root fragment entry',"self.doors>0&&document.readyState==='complete'&&!!document.querySelector('[data-testid=counter-increment]')?.onclick");await evaluate('self.fragmentDocument="retained"');
      const click=async id=>{const point=await evaluate(`(()=>{const n=document.querySelector('[data-testid=${id}]');n.scrollIntoView({block:'center'});const b=n.getBoundingClientRect();return{x:b.x+b.width/2,y:b.y+b.height/2}})()`);for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount:1});};
      await click('nav-docs');await fixtureReady({evaluate},'documentation route',"location.pathname==='/docs'&&!!document.querySelector('[data-testid=article-repeat-link]')");expect(await evaluate('fragmentDocument')).toBe('retained');expect(await evaluate("document.querySelector('[data-testid=article-repeat-link]').getAttribute('href')")).toBe('/docs#repeat');await click('article-repeat-link');await fixtureReady({evaluate},'native fragment',"location.hash==='#repeat'");await evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');expect(await evaluate('scrollY')).toBeGreaterThan(1000);expect(await evaluate('failures')).toEqual([]);
    }finally{await browser.cdp.send('Target.closeTarget',{targetId});}}
    await compare();const seed=s=>s.replace("return routeHrefBase(r.slice(0,i))+r.slice(i);","return routeHrefBase(r.slice(0,i));");const counter=dataSources(site);expect(seed(counter)).not.toBe(counter);await expect(compare(seed)).rejects.toThrow();console.info('fragment seed refused: lost fragment');
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);

test('the complete root journey matches runner checkpoints and native cold heads',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-root-journey-'));let browser,server,mutate=s=>s;
  const virtual=`let now=0,serial=0;self.queue=new Map();const stale=[];self.exactClock={now:()=>now,set:(f,d)=>{const id=++serial;queue.set(id,{f,at:now+d});return id},clear:id=>{if(queue.has(id))stale.push(queue.get(id));queue.delete(id)}};self.advance=at=>{let n=0;for(;;){if(n++>1000)throw Error('deadline loop');const next=[...queue].filter(([,x])=>x.at<=at).sort((a,b)=>a[1].at-b[1].at||a[0]-b[0])[0];if(!next)break;now=next[1].at;queue.delete(next[0]);next[1].f()}now=at};self.staleFire=()=>{for(const t of stale.splice(0))t.f()};self.errors=[];addEventListener('error',e=>errors.push(e.message));`;
  try{
    const site=resolve(dir,'site'),child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','root-full','fixture_root_publishes_against_its_bar'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROOT_SITE:site},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0);const data=JSON.parse(readFileSync(resolve(site,'reading.json'),'utf8')),table=JSON.parse(readFileSync(resolve(site,'routes.json'),'utf8'));const{documentFor}=await import('./routes-publication.mjs');
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:req=>{const u=new URL(req.url),row=(u.pathname.startsWith('/assets/')||u.pathname.endsWith('.js'))?{document:u.pathname.slice(1)}:documentFor(table,u.pathname+u.search),content=readFileSync(resolve(site,row.document),'utf8');return new Response(/\.(html|js)$/.test(row.document)?mutate(content,'/'+row.document):content,{status:row.status??200,headers:{'cache-control':'no-store','content-type':row.document.endsWith('.svg')?'image/svg+xml':row.document.endsWith('.js')?'application/javascript':'text/html'}})}});browser=await cdpBrowser();
    async function page(injected,run){const{targetId,sessionId}=await browser.page(),call=(m,p)=>browser.cdp.send(m,p,sessionId),evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};try{await call('Page.enable');if(injected)await call('Page.addScriptToEvaluateOnNewDocument',{source:injected});await run({call,evaluate});}finally{await browser.cdp.send('Target.closeTarget',{targetId});}}
    async function compare(change){mutate=seededPublication(site,change);await page(virtual,async p=>{
      await p.call('Page.navigate',{url:server.url.href});
      const click=async selector=>{const point=await p.evaluate(`(()=>{const n=document.querySelector(${JSON.stringify(selector)});if(!n)throw Error('missing input '+${JSON.stringify(selector)});n.scrollIntoView({block:'center'});const b=n.getBoundingClientRect();return{x:b.x+b.width/2,y:b.y+b.height/2}})()`);for(const type of ['mousePressed','mouseReleased'])await p.call('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount:1});};
      for(const [index,f]of data.frames.entries()){
        if(f.op==='navigate'){
          const selector='a[href="'+f.arg+'"]';const linked=await p.evaluate(`!!document.querySelector(${JSON.stringify(selector)})`);
          if(linked)await click(selector);else await p.evaluate(`navigation.navigate(${JSON.stringify(f.arg)});true`);
        }else if(f.op==='press')await click('[data-testid="'+f.arg+'"]');
        else if(f.op==='input'){await p.evaluate("document.querySelector('[data-testid=reply-address]').select()");await p.call('Input.insertText',{text:f.arg});}
        else if(f.op==='submit'){for(const type of ['keyDown','keyUp'])await p.call('Input.dispatchKeyEvent',{type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13,...(type==='keyDown'?{text:'\r',unmodifiedText:'\r'}:{})});}
        else if(f.op==='advance')await p.evaluate(`advance(${Number(f.arg)});true`);
        else if(f.op==='back'||f.op==='forward')await p.evaluate(`navigation.${f.op}();true`);
        await fixtureReady(p,'root checkpoint '+index,`document.readyState==='complete'&&document.title===${JSON.stringify(f.state.title)}&&location.pathname+location.search===${JSON.stringify(f.url)}`);
        await p.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');await p.evaluate('staleFire();true');
        const keys=Object.keys(f.state.values),actual=await p.evaluate(`({title:document.title,description:document.head.querySelector('meta[name="description"]')?.content??null,values:Object.fromEntries(${JSON.stringify(keys)}.map(id=>{const n=document.querySelector('[data-testid="'+id+'"]');return [id,${JSON.stringify(f.state.values)}[id]===true||${JSON.stringify(f.state.values)}[id]===false?!!n:n?.textContent??null]}))})`);
        const{status,...expected}=f.state;expect(actual,'root checkpoint '+index+' '+f.op+' '+f.arg).toEqual(expected);
        expect(await p.evaluate('queue.size?Math.min(...[...queue.values()].map(t=>t.at)):null'),'deadline '+index).toBe(f.timer_due);expect(await p.evaluate('errors'),'root exceptions '+index).toEqual([]);
        if(index===0){expect(await p.evaluate('document.scripts.length')).toBe(0);expect(await p.evaluate("(async()=>{const n=document.querySelector('[data-testid=hero-image]');await n.decode();return [n.complete,n.naturalWidth,n.naturalHeight]})()" )).toEqual([true,960,480]);}
      }
    });}
    expect(data.frames.length).toBe(35);await compare();
    for(const[name,from,to]of [['computed router top','l0.stack.at(-1)','routeTop()'],['email selection API','&&node.selectionEnd)node.selectionEnd=0',')node.selectionEnd=0'],['closed interval owner','if(k!==t.k)','if(k!==null&&k!==t.k)'],['scalar assignment','write(1,finite((s1+1)','write(1,finite((s1+2)'],['cold slot handoff','Object.hasOwn(regionState.slots,1)','false']]){const source=dataSources(site),seed=s=>s.replaceAll(from,to);expect(source.includes(from),name+' applies').toBe(true);await expect(compare(seed),name+' is refused').rejects.toThrow();console.info('root journey seed refused: '+name);}
    async function submitHandoff(change){mutate=seededPublication(site,change);await page(`(${countDoors.toString()})();`,async p=>{
      await p.call('Page.navigate',{url:new URL('/form',server.url).href});
      await fixtureReady(p,'cold form submit',"self.doors>0&&!!document.querySelector('[data-testid=reply-address]')?._submitRun");
      await p.evaluate("self.formDocument=true;document.querySelector('[data-testid=nav-counter]').click();true");
      await fixtureReady(p,'form handoff',"self.formDocument&&location.pathname==='/counter'&&!!document.querySelector('[data-testid=counter-value]')");
      await p.evaluate('history.back();true');
      await fixtureReady(p,'return to form',"location.pathname==='/form'&&!!document.querySelector('[data-testid=reply-address]')?._submitRun");
      await p.evaluate(`(()=>{const n=document.querySelector('[data-testid=reply-address]');let run=n._submitRun;self.submitEffects=0;Object.defineProperty(n,'_submitRun',{configurable:true,get(){submitEffects++;return run},set(v){run=v}});n.focus();})()`);
      await p.call('Input.insertText',{text:'fold@example.test'});
      for(const type of ['keyDown','keyUp'])await p.call('Input.dispatchKeyEvent',{type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13,...(type==='keyDown'?{text:'\r',unmodifiedText:'\r'}:{})});
      await fixtureReady(p,'submitted after handoff',"!!document.querySelector('[data-testid=form-success]')");
      expect(await p.evaluate('submitEffects')).toBe(change?2:1);
    });}
    await submitHandoff();
    const retireSeed=s=>s.replaceAll("r.removeEventListener('submit',regionState.submit);",'');
    expect(retireSeed(dataSources(site))).not.toBe(dataSources(site));
    await submitHandoff(retireSeed);
    console.info('root submit retirement seed refused');
    // /products loads the request-chunk kernel; back on /form it adopts the
    // cold document, and each typed key must stay in the field.
    async function returnedForm(change){mutate=seededPublication(site,change);let read;await page(`(${countDoors.toString()})();self.errors=[];addEventListener("error",e=>errors.push(e.message));`,async p=>{
      await p.call('Page.navigate',{url:new URL('/form',server.url).href});
      await fixtureReady(p,'release form',"self.doors>0&&!!document.querySelector('[data-testid=reply-address]')?._submitRun");
      await p.evaluate("self.formDocument=true;document.querySelector('[data-testid=nav-products]').click();true");
      await fixtureReady(p,'products with the kernel',"location.pathname==='/products'&&!!document.querySelector('[data-testid=product-list]')");
      await p.evaluate("document.querySelector('[data-testid=nav-form]').click();true");
      await fixtureReady(p,'form by its link',"location.pathname==='/form'&&!!document.querySelector('[data-testid=reply-address]')?._submitRun");
      const field="document.querySelector('[data-testid=reply-address]')",frames='new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))';
      expect(await p.evaluate('self.formDocument'),'the kernel keeps the cold document').toBe(true);
      await p.evaluate(field+'.focus()');read=[];
      for(const text of ['a','b']){await p.call('Input.insertText',{text});await p.evaluate(frames);read.push(await p.evaluate(field+'.value'));}
      read.push(await p.evaluate('errors'));
    });return read;}
    expect(await returnedForm()).toEqual(['a','ab',[]]);
    const activationSeed=s=>s.replaceAll('patch(r,source);for(const [n,v]of controlEarly)n.model=v;controlEarly=null;','patch(r,source);');
    expect(activationSeed(dataSources(site))).not.toBe(dataSources(site));
    expect(await returnedForm(activationSeed)).toEqual(['','',[]]);
    console.info('root returned form keeps typed text; the seed whose kernel stays in early mode is refused');
    mutate=s=>s;
    expect(data.cold.length).toBe(14);
    for(const cold of data.cold)await page('',async p=>{
      await p.call('Emulation.setScriptExecutionDisabled',{value:true});await p.call('Page.navigate',{url:new URL(cold.url,server.url).href});await fixtureReady(p,'cold head '+cold.url,"document.readyState==='complete'");
      expect(await p.evaluate(`({title:document.title,description:document.head.querySelector('meta[name="description"]')?.content??null,status:performance.getEntriesByType('navigation')[0].responseStatus})`),cold.url).toEqual({title:cold.title,description:cold.description??null,status:cold.status});
      if(cold.url.startsWith('/products/')&&!cold.url.includes('/absent'))expect(await p.evaluate("!!document.querySelector('[data-testid=product-detail]')")).toBe(true);
    });
    await page('',async p=>{await p.call('Emulation.setScriptExecutionDisabled',{value:true});await p.call('Page.navigate',{url:new URL('/products/%66old-box?category=absent',server.url).href});await fixtureReady(p,'encoded cold head',"document.readyState==='complete'");expect(await p.evaluate("[document.title,performance.getEntriesByType('navigation')[0].responseStatus]")).toEqual(['Foldroom objects',200]);});
    await page('self.errors=[];addEventListener("error",e=>errors.push(e.message));',async p=>{
      await p.call('Page.navigate',{url:new URL('/live',server.url).href});await fixtureReady(p,'root default clock',"document.querySelector('[data-testid=live-count]')?.textContent==='1 update'");
      expect(await p.evaluate("document.querySelector('[data-testid=live-item-0]').textContent")).toBe('Box folded');await p.evaluate("document.querySelector('[data-testid=nav-docs]').click()");await fixtureReady(p,'real clock leave',"!!document.querySelector('[data-testid=docs-page]')");await p.evaluate('new Promise(r=>setTimeout(r,1200))');expect(await p.evaluate('errors')).toEqual([]);expect(await p.evaluate('document.title')).toBe('How this fixture works');
    });
    console.info('root journey: 35 runner checkpoints, 14 cold heads plus encoded entry, native controls and a real-clock update');
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},180000);
