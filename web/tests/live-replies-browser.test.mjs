import {expect, test} from 'bun:test';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {staticPublication} from '../serve/static-publication.mjs';
import {webPublisher} from './support/browser.mjs';

const fixture=join(import.meta.dir,'fixtures/live-replies');
const cli=webPublisher(process.env.EXACT_WEB_PUBLISHER);
const frame=(text,snapshot=false)=>'data: '+JSON.stringify({text,snapshot})+'\r\n\r\n';
const encode=value=>new TextEncoder().encode(value);
async function until(predicate,description){
  for(let i=0;i<400;i++){
    if(await predicate())return;
    await Bun.sleep(10);
  }
  throw Error('No '+description);
}

test('stream admission follows the selected target',()=>{
  for(const args of [[],['web']]){
    const checked=Bun.spawnSync([cli,'check',...args,'--json'],{cwd:fixture});
    expect(JSON.parse(checked.stdout).result.ok).toBe(true);
    expect(checked.exitCode).toBe(0);
  }
  for(const target of ['--strict','ios','android','macos']){
    const checked=Bun.spawnSync([cli,'check',target,'--json'],{cwd:fixture});
    expect(checked.exitCode).toBe(1);
    expect(checked.stdout.toString()).toContain('event-stream-target');
  }
},30000);

for(const dev of [false,true])test('ordered live replies and selected Markdown dev='+dev,async()=>{
  const root=mkdtempSync(join(tmpdir(),'exact-live-replies-'));
  const out=join(root,'site');
  let browser,server;
  const requests=[],errors=[],warnings=[];
  try{
    const built=Bun.spawnSync([cli,'--static-web','build',fixture,...dev?['--dev']:[],'--out',out,'--json']);
    expect(built.exitCode,built.stdout.toString().slice(0,1300)).toBe(0);
    writeFileSync(out+'.json',built.stdout);
    const serve=staticPublication(out);
    let strict=false;
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:async req=>{
      if(new URL(req.url).pathname==='/changes'){
        let control;
        const body=new ReadableStream({start(c){control=c;c.enqueue(encode(': heartbeat\n\n'));}});
        const call={accept:req.headers.get('accept'),send:text=>control.enqueue(encode(text)),
          close:()=>control.close(),aborted:false};
        req.signal.addEventListener('abort',()=>call.aborted=true);
        requests.push(call);
        return new Response(body,{headers:{'Content-Type':'text/event-stream; charset=UTF-8'}});
      }
      const {found}=await serve('/');
      return new Response(found.body,{headers:{'Content-Type':'text/html; charset=utf-8',
        'Content-Security-Policy':strict?found.policy.replace(" 'wasm-unsafe-eval'",''):found.policy}});
    }});
    browser=await suiteBrowser();
    const page=await browser.newPage();
    await page.clock.install();
    page.on('pageerror',error=>errors.push(error.message));
    page.on('console',msg=>{if(msg.type()==='warning')warnings.push(msg.text());});
    page.setDefaultTimeout(4000);
    const click=name=>page.getByRole('button',{name,exact:true}).click();
    const show=(id,text)=>until(async()=>await page.getByTestId(id).textContent()===text,id+'='+text);
    const next=async n=>{await until(()=>requests.length>n,'request '+n);return requests[n];};
    try{
      await page.goto(server.url.href,{waitUntil:'domcontentloaded'});
      const first=await next(0);
      expect(first.accept).toBe('text/event-stream');
      await show('opens','1');
      await show('status','waiting');
      first.send(frame('first',true)+frame('**second**'));
      await show('history','first, **second**');
      await show('selected','second');
      await show('status','ready');
      first.send(frame('pause')+frame('late'));
      await show('history','first, **second**, pause');
      await until(()=>first.aborted,'cancelled reader');
      await click('Follow');
      const second=await next(1);
      await show('opens','2');
      await show('history','first, **second**, pause');
      second.send(frame('new',true)+'data: {}\n\n'+frame('late'));
      await show('status','failed');
      await show('history','new');
      await show('ends','1');
      await click('Reconnect');
      const third=await next(2);
      third.send(frame('[link](https://example.org)'));
      await show('selected','[link](https://example.org)');
      third.send(frame('**formatted again**'));
      await show('selected','formatted again');
      third.send(frame('![inert](image.png)')+'data: partial');
      third.close();
      await show('ends','2');
      await show('selected','![inert](image.png)');
      expect(await page.locator('a,img').count()).toBe(0);
      await click('Reconnect');
      const fourth=await next(3);
      fourth.send(':'+('x'.repeat(65536)));
      await show('status','failed');
      await show('ends','3');
      await click('Reconnect');
      await next(4);
      await show('status','failed');
      await show('ends','4');
      await click('Reconnect');
      const reopened=await next(5);
      await click('Reconnect');
      const last=await next(6);
      await until(()=>reopened.aborted,'retired request on refresh');
      const other=await browser.newPage();
      await other.goto(server.url.href,{waitUntil:'domcontentloaded'});
      const peer=await next(7);
      await other.close();
      await until(()=>peer.aborted,'retired observer');
      last.send(frame('still here',true));
      await show('selected','still here');
      await show('ends','4');
      // A background tab can delay the next task after bytes have arrived.
      await page.clock.pauseAt(new Date(await page.evaluate(()=>Date.now())+100));
      await page.evaluate(()=>{
        const schedule=window.setTimeout.bind(window);
        window.setTimeout=(fn,ms,...args)=>schedule(fn,ms===0?4000:ms,...args);
      });
      last.send(Array.from({length:40},(_,i)=>frame(String(i))).join(''));
      await until(async()=>/^\d+$/.test(await page.getByTestId('selected').textContent()),'batch delivery');
      await page.clock.runFor(4001);
      await show('history','32, 33, 34, 35, 36, 37, 38, 39');
      await show('status','ready');
      await page.clock.resume();
      strict=true;
      await page.reload({waitUntil:'domcontentloaded'});
      await until(()=>last.aborted,'retired page');
      (await next(8)).send(frame('**literal**'));
      await show('selected','**literal**');
      await until(()=>warnings.some(w=>w.includes('literal text')),'policy fallback');
      expect(errors).toEqual([]);
    }catch(error){
      console.error({errors,warnings,requests:requests.length,text:(await page.locator('body').innerText()).slice(0,200)});
      throw error;
    }
  }finally{
    await browser?.close();
    server?.stop(true);
    rmSync(root,{recursive:true,force:true});
  }
},45000);

// One byte per read forces the decoder through every split regardless of TCP buffering.
test('a split event upgrades only the current text after the reader loads',async()=>{
  const root=mkdtempSync(join(tmpdir(),'exact-live-split-'));
  const out=join(root,'site');
  let browser;
  try{
    const built=Bun.spawnSync([cli,'--static-web','build',fixture,'--out',out,'--json']);
    expect(built.exitCode).toBe(0);
    browser=await suiteBrowser();
    const page=await browser.newPage();
    await page.clock.install({time:new Date(0)});
    await page.clock.pauseAt(new Date(1000));
    await page.route('https://replies.example/',route=>route.fulfill({path:join(out,'index.html')}));
    await page.addInitScript(()=>{
      const original=WebAssembly.instantiate.bind(WebAssembly);
      const ready=new Promise(resolve=>globalThis.loadReader=resolve);
      WebAssembly.instantiate=async(...args)=>{await ready;return original(...args);};
      const bytes=new TextEncoder();
      globalThis.fetch=async()=>{
        await new Promise(resolve=>setTimeout(resolve,2000));
        return new Response(new ReadableStream({start(c){
          const bytewise=s=>{for(const n of bytes.encode(s))c.enqueue(Uint8Array.of(n));};
          globalThis.firstEvents=()=>{
            bytewise('\uFEFF: beat\revent: change\r\ndata: {"snapshot":true,\ndata: "text":"old"}\r\r');
            bytewise('data:{"snapshot":false,"text":"**café ☕**"}\r\n\r\n');
          };
          globalThis.sendText=value=>c.enqueue(bytes.encode('data: '+JSON.stringify({text:value,snapshot:true})+'\n\n'));
          globalThis.badUTF8=()=>c.enqueue(Uint8Array.of(100,97,116,97,58,255,10,10));
        }}),{headers:{'Content-Type':'text/event-stream'}});
      };
    });
    await page.goto('https://replies.example/');
    const shows=(id,text)=>until(async()=>await page.getByTestId(id).textContent()===text,id+' current text');
    await page.clock.runFor(2000);
    await shows('opens','1');
    await page.clock.runFor(2000);
    await page.evaluate(()=>firstEvents());
    await page.clock.resume();
    await shows('history','old, **café ☕**');
    await shows('selected','**café ☕**');
    await page.evaluate(()=>loadReader());
    await shows('selected','café ☕');
    for(const value of ['**'+('é'.repeat(8200))+'**','**x** '.repeat(514),'**literal** [x](https://example.org)','<i>inert</i>']){
      await page.evaluate(text=>sendText(text),value);
      await shows('selected',value);
    }
    expect(await page.locator('i,a,img').count()).toBe(0);
    await page.evaluate(()=>badUTF8());
    await shows('status','failed');
    await shows('selected','<i>inert</i>');
  }finally{
    await browser?.close();
    rmSync(root,{recursive:true,force:true});
  }
},30000);

test('a stream callback can read a page status derive that the view never reads',async()=>{
  const app=mkdtempSync(join(tmpdir(),'exact-stream-pages-'));
  const out=join(app,'site');
  let browser;
  try{
    writeFileSync(join(app,'app.json'),JSON.stringify({
      name:'History',app:{id:'dev.exact.history',name:'History'},
      event_streams:{event:{on_event:'record'}},
    }));
    // The page projection bypasses the derive cache. Only the callback needs it.
    writeFileSync(join(app,'app.contract'),`type Batch = { items: string[2], token: string? }
source changes() -> string:
  origin serving
  url "/changes"
source history(after: string) -> Batch:
  origin serving
  url "/history/{after}"
component App:
  state seen = ""
  resource event = changes()
  resource feed = history(cursor ?? "first")
    pages cursor: string
    next page => page.token
    limit 2
  derive displayed = feed.map(page => page.items).flat()
  derive moreAvailable = hasMore(feed)
  action record:
    seen = moreAvailable ? event : "done"
  action advance:
    more feed
  view:
    column:
      text displayed.length testId="count"
      text (failed(event) ? "failed" : seen) testId="seen"
      button "More" press=advance
`);
    const built=Bun.spawnSync([cli,'--static-web','build',app,'--out',out,'--json']);
    expect(built.exitCode,built.stdout.toString().slice(0,700)).toBe(0);
    browser=await suiteBrowser();
    const page=await browser.newPage();
    await page.route('https://history.example/',route=>route.fulfill({path:join(out,'index.html')}));
    await page.addInitScript(()=>{
      globalThis.fetch=async url=>{
        const path=new URL(url,location.href).pathname;
        if(path==='/history/first')return Response.json({items:['one'],token:'one'});
        if(path==='/history/one')return Response.json({items:['two'],token:'two'});
        if(path!=='/changes')throw Error('Unexpected request '+path);
        return new Response(new ReadableStream({start(controller){
          globalThis.sendEdit=()=>controller.enqueue(new TextEncoder().encode('data: "edit"\n\n'));
        }}),{headers:{'Content-Type':'text/event-stream'}});
      };
    });
    await page.goto('https://history.example/');
    const count=page.getByTestId('count'),seen=page.getByTestId('seen');
    await until(async()=>await count.textContent()==='1','first page');
    await page.evaluate(()=>sendEdit());
    await until(async()=>await seen.textContent()!=='','first event');
    expect(await seen.textContent()).toBe('edit');
    await page.getByRole('button',{name:'More'}).click();
    await until(async()=>await count.textContent()==='2','last page');
    await page.evaluate(()=>sendEdit());
    await until(async()=>await seen.textContent()!=='edit','second event');
    expect(await seen.textContent()).toBe('done');
  }finally{
    await browser?.close();
    rmSync(app,{recursive:true,force:true});
  }
},30000);

test('publication checks callbacks and ships no unused reader',()=>{
  const app=mkdtempSync(join(tmpdir(),'exact-stream-declaration-'));
  const options=JSON.parse(readFileSync(join(fixture,'app.json')));
  let n=0;
  const build=()=>{
    writeFileSync(join(app,'app.json'),JSON.stringify(options));
    const out=join(app,'build-'+(++n));
    const result=Bun.spawnSync([cli,'--static-web','build',app,'--out',out,'--json']);
    return {out,result,json:JSON.parse(result.stdout)};
  };
  try{
    writeFileSync(join(app,'app.contract'),readFileSync(join(fixture,'app.contract')));
    options.event_streams.event.on_end='reconnect';
    expect(build().result.stdout.toString()).toContain('never refresh');
    options.event_streams.event.on_end='absent';
    const missing=build();
    const checked=Bun.spawnSync([cli,'check','web','--json'],{cwd:app});
    expect(checked.exitCode).toBe(1);
    expect(missing.json.findings[0].message).toContain('Missing stream action');
    const errors=JSON.parse(checked.stdout).findings.filter(f=>f.severity==='error');
    expect(errors.map(f=>f.message)).toEqual([missing.json.findings[0].message]);
    // Only the editor buffer moves the callback into a child component.
    const source=readFileSync(join(app,'app.contract'),'utf8');
    const editor=source.replace('  action closed:\n    ends = ends + 1\n','')
      .replace('component StreamCount(value: number):',
        'component StreamCount(value: number):\n  state ends = 0\n  action closed:\n    ends = ends + 1');
    for(const callback of ['closed','StreamCount::closed']){
      options.event_streams.event.on_end=callback;
      writeFileSync(join(app,'app.json'),JSON.stringify(options));
      const unsaved=Bun.spawnSync([cli,'check','web','--stdin','--stdin-as','app.contract','--json'],
        {cwd:app,stdin:Buffer.from(editor)});
      expect(unsaved.exitCode).toBe(1);
      const errors=JSON.parse(unsaved.stdout).findings.filter(f=>f.severity==='error');
      expect(errors.map(f=>f.message)).toEqual(['Missing stream action '+callback+' on the root component']);
    }
    delete options.event_streams;
    writeFileSync(join(app,'app.contract'),'component App:\n  view:\n    text "**ready**" markup="markdown"\n');
    const unused=build();
    expect(unused.result.exitCode).toBe(0);
    expect(unused.json.result.reader_policies).toBeUndefined();
    delete options.web_live_markdown;
    const original=build();
    expect(readFileSync(join(unused.out,'index.html'))).toEqual(readFileSync(join(original.out,'index.html')));
  }finally{rmSync(app,{recursive:true,force:true});}
},30000);

test('a standalone state edit updates the selected preview without a stream',async()=>{
  const app=mkdtempSync(join(tmpdir(),'exact-selected-preview-'));
  const out=join(app,'site');
  let browser;
  try{
    writeFileSync(join(app,'app.json'),JSON.stringify({app:{id:'dev.exact.selected',name:'Preview'},name:'Preview',web_live_markdown:true}));
    writeFileSync(join(app,'app.contract'),`component Preview:
  state body = "**first**"
  action changeText:
    body = "*another*"
  view:
    column:
      text body markup="markdown" testId="doc"
      button "Replace" press=changeText
`);
    const built=Bun.spawnSync([cli,'--static-web','build',app,'--out',out,'--json']);
    expect(built.exitCode,built.stdout.toString().slice(0,700)).toBe(0);
    const html=readFileSync(join(out,'index.html'),'utf8');
    expect(html).not.toContain('text/event-stream');
    browser=await suiteBrowser();
    const page=await browser.newPage();
    await page.route('https://preview.example/',route=>route.fulfill({body:html,contentType:'text/html'}));
    await page.goto('https://preview.example/');
    const doc=page.getByTestId('doc');
    await until(async()=>await doc.textContent()==='first','strong text');
    expect(Number(await doc.locator('span').evaluate(el=>getComputedStyle(el).fontWeight))).toBeGreaterThan(500);
    await page.getByRole('button',{name:'Replace'}).click();
    await until(async()=>await doc.textContent()==='another','new text');
    expect(await doc.locator('span').evaluate(el=>getComputedStyle(el).fontStyle)).toBe('italic');
  }finally{
    await browser?.close();
    rmSync(app,{recursive:true,force:true});
  }
},30000);

for(const mode of ['direct','forwarded','siblings','guarded','branches','routed','shell'])test('live Markdown follows keyed resource rows, '+mode,async()=>{
  const forwarded=mode==='forwarded';
  const routed=mode==='routed'||mode==='shell';
  const stateful=mode==='guarded';
  const branches=mode==='branches';
  const guarded=routed||stateful||branches;
  const siblings=mode==='siblings';
  const row=branches?`if e.assistant:
          text e.text markup="markdown" testId=e.id
        else:
          button "Review" press=choose(e.id)
          for f in e.files key=f.id:
            text f.name
        if !e.assistant:
          text e.text`:guarded?`column gap=4 padding=2:
          text e.id
          if e.assistant:
            text e.text markup="markdown" testId=e.id
          else:
            text e.text
          button "Review" press=choose(e.id)${stateful?`
          button (selected == e.id ? "Hide code" : "Show code") press=choose(e.id) aria-expanded=(selected == e.id)
          button "Undo" disabled=(selected == e.id) press=choose(e.id)`:''}`:siblings?`text e.id
        text e.text markup="markdown" testId="reply"
        text "**plain**"
        for f in e.files key=f.id:
          text f.name`:'text e.text markup="markdown" testId="reply"';
  const app=mkdtempSync(join(tmpdir(),'exact-live-transcript-'));
  const out=join(app,'site');
  let browser;
  try{
    const config={app:{id:'dev.exact.transcript',name:'Transcript'},name:'Transcript',host:{web:{}}};
    if(mode==='shell')config.web_routes={client_shell:true};
    const source=`${routed?'routes nav:\n  home "/"\n\n':''}type File = { id: string, name: string }
type Message = { id: string, text: string, assistant: bool, files: File[] }
type Reply = { entries: Message[] }

component App:
  state query = "Hello"
  ${guarded?`state selected = ""
  action choose(id: string):
    selected = id
  state ready = false
  action start:
    ready = true
  action hide:
    query = "hide"
  `:''}resource reply = chat(query)${guarded?' when ready':''} as shape Reply else empty()
  action change:
    query = "World"
  action reorder:
    query = "swap"
  action remove:
    query = "remove"
  action unformatted:
    query = "literal"
  view:
    column:
      ${guarded?`text selected testId="selected"
      button "Start" press=start
      button "Hide" press=hide
      `:''}button "Change" press=change
      button "Swap" press=reorder
      button "Remove" press=remove
      button "Literal" press=unformatted
      ${forwarded?`Transcript(entries=reply.entries)

component Transcript:
  props:
    entries: Message[]
  view:
    column:
      `:''}for e in ${forwarded?'entries':'reply.entries'} key=e.id:
        ${row}
`;
    writeFileSync(join(app,'app.ts'),`export function chat(query: string) {
  const first = {id:"a",name:"**file-A**"};
  const other = {id:"b",name:"**file-B**"};
  const one = {id:"one",files:query === "Hello" ? [first,other] : [other,first],assistant:query!=="hide",text:query === "literal" ? "[inert](https://example.org)" :
    query === "Hello" ? "**Hello**" : "**World**"};
  const two = {id:"two",files:[{id:"a",name:"**file-C**"}],assistant:true,text:"*café*"};
  const entries=query === "swap" ? [two,one] :
    query === "remove" || query === "literal" ? [one] : [one,two];
  ${branches?`const a={id:"a",files:[first],assistant:false,text:"**A**"};
  const b={id:"b",files:[other],assistant:false,text:"**B**"};
  return {entries:query === "swap" ? [b,...entries,a] : [...entries,a,b]};`:'return {entries};'}
}`);
    writeFileSync(join(app,'app.contract'),source);
    const check=()=>Bun.spawnSync([cli,'check','web','app.contract','--json'],{cwd:app});
    writeFileSync(join(app,'app.json'),JSON.stringify(config));
    const rejected=check();
    expect(rejected.exitCode).toBe(1);
    expect(rejected.stdout.toString()).toContain(forwarded?'component property':guarded||siblings?'second node':'not baked');
    writeFileSync(join(app,'app.json'),JSON.stringify({...config,web_live_markdown:true}));
    if(siblings||branches){
      const sibling=siblings?'text "**plain**"':'button "Review" press=choose(e.id)';
      for(const extra of ['text e.text markup="markdown"','button "Change" press=change']){
        writeFileSync(join(app,'app.contract'),source.replace(sibling,extra));
        const invalid=check();
        expect(invalid.exitCode).toBe(1);
        expect(invalid.stdout.toString()).toContain('row has a second node');
      }
    }
    if(siblings){
      for(const invalid of [
        source.replace('key=f.id','key=e.id'),
        source.replace('text f.name','button "Open" press=change'),
        source.replace('text f.name','text f.name markup="markdown"'),
      ]){
        writeFileSync(join(app,'app.contract'),invalid);
        const refusal=check();
        expect(refusal.exitCode).toBe(1);
        expect(refusal.stdout.toString()).toContain('Row Markdown');
      }
    }
    const computed=source.replace('reply.entries','reply.entries.filter(e => e.id != "")');
    writeFileSync(join(app,'app.contract'),computed);
    expect(check().stdout.toString()).toContain('Row Markdown list');
    writeFileSync(join(app,'app.contract'),source);
    const checked=check();
    expect(checked.exitCode,checked.stdout.toString().slice(0,900)).toBe(0);
    const built=Bun.spawnSync([cli,'--static-web','build',app,'--out',out,'--json']);
    expect(built.exitCode,built.stdout.toString().slice(0,900)).toBe(0);
    writeFileSync(out+'.json',built.stdout);
    const serve=staticPublication(out);
    if(routed)expect((await serve('/')).found.policy).toContain("'wasm-unsafe-eval'");
    browser=await suiteBrowser();
    const page=await browser.newPage();
    page.setDefaultTimeout(4000);
    const errors=[];
    page.on('pageerror',error=>errors.push(error.message));
    await page.route('https://transcript.example/**',async route=>{
      const {found}=await serve(new URL(route.request().url()).pathname);
      if(!found)return route.abort();
      const headers={'Content-Type':found.policy?'text/html; charset=utf-8':'text/javascript'};
      if(found.policy)headers['Content-Security-Policy']=found.policy;
      await route.fulfill({body:found.body,headers});
    });
    await page.addInitScript(()=>{
      const original=WebAssembly.instantiate.bind(WebAssembly);
      const ready=new Promise(resolve=>globalThis.loadReader=resolve);
      globalThis.parses=0;
      WebAssembly.instantiate=async(...args)=>{
        await ready;
        const {instance}=await original(...args);
        const reader=instance.exports;
        return {instance:{exports:{...reader,parse(){parses++;return reader.parse();}}}};
      };
    });
    const rows=page.getByTestId(guarded?/^(one|two)$/: 'reply');
    const show=async(texts,n)=>{
      await until(async()=>JSON.stringify(await rows.allTextContents())===JSON.stringify(texts),
        'replies '+texts);
      expect(await page.evaluate(()=>parses)).toBe(n);
      if(siblings)expect(await page.getByText('**plain**',{exact:true}).count()).toBe(texts.length);
    };
    const click=name=>page.getByRole('button',{name,exact:true}).click();
    await page.goto('https://transcript.example/');
    if(guarded){
      await show([],0);
      await click('Start');
    }
    await show(['**Hello**','*café*'],0);
    await page.evaluate(()=>loadReader());
    const reviewFirst=async id=>{
      await page.getByRole('button',{name:'Review'}).first().click();
      await until(async()=>await page.getByTestId('selected').textContent()===id,'selected '+id);
    };
    await show(['Hello','café'],2);
    const files=page.getByText(/^\*\*file-/);
    const checkFiles=async order=>{
      expect(await files.allTextContents()).toEqual([...order].map(id=>'**file-'+id+'**'));
    };
    if(siblings)await checkFiles('ABC');
    if(branches){
      await checkFiles('AB');
      expect(await page.getByRole('button',{name:'Review'}).count()).toBe(2);
      expect(await page.getByText('**A**',{exact:true}).count()).toBe(1);
    }
    const toggles=page.getByRole('button',{name:/^(Show code|Hide code)$/});
    const undo=page.getByRole('button',{name:'Undo'});
    const checkSelection=async index=>{
      expect(await toggles.allTextContents()).toEqual(index===0?['Hide code','Show code']:['Show code','Hide code']);
      for(const i of [0,1]){
        expect(await toggles.nth(i).getAttribute('aria-expanded')).toBe(String(i===index));
        expect(await undo.nth(i).isDisabled()).toBe(i===index);
      }
    };
    if(stateful){
      await toggles.first().click();
      await until(async()=>await page.getByTestId('selected').textContent()==='one','selected one');
      await checkSelection(0);
    }else if(guarded)await reviewFirst(branches?'a':'one');
    const first=await rows.first().elementHandle();
    expect(await first.evaluate(el=>Number(getComputedStyle(el.firstElementChild).fontWeight))).toBeGreaterThan(500);
    await click('Change');
    await show(['World','café'],3);
    if(siblings)await checkFiles('BAC');
    await click('Swap');
    await show(['café','World'],3);
    if(siblings)await checkFiles('CBA');
    if(branches)await checkFiles('BA');
    if(stateful)await checkSelection(1);
    if(guarded)await reviewFirst(branches?'b':'two');
    if(stateful)await checkSelection(0);
    expect(await rows.last().evaluate((el,prior)=>el===prior,first)).toBe(true);
    await click('Remove');
    await show(['World'],3);
    if(siblings)await checkFiles('BA');
    await click('Literal');
    await show(['[inert](https://example.org)'],4);
    expect(await rows.locator('span,a,img').count()).toBe(0);
    await click('Change');
    await show(['World','café'],6);
    if(guarded){
      await click('Hide');
      await show(['café'],6);
      expect(await page.getByText('**World**',{exact:true}).count()).toBe(1);
      expect(await page.getByTestId('one').count()).toBe(0);
      if(branches){
        await checkFiles('BAAB');
        await reviewFirst('one');
      }
      await click('Change');
      await show(['World','café'],7);
      expect(await page.getByText('**World**',{exact:true}).count()).toBe(0);
    }
    expect(errors).toEqual([]);
  }finally{
    await browser?.close();
    rmSync(app,{recursive:true,force:true});
  }
},30000);

for(const [dev,styled] of [[false,false],[true,false],[false,true]])test('Markdown editing preserves UTF-16 ranges, undo and safe link sharing dev='+dev+' styled='+styled,async()=>{
  const app=mkdtempSync(join(tmpdir(),'exact-editor-')),out=join(app,'site');
  let browser;
  try{
    writeFileSync(join(app,'app.json'),JSON.stringify({name:'Editor',web_styled_markdown:styled,app:{name:'Editor',id:'dev.exact.editor'},data:['markdown-source-selection','markdown-paragraphs','markdown-links','markdown-preview','markdown-tables'],web_live_markdown:true}));
    writeFileSync(join(app,'app.contract'),`
routes nav:
  tab home "/":
    item "/item/:id"

component App:
  state editing = ${!styled}
  action openEditor:
    editing = true
  state body = "(🐱)"
  state edits = 0
  state offset = 0
  state range = ""
  state ready = false
  state facts = ""
  state selected = ""
  action edit(value: string, e: InputEvent):
    body = value
    edits = edits + 1
    offset = e.selectionEnd
  action move(e: InputEvent):
    range = (ready ? "" : "loading ") + e.selectionStart.toString() + "/" + e.selectionEnd.toString()
  action inspect(e: MarkdownSelection):
    ready = true
    facts = e.formats
  action pick(s: Selection):
    selected = s.start.toString() + "/" + s.end.toString()
  action follow:
    openURL(body)
  action sendLink:
    share(title="Draft", url=body)
  action bold:
    format("draft", "bold")
  view:
    column:
      text top(nav).name
      if !editing:
        button "Edit" press=openEditor
      else:
        textarea id="draft" aria-label="Draft" value=body markup="markdown" data-markdown-paragraphs="true" input=edit select=inspect selectionchange=move
      button "Bold" press=bold
      button "Open" press=follow
      button "Share" press=sendLink
      for name in ["reader"] key=name:
        text body testId=name markup="markdown" selectionchange=pick data-markdown-links="true" data-markdown-tables="true" data-markdown-source-selection=(body == "**drag**!" ? "true" : "false") user-select="text"
      for entry in stack(nav) key=entry.id:
        column navigationKey=entry.id.toString():
          LinkTool()
      text body markup="markdown" testId="caption" data-markdown-preview="true" data-markdown-links="true" data-markdown-tables="true"
      text edits.toString() testId="edits"
      text offset.toString() testId="offset"
      text range testId="range"
      text facts testId="facts"
      text selected testId="selected"

component LinkTool:
  state armed = true
  action apply:
    let insert = armed
    armed = false
    if insert:
      format("draft", "link", "https://example.org/plan")
  view:
    button "Apply link" press=apply

`);
    const built=Bun.spawnSync([cli,'--static-web','build',app,...dev?['--dev']:[],'--out',out,'--json']);
    expect(built.exitCode,built.stdout.toString().slice(0,1400)).toBe(0);
    writeFileSync(out+'.json',built.stdout);
    const serve=staticPublication(out);
    browser=await suiteBrowser();
    const page=await browser.newPage();
    page.setDefaultTimeout(4000);
    const errors=[];
    page.on('pageerror',e=>errors.push(e.message));
    await page.route('https://editor.example/**',async route=>{
      const {found}=await serve(new URL(route.request().url()).pathname);
      if(!found)return route.abort();
      const headers={'Content-Type':found.policy?'text/html; charset=utf-8':'text/javascript'};
      if(found.policy)headers['Content-Security-Policy']=found.policy;
      await route.fulfill({body:found.body,headers});
    });
    await page.addInitScript(()=>{
      const instantiate=WebAssembly.instantiate;
      const ready=new Promise(resolve=>window.releaseEditor=resolve);
      WebAssembly.instantiate=async(...args)=>{await ready;return instantiate(...args)};
    });
    await page.goto('https://editor.example/');
    if(styled)await page.getByRole('button',{name:'Edit',exact:true}).click();
    const field=page.getByRole('textbox',{name:'Draft'}),reader=page.getByTestId('reader');
    const value=()=>field.evaluate(n=>n.value);
    const show=(id,text)=>until(async()=>await page.getByTestId(id).textContent()===text,id+'='+text);
    await field.focus();
    await field.evaluate(n=>n.setSelectionRange(1,3));
    await show('range','loading 1/3');
    await page.evaluate(()=>window.releaseEditor());
    await reader.locator('span').first().waitFor();
    await show('range','1/3');
    await page.getByRole('button',{name:'Bold'}).click();
    expect(await value()).toBe('(**🐱**)');
    await show('offset','5');
    await show('facts','bold');
    await reader.evaluate(n=>getSelection().selectAllChildren(n.children[1]));
    await show('selected','3/5');
    await field.press('ControlOrMeta+z');
    expect(await value()).toBe('(🐱)');
    await field.evaluate(n=>n.setSelectionRange(1,3));
    await field.press('ControlOrMeta+b');
    expect(await value()).toBe('(**🐱**)');
    await field.press('ControlOrMeta+z');
    await field.press('ControlOrMeta+Shift+z');
    expect(await value()).toBe('(**🐱**)');
    const edits=async()=>Number(await page.getByTestId('edits').textContent());
    const rows=Array(32).fill('🐱 &lt; <em>café</em>');
    const source='('+rows.join('\n')+')',bold='('+rows.map(s=>'**'+s+'**').join('\n')+')';
    await field.fill(source);
    await field.evaluate(n=>n.setSelectionRange(1,n.value.length-1));
    const before=await edits();
    // Count native inputs before the editor can coalesce them. Slicing
    // the draft and the insertion should visit each string at most once.
    const finish=await field.evaluateHandle(n=>{
      let native=0,units=0;
      const slice=String.prototype.slice;
      const count=e=>{
        if(e.target!==n)return;
        String.prototype.slice=slice;
        if(e.isTrusted)native++;
      };
      window.addEventListener('input',count,true);
      String.prototype.slice=function(...args){
        const part=slice.apply(this,args);
        units+=part.length;
        return part;
      };
      return ()=>{
        String.prototype.slice=slice;
        window.removeEventListener('input',count,true);
        return {native,units};
      };
    });
    await page.keyboard.press('ControlOrMeta+b');
    const work=await finish.evaluate(read=>read());
    expect(await value()).toBe(bold);
    expect(await edits()).toBe(before+1);
    expect(work.native).toBe(styled?0:1);
    expect(work.units).toBeLessThanOrEqual(source.length+bold.length);
    await show('offset',String(bold.length-3));
    expect(await field.evaluate(n=>[n.selectionStart,n.selectionEnd])).toEqual([3,bold.length-3]);
    await field.press('ControlOrMeta+z');
    expect(await value()).toBe(source);
    await field.press('ControlOrMeta+Shift+z');
    expect(await value()).toBe(bold);
    expect(await edits()).toBe(before+3);
    if(!styled&&!dev){
      // Assigning the final value can hide a lost undo step on either fallback.
      for(const [line,refuse] of [['a\0b',false],['ab',true]]){
        await field.fill(line+'\nc');
        await field.press('ControlOrMeta+a');
        const count=await edits();
        if(refuse)await page.evaluate(()=>{
          const exec=document.execCommand.bind(document);
          document.execCommand=(name,...args)=>name!=='insertHTML'&&exec(name,...args);
        });
        try{await field.press('ControlOrMeta+b')}
        finally{if(refuse)await page.evaluate(()=>delete document.execCommand)}
        expect(await value()).toBe('**'+line+'**\n**c**');
        expect(await edits()).toBe(count+1);
        await field.press('ControlOrMeta+z');
        expect(await value()).toBe(line+'\nc');
      }
    }
    await field.fill('1. one\n2. two\n3. three');
    await field.evaluate(n=>n.setSelectionRange(6,6));
    const listed=await edits();
    await field.press('Enter');
    expect(await value()).toBe('1. one\n2. \n3. two\n4. three');
    expect(await edits()).toBe(listed+1);
    await show('offset','10');
    await field.fill('- task');
    await field.press('Enter');
    expect(await value()).toBe('- task\n- ');
    await field.fill('🐱');
    const paragraph=await edits();
    await field.press('Enter');
    expect(await value()).toBe('🐱\n\n');
    expect(await edits()).toBe(paragraph+1);
    await show('offset','4');
    await field.press('ControlOrMeta+z');
    expect(await value()).toBe('🐱');
    expect(await field.evaluate(n=>[n.selectionStart,n.selectionEnd])).toEqual([2,2]);
    await field.press('Shift+Enter');
    expect(await value()).toBe('🐱\n');
    const virtualReturn=isComposing=>field.evaluate((n,isComposing)=>
      n.dispatchEvent(new InputEvent('beforeinput',{cancelable:true,isComposing,inputType:'insertLineBreak'})),isComposing);
    expect(await virtualReturn(true)).toBe(true);
    expect(await virtualReturn(false)).toBe(false);
    expect(await value()).toBe('🐱\n\n\n');
    await field.fill('**drag**!');
    const box=await reader.locator('span').first().boundingBox(),y=box.y+box.height/2;
    await page.mouse.click(box.x+1,y);
    await show('selected','2/2');
    await page.mouse.down();
    await page.mouse.move(box.x+box.width-1,y,{steps:4});
    expect(await page.getByTestId('selected').textContent()).toBe('2/2');
    await page.mouse.up();
    await show('selected','2/6');
    await page.evaluate(()=>{
      window.targets=[];
      window.open=(...args)=>targets.push(args);
      navigator.canShare=()=>true;
      navigator.share=async data=>targets.push(data);
    });
    for(const value of ['javascript:alert(1)','//example.org','/\\example.org','https://user:pass@example.org','/item/1']){
      await field.fill(value);
      for(const name of ['Open','Share'])await page.getByRole('button',{name,exact:true}).click();
    }
    expect(await page.evaluate(()=>targets)).toEqual([
      ['https://editor.example/item/1','_blank','noopener,noreferrer'],
      {title:'Draft',url:'https://editor.example/item/1'}
    ]);
    await field.fill('Reference');
    await field.press('ControlOrMeta+a');
    const apply=page.getByRole('button',{name:'Apply link'});
    await apply.click();
    expect(await value()).toBe('[Reference](https://example.org/plan)');
    await field.fill('Other');
    await apply.click();
    expect(await value()).toBe('Other');
    if(styled){
      await field.fill('**🐱**!');
      expect(await field.innerText()).toBe('🐱!');
      expect(await field.locator('span').first().evaluate(n=>getComputedStyle(n).fontWeight)).toBe('700');
      await field.evaluate(n=>n.setSelectionRange(4,4));
      await field.press('Backspace');
      expect(await value()).toBe('!');
      await field.press('ControlOrMeta+z');
      expect(await value()).toBe('**🐱**!');
      const ime=await page.context().newCDPSession(page);
      await ime.send('Input.imeSetComposition',{text:'に',selectionStart:1,selectionEnd:1});
      expect(await value()).toBe('**🐱に**!');
      await ime.send('Input.insertText',{text:'日本'});
      expect(await value()).toBe('**🐱日本**!');
      await show('reader','🐱日本!');
      await ime.detach();
      await field.press('ControlOrMeta+z');
      expect(await value()).toBe('**🐱**!');
      await field.fill('**abcd**');
      await field.evaluate(n=>n.setSelectionRange(3,5));
      await field.press('ControlOrMeta+x');
      expect(await value()).toBe('**ad**');
      await field.press('ControlOrMeta+v');
      expect(await value()).toBe('**abcd**');
      for(const blur of [true,false]){
        await field.fill('A');
        await field.evaluate((n,blur)=>{
          n.dispatchEvent(new CompositionEvent('compositionstart'));
          n.textContent='A字';
          n.dispatchEvent(new InputEvent('input',{data:'字',isComposing:true,inputType:'insertCompositionText'}));
          if(blur)n.blur();
          else n.dispatchEvent(new InputEvent('input',{data:'字',inputType:'insertText'}));
          n.dispatchEvent(new CompositionEvent('compositionend',{data:'字'}));
        },blur);
        await show('reader','A字');
        await field.press('End');await field.press('b');
        expect(await value()).toBe('A字b');
      }
    }
    const caption=page.getByTestId('caption');
    for(const href of ['javascript:alert(1)','data:text/html,hi','//bad.test','https://a:b@bad.test']){
      await field.fill('[label]('+href+')');
      expect(await reader.locator('a').count()).toBe(0);
    }
    await field.fill('[<img src=x>](https://example.org/plan)\n\nMore');
    const link=reader.getByRole('link');
    expect(await link.getAttribute('href')).toBe('https://example.org/plan');
    expect(await link.getAttribute('rel')).toContain('noopener');
    expect(await reader.locator('img').count()).toBe(0);
    expect(await caption.locator('a').count()).toBe(0);
    await show('caption','<img src=x>');
    await field.fill('**'+'海'.repeat(6000)+'**');
    expect((await reader.textContent()).length).toBe(6000);
    const table='| Area | Cost |\n| --- | ---: |\n| 😀 | **10** |';
    await field.fill(table);
    expect(await reader.locator('.exact-markdown-table th').allTextContents()).toEqual(['Area','Cost']);
    expect(await reader.locator('td').allTextContents()).toEqual(['😀','10']);
    expect(await reader.locator('td').last().evaluate(node=>node.style.textAlign)).toBe('right');
    await show('caption','Area · Cost');
    await reader.locator('td').last().evaluate(node=>getSelection().selectAllChildren(node));
    const start=table.indexOf('10');
    await show('selected',start+'/'+(start+2));

    const mixed=readFileSync(join(fixture,'table-and-image.md'),'utf8').trimEnd();
    await field.fill(mixed);
    expect(await reader.locator('table').count()).toBe(1);
    expect(await reader.locator('th,td').allTextContents()).toEqual(['Area','Cost','East','10']);
    expect(await reader.locator('img').count()).toBe(0);
    expect(await reader.locator('a').allTextContents()).toEqual(['link']);
    expect(await reader.innerText()).toEndWith('A code block\n\nx');
    await reader.getByText('x',{exact:true}).evaluate(node=>getSelection().selectAllChildren(node));
    const alt=mixed.indexOf('![x]')+2;
    await show('selected',alt+'/'+(alt+1));
    await show('caption','Title');
    await field.fill(table+'\n\n![x](image.png)');
    expect(await reader.locator('td').allTextContents()).toEqual(['😀','10']);
    await show('caption','Area · Cost');
    expect(errors).toEqual([]);
  }finally{
    await browser?.close();
    rmSync(app,{recursive:true,force:true});
  }
},30000);

test('a reader grants same-origin workers only with an inventoried app worker', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-owned-worker-'));
  const out = join(app, 'site');
  try {
    await Bun.write(join(app, 'modules/web/index.mjs'),'export function implementation(){return {load:()=>"hi"}}');
    await Bun.write(join(app, 'modules/web/work.mjs'),'postMessage("ok")');
    writeFileSync(join(app, 'app.contract'), `component App:
  resource content = load() as shape string
  view:
    text content markup="markdown"
`);
    function build(worker, destination = out) {
      writeFileSync(join(app, 'app.json'),JSON.stringify({
        app:{id:'dev.test.worker',name:'Test'}, modules:['app-sources'],
        web_live_markdown:true, web_source_worker:worker,
      }));
      return Bun.spawnSync([cli,'--static-web','build',app,'--out',destination,'--json']);
    }
    for (const name of ['missing.mjs','../work.mjs','index.mjs']) {
      const invalid = build(name);
      expect(invalid.exitCode).not.toBe(0);
      expect(invalid.stdout.toString()).toContain('web_source_worker');
    }
    const result = build('work.mjs');
    expect(result.exitCode,result.stdout.toString().slice(0,850)).toBe(0);
    writeFileSync(out+'.json',result.stdout);
    const {found} = await staticPublication(out)('/');
    expect(found.policy).toContain("worker-src 'self';");
    const record = JSON.parse(result.stdout);
    let digest = record.receipt.input.inputs_sha256;
    for (const [file, source] of [['index.mjs', 'export function implementation(){return {load:()=>"yo"}}'],
                                  ['work.mjs', 'postMessage("go")']]) {
      writeFileSync(join(app, 'modules/web', file), source);
      const rebuilt = build('work.mjs', out + '-' + file);
      expect(rebuilt.exitCode).toBe(0);
      const next = JSON.parse(rebuilt.stdout).receipt.input.inputs_sha256;
      expect(next).not.toBe(digest);
      digest = next;
    }
    delete record.result.reader_worker;
    writeFileSync(out+'.json',JSON.stringify(record));
    expect(() => staticPublication(out)).toThrow('Invalid recorded policy');
  } finally { rmSync(app,{recursive:true,force:true}); }
},30000);

test('a stream callback alone can send ordered world messages',async()=>{
  const app=mkdtempSync(join(tmpdir(),'exact-stream-world-'));
  const out=join(app,'site');
  let browser;
  try{
    writeFileSync(join(app,'app.json'),JSON.stringify({
      app:{id:'dev.exact.stream',name:'Stream'},name:'Stream',
      event_streams:{row:{on_event:'sendEdit'}},web_worlds:{world:{dir:'world'}},
    }));
    writeFileSync(join(app,'app.contract'),`type Row = { text: string }
type Game = { live: bool }
source edits() -> Row:
  origin serving
  url "/edits"
component App:
  resource game = exactSurface("world") as shape Game
  resource row = edits() when game.live as shape Row else empty()
  action sendEdit:
    sendGameMessage("world", "edit", row.text)
  view:
    canvas surface=world() width=100 height=100 aria-label="Preview"
`);
    mkdirSync(join(app,'world'));
    writeFileSync(join(app,'world/bridge.json'),JSON.stringify({files:['embed.mjs'],messagesIn:{edit:'Str'}}));
    writeFileSync(join(app,'world/embed.mjs'),`export function mount(canvas,{onRecord}){
      window.log=[];
      return {
        ready:Promise.resolve().then(()=>{onRecord({live:true},1);return true}),
        send(topic,value){log.push([topic,value])},
        close(){}
      }
    }`);
    const built=Bun.spawnSync([cli,'--static-web','build',app,'--out',out,'--json']);
    expect(built.exitCode,built.stdout.toString().slice(0,1000)).toBe(0);
    writeFileSync(out+'.json',built.stdout);
    const serve=staticPublication(out);
    browser=await suiteBrowser();
    const page=await browser.newPage();
    const errors=[];
    page.on('pageerror',e=>errors.push(e.message));
    await page.route('**/*',async route=>{
      const path=new URL(route.request().url()).pathname;
      if(path==='/edits')return route.fulfill({contentType:'text/event-stream',body:frame('first')+frame('second')});
      const {found}=await serve(path);
      if(!found)return route.abort();
      return route.fulfill({contentType:path==='/'?'text/html':'text/javascript',body:found.body});
    });
    await page.goto('https://stream.example/');
    await until(async()=>errors.length || await page.evaluate(()=>window.log?.length>=2),'both messages');
    expect(errors).toEqual([]);
    expect(await page.evaluate(()=>window.log)).toEqual([['edit','first'],['edit','second']]);
  }finally{
    await browser?.close();
    rmSync(app,{recursive:true,force:true});
  }
},30000);

for (const [gated, shell] of [[false, false], [true, false], [true, true]]) test(
  `read-only routed transcript from a serving source, gated=${gated} shell=${shell}`, async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-routed-feed-'));
  const out = join(app, 'site');
  let browser;
  try {
    const config = JSON.parse(readFileSync('apps/hello/app.json', 'utf8'));
    if (shell) config.web_routes = {client_shell: true};
    writeFileSync(join(app, 'app.json'), JSON.stringify({...config, web_live_markdown: true}));
    writeFileSync(join(app, 'app.contract'), `routes nav:
  home "/"
type Message = { id: string, text: string }
type Feed = { entries: Message[] }
source feed() -> Feed:
  origin serving
  url "/feed"
  method "GET"
component App:
  ${gated ? 'state ready = true\n  ' : ''}resource replies = feed()${gated ? ' when ready' : ''} as shape Feed else empty()
  view:
    column:
      for entry in replies.entries key=entry.id:
        text entry.id
        text entry.text markup="markdown" testId="reply"
`);
    for (const args of [['check', 'web', 'app.contract'], ['--static-web', 'build', '.', '--out', out]]) {
      const result = Bun.spawnSync([cli, ...args, '--json'], {cwd: app});
      expect(result.exitCode, result.stdout.toString().slice(0, 900)).toBe(0);
      if (args[0] === '--static-web') writeFileSync(out + '.json', result.stdout);
    }
    const serve = staticPublication(out);
    expect((await serve('/')).found.policy).toContain("'wasm-unsafe-eval'");
    browser = await suiteBrowser();
    const page = await browser.newPage();
    page.setDefaultTimeout(4000);
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.route('https://transcript.example/**', async route => {
      const path = new URL(route.request().url()).pathname;
      if (path === '/feed') {
        return route.fulfill({json: {entries: [{id: '**literal**', text: '**reply**'}]}});
      }
      const {found} = await serve(path);
      if (!found) return route.abort();
      const headers = {'Content-Type': found.policy ? 'text/html; charset=utf-8' : 'text/javascript'};
      if (found.policy) headers['Content-Security-Policy'] = found.policy;
      await route.fulfill({body: found.body, headers});
    });
    await page.goto('https://transcript.example/');
    const formatted = page.getByTestId('reply').locator('span').first();
    await formatted.waitFor();
    expect(await formatted.textContent()).toBe('reply');
    expect(await formatted.evaluate(n => Number(getComputedStyle(n).fontWeight))).toBeGreaterThan(500);
    expect(await page.getByText('**literal**', {exact: true}).count()).toBe(1);
    expect(errors).toEqual([]);
  } finally {
    await browser?.close();
    rmSync(app, {recursive: true, force: true});
  }
});

test('a routed live reader does not enable event streams', () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-routed-stream-'));
  try {
    writeFileSync(join(app, 'app.json'), readFileSync(join(fixture, 'app.json')));
    const source = readFileSync(join(fixture, 'app.contract'), 'utf8');
    writeFileSync(join(app, 'app.contract'), 'routes nav:\n  home "/"\n\n' + source);
    const checked = Bun.spawnSync([cli, 'check', 'web', 'app.contract', '--json'], {cwd: app});
    expect(checked.exitCode).toBe(1);
    expect(checked.stdout.toString()).toContain('Live replies require a standalone web entry');
  } finally {
    rmSync(app, {recursive: true, force: true});
  }
});

for (const shell of [true, false]) test('a late transcript cannot replace the active visit across Back and Forward, shell=' + shell, async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-routed-visits-'));
  const out = join(app, 'site');
  let browser;
  const held = Promise.withResolvers();
  try {
    const config = JSON.parse(readFileSync('apps/hello/app.json', 'utf8'));
    writeFileSync(join(app, 'app.json'), JSON.stringify({...config, web_live_markdown: true, ...(shell ? {web_routes: {client_shell: true}} : {})}));
    writeFileSync(join(app, 'app.contract'), `routes nav:
  home "/"
    detail "/other"
type Message = { id: string, text: string }
type Feed = { entries: Message[] }
source feed(room: string) -> Feed:
  origin serving
  url "/feed/{room}"
  method "GET"
component App:
  resource replies = feed(top(nav).name) as shape Feed else empty()
  action visit:
    nav = push(nav, "/other")
  view:
    main:
      button "Visit" press=visit
      text top(nav).name testId="room"
      for entry in replies.entries key=entry.id:
        text entry.text markup="markdown" testId="reply"
`);
    const result = Bun.spawnSync([cli, '--static-web', 'build', '.', '--out', out, '--json'], {cwd:app});
    expect(result.exitCode, result.stdout.toString().slice(0, 1200)).toBe(0);
    writeFileSync(out + '.json', result.stdout);
    const serve = staticPublication(out);
    browser = await suiteBrowser();
    const page = await browser.newPage();
    page.setDefaultTimeout(4500);
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    let first = true;
    const started = Promise.withResolvers();
    const finished = Promise.withResolvers();
    await page.route('https://transcript.example/**', async route => {
      const path = new URL(route.request().url()).pathname;
      if (path.startsWith('/feed/')) {
        const delay = path === '/feed/home' && first;
        if (delay) {
          first = false;
          started.resolve();
          await held.promise;
        }
        const text = delay ? 'stale' : path.slice('/feed/'.length);
        try {
          await route.fulfill({json:{entries:[{id:'same',text:'**' + text + '**'}]}});
        } finally {
          if (delay) finished.resolve();
        }
        return;
      }
      const {found} = await serve(path);
      if (!found) return route.abort();
      const headers = {'Content-Type':found.policy?'text/html; charset=utf-8':'text/javascript'};
      if (found.policy) headers['Content-Security-Policy'] = found.policy;
      await route.fulfill({body:found.body,headers});
    });
    await page.goto('https://transcript.example/');
    await started.promise;
    const show = async (name, path) => {
      await page.waitForURL('https://transcript.example' + path);
      await page.getByTestId('reply').locator('span').filter({hasText:name}).first().waitFor();
      expect(await page.getByTestId('room').textContent()).toBe(name);
      expect(await page.getByTestId('reply').allTextContents()).toEqual([name]);
    };
    await page.getByRole('button',{name:'Visit'}).click();
    await show('detail','/other');
    held.resolve();
    await finished.promise;
    await show('detail','/other');
    await page.goBack();
    await show('home','/');
    await page.goForward();
    await show('detail','/other');
    expect(errors).toEqual([]);
  } finally {
    held.resolve();
    await browser?.close();
    rmSync(app,{recursive:true,force:true});
  }
},30000);
