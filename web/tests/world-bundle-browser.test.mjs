import {expect, test} from 'bun:test';
import {mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady, webPublisher} from './support/browser.mjs';

test.each(['plain', 'viewport', 'viewport list', 'late', 'prefixed', 'prefixed late'])('a %s page owns the startup, messages and retirement of its bundled game', async kind=>{
  const tmp=mkdtempSync(join(tmpdir(),'exact-world-'));
  let browser, server;
  try {
    const bundle=join(tmp,'preview'), late=kind.endsWith('late');
    const prefix=kind.startsWith('prefixed')?'/games/vfx':'';
    const entry=prefix?'/scenes/preview/':'/';
    let out=join(tmp,'site');
    mkdirSync(bundle);
    writeFileSync(join(bundle,'bridge.json'),JSON.stringify({
      files:['bridge.json','embed.mjs',...(late?['game.wasm']:[])],
      messagesIn:{edit:{record:[['patch',{record:[['value','I32']]}],['file','Str']]},zoom:'F32'}
    }));
    writeFileSync(join(bundle,'embed.mjs'),`
      export function mount(canvas,options){
        const mounts=window.mounts??=[];
        let settle,fail;
        const ready=new Promise((ok,no)=>{settle=ok;fail=no;});
        const state={canvas,options,settle,fail,posts:[],scales:[],closes:0,keys:[]};
        const key=event=>{if (!event.defaultPrevented) state.keys.push(event.code)};
        options.keyTarget.addEventListener('keydown',key);
        canvas.width=options.renderScale*320;canvas.height=options.renderScale*180;
        mounts.push(state);
        return {ready,
          onFrame(listener){state.frame=listener;},
          async renderScale({renderScale}){
            state.scales.push(renderScale);
            const box=canvas.getBoundingClientRect();
            if(!box.width||!box.height)throw Error('resize before the canvas has a size');
            canvas.width=renderScale*320;
            canvas.height=renderScale*180;
          },
          close(){options.keyTarget.removeEventListener('keydown',key);state.closes++;},post(value){state.posts.push(value);},
          send(topic,value){
            state.posts.push([topic,value]);
            if(topic==='zoom')return new Promise((resolve,reject)=>{state.accept=resolve;state.reject=reject;});
          }};
      }
    `);
    writeFileSync(join(tmp,'app.json'),JSON.stringify({name:'World',app:{id:'dev.exact.world',name:'World'},web_shortcuts:{},web_worlds:{world:{dir:'preview',wait_for_bundle:late,input_outcomes:kind==='plain',url_prefix:prefix||undefined}}}));
    const viewport=kind.startsWith('viewport'), grouped=kind==='viewport list';
    writeFileSync(join(tmp,'app.contract'),`type Display = {
  devicePixelRatio: number,
}
type Hud = {
  count: number,
}
type Patch = {
  value: number,
}
type Edit = {
  file: string,
  patch: Patch,
}
type Size = {
  pixelWidth: number?,
  pixelHeight: number?,
}
component App:
  ${viewport ? 'resource screen = exactViewport() as shape Display' : ''}
  ${grouped ? 'state slots = [1]' : ''}
  resource pixels = exactCanvasPerformance("world") as shape Size
  state scale = 1
  state revision = 3
  state visible = true
  state event = ""
  state errorText = ""
  resource hud = exactSurface("world") as shape Hud
  action shrink:
    scale = scale / 2
  action toggle:
    visible = !visible
  action post:
    postMessage("add", "world")
    sendGameMessage("world", "edit", Edit(file="table", patch=Patch(value=revision)))
    sendGameMessage("world", "zoom", 0.5, revision.toString())
  action start:
    sendGameMessage("world", "zoom", 1, "a")
  action message(value: string):
    event = value
    if value == "{\\"type\\":\\"inputAccepted\\",\\"topic\\":\\"zoom\\",\\"requestId\\":\\"a\\"}":
      sendGameMessage("world", "zoom", 0.25, "b")
    if value == "{\\"type\\":\\"inputReady\\"}":
      sendGameMessage("world", "zoom", 0.25, "retry")
  action problem(value: string):
    errorText = value
  view:
    column:
      button "Start" testId="start" press=start
      button "Shrink" testId="shrink" aria-keyshortcuts="Space" press=shrink
      button "Toggle" testId="toggle" press=toggle
      if visible:
        canvas surface=world(seed=7, renderScale=scale) width=180 height=120 cursor="grab" aria-label="Preview" message=message error=problem:
          :active:
            cursor="grabbing"
          :focus-visible:
            ${late ? '' : 'outline="2px solid #ff0000"\n            outline-offset=2'}
            box-shadow="0 0 0 3px #336699"
          button "Add" testId="post" press=post
        ${grouped ? 'for slot in slots key=slot:\n          text slot.toString() testId="neighbor"' : ''}
      ${viewport ? 'text screen.devicePixelRatio.toString() testId="ratio"' : ''}
      text hud.count.toString() testId="count"
      text (match failure(hud) { case some(why) => why.code, case none => "" }) testId="failure-code"
      text (match failure(hud) { case some(why) => why.reason, case none => "" }) testId="failure-reason"
      text (match pixels.pixelWidth { case some(w) => w, case none => 0 }).toString() testId="pixels"
      text event testId="event"
      text errorText testId="error"
`);
    const build=()=>Bun.spawnSync([webPublisher(process.env.EXACT_WEB_PUBLISHER),'--static-web','build',tmp,'--out',out,'--json',...(late?['--dev']:[])]);
    const built=build();
    expect(built.exitCode,built.stdout.toString()+built.stderr.toString()).toBe(0);
    if(kind==='plain'){
      const contract=join(tmp,'app.contract'), original=readFileSync(contract,'utf8');
      for(const [call,reason] of [
        ['sendGameMessage("world", "absent", 7)','no declared inbound topic absent'],
        ['sendGameMessage("world", "zoom", "large")','does not match game shape'],
        ['sendGameMessage("world", "edit", Patch(value=3))','different fields'],
        ['sendGameMessage("world", event, 7)','literal nonempty topic'],
        ['sendGameMessage("world", "zoom", 0.5, 17)','request ID must be a string'],
      ]){
        writeFileSync(contract,original.replace('sendGameMessage("world", "zoom", 0.5, revision.toString())',call));
        const refused=Bun.spawnSync([webPublisher(process.env.EXACT_WEB_PUBLISHER),'--static-web','build',tmp,'--out',join(tmp,'refused'),'--json']);
        expect(refused.exitCode).not.toBe(0);
        expect(refused.stdout.toString()).toContain(reason);
      }
      writeFileSync(contract,original);
      const manifest=join(tmp,'app.json'), config=JSON.parse(readFileSync(manifest,'utf8'));
      config.web_worlds.world.url_prefix='/games/../';
      writeFileSync(manifest,JSON.stringify(config));
      const invalid=build();
      expect(invalid.exitCode).not.toBe(0);
      const [finding]=JSON.parse(invalid.stdout.toString()).findings;
      expect(finding.message).toContain('invalid url_prefix');
      expect(finding.fixes[0].title).toContain('web_worlds.world.url_prefix');
    }
    let firstMarker;
    const requested=new Promise(resolve=>{firstMarker=resolve;});
    server=Bun.serve({hostname:'127.0.0.1',port:0,async fetch(req){
      const pathname=new URL(req.url).pathname;
      if(!pathname.startsWith(prefix+'/'))return new Response(null,{status:404});
      const path=pathname.slice(prefix.length);
      if(path.startsWith('/worlds/ready/'))firstMarker(path);
      const file=Bun.file(join(out,path===entry?'index.html':path));
      if(!await file.exists())return new Response(null,{status:404});
      return new Response(file,{headers:{'Content-Type':path.endsWith('.mjs')?'text/javascript':'text/html'}});
    }});
    browser=await cdpBrowser();
    const {sessionId}=await browser.page('about:blank');
    const evaluate=async expression=>{
      const {result,exceptionDetails}=await browser.cdp.send('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true},sessionId);
      if(exceptionDetails)throw Error(exceptionDetails.exception?.description??exceptionDetails.text);
      return result.value;
    };
    const wait=(name,signal)=>fixtureReady({evaluate},name,signal);
    await browser.cdp.send('Page.navigate',{url:new URL(prefix+entry,server.url).href},sessionId);
    if(late){
      const marker=await requested;
      expect(JSON.parse(readFileSync(join(out,marker),'utf8'))).toBeNull();
      await evaluate("document.querySelector('[data-testid=toggle]').click()");
      writeFileSync(join(bundle,'game.wasm'),new Uint8Array([0,97,115,109]));
      out=join(tmp,'ready-site');
      const ready=build();
      expect(ready.exitCode,ready.stdout.toString()).toBe(0);
      expect(JSON.parse(readFileSync(join(out,marker),'utf8'))).toMatch(/^[a-f0-9]{64}$/);
      expect(await evaluate('window.mounts?.length??0')).toBe(0);
      await evaluate("document.querySelector('[data-testid=toggle]').click()");
    }
    await wait('first mount','window.mounts?.length===1');
    expect(await evaluate("const id=n=>document.querySelector('[data-testid='+n+']'); mounts[0].options.seed")).toBe(7);
    if(viewport)expect(await evaluate("Number(id('ratio').textContent)===devicePixelRatio")).toBe(true);
    expect(await evaluate("mounts[0].canvas.parentElement.inert")).toBe(true);
    if(grouped)expect(await evaluate("id('neighbor').textContent")).toBe('1');
    if(kind==='plain'){
      await evaluate("id('start').click()");
      expect(await evaluate("JSON.parse(id('event').textContent)")).toEqual({type:'inputRefused',topic:'zoom',requestId:'a'});
      expect(await evaluate("mounts[0].posts")).toEqual([]);
    }
    await evaluate("id('toggle').click()");
    if(grouped)expect(await evaluate("id('neighbor')")).toBeNull();
    await evaluate("id('toggle').click()");
    await wait('replacement mount','mounts.length===2');
    expect(await evaluate('mounts[0].closes')).toBe(1);
    await evaluate("mounts[0].options.onRecord({count:99},8);mounts[0].options.onMessage('retired',99);mounts[0].settle(true)");
    expect(await evaluate("[id('count').textContent,id('event').textContent,mounts[1].canvas.parentElement.inert]")).toEqual(['0',kind==='plain'?JSON.stringify({type:'inputRefused',topic:'zoom',requestId:'a'}):'',true]);
    expect(await evaluate("[mounts[1].options.renderScale,id('pixels').textContent]")).toEqual([1,'0']);
    await evaluate(`const sheet=document.createElement('style');
      sheet.textContent='html.hide-world :has(> canvas[data-exact-world]){display:none!important}';
      document.head.append(sheet);
      const hide=value=>document.documentElement.classList.toggle('hide-world',value);
      hide(true);id('shrink').click()`);
    expect(await evaluate('mounts[1].scales')).toEqual([]);
    await evaluate("mounts[1].options.onRecord({count:3},1);mounts[1].options.onRecord({count:2},1);mounts[1].settle(true)");
    await wait('ready HUD',"!mounts[1].canvas.parentElement.inert && id('count').textContent==='3'");
    expect(await evaluate("[mounts[1].canvas.getBoundingClientRect().width,mounts[1].scales,id('error').textContent]")).toEqual([0,[],'']);
    await evaluate("hide(false)");
    if(late){
      await evaluate("document.addEventListener('exactgameframe',e=>window.lastFrame=e.detail);mounts[1].frame({fps:60})");
      expect(await evaluate('lastFrame')).toEqual({fps:60});
    }
    await wait('scale changed during startup','mounts[1].scales.length===1');
    expect(await evaluate(`const backing=mounts[1].canvas, wrapper=backing.parentElement;
      backing.focus(); [backing.matches(':focus-visible'), getComputedStyle(wrapper).boxShadow.includes('rgb(51, 102, 153)')]`)).toEqual([true,true]);
    if(late){
      expect(await evaluate('getComputedStyle(backing).outlineStyle')).not.toBe('none');
    }else{
      expect(await evaluate("[getComputedStyle(wrapper).outlineStyle,getComputedStyle(wrapper).outlineOffset]")).toEqual(['solid','2px']);
      expect(await evaluate('getComputedStyle(backing).outlineStyle')).toBe('none');
    }
    const point=await evaluate(`const rect=backing.getBoundingClientRect(), x=rect.right-8, y=rect.bottom-8;
      [x,y,document.elementFromPoint(x,y)===backing]`);
    expect(point[2]).toBe(true);
    const [x,y]=point;
    const mouse=(type,buttons)=>browser.cdp.send('Input.dispatchMouseEvent',{type,x,y,button:'left',buttons,clickCount:1},sessionId);
    const cursor=()=>evaluate('getComputedStyle(backing).cursor');
    expect(await cursor()).toBe('grab');
    expect(await evaluate("id('post').focus(); document.activeElement===id('post')")).toBe(true);
    await mouse('mousePressed',1);
    expect(await evaluate('document.activeElement===backing')).toBe(true);
    expect(await cursor()).toBe('grabbing');
    await mouse('mouseReleased',0);
    expect(await cursor()).toBe('grab');
    if(kind==='plain'){
      await mouse('mousePressed',1);
      expect(await cursor()).toBe('grabbing');
      expect(await evaluate(`const cover=document.body.appendChild(document.createElement('iframe'));
        let windowBlur=false;
        window.addEventListener('blur',e=>{windowBlur=e.isTrusted && e.target===window},{once:true});
        cover.contentDocument.body.tabIndex=0;cover.contentDocument.body.focus();windowBlur`)).toBe(true);
      expect(await cursor()).toBe('grab');
      await evaluate('cover.remove()');
      await mouse('mouseReleased',0);
    }
    await browser.cdp.send('Emulation.setTouchEmulationEnabled',{enabled:true},sessionId);
    const touch=(type,touchPoints)=>browser.cdp.send('Input.dispatchTouchEvent',{type,touchPoints},sessionId);
    await touch('touchStart',[{x,y}]);
    expect(await cursor()).toBe('grabbing');
    await touch('touchCancel',[]);
    await wait('cursor after cancellation',"getComputedStyle(backing).cursor==='grab'");
    expect(await evaluate(`id('post').focus(); getComputedStyle(wrapper).boxShadow.includes('rgb(51, 102, 153)')`)).toBe(false);
    expect(await evaluate(`const gameKey=(key,code)=>mounts[1].canvas.dispatchEvent(new KeyboardEvent('keydown',{key,code,bubbles:true,cancelable:true}));
      [gameKey(' ','Space'),gameKey('w','KeyW'),mounts[1].keys]`)).toEqual([false,true,['KeyW']]);
    await wait('scale changed on the running worker','mounts[1].scales.length===2');
    await wait('Contract reads the backing width',"id('pixels').textContent==='80'");
    expect(await evaluate('[mounts.length,mounts[1].scales,mounts[1].closes]')).toEqual([2,[0.5,0.25],0]);
    await evaluate("hide(true);id('shrink').click();id('shrink').click()");
    expect(await evaluate("[mounts[1].scales,id('error').textContent]")).toEqual([[0.5,0.25],'']);
    await evaluate('hide(false)');
    await wait('latest scale after reveal','mounts[1].scales.length===3');
    expect(await evaluate('[mounts.length,mounts[1].scales,mounts[1].canvas.width]')).toEqual([2,[0.5,0.25,0.0625],20]);
    await evaluate("id('post').click();mounts[1].options.onMessage('edit',{value:7})");
    expect(await evaluate("[mounts[1].posts,JSON.parse(id('event').textContent)]")).toEqual([
      ['add',['edit',{file:'table',patch:{value:3}}],['zoom',0.5]],{topic:'edit',payload:{value:7}}
    ]);
    await evaluate("mounts[1].options.onMessage('wide',{id:9007199254740991n})");
    expect(await evaluate("JSON.parse(id('event').textContent).payload.id")).toBe(Number.MAX_SAFE_INTEGER);
    await evaluate("mounts[1].options.onMessage('wide',{id:9007199254740993n});mounts[1].options.onMessage('next',7)");
    expect(await evaluate("[id('error').textContent.includes('safe integer'),JSON.parse(id('event').textContent).topic]")).toEqual([true,'next']);
    await evaluate("mounts[1].options.onMessage('invalid',[Infinity])");
    expect(await evaluate("id('error').textContent")).toContain('finite number');
    const blocked = `const w=mounts[1]; w.reject(Object.assign(Error('wait for capacity'),{
      code:'game.input-capacity',topic:'zoom',limit:'messages',ready:new Promise(resolve=>w.release=resolve)
    }))`;
    await evaluate('(()=>{'+blocked+'})()');
    await wait('correlated refusal', "id('event').textContent.includes('inputBlocked')");
    expect(await evaluate("JSON.parse(id('event').textContent)")).toEqual({type:'inputBlocked',topic:'zoom',requestId:'3',limit:'messages'});
    expect(await evaluate("mounts[1].posts.length")).toBe(3);
    await evaluate("mounts[1].release()");
    await wait('Contract explicitly retries', 'mounts[1].posts.length===4');
    expect(await evaluate("mounts[1].posts[3]")).toEqual(['zoom',0.25]);
    await evaluate("wrapper.addEventListener('error',event=>window.refusedTopic=event.error?.topic,{once:true});mounts[1].reject(Object.assign(Error('zoom refused'),{code:'game.invalid-input',topic:'zoom'}))");
    await wait('send refusal', "id('error').textContent.includes('zoom refused')");
    expect(await evaluate("JSON.parse(id('event').textContent)")).toEqual({type:'inputRefused',topic:'zoom',requestId:'retry'});
    expect(await evaluate("[id('failure-code').textContent,id('failure-reason').textContent,window.refusedTopic]")).toEqual(['game.invalid-input','zoom','zoom']);
    await evaluate(`const outcomes=[];
      wrapper.addEventListener('message',event=>outcomes.push(JSON.parse(event.data)));
      id('start').click()`);
    expect(await evaluate("mounts[1].posts.slice(4)")).toEqual([['zoom',1]]);
    await evaluate("mounts[1].accept()");
    if(kind==='plain'){
      await wait('acceptance advances the queue', 'mounts[1].posts.length===6');
      await evaluate('(()=>{'+blocked+'})()');
      await wait('blocked second row', "id('event').textContent.includes('inputBlocked')");
      expect(await evaluate("JSON.parse(id('event').textContent).requestId")).toBe('b');
      await evaluate("mounts[1].release()");
      await wait('explicit retry', 'mounts[1].posts.length===7');
      expect(await evaluate("mounts[1].posts.slice(4)")).toEqual([['zoom',1],['zoom',0.25],['zoom',0.25]]);
      await evaluate("mounts[1].accept()");
      await wait('retry accepted', "id('event').textContent.includes('inputAccepted')");
      expect(await evaluate("outcomes")).toEqual([
        {type:'inputAccepted',topic:'zoom',requestId:'a'},
        {type:'inputBlocked',topic:'zoom',requestId:'b',limit:'messages'},
        {type:'inputReady'},
        {type:'inputAccepted',topic:'zoom',requestId:'retry'},
      ]);
    }else{
      expect(await evaluate("outcomes")).toEqual([]);
      expect(await evaluate("mounts[1].posts.length")).toBe(5);
      expect(await evaluate("JSON.parse(id('event').textContent).type")).toBe('inputRefused');
    }
    const liveError=await evaluate("id('error').textContent");
    await evaluate("id('post').click()");
    await evaluate('(()=>{'+blocked+'})()');
    await wait('second blocked request', "id('event').textContent.includes('inputBlocked')");
    await evaluate("id('post').click()");
    await evaluate("hide(true);id('shrink').click();id('toggle').click();hide(false);id('toggle').click()");
    await wait('third mount','mounts.length===3');
    await evaluate("mounts[1].release()");
    await evaluate(kind==='plain'?"mounts[1].accept()":"mounts[1].reject(Error('old rejection'))");
    expect(await evaluate("JSON.parse(id('event').textContent).type")).toBe('inputBlocked');
    expect(await evaluate("id('error').textContent")).toBe(liveError);
    expect(await evaluate('[mounts[1].scales,mounts[2].options.renderScale]')).toEqual([[0.5,0.25,0.0625],0.03125]);
    await evaluate("mounts[2].fail(Error('device unavailable'))");
    await wait('startup error',"id('error').textContent.includes('device unavailable')");
    expect(await evaluate("[id('failure-code').textContent,id('failure-reason').textContent]")).toEqual(['world','']);
    expect(await evaluate('[mounts[1].closes,mounts[2].canvas.parentElement.inert]')).toEqual([1,false]);
  }finally{
    await browser?.close();
    await server?.stop(true);
    rmSync(tmp,{recursive:true,force:true});
  }
},45000);
