// The compiler's neutral section and row numbers are the geometry oracle.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { cdpBrowser } from '../../tools/browser/launch.mjs';
import { fixtureReady } from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');
const modes = [false, true];
const styles = ['inset-grouped', 'grouped', 'plain'];
const list = '[data-exact-list-style]';
const row = '[data-exact-grouped-row]';
const rows = `${list}>section>div>[data-testid]`;
let browser, server, temp, origin, reports, page, cold;
let requests = [];

beforeAll(async () => {
  temp = mkdtempSync(join(tmpdir(), 'exact-grouped-'));
  server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const url = new URL(request.url);
      if (url.pathname === '/rows/empty') return Response.json([]);
      if (url.pathname === '/rows') return new Promise(resolve => requests.push(resolve));
      const product = request.headers.get('x-exact-grouped-product');
      const route = product && url.pathname === '/detail' ? 'detail' : '';
      const name = product ?? url.pathname.slice(1);
      if (!reports?.[name] || reports[name].status !== 0) return new Response('', { status: 404 });
      const headers = { 'Content-Type': 'text/html' };
      if (url.searchParams.has('cold')) headers['Content-Security-Policy'] = "script-src 'none'";
      return new Response(Bun.file(join(temp, name, route, 'index.html')), { headers });
    },
  });
  origin = new URL(server.url).origin;
  const run = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'grouped_list',
    'grouped_list_browser_products', '--', '--ignored'], {
    cwd: root,
    env: { ...process.env, EXACT_GROUPED_OUT: temp, EXACT_GROUPED_SOURCE: `${origin}/rows` },
    stdout: 'inherit',
    stderr: 'inherit',
  });
  if (run.exitCode !== 0) throw Error('Grouped browser products failed to build');
  reports = JSON.parse(readFileSync(join(temp, 'findings.json')));
  const refused = Object.entries(reports)
    .filter(([name, result]) => !/^(bound|themed)-gap-/.test(name) && result.status !== 0);
  const reasons = refused.map(([name, result]) => [name, [...new Set(result.findings.map(d => d.message))]]);
  expect(refused.map(([name]) => name), JSON.stringify(reasons)).toEqual([
    'edges-3-false', 'edges-3-true', 'replaced-false', 'replaced-true',
  ]);
  for (const [name, result] of refused) {
    const reason = name.startsWith('edges') ? 'groupedListNextShownEdge' : 'groupedListReplacedRow';
    expect(result.findings.map(d => d.message)).toEqual([expect.stringContaining(reason)]);
    expect(result.findings[0].range).toBeDefined();
  }
  browser = await cdpBrowser();
  page = await tab();
  cold = await tab();
}, 120000);

afterAll(async () => {
  for (const respond of requests) respond(new Response('', { status: 503 }));
  await browser?.close();
  server?.stop(true);
  if (temp) rmSync(temp, { recursive: true, force: true });
});

const literal = JSON.stringify;

async function tab() {
  const { sessionId } = await browser.page();
  const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const { result, exceptionDetails } = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (exceptionDetails) throw Error(JSON.stringify(exceptionDetails));
    return result.value;
  };
  await send('Emulation.setDeviceMetricsOverride', { width: 1000, height: 800, deviceScaleFactor: 1, mobile: false });
  return { send, evaluate, sessionId };
}

async function navigate(tab, name, blockScripts = false) {
  const url = `${origin}/${name}${blockScripts ? '?cold' : ''}`;
  await tab.send('Page.navigate', { url });
  await fixtureReady(tab, name, `location.href===${literal(url)}&&document.readyState==='complete'`);
}

const scheme = (tab, value) => tab.send('Emulation.setEmulatedMedia', {
  features: [{ name: 'prefers-color-scheme', value }],
});

// Read the actual background layers before testing pixels on the focused paint fixtures.
async function lines(tab, selector) {
  return tab.evaluate(`[...document.querySelectorAll(${literal(selector)})].map(e=>{
    const s=getComputedStyle(e);
    if (!s.backgroundImage.startsWith('linear-gradient(')) return null;
    const b=e.getBoundingClientRect(), [left,right,top,bottom]=[
      s.borderLeftWidth,s.borderRightWidth,s.borderTopWidth,s.borderBottomWidth].map(parseFloat);
    const [width,height]=s.backgroundSize.split(',')[0].match(/^(.+) ([^ ]+)$/).slice(1);
    const dx=parseFloat(s.paddingLeft), dy=parseFloat(s.paddingTop);
    const cw=b.width-left-right-dx-parseFloat(s.paddingRight);
    const ch=b.height-top-bottom-dy-parseFloat(s.paddingBottom);
    const offset=(text,extent)=>{
      const tokens=text.split(',')[0].match(/[+-]?\\s*[\\d.]+(?:%|px)/g)??[];
      return tokens.reduce((sum,token)=>{
        const part=token.replace(/\\s/g,'');
        return sum+parseFloat(part)*(part.endsWith('%')?extent/100:1);
      },0);
    };
    const w=offset(width,cw), h=parseFloat(height);
    const x=b.x+left+dx+offset(s.backgroundPositionX,cw-w);
    const y=b.y+top+dy+offset(s.backgroundPositionY,ch-h);
    const start=Math.max(x,b.x+left), end=Math.min(x+w,b.right-right);
    return [start,y,end-start,h];
  })`);
}

function rowReadings(selector) {
  const rect = e => {
    const { x, y, width, height } = e.getBoundingClientRect();
    return [x, y, width, height];
  };
  return [...document.querySelectorAll(selector)].map(e => {
    const s = getComputedStyle(e);
    return {
      box: rect(e), id: e.dataset.testid, text: e.textContent,
      card: [...e.parentElement.parentElement.parentElement.children].indexOf(e.parentElement.parentElement),
      hidden: s.display === 'none', padding: parseFloat(s.paddingInlineStart),
      left: parseFloat(s.borderLeftWidth), right: parseFloat(s.borderRightWidth),
      bottom: parseFloat(s.borderBottomWidth), dir: s.direction,
      ink: s.backgroundImage,
    };
  });
}

function expectedLine(reading, inset) {
  const { box: [x, y, w, h], left, right, bottom, dir } = reading;
  return [x + left + (dir === 'rtl' ? 0 : inset), y + h - bottom - 1, w - left - right - inset, 1];
}

function checkLines(readings, actual, expected, name) {
  const errors = [];
  for (let i = 0; i < readings.length; i++) {
    const r = readings[i];
    const want = expected(r, i);
    const got = actual[i];
    if (!!got !== !!want || got && got.some((value, axis) => Math.abs(value - want[axis]) > 0.1)) {
      const why = actual[i] && !want ? 'unexpected separator' : !actual[i] ? 'missing separator' : 'separator geometry';
      errors.push(`${why} at ${name} row ${i} ${r.id}: got ${literal(actual[i])}, expected ${literal(want)}`);
    }
  }
  return errors;
}

async function matrix(tab, style, cardless) {
  return tab.evaluate(`(()=>{
    const list=document.querySelector(${literal(list)}), bounds=e=>e.getBoundingClientRect();
    const accent=document.createElement('span');accent.style.color='AccentColor';document.body.append(accent);
    const expectedInk=getComputedStyle(accent).color;accent.remove();
    return [...list.children].map(section=>{
      const card=section.querySelector(':scope>div'), s=getComputedStyle(section), c=getComputedStyle(card);
      const a=bounds(list), b=bounds(section), d=bounds(card);
      const direct=selector=>[...card.querySelectorAll(':scope>'+selector)];
      const actions=direct('button').map(button=>{
        const row=bounds(button), line=bounds(button.firstElementChild);
        return [row.y>=d.y&&row.bottom<=d.bottom, line.y>=row.y&&line.bottom<=row.bottom,
          line.x-row.x, getComputedStyle(button).color, expectedInk, row.height,
          row.left-d.left-parseFloat(c.borderLeftWidth)-parseFloat(c.paddingLeft),
          d.right-row.right-parseFloat(c.borderRightWidth)-parseFloat(c.paddingRight)];
      });
      return {width:b.width, offset:b.x-a.x, listWidth:a.width, cardInset:d.x-b.x, cardWidth:d.width,
        top:parseFloat(s.marginTop), bottom:parseFloat(s.marginBottom),
        borders:[c.borderLeftWidth,c.borderTopWidth,c.borderRightWidth,c.borderBottomWidth].map(parseFloat),
        radius:parseFloat(c.borderTopLeftRadius), curved:CSS.supports("corner-shape:superellipse(2)"), actions,
        header:section.querySelectorAll(':scope>header').length, footer:section.querySelectorAll(':scope>footer').length,
        rows:direct('[data-testid]').length};
    });
  })()`);
}

async function verifyMatrix(tab, style, cardless, name, shape = reports[name.split('/')[0]]?.shape) {
  const sections = await matrix(tab, style, cardless);
  const errors = [];
  if (shape) {
    const rendered = sections.map(section => [section.header, section.footer, section.actions.length, section.rows]);
    if (literal(rendered) !== literal(shape)) {
      errors.push(`generated shape ${name}: rendered header, footer, action and row counts ${literal(rendered)}, expected ${literal(shape)}`);
    }
  }
  const edge = cardless ? [0, 0, 0, 0] : style === 'grouped' ? [0, 1, 0, 1] :
    style === 'inset-grouped' ? [1, 1, 1, 1] : [0, 0, 0, 0];
  for (const [index, section] of sections.entries()) {
    const width = style === 'plain' ? section.listWidth : Math.min(720, section.listWidth);
    const inset = style === 'inset-grouped' ? 16 : 0;
    const top = style === 'plain' || section.header ? 0 : index === 0 ? 16 : 24;
    const bottom = style === 'plain' || section.footer ? 0 : 16;
    const want = [width, (section.listWidth - width) / 2, inset, width - 2 * inset, top, bottom,
      edge, !cardless && style === 'inset-grouped' ? (section.curved ? 18.24 : 12) : 0];
    const actual = [section.width, section.offset, section.cardInset, section.cardWidth, section.top,
      section.bottom, section.borders, section.radius];
    if (literal(actual) !== literal(want)) errors.push(`section geometry ${name}/${index}: ${literal(actual)} != ${literal(want)}`);
    for (const [inCard, inRow, lead, color, expectedInk, height, left, right] of section.actions) {
      if (Math.abs(left) > 0.05 || Math.abs(right) > 0.05) {
        errors.push(`action width ${name}/${index}: button edges differ from card content edges by ${left}, ${right}`);
      }
      if (!inCard || !inRow || lead !== 16 || color !== expectedInk || height !== 52) {
        errors.push(`action box or colour ${name}/${index}: ${literal([inCard, inRow, lead, color, expectedInk, height])}`);
      }
    }
  }
  const readings = await tab.evaluate(`(${rowReadings})(${literal(rows)})`);
  const actual = await lines(tab, rows);
  errors.push(...checkLines(readings, actual, (r, i) => !cardless && r.card === readings[i + 1]?.card ? expectedLine(r, 16) : null, name));
  const drawn = readings.find((_, i) => actual[i]);
  return { errors, sections, ink: drawn?.ink };
}

async function compareSchemes(tab, style, cardless, name) {
  const measured = [];
  for (const value of ['light', 'dark']) {
    await scheme(tab, value);
    measured.push(await verifyMatrix(tab, style, cardless, `${name}/${value}`));
  }
  const errors = measured.flatMap(m => m.errors);
  if (!cardless && measured[0].ink === measured[1].ink) {
    errors.push(`separator colour did not change for ${name}`);
  }
  return errors;
}

async function css(tab, rule) {
  await tab.evaluate(`{const style=document.createElement('style');style.textContent=${literal(rule)};document.head.append(style);}`);
}

test('generated sections, action rows and separators match their neutral geometry in both schemes', async () => {
  const errors = [];
  for (const development of modes) for (const style of styles) for (const cardless of [false, true]) {
    const name = `${style}-${cardless}-${development}`;
    expect(reports[name].shape, `${name}: generated section expectation floor`).toHaveLength(13);
    await navigate(page, name);
    errors.push(...await compareSchemes(page, style, cardless, name));
    const selected = await page.evaluate(`[...document.styleSheets].flatMap(s=>[...s.cssRules]).map(r=>r.cssText).join('')`);
    for (const other of styles.filter(s => s !== style)) {
      if (selected.includes(`[data-exact-list-style="${other}"]`)) errors.push(`unused ${other} on ${name}`);
    }
  }
  expect(errors, errors.join('\n')).toEqual([]);
}, 120000);

test('authored edges suppress the separator across zero, one and two hidden rows', async () => {
  for (const development of modes) for (let hidden = 0; hidden <= 2; hidden++) {
    const name = `edges-${hidden}-${development}`;
    await navigate(page, name);
    const readings = await page.evaluate(`(${rowReadings})(${literal(rows)})`);
    const actual = await lines(page, rows);
    expect(checkLines(readings, actual, r => r.id === 'top' ? expectedLine(r, 23) : null, name)).toEqual([]);
    expect(readings.find(r => r.id === 'before').padding).toBe(23);
    expect((await matrix(page, 'inset-grouped', false))[0]).toMatchObject({ top: 7, bottom: 9 });
    expect(readings.find(r => r.id === 'last').text).toBe('[data-exact-grouped-row]');
  }
});

test('the geometry check refuses last, inset, action and scheme seeds for their own reasons', async () => {
  for (const development of modes) {
    const name = `inset-grouped-false-${development}`;
    for (const [seed, rule, reason] of [
      ['last', `${list}>section>div>${row}:last-child{background-image:linear-gradient(red,red)!important;background-size:10px 1px!important}`, 'unexpected separator'],
      ['inset', `#seed-wrapper ${row}{background-position-x:-16px!important}`, 'separator geometry'],
      ['action', `button${row}>div{position:relative;top:60px}`, 'action box'],
    ]) {
      await navigate(page, name);
      expect((await verifyMatrix(page, 'inset-grouped', false, name)).errors).toEqual([]);
      await page.evaluate("document.body.id='seed-wrapper'");
      await css(page, rule);
      const { errors } = await verifyMatrix(page, 'inset-grouped', false, seed, reports[name].shape);
      expect(errors.some(e => e.includes(reason)), errors.join('\n')).toBe(true);
      console.info(`seed ${seed}/${development}: ${errors.find(e => e.includes(reason))}`);
    }
    await navigate(page, name);
    await css(page, `${list}{--exact-separator:rgb(100,100,100)!important}`);
    const errors = await compareSchemes(page, 'inset-grouped', false, 'colour seed');
    expect(errors).toEqual(['separator colour did not change for colour seed']);
    console.info(`seed colour/${development}: ${errors[0]}`);
  }
}, 120000);

function states(size) {
  const base = Array.from({ length: size }, (_, i) => i + 1);
  const head = [size + 1, ...base];
  const middle = [...head.slice(0, size / 2), size + 2, ...head.slice(size / 2)];
  return [base, head, middle, [...middle, size + 3], middle, []];
}

const entries = '[data-testid="card-host"] [data-testid^="entry-"]';
const ids = values => values.map(id => `entry-${Math.abs(id)}`);

async function request() {
  const deadline = performance.now() + 5000;
  while (requests.length === 0 && performance.now() < deadline) await Bun.sleep(5);
  const respond = requests.shift();
  if (!respond) throw Error('Expected one real browser request for grouped rows');
  return (values, status = 200) => respond(Response.json(
    values.map(id => ({ id: Math.abs(id), hidden: id < 0 })),
    { status, headers: { 'Cache-Control': 'no-store' } },
  ));
}

async function settled(tab, values, failed = false) {
  await fixtureReady(tab, 'settled grouped rows', `(()=>{
    const text=id=>document.querySelector('[data-testid="'+id+'"]')?.textContent;
    const fields=[...document.querySelectorAll(${literal(entries)})].map(e=>e.dataset.testid);
    return text('pending')==='false'&&text('failed')===${literal(String(failed))}
      &&JSON.stringify(fields)===${literal(literal(ids(values)))};
  })()`);
}

async function subtree(tab, selector) {
  return tab.evaluate(`(()=>{
    const bookkeeping=new Set(['data-k','data-x','data-site','data-exact-key','data-symbol']);
    const visit=node=>node.nodeType===Node.TEXT_NODE?node.data:node.nodeType===Node.ELEMENT_NODE?[
      node.localName,
      [...node.attributes].filter(a=>!bookkeeping.has(a.name)).map(a=>[a.name,
        a.name==='style'?[...node.style].sort().map(p=>[p,node.style.getPropertyValue(p),node.style.getPropertyPriority(p)]):a.value
      ]).sort(),
      [...node.childNodes].map(visit).filter(part=>part!==null),
    ]:null;
    return visit(document.querySelector(${literal(selector)}));
  })()`);
}

async function geometry(tab, values, seed = '') {
  const items = await tab.evaluate(`(${rowReadings})(${literal(entries)})`);
  const separators = await lines(tab, entries);
  const errors = checkLines(items, separators, (r, i) =>
    !r.hidden && items.slice(i + 1).some(after => !after.hidden) ? expectedLine(r, 16) : null, seed || 'keyed');
  const card = await tab.evaluate(`(()=>{
    const card=document.querySelector('[data-testid=card-host]>div');
    const b=card.getBoundingClientRect(), s=getComputedStyle(card);
    return [b.x,b.y,b.width,b.height,
      [s.borderTopWidth,s.borderRightWidth,s.borderBottomWidth,s.borderLeftWidth].map(parseFloat)];
  })()`);
  const relative = b => b && [b[0] - card[0], b[1] - card[1], b[2], b[3]];
  const data = items.map((r, i) => [r.id, r.text, r.hidden ? null : relative(r.box), relative(separators[i]), r.ink]);
  const width = values.length === 0 ? 0 : 1;
  if (card[4].some(edge => edge !== width)) {
    errors.push(`card edge with ${values.length} mounted rows: ${literal(card[4])}, expected ${width}px on each side`);
  }
  return { errors, data, card: card.slice(2), dom: await subtree(tab, '[data-testid=card-host]>div') };
}

async function observe(tab, old, next, seed = false) {
  const retained = ids(old.filter(id => next.includes(id)));
  await tab.evaluate(`(()=>{
    const selector=${literal(entries)};
    const retained=new Set(${literal(retained)});
    const old=new Map([...document.querySelectorAll(selector)].map(e=>[e.dataset.testid,e]));
    const records=[];
    const card=document.querySelector('[data-testid=card-host]');
    const observer=new MutationObserver(changes=>records.push(...changes));
    observer.observe(card,{subtree:true,attributes:true,childList:true,characterData:true});
    const seeder=${seed}?new MutationObserver(changes=>{
      if(!changes.some(m=>m.type==='childList'))return;
      seeder.disconnect();
      for(const e of document.querySelectorAll(selector)) e.setAttribute('data-exact-grouped-row', e.getAttribute('data-exact-grouped-row'));
    }):null;
    seeder?.observe(card,{subtree:true,childList:true});
    globalThis.groupedCost=()=>{
      records.push(...observer.takeRecords());
      observer.disconnect();
      seeder?.disconnect();
      let writes=0, inserts=0, removals=0;
      for(const m of records){
        const e=m.target.nodeType===1?m.target:m.target.parentElement;
        if(retained.has(e?.closest('[data-testid^="entry-"]')?.dataset.testid))writes++;
        for(const node of m.addedNodes) if(node.nodeType===1&&node.matches('[data-testid^="entry-"]'))inserts++;
        for(const node of m.removedNodes) if(node.nodeType===1&&node.matches('[data-testid^="entry-"]'))removals++;
      }
      const identity=[...document.querySelectorAll(selector)]
        .every(e=>!retained.has(e.dataset.testid)||old.get(e.dataset.testid)===e);
      return {writes,inserts,removals,identity};
    };
  })()`);
}

function cost(receipt, old, next) {
  const expected = {
    writes: 0,
    inserts: next.filter(id => !old.includes(id)).length,
    removals: old.filter(id => !next.includes(id)).length,
    identity: true,
  };
  const differences = Object.keys(expected).filter(key => expected[key] !== receipt[key]);
  return differences.map(key => `${key} was ${receipt[key]}, expected ${expected[key]}`);
}

async function refresh(tab) {
  await tab.evaluate(`document.querySelector('[data-testid=refresh]').click()`);
  return request();
}

test('keyed live changes equal cold publication and cost zero retained row writes', async () => {
  await Promise.all([scheme(page, 'light'), scheme(cold, 'light')]);
  for (const development of modes) for (const size of [8, 64]) {
    const changes = states(size);
    for (const grouped of [false, true]) {
      const name = `${grouped ? 'running' : 'control'}-${size}-${development}`;
      await navigate(page, name);
      const initial = await request();
      if (grouped) {
        await navigate(cold, name, true);
        expect(await geometry(page, [])).toEqual(await geometry(cold, []));
      }
      initial(changes[0]);
      await settled(page, changes[0]);
      for (const [step, next] of changes.entries()) {
        let receipt;
        if (step > 0) {
          const old = changes[step - 1];
          await observe(page, old, next);
          const time = performance.now();
          const respond = await refresh(page);
          respond(next);
          await settled(page, next);
          receipt = await page.evaluate('groupedCost()');
          console.info(`${name}/${step}: ${literal(receipt)}, ${(performance.now()-time).toFixed(2)} ms`);
          expect(cost(receipt, old, next)).toEqual([]);
        }
        if (grouped) {
          await navigate(cold, `live-${size}-${step}-${development}`, true);
          const live = await geometry(page, next);
          const rebuilt = await geometry(cold, next);
          expect(live.errors, live.errors.join('\n')).toEqual([]);
          expect(rebuilt.errors, rebuilt.errors.join('\n')).toEqual([]);
          expect(live).toEqual(rebuilt);
        }
      }
    }
  }
}, 120000);

test('the same live check refuses stale-last and sibling-restamping seeds', async () => {
  for (const development of modes) for (const size of [8, 64]) {
    const changes = states(size);
    await navigate(page, `running-${size}-${development}`);
    const initial = await request();
    initial(changes[3]);
    await settled(page, changes[3]);
    expect((await geometry(page, changes[3])).errors).toEqual([]);
    const target = changes[4].at(-1);
    await css(page, `[data-testid="entry-${target}"]:last-child{background-image:linear-gradient(red,red)!important;background-size:10px 1px!important}`);
    await observe(page, changes[3], changes[4], true);
    const respond = await refresh(page);
    respond(changes[4]);
    await settled(page, changes[4]);
    const measured = await geometry(page, changes[4], 'stale last');
    expect(measured.errors).toEqual([expect.stringContaining(`unexpected separator at stale last row ${changes[4].length - 1} entry-${target}`)]);
    const receipt = await page.evaluate('groupedCost()');
    expect(cost(receipt, changes[3], changes[4])).toEqual([`writes was ${changes[4].length}, expected 0`]);
    console.info(`seed stale last/${development}/${size}: ${measured.errors[0]}`);
    console.info(`seed restamp/${development}/${size}: ${cost(receipt, changes[3], changes[4])[0]}`);
  }
}, 120000);

test('a refused and a superseded reply preserve the grouped rows and their edges', async () => {
  for (const development of modes) {
    const [base, next] = states(8);
    await navigate(page, `running-8-${development}`);
    (await request())(base);
    await settled(page, base);
    const original = await geometry(page, base);
    (await refresh(page))([NaN]);
    await settled(page, base, true);
    expect(await geometry(page, base)).toEqual(original);
    const network = [];
    const record = message => {
      if (message.sessionId === page.sessionId
          && ['Network.requestWillBeSent', 'Network.loadingFailed'].includes(message.method)) network.push(message);
    };
    await page.send('Network.enable');
    browser.cdp.listeners.push(record);
    try {
      const aborted = await refresh(page);
      const active = await refresh(page);
      active(next);
      await settled(page, next);
      const accepted = await geometry(page, next);
      aborted([]);
      await settled(page, next);
      expect(await geometry(page, next)).toEqual(accepted);
      const fetches = network.filter(m => m.method === 'Network.requestWillBeSent' && m.params.request.url === `${origin}/rows`);
      expect(fetches).toHaveLength(2);
      expect(network.some(m => m.method === 'Network.loadingFailed' && m.params.canceled
        && m.params.requestId === fetches[0].params.requestId)).toBe(true);
    } finally {
      browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(record), 1);
      await page.send('Network.disable');
    }
  }
}, 120000);

test('bound display keeps the card edge with rows mounted and agrees with cold publication', async () => {
  const errors = [];
  for (const development of modes) for (const size of [8, 64]) {
    const [base] = states(size);
    await navigate(page, `running-${size}-${development}`);
    (await request())(base);
    await settled(page, base);
    const original = await geometry(page, base);
    expect(original.errors).toEqual([]);
    const hidden = [...base.slice(0, -1), -base.at(-1)];
    (await refresh(page))(hidden);
    await fixtureReady(page, 'last row hidden', `getComputedStyle([...document.querySelectorAll(${literal(entries)})].at(-1)).display==='none'`);
    await settled(page, hidden);
    await navigate(cold, `hidden-${size}-${development}`, true);
    const live = await geometry(page, hidden);
    expect(live.errors).toEqual([]);
    expect(live).toEqual(await geometry(cold, hidden));
    const allHidden = base.map(id => -id);
    (await refresh(page))(allHidden);
    await settled(page, allHidden);
    await fixtureReady(page, 'all rows hidden', `[...document.querySelectorAll(${literal(entries)})].every(e=>getComputedStyle(e).display==='none')`);
    await navigate(cold, `all-hidden-${size}-${development}`, true);
    const allLive = await geometry(page, allHidden);
    const allCold = await geometry(cold, allHidden);
    expect(allLive).toEqual(allCold);
    expect(allLive.data).toHaveLength(size);
    expect(allLive.data.every(([, , box, separator]) => box === null && separator === null)).toBe(true);
    errors.push(...allLive.errors.map(error => `development=${development}, ${error}`));
    await css(cold, '[data-testid=card-host]>div{border-style:none!important}');
    const seeded = await geometry(cold, allHidden);
    expect(seeded.errors).toEqual([
      `card edge with ${size} mounted rows: [0,0,0,0], expected 1px on each side`,
    ]);
    console.info(`seed card edge/${development}/${size}: ${seeded.errors[0]}`);
    (await refresh(page))(base);
    await fixtureReady(page, 'last row shown', `getComputedStyle([...document.querySelectorAll(${literal(entries)})].at(-1)).display!=='none'`);
    await settled(page, base);
    expect(await geometry(page, base)).toEqual(original);
  }
  expect(errors, errors.join('\n')).toEqual([]);
}, 120000);

async function paintedPixels(tab, line) {
  await tab.send('Page.bringToFront');
  const { data } = await tab.send('Page.captureScreenshot', {
    clip: { x: Math.round(line[0]) + 10, y: Math.round(line[1]) - 1, width: 1, height: 3, scale: 1 },
    fromSurface: true,
  });
  return tab.evaluate(`(async()=>{
    const image=new Image();image.src='data:image/png;base64,${data}';await image.decode();
    const canvas=document.createElement('canvas');canvas.width=1;canvas.height=3;
    const context=canvas.getContext('2d');context.drawImage(image,0,0);
    const pixels=context.getImageData(0,0,1,3).data;
    return [0,4,8].map(at=>[...pixels.slice(at,at+3)]);
  })()`);
}

test('a two-row grouped list has an HTML cost and uses no script', async () => {
  for (const development of modes) {
    const file = grouped => reports[`one-${grouped}-${development}`].result.files.find(file => file.file === 'index.html');
    const control = file(false), grouped = file(true);
    console.info(`one list/${development}: ${grouped.raw - control.raw} raw and ${grouped.brotli - control.brotli} Brotli bytes; control ${control.raw}/${control.brotli}, grouped ${grouped.raw}/${grouped.brotli}`);
    await navigate(page, `one-true-${development}`);
    expect(await page.evaluate("document.scripts.length")).toBe(0);
    for (const [value, alpha, foreground] of [['light', 31, 0], ['dark', 41, 255]]) {
      await scheme(page, value);
      const [line, last] = await lines(page, row);
      expect(last).toBeNull();
      const [above, ink, below] = await paintedPixels(page, line);
      expect(above).toEqual(below);
      for (const [channel, background] of above.entries()) {
        const want = Math.round((foreground * alpha + background * (255 - alpha)) / 255);
        expect(Math.abs(ink[channel] - want)).toBeLessThanOrEqual(1);
        expect(ink[channel]).not.toBe(background);
      }
    }
    await navigate(page, `one-false-${development}`);
    expect(await page.evaluate(`!document.querySelector(${literal(list)})&&!document.head.textContent.includes('--exact-separator')`)).toBe(true);
  }
}, 120000);


test('a leading unsized symbol moves the line to its title and keeps the action in the row', async () => {
  const errors = [];
  for (const development of modes) {
    const name = `symbols-${development}`;
    const inspect = tab => tab.evaluate(`['symbol','spaced'].map(id=>{
        const action=document.querySelector('[data-testid='+id+'-action]');
        const title=document.querySelector('[data-testid='+id+'-title]');
        const a=action.getBoundingClientRect(), t=title.getBoundingClientRect(), icon=action.firstElementChild.getBoundingClientRect();
        return {inRow:t.left>icon.right&&t.top>=a.top&&t.bottom<=a.bottom,
          x:t.x-a.x, gap:getComputedStyle(action).columnGap, iconWidth:icon.width, ink:getComputedStyle(action).color};
      })`);
    const alignment = async (tab, label) => {
      const symbols = await inspect(tab);
      const readings = await tab.evaluate(`(${rowReadings})(${literal(rows)})`);
      const actual = await lines(tab, rows);
      return checkLines(readings, actual, (r, i) => i < 2 ? expectedLine(r, symbols[i].x)
        : i === 2 ? expectedLine(r, 16) : null, label);
    };
    for (const blockScripts of [false, true]) {
      await navigate(page, name, blockScripts);
      for (const value of ['light', 'dark']) {
        await scheme(page, value);
        const symbols = await inspect(page);
        expect(symbols.map(s => s.gap)).toEqual(['8px', '20px']);
        for (const symbol of symbols) {
          expect(symbol.inRow).toBe(true);
          // The compiler’s list-symbol-width ramp reads 22.64px at a 16px root.
          expect(symbol.iconWidth).toBeCloseTo(22.64, 1);
          expect(symbol.ink).toBe((await matrix(page, 'inset-grouped', false))[0].actions[0][4]);
        }
        errors.push(...await alignment(page, `${name}/${value}/blocked=${blockScripts}`));
      }
    }
    const defaultLead = await page.evaluate(
      "getComputedStyle(document.querySelector('[data-testid=symbol-action]')).getPropertyValue('--exact-separator-lead')",
    );
    await css(page, `[data-testid=spaced-action]{--exact-separator-lead:${defaultLead}!important}`);
    const seeded = await alignment(page, `${name}/default gap seed`);
    expect(seeded).toEqual([expect.stringContaining('separator geometry')]);
    expect(seeded[0]).toContain('spaced-action');
    console.info(seeded[0]);
  }
  expect(errors, errors.join('\n')).toEqual([]);
});

test('publication names the changing gap that would move a leading symbol separator', () => {
  for (const development of modes) for (const gap of ['bound', 'themed']) {
    const name = `${gap}-gap-${development}`;
    const { status, findings } = reports[name];
    expect(status, `${name}: expected a named refusal, got ${JSON.stringify(findings)}`).toBe(1);
    expect(findings.map(d => d.message)).toEqual([expect.stringContaining('groupedListSeparatorGap')]);
    expect(findings[0].range).toBeDefined();
  }
});

const testId = id => `[data-testid="${id}"]`;

test('metric strings in the disabled condition still select the disabled ink', async () => {
  for (const development of modes) {
    const name = `metric-${development}`;
    expect(reports[name].status, JSON.stringify(reports[name].findings)).toBe(0);
    const read = tab => tab.evaluate(`['subject','disabled','enabled'].map(id=>{
      const node=document.querySelector('[data-testid="'+id+'"]');
      return [node.disabled,getComputedStyle(node).color];
    })`);
    await navigate(page, name);
    await navigate(cold, name, true);
    for (const tab of [page, cold]) {
      const [subject, disabled, enabled] = await read(tab);
      expect(subject, `${name}: disabled button ink disagrees with the disabled reference`).toEqual(disabled);
      expect(subject[1]).not.toBe(enabled[1]);
    }
    await page.evaluate(`document.querySelector(${literal(testId('toggle'))}).click()`);
    await fixtureReady(page, 'subject becomes enabled', `!document.querySelector(${literal(testId('subject'))}).disabled`);
    const [subject, , enabled] = await read(page);
    expect(subject).toEqual(enabled);
  }
});

const disableAnchorRules = tab => tab.evaluate(`[...document.styleSheets].forEach(sheet=>{
  for (const rule of sheet.cssRules) {
    if (rule instanceof CSSSupportsRule && rule.conditionText.includes('anchor-scope')) {
      rule.conditionText=rule.conditionText.startsWith('not') ? '(display:block)' : '(display:invalid)';
    }
  }
})`);

async function paintBounds(tab, id) {
  return tab.evaluate(`(()=>{
    const node=document.querySelector(${literal(testId(id))}), box=node.getBoundingClientRect(), style=getComputedStyle(node);
    return [box.left,box.bottom-parseFloat(style.borderBottomWidth)-1,box.width,parseFloat(style.paddingInlineStart)];
  })()`);
}

async function paintedAt(tab, x, y) {
  const [above, ink] = await paintedPixels(tab, [x - 10, y]);
  return literal(above) !== literal(ink);
}

test('percentage padding uses the row content edge', async () => {
  const errors = [];
  for (const development of modes) {
    const name = `review-paint-${development}`;
    await navigate(page, name);
    await scheme(page, 'light');
    for (const [id, rtl] of [['percentage', false], ['right-to-left', true]]) {
      const [x, y, width, padding] = await paintBounds(page, id);
      expect(width, `${name}/${id}: the row is narrower than its card`).toBe(200);
      expect(padding, `${name}/${id}: 10% resolves against the 600px card`).toBe(60);
      const start = rtl ? x + width - padding : x + padding, step = rtl ? -3 : 3;
      if (!(await paintedAt(page, start + step, y))) errors.push(`${name}/${id}: separator missing after content edge`);
      if (await paintedAt(page, start - step, y)) errors.push(`${name}/${id}: separator painted before content edge`);
    }
  }
  expect(errors, errors.join('\n')).toEqual([]);
}, 120000);

test('a separator keeps the authored containing block without anchor scoping', async () => {
  for (const development of modes) {
    await navigate(page, `review-paint-${development}`);
    const placement = () => page.evaluate(`(()=>{
      const card=document.querySelector(${literal(list + '>section>div')});
      const child=document.querySelector(${literal(testId('positioned'))});
      return [child.offsetParent===card,child.offsetLeft,child.offsetTop];
    })()`);
    await disableAnchorRules(page);
    expect(await placement(), 'separator fallback changed the containing block').toEqual([true, 5, 4]);
    await css(page, `${testId('static-row')}{position:relative!important}`);
    const seeded = await placement();
    expect(seeded[0], 'positioning seed kept the authored containing block').toBe(false);
    console.info(`seed containing block/${development}: positioned row became the containing block`);
  }
});

test('a conditional leading symbol begins the separator at the shown title in live and cold DOM', async () => {
  const errors = [];
  const name = (state, mode) => `conditional-${state}-${mode}`;
  const title = tab => tab.evaluate(`document.querySelector(${literal(testId('conditional-title'))}).getBoundingClientRect().left`);
  for (const development of modes) {
    await navigate(page, name('live', development));
    await navigate(cold, name('live', development), true);
    expect(await subtree(page, list + '>section>div'), 'populated card before activation')
      .toEqual(await subtree(cold, list + '>section>div'));
    await scheme(page, 'light');
    await scheme(cold, 'light');
    for (const disabledAnchors of [false, true]) {
      if (disabledAnchors) {
        await navigate(page, name('live', development));
        await disableAnchorRules(page);
      }
      for (const shown of [true, false]) {
        await navigate(cold, name(shown ? 'shown' : 'hidden', development), true);
        if (disabledAnchors) await disableAnchorRules(cold);
        const condition = `!!document.querySelector(${literal(testId('conditional-symbol'))})===${shown}`;
        await fixtureReady(page, 'conditional symbol state', condition);
        const start = await title(page);
        expect(await title(cold)).toBe(start);
        expect(await subtree(page, list + '>section>div'), 'live and preactivation cards differ')
          .toEqual(await subtree(cold, list + '>section>div'));
        for (const [kind, tab] of [['live', page], ['cold', cold]]) {
          const [, y] = await paintBounds(tab, 'conditional');
          if (await paintedAt(tab, start - 3, y) || !(await paintedAt(tab, start + 3, y))) {
            errors.push(`conditional separator missed the title: development=${development}, shown=${shown}, fallback=${disabledAnchors}, ${kind}`);
          }
        }
        if (shown) await page.evaluate(`document.querySelector(${literal(testId('toggle'))}).click()`);
      }
    }
  }
  expect(errors, errors.join('\n')).toEqual([]);
}, 120000);

test('a route ships the sheet for a grouped list that its live arm reveals', async () => {
  const visit = async path => {
    const href = origin + path;
    await page.send('Page.navigate', { url: href });
    await fixtureReady(page, path, `location.href===${literal(href)}&&document.readyState==='complete'`);
  };
  await page.send('Network.enable');
  try {
    for (const development of modes) {
      const name = `routes-${development}`;
      await page.send('Network.setExtraHTTPHeaders', { headers: { 'x-exact-grouped-product': name } });
      await visit('/');
      expect(await page.evaluate(`document.head.textContent.includes('--exact-separator')`)).toBe(development);
      if (development) {
        await fixtureReady(page, 'development surface', '!!document.body.sessionHost');
        expect(await page.evaluate("document.body.sessionHost.open('/detail')")).toEqual({ Ok: '/detail' });
      } else {
        await visit('/detail');
      }
      expect(await page.evaluate(`document.querySelector(${literal(list)})===null`)).toBe(true);
      await page.evaluate(`document.querySelector(${literal(testId('reveal'))}).click()`);
      await fixtureReady(page, 'visible grouped list after reveal', `!!document.querySelector(${literal(list)})`);
      const readings = await page.evaluate(`(${rowReadings})(${literal(rows)})`);
      const actual = await lines(page, rows);
      expect(checkLines(readings, actual, (r, i) => i === 0 ? expectedLine(r, 16) : null, name)).toEqual([]);
    }
  } finally {
    await page.send('Network.setExtraHTTPHeaders', { headers: {} });
    await page.send('Network.disable');
  }
}, 120000);

test('the geometry check refuses a half-width button', async () => {
  for (const development of modes) {
    const name = `inset-grouped-false-${development}`;
    await navigate(page, name);
    await css(page, `button${row}{width:50%!important}`);
    const { errors } = await verifyMatrix(page, 'inset-grouped', false, name);
    const error = errors.find(error => error.includes('action width'));
    expect(error, 'action check accepted a half-width button').toBeDefined();
    console.info(`seed half-width/${development}: ${error}`);
  }
});

test('live and cold comparison refuses an accessibility change within the card', async () => {
  for (const development of modes) {
    const name = `live-8-0-${development}`;
    await navigate(page, name);
    await navigate(cold, name, true);
    const [base] = states(8);
    expect(await geometry(page, base)).toEqual(await geometry(cold, base));
    await page.evaluate(`document.querySelector(${literal(entries)}).setAttribute('aria-label','Seeded label')`);
    const differences = await geometry(page, base);
    expect(differences, 'live/cold comparison accepted a changed accessible name').not.toEqual(await geometry(cold, base));
    expect(literal(differences.dom)).toContain('Seeded label');
    console.info(`seed accessible name/${development}: card DOM differs at aria-label`);
  }
});

test('the generated shape check refuses a missing many-row section', async () => {
  for (const development of modes) {
    const name = `inset-grouped-false-${development}`;
    await navigate(page, name);
    await page.evaluate(`[...document.querySelectorAll(${literal(list + '>section')})].at(2).remove()`);
    const { errors } = await verifyMatrix(page, 'inset-grouped', false, name);
    const error = errors.find(error => error.includes('generated shape'));
    expect(error, 'fixture floor accepted a missing many-row section').toBeDefined();
    console.info(`seed section floor/${development}: ${error}`);
  }
});

test('fixed card inset preserves separators and adds to default label padding', async () => {
  for (const development of modes) {
    await navigate(page, `fixed-inset-${development}`);
    const edges = await page.evaluate(`[...document.querySelector('${list}>section').children].map(e=>{
      const s=getComputedStyle(e);
      return [s.marginLeft,s.marginRight,s.paddingLeft,s.paddingRight].map(parseFloat);
    })`);
    expect(edges).toEqual([[0, 0, 24, 24], [8, 8, 0, 0], [0, 0, 7, 24]]);
    const [card] = await matrix(page, 'inset-grouped', false);
    expect(card.borders).toEqual([1, 1, 1, 1]);
    expect(card.cardInset).toBe(8);
    expect(card.cardWidth).toBe(card.width - 16);
    const readings = await page.evaluate(`(${rowReadings})(${literal(row)})`);
    expect(readings).toHaveLength(2);
    expect(await lines(page, row)).toEqual([expectedLine(readings[0], 16), null]);
  }
});
