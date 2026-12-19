// The browser carrier for the refused-turn product: the emitted page in Chrome,
// its requests held by a local server until the schedule replies, compared after
// every step with the engine's frame by the web's one comparison.
import {createServer} from 'node:http';
import {compareFrame} from './comparison.mjs';
import {Recorder} from './recorder.mjs';
import {fixtureReady} from './support/browser.mjs';
import {countDoors} from './route-loading/literal-browser.mjs';

// Redirect transport here so the browser checks each module's published bytes.
function carrier(){
  self.exactReplies=[];
  const send=fetch;
  self.fetch=async (url,options={})=>{
    const headers=new Headers(options.headers);
    const {promise,resolve}=Promise.withResolvers();
    headers.set('x-exact-ticket',String(exactReplies.push(promise)));
    // Let the page's continuation finish after the last read or cancellation.
    const done=()=>setTimeout(resolve,0);
    options.signal?.addEventListener('abort',done,{once:true});
    const response=await send(url.replace('https://feed.example',location.origin),{...options,headers});
    const text=response.text.bind(response);
    response.text=()=>text().finally(done);
    const body=response.body;
    if(body){
      const open=body.getReader.bind(body);
      body.getReader=(...args)=>{
        const reader=open(...args);
        reader.closed.then(done,done);
        return reader;
      };
    }
    return response;
  };
}

export function refusalsTests({test,expect,tab,site,connection}){
  async function run(p,html,door){
    const requests=[],held=new Map(),errors=[],failures=[],recorder=new Recorder();
    const server=createServer((request,response)=>{
      response.setHeader('Cache-Control','no-store');
      const url=new URL(request.url,'http://localhost');const ticket=request.headers['x-exact-ticket'];
      if(!ticket){
        if(url.pathname.startsWith('/regions/')){
          const source=p.chunks[url.pathname];
          response.writeHead(source?200:404,{'Content-Type':'text/javascript'});
          response.end(source);
        }else{
          response.setHeader('Content-Type','text/html');
          response.end(html.replace('href="https://feed.example"',`href="${origin}"`));
        }
        return;
      }
      const chunks=[];request.on('data',c=>chunks.push(c));
      request.on('end',()=>{requests[ticket-1]={method:request.method,url:`https://feed.example${url.pathname}${url.search}`,body:Buffer.concat(chunks).toString()};held.set(ticket-1,response);recorder.changed();});
    });
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const origin=`http://127.0.0.1:${server.address().port}`;
    const page=await tab();
    await page.call('Network.enable');
    await page.call('Network.setCacheDisabled',{cacheDisabled:true});
    const listener=m=>{if(m.sessionId===page.sessionId&&m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails.exception?.description??m.params.exceptionDetails.text);};
    connection().listeners.add(listener);
    let at=0;const given=new Map();
    async function check(verdict,ticket){
      const expected=p.expected[at],want_server=p.expected.slice(0,at+1).flatMap(f=>f.released).map(w=>({method:w.method,url:w.url,body:w.body}));
      await recorder.wait(()=>requests.filter(Boolean).length>=want_server.length, `${p.name}: server requests`).catch(error=>errors.push(error.message));
      const seen=await page.evaluate(`(()=>{const x=document.currentScript?.parentElement?.exact??document.body.exact??null;return {texts:Object.fromEntries(${JSON.stringify(p.ids)}.map(id=>[id,[...document.querySelectorAll('[data-testid="'+id+'"]')].find(n=>!n.closest('[inert]'))?.textContent??null])),url:location.pathname+location.search,
        door:${door}&&x?{released:x.work.splice(0).map(({ticket,method,url,body,forced})=>({ticket,method,url,body:body??'',forced})),cancelled:x.cancelled.splice(0),deliveries:x.deliveries.splice(0).map(({ticket,verdict})=>({ticket,verdict}))}:null}})()`);
      const actual={texts:seen.texts,url:seen.url,server:requests.filter(Boolean),errors:errors.splice(0)};
      const want={texts:expected.texts,url:expected.url,server:want_server,errors:[]};
      if(door){
        const d=seen.door??{released:[],cancelled:[],deliveries:[]};
        if(ticket!==undefined)verdict=d.deliveries.find(x=>x.ticket===ticket)?.verdict??null;
        Object.assign(actual,{verdict,...d});
        Object.assign(want,{verdict:expected.verdict,released:expected.released,cancelled:expected.cancelled,deliveries:expected.deliveries});
      }
      try{compareFrame(actual,want,`${p.name} ${door?'development':'release'} frame ${at}`);}
      catch(error){if(!error.comparison)throw error;failures.push({name:p.name,build:door?'development':'release',frame:at,step:p.steps[at-1]??null,fields:error.fields,actual:error.actual,expected:error.expected});}
      at++;
    }
    try{
      const listen=p.steps.some(step=>step.action==='navigate')?`(${countDoors})();`:'';
      await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`(${carrier})();${listen}`});
      await page.navigate(`${origin}/`);
      await check('Accepted');
      for(const step of p.steps){
        let verdict='Accepted',ticket;
        if(step.action==='press'){
          verdict=await page.evaluate(`(()=>{document.querySelector('[data-testid="${step.id}"]').click();const x=document.body.exact;return x&&'verdict' in x?x.verdict:'Accepted'})()`);
        }else if(step.action==='navigate'){
          await fixtureReady(page,p.name,'doors>0');
          await page.evaluate(`navigation.navigate(${JSON.stringify(step.url)}).finished.then(()=>true)`);
        }else if(step.action==='reply'){
          given.set(step.ticket,step.reply);ticket=step.ticket+1;
          const response=held.get(step.ticket);
          if(!response)errors.push(`no request ${ticket} to complete`);
          else{
            response.statusCode=step.reply.status;
            response.end(step.reply.body);
            await page.evaluate(`exactReplies[${step.ticket}]`);
          }
        }else if(step.action==='again'){
          ticket=step.ticket+1;
          if(door)await page.evaluate(`(()=>{const x=document.body.exact;if(x)x.deliver(x.capabilities[${step.ticket}],${JSON.stringify(given.get(step.ticket))})})()`);
        }
        await check(verdict,ticket);
      }
    }finally{connection().listeners.delete(listener);await page.close();for(const r of held.values())r.destroy();server.close();}
    return failures;
  }
  test('refused turns agree with the engine in Chrome',async()=>{
    const payloads=await(await fetch(`${site()}/refusals`)).json(),found=new Map(),failures=[];let checkpoints=0;
    const key=d=>`${d.build}|${d.frame}|${d.fields}`;
    for(const p of payloads){
      const differences=[...await run(p,p.html,true),...await run(p,p.release,false)];checkpoints+=2*p.expected.length;
      for(const d of differences)console.info(`${p.seed?`seed ${p.seed}: `:''}${d.name} ${d.build} frame ${d.frame} after ${JSON.stringify(d.step)}: ${d.fields}\n  actual=${JSON.stringify(d.actual)}\n  expected=${JSON.stringify(d.expected)}`);
      if(p.seed){const before=new Set((found.get(p.name)??[]).map(key));if(!differences.some(d=>!before.has(key(d))))failures.push(`seed ${p.seed} passed the comparison`);continue;}
      found.set(p.name,differences);
      if(p.awaited&&!differences.length)failures.push(`${p.name}: awaited ${p.awaited} passed`);
      if(!p.awaited&&differences.length)failures.push(`${p.name}: ${differences.length} differing frames`);
    }
    console.info(`refused turns in Chrome: ${payloads.length} runs, ${checkpoints} checkpoints`);
    expect(failures).toEqual([]);
  },300000);
}
