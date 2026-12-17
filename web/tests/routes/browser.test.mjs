import {fragmentOpenTests} from './fragment-open.mjs';
import {deliveryOrderTests} from './delivery-order.mjs';
import {tabStopTests} from "./tab-stops.mjs";
import {historyCommitTests} from './history-commits.mjs';
import {publicationScopeTests} from './publication-scope.mjs';
import {historyTests} from './history.mjs';
import {linksTests} from './links.mjs';
import {coldStackTests} from './cold-stack.mjs';
import {coveringTests} from './covering.mjs';
import {declaredSplitTests} from './declared-split.mjs';
import {forwardFallbackTests} from './forward-fallback.mjs';
import {redoBrowserTests} from './redo-browser.mjs';
import {sameAddressFocusTests} from './same-address-focus.mjs';
import {scrollOwnershipAwaited, scrollOwnershipTests} from './scroll-ownership.mjs';
import assert from 'node:assert/strict';
import {test as register, beforeAll, afterAll} from 'bun:test';
import {cdpBrowser} from '../../../tools/browser/launch.mjs';
import {fixtureDeadlineMs} from '../support/browser.mjs';
import {emittedTests} from '../routes-publication.mjs';import {keyboardTests} from '../keyboard-browser.mjs';

const awaiting = {
  ...scrollOwnershipAwaited([
    // Before a restore's frame, the departure overwrites saved offsets with live ones.
    [108, 'depart-before-restore'],
    // The reset runs after Tab has scrolled the focused control into view.
    [114, 'keyboard-no-departure'],
    [134, 'post-write-refusal'],
    [140, 'post-write-refusal-wheel'],
    [146, 'cold-link-placement'],
  ]),
  "scroll ownership tab-inside-back-window-only/chromium/development": [120, "the tab selected inside Back settles at the origin"],
  "scroll ownership tab-inside-back-window-only/chromium/release": [121, "the tab selected inside Back settles at the origin"],
  "foreign route reload settles at the cold window offset/chromium/development/window-only": [38, "foreign reload restores the cold window and element positions"],
  "foreign route reload settles at the cold window offset/chromium/release/window-only": [39, "foreign reload restores the cold window and element positions"],
  "foreign route reload settles at the cold window offset/firefox/development/window-only": [40, "foreign reload restores the cold window and element positions"],
  "foreign route reload settles at the cold window offset/firefox/release/window-only": [41, "foreign reload restores the cold window and element positions"],
  "route publication restores the original scroller after insertion/development": [34, "an insertion preserves the original scroller position"],
  "route publication restores the original scroller after insertion/release": [35, "an insertion preserves the original scroller position"],
  "covering agrees on the native literal document": [33, "native literal panes have the same cold cover"],
  "history commits mounted-fallback/dev/reselect-abort": [1, "the refused traversal rewrites the current entry to the accepted reselect"],
  "history commits mounted-fallback/release/reselect-abort": [2, "the refused traversal rewrites the current entry to the accepted reselect"],
  "history commits adverse receipt missed/dev": [3, "a swallowed receipt stamps the accepted router"],
  "history commits adverse receipt dropped/dev": [4, "a dropped traversal reconciles the current entry"],
  "history commits adverse receipt replace-throws/dev": [5, "a rejected replacement releases the wait"],
  "history commits adverse receipt traverse-throws/dev": [6, "a synchronously refused traversal settles"],
  "history commits adverse receipt person-hit/dev": [7, "toolbar traversal to the first request reconciles the intermediate view"],
  "history commits adverse receipt refusal-restore/dev": [8, "the refused Back reaches its accepted address"],
  "history commits supersession/dev": [9, "receipt or refusal settles the accepted Back"],
  "history commits supersession/dev/compatible": [10, "receipt or refusal settles the accepted Back"],
  "history commits asynchronous-refusal/dev": [11, "terminal refusal keeps the accepted route, writes and effects"],
  "history commits asynchronous-refusal/dev/compatible": [12, "terminal refusal keeps the accepted route, writes and effects"],
  "history commits adverse receipt missed/release": [13, "a swallowed receipt stamps the accepted router"],
  "history commits adverse receipt dropped/release": [14, "a dropped traversal reconciles the current entry"],
  "history commits adverse receipt replace-throws/release": [15, "a rejected replacement releases the wait"],
  "history commits adverse receipt traverse-throws/release": [16, "a synchronously refused traversal settles"],
  "history commits adverse receipt person-hit/release": [17, "toolbar traversal to the first request reconciles the intermediate view"],
  "history commits adverse receipt refusal-restore/release": [18, "the refused Back reaches its accepted address"],
  "history commits supersession/release": [19, "receipt or refusal settles the accepted Back"],
  "history commits supersession/release/compatible": [20, "receipt or refusal settles the accepted Back"],
  "history commits asynchronous-refusal/release": [21, "terminal refusal keeps the accepted route, writes and effects"],
  "history commits asynchronous-refusal/release/compatible": [22, "terminal refusal keeps the accepted route, writes and effects"],
};
function test(name, check, timeout) {
  const entry = awaiting[name];
  if (!entry) return register(name, check, timeout);
  return register(name, async () => {
    const [id, reason] = entry;
    await assert.rejects(async () => check(),
      error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]===reason);
    console.info('ROUTE_AWAITED '+id+' '+name);
  }, timeout);
}
let browser, cacheBrowser, receive;
const listeners=new Set(),errors=new Map(),network=new Map();
function call(method,params={},sessionId) {
  return browser.cdp.send(method,params,sessionId,fixtureDeadlineMs);
}
function event(method,sessionId) {
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{listeners.delete(listener);reject(Error(`${method} deadline`));},fixtureDeadlineMs);
    const listener=m=>{if(m.method===method&&m.sessionId===sessionId){clearTimeout(timer);listeners.delete(listener);resolve(m.params);}};listeners.add(listener);
  });
}
beforeAll(async()=>{
  browser=await cdpBrowser({args:['--disable-back-forward-cache']});
  receive=m=>{
    const net=network.get(m.sessionId);if(net){
      if(m.method==='Page.frameNavigated'&&!m.params.frame.parentId)net.loader=m.params.frame.loaderId;
      if(m.method==='Network.requestWillBeSent'){const ticket=/\/__work\/(\d+)$/.exec(m.params.request.url)?.[1];if(ticket)net.requests.set(m.params.requestId,{ticket:Number(ticket),loader:m.params.loaderId});}
      if(m.method==='Network.loadingFailed'&&m.params.canceled){const request=net.requests.get(m.params.requestId);if(request)net.cancelled.push(request);}
    }
    if(m.method==='Runtime.exceptionThrown'){if(!errors.has(m.sessionId))errors.set(m.sessionId,[]);errors.get(m.sessionId).push(m.params);}
    for(const listener of listeners)listener(m);
  };
  browser.cdp.listeners.push(receive);
},fixtureDeadlineMs);
afterAll(async()=>{
  for(const carrier of [browser,cacheBrowser])if(carrier){carrier.cdp.listeners.splice(carrier.cdp.listeners.indexOf(receive),1);await carrier.close();}
},fixtureDeadlineMs);

async function tab({cache=false,viewport=false}={}) {
  if(cache&&!cacheBrowser){cacheBrowser=await cdpBrowser({needs:['bfcache']});await cacheBrowser.cdp.send('Memory.setPressureNotificationsSuppressed',{suppressed:true});cacheBrowser.cdp.listeners.push(receive);}
  const carrier=cache?cacheBrowser:browser;
  const {targetId,sessionId}=await carrier.page();
  const send=(method,params)=>carrier.cdp.send(method,params,sessionId,fixtureDeadlineMs);
  network.set(sessionId,{requests:new Map(),cancelled:[],loader:null});await send('Network.enable');await send('Page.enable');await send('Runtime.enable');
  if(viewport)await send('Emulation.setDeviceMetricsOverride',{width:375,height:800,deviceScaleFactor:1,mobile:false});
  return {sessionId,call:send,aborts:()=>{const n=network.get(sessionId);return n.cancelled.filter(r=>r.loader===n.loader).map(r=>r.ticket);},errors:()=>errors.get(sessionId)||[],
    async reload(){const loaded=event('Page.loadEventFired',sessionId);await send('Page.reload');await loaded;},
    async traverseDocument(n){const h=await send('Page.getNavigationHistory'),target=h.entries[h.currentIndex+n];if(!target)throw Error('unavailable document traversal');const navigated=event('Page.frameNavigated',sessionId);await send('Page.navigateToHistoryEntry',{entryId:target.id});await navigated;},
    async navigate(url,push=false){const loaded=event('Page.loadEventFired',sessionId);if(push)await send('Runtime.evaluate',{expression:`navigation.navigate(${JSON.stringify(url)},{history:'push'});void 0`});else await send('Page.navigate',{url});await loaded;},
    async evaluate(expression){const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;},
    close:()=>carrier.cdp.send('Target.closeTarget',{targetId}),
  };
}
fragmentOpenTests({test, afterAll});
deliveryOrderTests(test);
historyCommitTests({test,tab,afterAll});
publicationScopeTests({test,tab,afterAll});
historyTests({test,tab,afterAll});linksTests({test,tab});emittedTests({test,tab});keyboardTests({test,tab});
coldStackTests({test,tab,afterAll});
coveringTests({test,tab,afterAll});
declaredSplitTests({test,afterAll});
forwardFallbackTests({test,tab,afterAll});
redoBrowserTests({test,afterAll});
sameAddressFocusTests({test,tab,afterAll});
tabStopTests({test,tab,afterAll});
scrollOwnershipTests({test,afterAll});
for (const mode of ['release','development']) {
  test(`routed browser reload opens a fresh app with visit history/${mode}`,async()=>{
    const {browserReload} = await import('../routed-turn-differential/run.mjs');
    await browserReload(mode);
  }, 120_000);
}
if(process.env.EXACT_ROUTES_SHELL)test('routes shell binds the requested URL before activation',async()=>{
  const {publication}=await import('../routes-publication.mjs'),{siteFor}=await import('../routes-browser.mjs');
  const server=publication(process.env.EXACT_ROUTES_SHELL);
  await siteFor(server.handler,async origin=>{
    for(const [raw,url,query,fragment='']of [['/','/',''],['/items/a','/items/a',''],['/items/a#end','/items/a','','end'],['/items/a#heading','/items/a','','heading'],['/missing?q=a+b','/missing?q=a%2Bb','a+b'],['/items/%61?q=a+b','/items/a?q=a%2Bb','a+b'],['/?%71=first','/?q=first','first'],['/items/b?unread=%ZZ','/items/b','']]) {
      const page=await tab();try {
        await page.navigate(origin+raw);
        const actual=await page.evaluate(`({url:document.querySelector('[data-testid=url]').textContent,query:document.querySelector('[data-testid=query]').textContent,fragment:document.querySelector('[data-testid=fragment]').textContent,address:location.pathname+location.search})`);
        const {compareFrame}=await import('../comparison.mjs');compareFrame(actual,{url,query,fragment,address:url},raw);
        compareFrame(await page.evaluate("document.querySelector('[data-testid=url]').tagName"),'H3','URL heading');
        if(fragment==='heading')compareFrame(await page.evaluate("document.querySelector('[data-testid=conditional-heading]').tagName"),'H4','conditional heading');
        if(raw.startsWith('/missing'))compareFrame(await page.evaluate("document.querySelector('[data-testid=missing]').textContent"),'Missing','authored 404');
        compareFrame(server.documents.at(-1).status,raw.startsWith('/missing')?404:200,'document status');
        if(fragment){await page.call('Page.navigate',{url:origin+url+'#changed'});await page.evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');compareFrame(await page.evaluate("document.querySelector('[data-testid=fragment]').textContent"),'changed','fragment update');}
      }finally{await page.close();}
    }
  });
},60000);
