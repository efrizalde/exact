// Contributor-only measurement of LLP 1172.011; no code here ships with an app.
import {readFileSync, writeFileSync, readdirSync, mkdirSync, mkdtempSync, rmSync} from 'node:fs';
import {resolve, relative} from 'node:path';
import {createHash} from 'node:crypto';
import {brotliCompressSync, constants} from 'node:zlib';
import {cpus} from 'node:os';
import {execFileSync} from 'node:child_process';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {documentFor} from './routes-publication.mjs';
import {barPath, inputKinds, loadMetrics, readBar, readingsPath, recordLab, selectLabHost, timingVerdict} from './bar-readings.mjs';
import { browserInputTime, firstPaintAfter, frameCategories, frameTiming, observedRefreshes, paintCategory, rendererAt, rendererFrames, scriptWork, taggedPaintKey } from './bar-frames.mjs';
export {timingFailures} from './bar-readings.mjs';

const root=resolve(import.meta.dir,'../..');
const LCP_WAIT_MS = 2000;
const PAGESHOW_WAIT_MS = 2000;
const CACHE_REFUSAL_WAIT_MS = 2000;
const REPEAT_PAINT_WAIT_MS = 2000;
const compress=b=>b.length ? brotliCompressSync(b,{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length : 0;
export function measureBytes(files, names) {
  let raw=0,brotli=0,script=0,script_brotli=0;
  for(const name of new Set(names)) {
    const bytes=files.get(name);if(!bytes)throw Error(`Missing delivered file ${name}`);
    raw+=bytes.length;brotli+=compress(bytes);
    const scripts=name.endsWith('.html') ? [...bytes.toString().matchAll(/<script\b[^>]*>([\s\S]*?)<\/script\s*>/gi)].map(m=>Buffer.from(m[1])) : /\.(m?js)$/.test(name) ? [bytes] : [];
    for(const body of scripts){script+=body.length;script_brotli+=compress(body);}
  }
  return {raw,brotli,script,script_brotli};
}
export function closureFiles(files,document,entryURL,observed=[]) {
  const found=new Set(),origin=new URL(entryURL).origin;
  const visit=(name,url,map={})=>{
    if(found.has(name))return;found.add(name);
    const bytes=files.get(name);if(!bytes)throw Error(`Missing prepared closure file ${name}; publish it beside its entry`);
    const text=bytes.toString(),refs=[];
    // A bare specifier resolves through the document's import map, by its longest prefix.
    const maps=name.endsWith('.html')?[...text.matchAll(/<script\b[^>]*type=["']importmap["'][^>]*>([\s\S]*?)<\/script\s*>/gi)].map(m=>JSON.parse(m[1]).imports??{}):[];
    const imports=Object.assign({},map,...maps);
    const bare=path=>!/^(\/|\.\.?\/|[a-z][a-z0-9+.-]*:)/i.test(path);
    const mapped=path=>{if(!bare(path))return path;const prefix=Object.keys(imports).filter(k=>k===path||k.endsWith('/')&&path.startsWith(k)).sort((a,b)=>b.length-a.length)[0];if(prefix===undefined)throw Error(`Unmapped bare specifier ${path} in ${name}`);return imports[prefix]+path.slice(prefix.length);};
    const scripts=code=>refs.push(...new Bun.Transpiler({loader:'js'}).scanImports(code).map(i=>mapped(i.path)));
    const css=code=>{for(const m of code.matchAll(/(?:@import\s*|url\(\s*)["']([^"']+)["']/g))refs.push(m[1]);};
    if(name.endsWith('.html')){
      for(const m of text.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi)){
        const src=m[1].match(/\bsrc=["']([^"']+)["']/i);if(src)refs.push(src[1]);else if(!/type=["'](?:application\/(?:ld\+)?json|importmap)/.test(m[1]))scripts(m[2]);
      }
      for(const m of text.matchAll(/<link\b([^>]*)>/gi))if(/\brel=["'](?:stylesheet|preload|modulepreload)["']/i.test(m[1])){const href=m[1].match(/\bhref=["']([^"']+)["']/i);if(href)refs.push(href[1]);}
      for(const m of text.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/gi))css(m[1]);
    }else if(/\.m?js$/.test(name))scripts(text);
    else if(name.endsWith('.css'))css(text);
    for(const ref of refs){if(ref.startsWith('data:'))continue;const resolved=new URL(ref,url);if(resolved.origin!==origin)throw Error(`Outside prepared closure: ${resolved.origin}`);visit(decodeURIComponent(resolved.pathname.slice(1)),resolved,imports);}
  };
  visit(document,new URL(entryURL));
  for(const name of observed)visit(name,new URL('/'+name,entryURL));
  return [...found];
}
export function codeRequestsFail(requests) {
  const seen = new Set();
  return requests.filter(row => row.bytes > 0 && !row.failed && row.status >= 200 && row.status < 300).flatMap(row => {
    const url = new URL(row.url).pathname;
    const key = row.document + ' ' + url;
    if (seen.has(key)) return [`route code transferred twice: ${url}`];
    seen.add(key);
    return [];
  });
}
export function routeCodeRequests(events) {
  const rows = new Map();
  for (const {method, params} of events) {
    if (method === 'Network.responseReceived' && new URL(params.response.url).pathname.startsWith('/regions/')) {
      rows.set(params.requestId, {url:params.response.url, document:params.loaderId,
        status:params.response.status, bytes:0, cached:false, failed:false});
    } else if (method === 'Network.dataReceived') {
      const row = rows.get(params.requestId);
      // A late consumer of a cache fill can have its own response and no cache flag.
      if (row) row.bytes += params.encodedDataLength;
    } else if (method === 'Network.loadingFailed') {
      const row = rows.get(params.requestId);
      if (row) row.failed = true;
    }
  }
  for (const row of rows.values()) row.cached = row.bytes === 0 && !row.failed && row.status === 200;
  return [...rows.values()];
}
export function codeBytes(files,regions) {
  return Object.entries({'@continuation':regions.continuation,...regions.templates}).map(([name,path])=>({name,path,...measureBytes(files,[path.replace(/^\//,'')])}));
}
export function checkReading(reading, limits) {
  return ['raw','brotli','script','script_brotli'].flatMap(key=> !Number.isFinite(limits?.[key]) ? [`${key} missing ceiling`] : reading[key]>limits[key] ? [`${key} exceeds ceiling`] : []);
}
function byteFailures(label,value,cap) {
  return checkReading(value,cap).map(f=>{const key=f.split(' ')[0];return `${label}: ${f}; ${value[key]} / ${cap?.[key]??'missing'}; reduce the delivered closure to its recorded ceiling`;});
}
export function summarize(values) {
  if(!values.length||values.some(n=>!Number.isFinite(n)))throw Error('missing finite reading');
  const v=[...values].sort((a,b)=>a-b);return {median:v[Math.floor(v.length/2)],min:v[0],max:v.at(-1),spread:v.at(-1)-v[0]};
}
function frameFailure(action, presentation) {
  if (action.classification === 'LATE WORK') return 'event task or paint commit exceeded the first deadline';
  if (!presentation) {
    if (!action.task) return 'missing activation RunTask';
    if (!Number.isFinite(action.deadline)) return 'missing activation frame deadline';
    return;
  }
  if (action.released_before_presentation) return 'pressed feedback was not presented before release';
  if (!action.event || !Number.isFinite(action.boundaries) || action.next == null) {
    return 'missing trace from the writing event to presentation';
  }
  if (!action.next) return 'missed the first presentation opportunity';
  if (action.boundaries > 1) return `presented after ${action.boundaries} frame boundaries`;
}

export function presentationVerdict(misses, checked, repetitions) {
  const inputCount = kind => new Set(misses.filter(miss => miss.classification === kind)
    .map(miss => `${miss.sample}/${miss.kind}/${miss.hardware}`)).size;
  const late_work = inputCount('LATE WORK');
  const late_presentation = inputCount('LATE PRESENTATION');
  const legs = new Map();
  for (const miss of misses) {
    const leg = `${miss.kind}/${miss.description}`;
    if (!legs.has(leg)) legs.set(leg, new Set());
    legs.get(leg).add(miss.sample);
  }
  const repeated = [...legs].filter(([leg, seen]) =>
    seen.size === (typeof repetitions === 'number' ? repetitions : repetitions.get(leg))).map(([leg]) => leg);
  const policy = readBar().measures.inp.presentation_allowance;
  const allowance = { ...policy, checked, late_presentation, repeated, accepted: 0 };
  const limit = late_presentation * 100 > checked * policy.maximum_per_100;
  const failures = [];
  const accepted = new Set(), refused = new Set();
  for (const miss of misses) {
    const { label, classification, description, failure, evidence, sample, kind, hardware } = miss;
    const leg = `${kind}/${description}`;
    const pattern = repeated.includes(leg);
    const input = `${sample}/${kind}/${hardware}`;
    if (classification === 'LATE PRESENTATION' && miss.allowable && !limit && !pattern) {
      accepted.add(input);
      continue;
    }
    refused.add(input);
    const reason = classification === 'LATE PRESENTATION' ?
      ` (${evidence?.event ?? 'no compositor reason in trace'}${pattern ? '; missed every repetition' : ''}${limit ? `; exceeds ${policy.maximum_per_100} in 100` : ''})` : '';
    failures.push(`${label}: ${description}: ${classification ? classification + ': ' : ''}${failure}${reason}`);
  }
  allowance.accepted = [...accepted].filter(input => !refused.has(input)).length;
  return { checked, late_work, late_presentation, allowance, misses, failures };
}

export function inputVerdict(route, profile, samples) {
  const failures = [], misses = [];
  const navigationKinds = new Map(), repetitions = new Map();
  let checked = 0;
  const step = route.interaction?.find(step => step.measure === 'inp');
  const regions = step?.outcomes ?? (step?.outcome ? [step.outcome] : []);
  const navigation = step?.timing === 'browser-navigation';
  for (const [index, sample] of samples.entries()) for (const input of sample.interactions) {
    const label = `${route.name}/${profile}/${input.kind}/${index + 1}`;
    if (!input.outcome) failures.push(`${label}: missing presented outcome`);
    if (!input.event_count || !Number.isFinite(input.duration)) failures.push(`${label}: missing Event Timing`);
    if (!step) continue;
    if (navigation && typeof input.document_replaced === 'boolean') {
      const first = navigationKinds.get(input.kind);
      if (first === undefined) navigationKinds.set(input.kind, input.document_replaced);
      else if (first !== input.document_replaced) {
        failures.push(`${label}: mixed navigation kinds in one leg`);
      }
    }
    const events = new Set();
    const repeat = description => {
      const leg = `${input.kind}/${description}`;
      repetitions.set(leg, (repetitions.get(leg) ?? 0) + 1);
    };
    const judge = (action, description, presentation = true) => {
      const failure = frameFailure(action, presentation);
      if (!failure) return;
      misses.push({ label, sample: index, kind: input.kind, description, failure,
        hardware: action.event?.hardware, classification: action.classification, evidence: action.evidence,
        allowable: !!action.evidence && !action.released_before_presentation,
        task_end: action.task?.end, commit: action.commit, deadline: action.deadline, shown: action.frame?.shown });
    };
    if (input.kind.startsWith('pointer-')) repeat('pointerdown');
    for (const press of input.presses ?? []) {
      if (press.event) events.add(press.event.hardware);
      if (profile === 'mac' && (press.changed !== false || !press.event)) judge(press, 'pointerdown');
    }
    if (profile === 'mac' && input.kind.startsWith('pointer-') && input.presses?.length !== 1) {
      failures.push(`${label}: missing pointerdown feedback reading`);
    }
    const actions = input.actions ?? [];
    if (navigation && input.document_replaced === true) {
      checked += events.size;
      const activation = actions.find(({ event }) => event?.type === 'click' ||
        (event?.type === 'keydown' && input.kind.startsWith('keyboard-')));
      if (activation) judge(activation, 'activation', false);
      else failures.push(`${label}: missing activation Event Timing`);
      continue;
    }
    for (const action of actions) if (action.event) events.add(action.event.hardware);
    checked += events.size;
    for (const region of regions) {
      repeat(region);
      const writes = actions.filter(action => action.region === region);
      const expected = input.expected_writes ?? 1;
      if (writes.length !== expected) failures.push(`${label}: ${region}: traced ${writes.length} of ${expected} writes`);
      for (const action of writes) {
        if (action.overwritten) failures.push(`${label}: ${region}: write overwritten before paint`);
        if (action.classification === 'LATE WORK' || !action.overwritten) {
          if (profile === 'mac') judge(action, region);
          else if (!action.event || !Number.isFinite(action.boundaries) || action.next == null) {
            failures.push(`${label}: ${region}: missing trace from the writing event to presentation`);
          }
        }
        if (regions.length > 1 && action.event) {
          const sameEvent = actions.filter(other => other.event?.at === action.event.at);
          for (const other of regions.filter(other => other !== region)) {
            if (!sameEvent.some(write => write.region === other && write.frame?.begin === action.frame?.begin &&
                write.frame?.source === action.frame?.source)) {
              failures.push(`${label}: ${region} and ${other} need the same event and frame`);
            }
          }
        }
      }
    }
  }
  const verdict = presentationVerdict(misses, checked, repetitions);
  return { ...verdict, failures: [...failures, ...verdict.failures] };
}
export function validateCoverage(bar, profiles, readings, inputPresentation = []) {
  const failures=[];
  for(const route of bar.route)for(const profile of profiles){
    const row=readings.find(r=>r.route===route.name&&r.profile===profile), label=`${route.name}/${profile}`;
    if(!row){failures.push(`${label}: missing reading`);continue;}
    if(row.samples.length!==bar.measures.lcp.samples)failures.push(`${label}: expected ${bar.measures.lcp.samples} samples`);
    if (route.measures.includes('inp')) {
      const samples = row.samples.map(sample => ({
        interactions: inputKinds.map(kind => sample.interactions?.find(i => i.kind === kind) ?? { kind }),
      }));
      const verdict = inputVerdict(route, profile, samples);
      failures.push(...verdict.failures);
      if (profile === 'mac') inputPresentation.push({ route: route.name, ...verdict });
    }
    for(const s of row.samples){
      if(!Number.isFinite(s.lcp)||s.lcp<=0||!Number.isFinite(s.cls))failures.push(`${label}: missing vitals`);
      for (const error of s.errors ?? []) failures.push(`${label}: page error: ${error}`);
      failures.push(...codeRequestsFail(s.code_requests??[]).map(f=>`${label}: ${f}`));
    }
  }
  return [...new Set(failures)];
}
function filesIn(dir) {
  const files=new Map();
  function visit(at){for(const e of readdirSync(at,{withFileTypes:true})){const p=resolve(at,e.name);if(e.isDirectory())visit(p);else if(!p.endsWith('/reading.json'))files.set(relative(dir,p),readFileSync(p));}}
  visit(dir);return files;
}
function machine() {
  if(process.platform==='darwin'){
    const version=execFileSync('sw_vers',['-productVersion'],{encoding:'utf8'}).trim();
    const model=execFileSync('sysctl',['-n','hw.model'],{encoding:'utf8'}).trim();
    return {os:`macOS ${version}`,hardware:`${model}; ${cpus()[0].model}`,profile:'mac'};
  }
  if(process.platform!=='linux')throw Error('Run the bar on a recorded Linux host or on a Mac');
  const os=readFileSync('/etc/os-release','utf8').match(/^PRETTY_NAME="([^"]+)"/m)?.[1];
  const model=readFileSync('/sys/devices/virtual/dmi/id/product_name','utf8').trim();
  const cpu=cpus()[0].model,profile='linux_'+(cpu.match(/EPYC (\w+)/)?.[1]?'epyc_'+cpu.match(/EPYC (\w+)/)[1]:cpu.replace(/[^a-z0-9]+/gi,'_').toLowerCase());
  return {os,hardware:`${model}; ${cpu}`,profile};
}
const observation=`
self.bar={id:crypto.randomUUID(),lcp:0,cls:0,shifts:[],events:[],errors:[],pageshows:[],effects:[]};
addEventListener('error',e=>bar.errors.push(e.message));
addEventListener('unhandledrejection',e=>bar.errors.push(e.reason?.message||String(e.reason)));
addEventListener('pageshow',e=>bar.pageshows.push({persisted:e.persisted,time:performance.now()}));
new PerformanceObserver(l=>{for(const e of l.getEntries())bar.lcp=e.startTime}).observe({type:'largest-contentful-paint',buffered:true});
new PerformanceObserver(l=>{for(const e of l.getEntries())if(!e.hadRecentInput){bar.cls+=e.value;bar.shifts.push({...e.toJSON(),sources:e.sources.map(s=>({node:s.node?.outerHTML.slice(0,300),previous:s.previousRect.toJSON(),current:s.currentRect.toJSON()}))})}}).observe({type:'layout-shift',buffered:true});
for(const type of ['event','first-input'])new PerformanceObserver(l=>{for(const e of l.getEntries())bar.events.push({...e.toJSON(),target:e.target?.getAttribute('data-testid'),kind:type})}).observe({type,buffered:true,durationThreshold:16});
`;
const pause=ms=>new Promise(r=>setTimeout(r,ms));
export async function waitForEvidence(probe, ms) {
  const deadline = performance.now() + ms;
  let timer;
  const expired = new Promise(resolve => { timer = setTimeout(() => resolve(false), ms); });
  const observed = async () => {
    while (performance.now() < deadline) {
      try {
        if (await probe()) return performance.now() < deadline;
      } catch (error) {
        if (!/context (?:was destroyed|(?:was )?lost|is not available)|cannot find (?:default execution )?context|(?:target|page|frame) (?:is navigating|navigated)/i.test(error?.message)) throw error;
      }
      const remaining = deadline - performance.now();
      if (remaining > 0) await pause(Math.min(10, remaining));
    }
    return false;
  };
  try { return await Promise.race([observed(), expired]); }
  finally { clearTimeout(timer); }
}
export async function readVitals(page, { navigation = false, afterRead } = {}) {
  const nav = navigation ? ',navigation:performance.getEntriesByType("navigation")[0].toJSON()' : '';
  const read = () => page.evaluate(`({lcp:bar.lcp,cls:bar.cls,shifts:bar.shifts,errors:bar.errors${nav}})`);
  const sample = await read();
  if (afterRead) await afterRead();
  if (sample.lcp !== 0) return sample;
  await waitForEvidence(() => page.evaluate('bar.lcp > 0'), LCP_WAIT_MS);
  return read();
}
export async function until(p,expression,ms=10000){const end=Date.now()+ms;do{try{if(await p.evaluate(expression))return;}catch(e){if(!/context|navigat/i.test(e.message))throw e;}await pause(10);}while(Date.now()<end);throw Error(`Deadline: ${expression}; ${JSON.stringify(await p.evaluate("({url:location.href,body:document.body?.innerText.slice(0,800),errors:self.bar?.errors})"))}`);}
export const selector=id=>`document.querySelector(${JSON.stringify(`[data-testid="${id}"]`)})`;
export async function frames(p){await p.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');}
export async function pageFor(profile, {observe=true, attached, read, windowSize}={}) {
  if (attached) {
    const {withAttachedPage}=await import('./bar-attached.mjs');
    return withAttachedPage(attached,profile,observe?observation:'',read);
  }
  const [width, height] = Array.isArray(profile.viewport) ? profile.viewport :
    profile.rtt_ms ? readBar().profiles.mobile_lab.viewport : [1280, 900];
  // The launch flag sizes the outer window. Leave room for browser chrome.
  const outer = windowSize ?? [width, height + 200];
  const browser=await cdpBrowser({needs:['perf','bfcache'], args:[`--window-size=${outer.join(',')}`]});
  const {targetId,sessionId}=await browser.page();const events=[];
  const listener=m=>{if(m.sessionId===sessionId)events.push(m);};browser.cdp.listeners.push(listener);
  const call=(m,args={})=>browser.cdp.send(m,args,sessionId);
  const p={events,call,browser,sessionId,async evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.text+': '+r.exceptionDetails.exception?.description);return r.result.value;},async close(){browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener),1);await browser.cdp.send('Target.closeTarget',{targetId});await browser.close();}};
  try {
    await call('Page.enable');await call('Network.enable');await call('Performance.enable');
    // Read the actual content viewport while the new target is still blank and unemulated.
    const { cssVisualViewport: { clientWidth, clientHeight } } = await call('Page.getLayoutMetrics');
    if (!(clientWidth >= width && clientHeight >= height)) {
      throw Error(`Cannot measure: browser content ${clientWidth} × ${clientHeight} does not cover emulated viewport ${width} × ${height}`);
    }
    p.surface = { content: { width: clientWidth, height: clientHeight }, viewport: { width, height } };
    await call('Emulation.setCPUThrottlingRate',{rate:profile.cpu_slowdown});
    if(profile.rtt_ms)await call('Network.emulateNetworkConditions',{offline:false,latency:profile.rtt_ms,downloadThroughput:profile.down_kbps*1000/8,uploadThroughput:profile.up_kbps*1000/8,connectionType:'cellular3g'});
    await call('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:!!profile.rtt_ms});
    if(observe)await call('Page.addScriptToEvaluateOnNewDocument',{source:observation});
    return p;
  } catch (error) {
    await p.close();
    throw error;
  }
}
export async function navigate(p,url,ready){const old=await p.evaluate('self.bar?.id??null');await p.call('Page.navigate',{url});await until(p,`self.bar?.id!==${JSON.stringify(old)}&&document.readyState==='complete'&&${ready?`!!${selector(ready)}`:'true'}`);await p.evaluate('Promise.all([...document.images].filter(i=>i.loading!=="lazy"||i.getBoundingClientRect().top<innerHeight).map(i=>i.decode()))');await frames(p);await pause(100);}
// CDP input uses the visual viewport; DOM rectangles use the layout viewport.
export function inputPoint(b,v) {
  return {x:(Math.max(v.offsetLeft,b.left)+Math.min(v.offsetLeft+v.width,b.right))/2-v.offsetLeft,y:(Math.max(v.offsetTop,b.top)+Math.min(v.offsetTop+v.height,b.bottom))/2-v.offsetTop};
}
export function controlPoint(p, id) {
  return p.evaluate(`(() => {
    const node = ${selector(id)}, name = ${JSON.stringify(id)};
    if (!node) throw Error('Cannot measure: missing control ' + name);
    const box = node.getBoundingClientRect(), v = visualViewport;
    const surface = ${JSON.stringify(p.surface ?? null)};
    if (surface) {
      const width = Math.min(v.width, surface.content.width / v.scale, surface.viewport.width / v.scale);
      const height = Math.min(v.height, surface.content.height / v.scale, surface.viewport.height / v.scale);
      const rect = [box.left - v.offsetLeft, box.top - v.offsetTop, box.right - v.offsetLeft, box.bottom - v.offsetTop];
      if (!(box.width > 0 && box.height > 0 && rect[0] >= 0 && rect[1] >= 0 && rect[2] <= width && rect[3] <= height)) {
        throw Error('Cannot measure: control ' + name + ' rect [' + rect.join(', ') +
          '] outside displayed surface ' + width + ' × ' + height + ' CSS px');
      }
    }
    return (${inputPoint})(box, v);
  })()`);
}
export async function input(p,id,keyboard,typeValue,measurement) {
  const expression=selector(id);
  await p.evaluate(`if(!${expression})throw Error('Missing bar input '+${JSON.stringify(id)}+' at '+location.href);${expression}.scrollIntoView({block:'center',inline:'nearest'});${expression}.focus();true`);
  await frames(p);
  const dispatchKey = async args => {
    if (p.surface && args.type !== 'keyUp') await controlPoint(p, id);
    const sentAt = performance.now();
    await p.call('Input.dispatchKeyEvent', args);
    return sentAt;
  };
  const pointer = async () => {
    const mouse = (type, point) => p.call('Input.dispatchMouseEvent', { type, button: 'left', clickCount: 1, ...point });
    if (measurement?.readPress) await measurement.readPress('before');
    const point = await controlPoint(p, id);
    await mouse('mousePressed', point);
    if (measurement?.readPress) await measurement.readPress('after', performance.now());
    if (p.surface) await controlPoint(p, id);
    await mouse('mouseReleased', point);
  };
  if(typeValue!==undefined){
    if(!keyboard)await pointer();
    const select={key:'a',code:'KeyA',windowsVirtualKeyCode:65};
    await dispatchKey({...select,type:'rawKeyDown',commands:['selectAll']});
    await dispatchKey({...select,type:'keyUp'});
    let previous = performance.now();
    for (const ch of typeValue) {
      if (measurement?.keyInterval) await pause(Math.max(0, previous + measurement.keyInterval - performance.now()));
      previous = await dispatchKey({ type: 'keyDown', key: ch, text: ch });
      await dispatchKey({ type: 'keyUp', key: ch });
    }
  }else if(keyboard){
    await dispatchKey({type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
    await dispatchKey({type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  }else{
    await pointer();
  }
}
export async function presented(p,step,expected) {
  const e=selector(step.outcome??step.target);
  await until(p, `(${expected??`!!${e}`})&&!!${e}?.getClientRects().length&&getComputedStyle(${e}).visibility!=='hidden'`);await frames(p);
  return p.evaluate(`({time:performance.now(),text:${e}?.textContent,value:${e}?.value})`);
}
export function outcomeFor(route,iteration) {
  if(route.name==='counter')return `${selector('counter-value')}?.textContent===${JSON.stringify(String(iteration+1))}`;
  if(route.name==='product')return `${selector('cart-value')}?.textContent===${JSON.stringify(`${iteration+1} ${iteration?'objects':'object'} in your cart`)} && ${selector('cart-badge')}?.textContent===${JSON.stringify(`Cart: ${iteration+1}`)}`;
  if(route.name==='live')return `${selector('live-mark-state')}?.textContent===${JSON.stringify(iteration?'Unmarked':'Marked')}`;
  if(route.name==='products')return `location.search===${JSON.stringify(iteration?'?category=light':'?category=storage')}`;
  return `${selector('reply-address')}?.value===${JSON.stringify(iteration?'parcel@example.invalid':'unfinished')}`;
}

function armOutcome(input, outcomes, typing) {
  const source = document.querySelector(input);
  if (!source) throw Error('Missing input to trace');
  const abort = new AbortController(), options = { capture: true, passive: true, signal: abort.signal };
  const events = [], writes = [], observers = [];
  for (const region of outcomes) {
    const target = document.querySelector(`[data-testid="${CSS.escape(region)}"]`);
    if (!target) throw Error(`Missing outcome ${region} to trace`);
    const value = () => typing ? target.value : target.textContent;
    let last = value();
    const change = () => {
      const current = value();
      if (last === current) return;
      performance.mark('bar-outcome-write-' + writes.length);
      writes.push({ region, value: current });
      last = current;
    };
    if (typing) {
      document.addEventListener('input', event => {
        if (event.isTrusted && event.target === target) change();
      }, options);
    } else {
      const observer = new MutationObserver(change);
      observer.observe(target, { childList: true, characterData: true, subtree: true });
      observers.push(observer);
    }
  }
  const type = typing ? 'keydown' : 'click';
  document.addEventListener(type, event => {
    if (!event.isTrusted || !source.contains(event.target)) return;
    performance.mark('bar-outcome-event-' + events.length);
    events.push(type);
  }, options);
  self.barOutcome = () => {
    observers.forEach(observer => observer.disconnect());
    abort.abort();
    return { events, writes, url: location.href };
  };
  performance.mark('bar-outcome-clock');
}

function pressAppearance(query) {
  const node = document.querySelector(query);
  const properties = ['backgroundColor', 'backgroundImage', 'borderColor', 'borderWidth', 'boxShadow', 'color',
    'filter', 'fontWeight', 'opacity', 'outlineColor', 'outlineWidth', 'textDecoration', 'transform', 'visibility'];
  const appearance = element => {
    const style = getComputedStyle(element);
    return properties.map(property => style[property]);
  };
  return { active: node.matches(':active'),
    native: node.tagName === 'BUTTON' && getComputedStyle(node).appearance !== 'none',
    styles: [node, ...node.querySelectorAll('*')].map(appearance) };
}

export function outcomeActions(events, writes, tasks, frames, refreshes) {
  const actions = writes.map(write => {
    const { at, region } = typeof write === 'number' ? { at: write } : write;
    const task = tasks.find(task => task.start <= at && at < task.end);
    const event = task && events.findLast(event => task.start <= event.at && event.at <= at);
    const frame = firstPaintAfter(frames, at);
    // Chrome can run a trusted edit inside the task that produces its frame.
    const withinFrame = !!task && !!frame && task.start <= frame.start && frame.end <= task.end &&
      frame.sequence === frame.presented_sequence;
    return { event, write: at, region, task, frame,
      ...frameTiming(event?.hardware, task?.end, frame, refreshes?.get(frame?.source >>> 0),
        event?.browser_input, withinFrame) };
  });
  return actions.map((action, index) => ({ ...action, overwritten: !!action.frame &&
    actions.slice(index + 1).some(next => next.region === action.region && (next.frame === action.frame ||
      (action.frame.shown !== undefined && next.frame?.shown === action.frame.shown))) }));
}

function replacementActions(renderer, clock, timings, tasks, refreshes, { destination, keyboard }) {
  const navigation = renderer.find(event => event.ts >= clock.ts && event.name === 'navigationStart' &&
    event.args?.data?.isOutermostMainFrame && event.args.data.documentLoaderURL === destination);
  if (!navigation) return [];
  const activations = timings.filter(event => event.hardware >= clock.ts && event.interactionId > 0 &&
    Number.isFinite(event.duration) &&
    event.dispatch_start - 3 <= navigation.ts && navigation.ts <= event.dispatch_end + 3);
  const event = activations.find(event => event.type === 'click') ??
    (keyboard ? activations.find(event => event.type === 'keydown') : undefined);
  if (!event) return [];
  const task = tasks.find(task => task.start <= event.dispatch_start && event.dispatch_end <= task.end &&
    task.start <= navigation.ts && navigation.ts < task.end);
  // Without a painted frame, use the renderer's refresh stream spanning input.
  const cadences = [...refreshes.values()].filter(cadence =>
    cadence.ticks[0] <= event.hardware && event.hardware < cadence.ticks.at(-1));
  const cadence = cadences.length === 1 ? cadences[0] : undefined;
  return [{ event, task, ...frameTiming(event.hardware, task?.end, undefined, cadence) }];
}

export function readOutcome(trace, frameId, reading, pressed, replacement) {
  const { clock, renderer } = rendererAt(trace, 'bar-outcome-clock');
  const marks = new Map(renderer.filter(e => e.name.startsWith('bar-outcome-'))
    .map(e => [e.name, e.args?.data?.callTime ?? e.ts]));
  const timings = renderer.filter(e => e.name === 'EventTiming' && e.ph === 'b' && e.args?.data?.frame === frameId)
    .map(({ ts, args: { data } }) => ({
      type: data.type, hardware: ts, duration: data.duration, interactionId: data.interactionId,
      dispatch_start: ts + Math.round((data.processingStart - data.timeStamp) * 1000),
      dispatch_end: ts + Math.round((data.processingEnd - data.timeStamp) * 1000),
    }));
  const events = reading.events.flatMap((type, index) => {
    const at = marks.get('bar-outcome-event-' + index);
    // Trace dispatch times and mark call time share a clock. The trace payload rounds to microseconds.
    const timing = timings.find(e => e.type === type && e.dispatch_start - 3 <= at && at <= e.dispatch_end + 3);
    return timing ? [{ ...timing, at, browser_input: browserInputTime(trace, timing.hardware) }] : [];
  });
  const tasks = renderer.filter(e => e.name === 'RunTask' && e.ph === 'X')
    .map(e => ({ start: e.ts, end: e.ts + e.dur }));
  const writes = reading.writes.map(({ region }, i) => ({ region, at: marks.get('bar-outcome-write-' + i) }));
  if (writes.some(write => !Number.isFinite(write.at))) throw Error('Missing outcome write mark');
  const paint = rendererFrames(trace, renderer, pressed?.key ? [pressed.key] : []);
  const refreshes = observedRefreshes(trace, renderer);
  const readings = replacement ? replacementActions(renderer, clock, timings, tasks, refreshes, replacement) :
    outcomeActions(events, writes, tasks, paint, refreshes);
  const actions = readings.map((action, i) => ({
    ...action, value: reading.writes[i]?.value,
    script: action.task && scriptWork(renderer, action.task.start, action.task.end, reading.url),
  }));
  if (!pressed) return { actions, presses: [] };
  const event = timings.find(event => event.type === 'pointerdown');
  const task = event && tasks.find(task => task.start <= event.dispatch_start && event.dispatch_end <= task.end);
  const release = timings.find(event => event.type === 'pointerup');
  const frame = task && release && paint.find(frame => frame.paint >= task.end &&
    frame.paint < release.dispatch_start && frame.paintNodes.includes(pressed.key));
  return { actions, presses: [{ ...pressed, event, task, frame,
    held_ms: event && release ? (release.hardware - event.hardware) / 1000 : null,
    released_before_presentation: pressed.changed && frame?.shown >= release?.dispatch_start,
    ...(pressed.changed && frameTiming(event?.hardware, task?.end, frame,
      refreshes.get(frame?.source >>> 0), browserInputTime(trace, event?.hardware))) }] };
}

async function interaction(p, route, keyboard, warm, saveTrace) {
  const step = route.interaction.find(step => step.measure === 'inp');
  if (route.name === 'live' && !warm) await until(p, `!!${selector('live-item-0')}`, 3000);
  const target = route.name === 'products' && warm ? 'filter-light' : step.target;
  const navigation = step.timing === 'browser-navigation';
  const source = JSON.stringify(`[data-testid="${target}"]`);
  const kind = `${keyboard ? 'keyboard' : 'pointer'}-${warm ? 'warm' : 'cold'}`;
  const key = keyboard ? undefined : await p.evaluate(`(${taggedPaintKey})(
    document.querySelector(${source}), 'bar-press-${warm ? 'warm' : 'cold'}')`);
  const finish = await traceStart(p, [...frameCategories, ...(key ? [paintCategory] : [])]);
  let trace;
  try {
    const { id: frameId, loaderId } = (await p.call('Page.getFrameTree')).frameTree.frame;
    const before = await p.evaluate('performance.now()');
    const url = await p.evaluate('location.href');
    const typing = step.op === 'type';
    const outcomes = step.outcomes ?? [step.outcome];
    await p.evaluate(`(${armOutcome})(${source},${JSON.stringify(outcomes)},${typing})`);
    const text = typing ? (warm ? 'parcel@example.invalid' : 'unfinished') : undefined;
    const appearance = {};
    const readPress = key && (async (phase, pressedAt) => {
      appearance[phase] = await p.evaluate(`(${pressAppearance})(${source})`);
      if (phase === 'after' && !navigation) {
        // A held button has a presentation opportunity before release. The
        // duration is fixed independently of whether Chrome produced a frame.
        await pause(Math.max(0, 45 - (performance.now() - pressedAt)));
        appearance.held = await p.evaluate(`(${pressAppearance})(${source})`);
      }
    });
    await input(p, target, keyboard, text, { readPress, keyInterval: 45 });
    const expected = outcomeFor(route, warm ? 1 : 0);
    const visible = outcomes.map(region => `${selector(region)}?.checkVisibility({opacityProperty:true,visibilityProperty:true})`);
    const outcome = await presented(p, step, [expected, ...visible].join(' && '));
    const reached = navigation && (await p.call('Page.getFrameTree')).frameTree.frame;
    const document_replaced = navigation && reached.loaderId !== loaderId;
    await pause(160);
    trace = await finish();
    saveTrace?.(kind, trace);
    const errors = await p.evaluate('bar.errors');
    if (errors.length) throw Error(`${route.name}/${kind}: page error: ${errors.join('\n')}`);
    const events = inputTimings(trace, frameId, before);
    const duration = events.length ? Math.max(...events.map(event => event.duration)) : null;
    const pressed = key && { key, changed: [appearance.after, appearance.held].filter(Boolean).some(state =>
      (state.active && state.native) || JSON.stringify(appearance.before.styles) !== JSON.stringify(state.styles)) };
    const reading = document_replaced ? { events: [], writes: [], url } : await p.evaluate('barOutcome()');
    const replacement = document_replaced ? { destination: reached.url, keyboard } : undefined;
    const { actions, presses } = readOutcome(trace, frameId, reading, pressed, replacement);
    if (key && !navigation) await p.evaluate(`document.querySelector(${source}).removeAttribute('id')`);
    const latency = actions.map(action => action.ms);
    const presented_ms = latency.length && latency.every(Number.isFinite) ? Math.max(...latency) : null;
    return { kind, duration, event_count: events.length, outcome: !!outcome, presented_ms, events, actions, presses,
      ...(navigation ? { document_replaced } : {}),
      expected_writes: text === undefined ? 1 : Array.from(text).length };
  } finally {
    if (!trace) {
      trace = await finish();
      saveTrace?.(kind, trace);
    }
  }
}
export async function inputPair(route, profile, base, keyboard, after = () => undefined, saveTrace) {
  // A fresh document per cold modality; inline activation shares document delivery.
  const active = await pageFor(profile);
  try {
    await active.call('Network.setExtraHTTPHeaders', { headers: { 'X-Bar-Code-Delay': '200' } });
    await navigate(active, new URL(route.entry_url, base).href, route.ready);
    const cold = await interaction(active, route, keyboard, false, saveTrace);
    const warm = await interaction(active, route, keyboard, true, saveTrace);
    return { interactions: [cold, warm], after: await after(active) };
  } finally { await active.close(); }
}
export function inputTimings(trace,frame,since) {
  return trace.filter(e=>e.name==='EventTiming'&&e.ph==='b').map(e=>e.args?.data).filter(e=>e?.frame===frame&&e.interactionId>0&&e.timeStamp>=since&&Number.isFinite(e.duration));
}
export async function traceStart(p, extraCategories=[]){
  const trace=[];const listen=m=>{if(m.method==='Tracing.dataCollected')trace.push(...m.params.value);};
  p.browser.cdp.listeners.push(listen);
  await p.browser.cdp.send('Tracing.start',{categories:['devtools.timeline','v8','disabled-by-default-devtools.timeline',...extraCategories].join(','),transferMode:'ReportEvents'});
  return async()=>{let done;const completed=new Promise(r=>done=r),end=m=>{if(m.method==='Tracing.tracingComplete')done();};p.browser.cdp.listeners.push(end);
    await p.browser.cdp.send('Tracing.end');await completed;
    p.browser.cdp.listeners.splice(p.browser.cdp.listeners.indexOf(listen),1);p.browser.cdp.listeners.splice(p.browser.cdp.listeners.indexOf(end),1);
    return trace;};
}
export function traceTimes(trace) {
  // Top-level compile and evaluation slices are reported separately, never summed into total main-thread time.
  const total=name=>trace.filter(e=>name.test(e.name)&&e.ph==='X'&&e.args?.data?.url?.startsWith('http://127.0.0.1:')).reduce((n,e)=>n+(e.dur??0)/1000,0);
  return {parse_ms:total(/^(v8\.compile|V8\.CompileScript|V8\.CompileCode)$/),evaluation_ms:total(/^(EvaluateScript|EvaluateModule)$/)};
}
export function cacheAccepted(timing,networkRequests) {
  return timing.transfer===0&&timing.encoded>0&&networkRequests===0;
}
export function repeatFailures(reading) {
  const failures=[];
  if(!reading?.second?.cache)failures.push('second visit did not paint without a network request');
  if(!reading?.back)failures.push('missing bfcache reading');
  else if(reading.back.exact_owned_reasons?.length)failures.push('Exact-owned bfcache blocker');
  else if(!reading.back.restored&&!reading.back.cdp_reasons?.length)failures.push('missing bfcache refusal reason');
  return failures;
}
export async function repeat(p,route,base,requestCount) {
  await navigate(p,new URL(route.entry_url,base).href,route.ready);
  const { marker, shows } = await p.evaluate('({ marker: self.barDocument = crypto.randomUUID(), shows: bar.pageshows.length })');
  await navigate(p,new URL(route.away_url,base).href,route.away_ready);
  await p.evaluate('history.back()');await until(p,`location.pathname===${JSON.stringify(route.entry_url.split('?')[0])}&&!!${selector(route.ready)}`);
  await frames(p);
  const readBack = () => p.evaluate(`({back:{restored:self.barDocument===${JSON.stringify(marker)},persisted:bar.pageshows.at(-1)?.persisted,reasons:performance.getEntriesByType('navigation')[0]?.notRestoredReasons?.toJSON()??null},shows:bar.pageshows.length})`);
  let { back, shows: seen } = await readBack();
  const refused = () => p.events.findLast(event => event.method === 'Page.backForwardCacheNotUsed');
  let event = refused();
  if (back.restored && seen <= shows) {
    await waitForEvidence(() => p.evaluate(`bar.pageshows.length > ${shows}`), PAGESHOW_WAIT_MS);
    ({ back } = await readBack());
  } else if (!back.restored && !event) {
    await waitForEvidence(refused, CACHE_REFUSAL_WAIT_MS);
    event = refused();
  }
  if(event)back.cdp_reasons=event.params.notRestoredExplanations;
  back.exact_owned_reasons=(back.cdp_reasons??[]).filter(r=>!['HTTPStatusNotOK','BrowsingInstanceNotSwapped'].includes(r.reason));
  p.events.length=0;
  const beforeSecond=requestCount();
  await navigate(p,new URL(route.entry_url,base).href,route.ready);
  const readTiming = () => p.evaluate(`(()=>{const n=performance.getEntriesByType('navigation')[0];return {transfer:n.transferSize,encoded:n.encodedBodySize,request_ms:n.responseStart-n.requestStart,load_ms:n.loadEventEnd,paint:performance.getEntriesByType('paint').map(e=>e.toJSON())}})()`);
  let timing = await readTiming();
  const response=p.events.find(e=>e.method==='Network.responseReceived'&&e.params.type==='Document')?.params.response;
  const network_requests=requestCount()-beforeSecond;
  if (!timing.paint.some(entry => entry.name === 'first-contentful-paint')) {
    await waitForEvidence(() => p.evaluate("performance.getEntriesByName('first-contentful-paint', 'paint').length > 0"), REPEAT_PAINT_WAIT_MS);
    timing = await readTiming();
  }
  return {back,second:{...timing,network_requests,from_disk_cache:response?.fromDiskCache??false,cache:cacheAccepted(timing,network_requests)}};
}
function predicate(step) {
  const text=step.predicate??'visible',el=selector(step.target),conditions=[`!!${el}`,`!!${el}.getClientRects().length`,`getComputedStyle(${el}).visibility!=='hidden'`];
  if(text.startsWith('text='))conditions.push(`${el}.textContent===${JSON.stringify(text.slice(5).split(';')[0])}`);
  if(text.includes('URL='))conditions.push(`location.pathname+location.search+location.hash===${JSON.stringify(text.split('URL=')[1].split(';')[0])}`);
  if(text.includes('href='))conditions.push(`${el}.getAttribute('href')===${JSON.stringify(text.split('href=')[1].split(';')[0])}`);
  if(text.includes('role='))conditions.push(`${el}.getAttribute('role')===${JSON.stringify(text.split('role=')[1].split(/[ ;]/)[0])}`);
  if(text.includes('in viewport'))conditions.push(`${el}.getBoundingClientRect().top>=0&&${el}.getBoundingClientRect().top<innerHeight`);
  if(text.includes('image decoded'))conditions.push(`${el}.complete&&${el}.naturalWidth>0`);
  if(text.includes('before live-item-4'))conditions.push(`!${selector('live-item-4')}`);
  for(const kind of ['contains','excludes'])if(text.includes(kind+' '))for(const part of text.split(kind+' ')[1].split(';')[0].split(' and '))conditions.push(`${kind==='excludes'?'!':''}${el}.textContent.includes(${JSON.stringify(part)})`);
  return conditions.join('&&');
}
const driverSteps = new Map([
  ['navigate', (p, step, base) => navigate(p, new URL(step.url, base).href)],
  ['back', p => p.evaluate('history.back();true')],
  ['forward', p => p.evaluate('history.forward();true')],
  ['reload', async p => navigate(p, await p.evaluate('location.href'))],
  ['tap', (p, step) => input(p, step.target, false)],
  ['type', (p, step) => input(p, step.target, false, step.value)],
  ['wait-for', async (p, step, _base, route) => {
    await until(p, predicate(step), step.timeout_ms);
    if (step.predicate.includes('HTTP 404')) {
      const status = await p.evaluate("performance.getEntriesByType('navigation')[0].responseStatus");
      if (status !== 404) throw Error(`Expected HTTP 404, received ${status}`);
    }
    if (step.predicate.includes('five rows in declared order')) {
      const rows = await p.evaluate("[...document.querySelectorAll('[data-testid^=live-item-]')].map(e=>e.textContent)");
      if (JSON.stringify(rows) !== JSON.stringify(route.feed.messages)) throw Error('Feed order differs from the workload');
    }
  }],
]);
export const driverVerbs = Object.freeze([...driverSteps.keys()]);

async function declaredLeg(p, route, base) {
  let checks = 0;
  for (const step of route.interaction) {
    const drive = driverSteps.get(step.op);
    if (!drive) throw Error(`Unknown bar operation ${step.op}`);
    await drive(p, step, base, route);
    if (step.op === 'wait-for') checks++;
  }
  return checks;
}
async function runSample(route,profile,base,tracePath) {
  const p=await pageFor(profile);let finish;
  try{
    finish=await traceStart(p);
    await navigate(p,new URL(route.entry_url,base).href,route.ready);
    if(route.name==='live')await until(p,`!!${selector('live-item-4')}`,7000);
    let resources, trace;
    const sample = await readVitals(p, { navigation: true, afterRead: async () => {
      resources=p.events.filter(e=>e.method==='Network.responseReceived').map(e=>({url:e.params.response.url,type:e.params.type,status:e.params.response.status}));
      trace=await finish();finish=null;
    } });
    Object.assign(sample,traceTimes(trace));
    writeFileSync(tracePath,JSON.stringify(trace));
    sample.resources=resources;
    sample.interactions=[];
    sample.declared_checks=await declaredLeg(p,route,base);
    sample.code_requests = routeCodeRequests(p.events);

    if(route.measures.includes('inp'))for(const keyboard of [false,true]){
      const { interactions } = await inputPair(route, profile, base, keyboard);
      sample.interactions.push(...interactions);
    }
    return sample;
  }finally{if(finish)await finish();await p.close();}
}
export async function publicationBytes(files,table,base,limits) {
  const documents=[],failures=[],p=await pageFor({cpu_slowdown:1});
  try {
    const urls=new Map();for(const row of table)if(!row.redirect&&!urls.has(row.document))urls.set(row.document,row.sample_url??row.url??(row.notfound?'/absent':row.pattern.replace(/:[^/]+/g,'unpublished')));
    for(const [document,url] of urls){try{
      p.events.length=0;await navigate(p,new URL(url,base).href);
      const names=[document,...p.events.filter(e=>e.method==='Network.responseReceived').map(e=>e.params.response.url).filter(u=>new URL(u).pathname!=='/favicon.ico').map(u=>{const parsed=new URL(u);if(parsed.origin!==base.origin)throw Error(`Outside closure: ${parsed.origin}`);return files.has(parsed.pathname.slice(1))?parsed.pathname.slice(1):documentFor(table,parsed.pathname+parsed.search).document;})];
      const closure=closureFiles(files,document,new URL(url,base).href,names);
      const value={document,url,files:closure,...measureBytes(files,closure)};documents.push(value);
      const cap=limits.fixture_root_routes[document];failures.push(...byteFailures(document,value,{raw:cap?.closure_raw,brotli:cap?.closure_brotli,script:cap?.script,script_brotli:cap?.script_brotli}));
      const original=files.get(document);files.set(document,Buffer.concat([original,Buffer.from(' ')]));
      const refused=checkReading(measureBytes(files,closure),value);files.set(document,original);
      if(!refused.includes('raw exceeds ceiling'))failures.push(`${document}: one-byte seed was accepted`);
    }catch(error){failures.push(`${document}: ${error.message}`);}}
  }finally{await p.close();}
  for(const name of files.keys())if(name.endsWith('.html')&&!documents.some(d=>d.document===name))failures.push(`${name}: published document has no reading`);
  const app=measureBytes(files,[...documents.flatMap(d=>d.files),...[...files.keys()].filter(n=>n.endsWith('.js'))]);
  failures.push(...byteFailures('app closure',app,limits.fixture_root_app));
  return {documents,app,failures};
}
async function remeasureRepeat(row,profile,route,server,requests,result) {
  row.repeats=[];
  for(let i=0;i<result.samples_per_route_profile;i++){
    const p=await pageFor(profile);
    try{
      result.browser??=(await p.browser.cdp.send('Browser.getVersion')).product;
      const reading=await repeat(p,route,server.url,()=>requests.filter(u=>u===route.entry_url).length);
      row.repeats.push(reading);
      result.failures.push(...repeatFailures(reading).map(f=>`${route.name}/${row.profile}/repeat/${i}: ${f}`));
    }catch(e){result.failures.push(`${route.name}/${row.profile}/repeat/${i}: ${e.message}`);}
    finally{await p.close();}
  }
  row.repeat=row.repeats[0];
}
export function servePublication(site, port=0) {
  const files=filesIn(site),table=JSON.parse(files.get('routes.json'));
  const requests=[];
  const server=Bun.serve({port,hostname:'127.0.0.1',fetch(req){
    const url=new URL(req.url);requests.push(url.pathname+url.search);if(url.pathname==='/favicon.ico')return new Response(null,{status:204});
    const row=files.has(url.pathname.slice(1))?{document:url.pathname.slice(1)}:documentFor(table,url.pathname+url.search);
    const bytes=files.get(row.document);if(!bytes)return new Response('Missing publication file',{status:500});
    const type=row.document.endsWith('.svg')?'image/svg+xml':row.document.endsWith('.html')?'text/html; charset=utf-8':row.document.endsWith('.js')?'application/javascript':row.document.endsWith('.css')?'text/css':row.document.endsWith('.json')?'application/json':row.document.endsWith('.wasm')?'application/wasm':row.document.endsWith('.png')?'image/png':'application/octet-stream';
    const headers={'content-type':type,'cache-control':'public, max-age=3600',etag:'"'+createHash('sha256').update(bytes).digest('hex')+'"'};
    const delay=Number(req.headers.get('X-Bar-Code-Delay')??0),offset=bytes.indexOf('<script');
    if(delay&&offset>=0)return new Response(new ReadableStream({async start(c){c.enqueue(bytes.subarray(0,offset));await pause(delay);c.enqueue(bytes.subarray(offset));c.close();}}),{status:row.status??200,headers});
    return new Response(bytes,{status:row.status??200,headers});
  }});
  return {files,table,requests,server};
}
export async function run({site=resolve(root,'target/wbar-site'),lab=false,record=false,firstRecord=false,only,profile:requested,bytesOnly=false,repeatOnly=false,journeysOnly=false,output=resolve(root,'target/wbar-reading.json')}={}) {
  if (firstRecord && !record) throw Error('Use --first-record with --record');
  if (record && (only || requested || bytesOnly || repeatOnly || journeysOnly)) {
    throw Error('Run the full bar on both lab profiles to use --record');
  }
  if ([barPath, readingsPath].includes(resolve(output))) throw Error('Pass a separate JSON receipt path');
  const bar=readBar();
  const limits=Object.assign({},...readdirSync(resolve(root,'web/ratchets')).sort().map(name=>Bun.TOML.parse(readFileSync(resolve(root,'web/ratchets',name),'utf8'))));
  const host=machine();
  const profiles={[host.profile]:host.profile==='mac'?bar.profiles.mac:{cpu_slowdown:1},mobile_lab:bar.profiles.mobile_lab};
  if(requested&&!Object.hasOwn(profiles,requested)){
    if(requested==='mac')throw Error('Run --profile mac on a Mac to take the hardware reading');
    throw Error(`Unknown profile ${requested}; choose ${Object.keys(profiles).join(' or ')}`);
  }
  const selected=requested?{[requested]:profiles[requested]}:profiles;
  const retained=bytesOnly?undefined:selectLabHost(readBar(readingsPath),host,{firstRecord});
  const {files,table,requests,server}=servePublication(site);
  const build_digest=createHash('sha256');for(const [name,bytes] of [...files].sort(([a],[b])=>a.localeCompare(b))){build_digest.update(name);build_digest.update('\0');build_digest.update(bytes);}
  const result={date:new Date().toISOString(),...host,browser:null,samples_per_route_profile:bar.measures.lcp.samples,file_sizes:Object.fromEntries([...files].map(([name,b])=>[name,{raw:b.length,brotli:compress(b)}])),build_digest:build_digest.digest('hex'),bytes:[],readings:[],failures:[],findings:[]};
  const traceDir=resolve(root,'target/wbar-traces');mkdirSync(traceDir,{recursive:true});
  let timingFindings=0;
  try{
    const receipt=JSON.parse(readFileSync(resolve(site,'reading.json'),'utf8'));
    if(receipt.regions){result.code=codeBytes(files,receipt.regions);for(const row of result.code){const cap=limits.fixture_root_code?.[row.name];result.failures.push(...byteFailures('code '+row.name,row,{raw:cap?.raw,brotli:cap?.brotli,script:cap?.raw,script_brotli:cap?.brotli}));}}
    else if(limits.fixture_root_code)result.failures.push('Missing region receipt; rebuild the publication with --build');
    const publication=await publicationBytes(files,table,server.url,limits);
    result.documents=publication.documents;result.app_closure=publication.app;result.failures.push(...publication.failures);
    if(bytesOnly){writeFileSync(output,JSON.stringify(result,null,2));console.info(JSON.stringify({output,failures:result.failures}));return result;}
    for(const route of bar.route.filter(r=>!only||r.name===only)){
      for(const [profile,definition] of Object.entries(selected)){
        const row={route:route.name,profile,samples:[]};result.readings.push(row);
        if(journeysOnly){const p=await pageFor(definition);try{row.declared_checks=await declaredLeg(p,route,server.url);}catch(error){result.failures.push(`${route.name}/${profile}/journey: ${error.message}`);}finally{await p.close();}continue;}
        if(repeatOnly){
          await remeasureRepeat(row,definition,route,server,requests,result);
          continue;
        }
        for(let i=0;i<bar.measures.lcp.samples;i++){
          try{row.samples.push(await runSample(route,definition,server.url,resolve(traceDir,`${route.name}-${profile}-${i}.json`)));}
          catch(e){result.failures.push(`${route.name}/${profile}/${i}: ${e.message}`);}
        }
        if(row.samples.length){
          for(const metric of loadMetrics)row[metric]=summarize(row.samples.map(s=>s[metric]));
          if(route.measures.includes('inp'))for(const kind of inputKinds){
            const values=row.samples.flatMap(s=>s.interactions.filter(i=>i.kind===kind).map(i=>i.duration));
            row[kind]=values.every(Number.isFinite)?summarize(values):{pending:'Event Timing did not report every input'};
          }
          await remeasureRepeat(row,definition,route,server,requests,result);
          console.info(`${route.name}/${profile}: LCP ${row.lcp.median} [${row.lcp.min},${row.lcp.max}], CLS ${row.cls.median}; repeat ${row.repeat?.second.cache}, Back ${row.repeat?.back.restored}`);
        }
      }
      const sample=result.readings.find(r=>r.route===route.name)?.samples[0];
      if(sample){
        const names=[...new Set(sample.resources.filter(r=>new URL(r.url).origin===server.url.origin&&new URL(r.url).pathname!=='/favicon.ico').map(r=>{const u=new URL(r.url);return files.has(u.pathname.slice(1))?u.pathname.slice(1):documentFor(table,u.pathname+u.search).document;}))];
        const closure=closureFiles(files,documentFor(table,route.entry_url).document,new URL(route.entry_url,server.url).href,names);
        const value={route:route.name,files:closure,...measureBytes(files,closure)};result.bytes.push(value);
        if(route.name==='counter'&&value.script_brotli>bar.measures.script.counter_target)result.findings.push(`counter: ${value.script_brotli} Brotli script bytes > target ${bar.measures.script.counter_target}`);
        result.failures.push(...byteFailures(route.name,value,(()=>{const c=limits.fixture_root_routes[documentFor(table,route.entry_url).document];return {raw:c?.closure_raw,brotli:c?.closure_brotli,script:route.stateful_regions.length?c?.script:0,script_brotli:route.stateful_regions.length?c?.script_brotli:0};})()));
        if(route.stateful_regions.length===0&&value.script)result.findings.push(`${route.name}: static route delivers ${value.script} raw / ${value.script_brotli} Brotli script bytes`);
      }
      writeFileSync(output,JSON.stringify(result,null,2));
    }
    if (!repeatOnly && !journeysOnly) {
      result.input_presentation = [];
      result.failures.push(...validateCoverage({ ...bar, route: bar.route.filter(r => !only || r.name === only) },
        Object.keys(selected), result.readings, result.input_presentation));
    }
    for(const row of result.readings){
      const route=bar.route.find(r=>r.name===row.route),previous=retained?.reading?.find(r=>r.route===row.route&&r.profile===row.profile);
      if(!row.lcp)continue;
      if(row.cls.median>route.cls_max)result.findings.push(`${row.route}/${row.profile}: CLS ${row.cls.median} > ${route.cls_max}`);
      for(const [i, reading] of row.repeats.entries()){
        if(!reading.back.restored)result.findings.push(`${row.route}/${row.profile}/${i}: Back not restored: ${JSON.stringify(reading.back)}`);
        if(!reading.second.cache)result.findings.push(`${row.route}/${row.profile}/${i}: second visit waits for network`);
      }
      const verdict=timingVerdict(row,previous,bar.measures,host,{lab,record,firstRecord});
      result.failures.push(...verdict.failures);
      result.findings.push(...verdict.findings);
      timingFindings+=verdict.findings.length;
    }
  }finally{server.stop(true);}
  writeFileSync(output,JSON.stringify(result,null,2));
  if(record&&!result.failures.length)recordLab(readingsPath,result,execFileSync('git',['rev-parse','HEAD'],{cwd:root,encoding:'utf8'}).trim(),{firstRecord,measures:bar.measures});
  if(timingFindings)console.info(`${timingFindings} retained timing ceilings exceeded. They are judged with --lab on an idle recorded host.`);
  console.info(JSON.stringify({output,failures:result.failures,findings:result.findings,
    input_presentation:result.input_presentation?.map(({route,late_work,late_presentation,allowance}) =>
      ({route,late_work,late_presentation,allowance}))}));return result;
}
export async function buildPublication() {
  mkdirSync(resolve(root,'target'),{recursive:true});
  const parent=mkdtempSync(resolve(root,'target/wbar-build-')),site=resolve(parent,'site');
  const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','bar','--','--exact','bar_publication'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_BAR_SITE:site},stdout:'inherit',stderr:'inherit'});
  if(await child.exited!==0){rmSync(parent,{recursive:true,force:true});throw Error('The bar publication failed; fix its compiler or emitter diagnostic');}
  return {site,close:()=>rmSync(parent,{recursive:true,force:true})};
}
if (import.meta.main && process.argv.includes('--record-from')) {
  const {recordFromMain}=await import('./bar-attached.mjs');
  process.exitCode=recordFromMain(process.argv.slice(2));
} else if (import.meta.main && process.argv.includes('--attach')) {
  const {attachedMain}=await import('./bar-attached.mjs');
  process.exitCode=await attachedMain(process.argv.slice(2));
} else if(import.meta.main){
  const args=process.argv.slice(2);
  const arg=name=>args.includes(name)?args[args.indexOf(name)+1]:undefined;
  const profile=arg('--profile');
  if(args.includes('--profile')&&(!profile||profile.startsWith('--')))throw Error('Pass a profile name after --profile');
  const build=args.includes('--build')?await buildPublication():null;
  try{
    const result=await run({
      lab:args.includes('--lab'),record:args.includes('--record'),firstRecord:args.includes('--first-record'),
      bytesOnly:args.includes('--bytes-only'),repeatOnly:args.includes('--repeat-only'),
      journeysOnly:args.includes('--journeys-only'),only:arg('--route'),profile,site:build?.site??arg('--site'),output:arg('--output'),
    });
    process.exitCode=result.failures.length?1:0;
  }finally{build?.close();}
}
