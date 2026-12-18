import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { documentFor } from './routes-publication.mjs';

const addresses = {
  'visit-href': '/',
  'duplicate-site': '/home',
  'query-shell': '/home?q=blue',
  'query-link': '/?q=blue',
  'row-key': '/',
  'covering-guard': '/home',
  'covering-css': '/home',
  'covering-8': '/home',
  'covering-64': '/home',
  'derive-alias': '/',
  'covered-original': '/',
  'hash-minimal': '/?q=1#x',
  'href-minimal': '/detail#x',
  'hash-view': '/#x',
  'href-identity': '/detail#x',
  'href-slot': '/#x',
  'string-key': '/',
};
let root, browser;
const engine = process.env.EXACT_KEYED_STACK_BROWSER ?? 'chromium';
const covers = name => name.startsWith('covering-');
const fragmentCases = new Set(['hash-minimal', 'href-minimal', 'hash-view', 'href-slot']);

beforeAll(async () => {
  root = process.env.EXACT_KEYED_STACK_OUT;
  if (!root) {
    root = await mkdtemp(join(tmpdir(), 'keyed-stack-'));
    const cargo = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test',
      'keyed-stack', '--', '--ignored'], {
      env: { ...process.env, CARGO_INCREMENTAL: '0', EXACT_KEYED_STACK_OUT: root },
      stdout: 'inherit', stderr: 'inherit',
    });
    expect(await cargo.exited).toBe(0);
  }
  browser = await suiteBrowser(engine);
}, 180000);

afterAll(async () => {
  await browser?.close();
  if (root && !process.env.EXACT_KEYED_STACK_OUT) await rm(root, { recursive: true, force: true });
});

async function frame(page) {
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  return page.evaluate(() => {
    const nodes = id => [...document.querySelectorAll(`[data-testid="${id}"]`)];
    const shown = id => nodes(id).find(node => !node.closest('[inert],[hidden]'));
    const text = id => shown(id)?.textContent.trim() ?? null;
    return {
      address: location.pathname + location.search,
      hash: location.hash,
      route: text('route'), query: text('query'), count: text('count'),
      row: text('row'), home: text('home-row'),
      href: shown('permalink')?.getAttribute('href') ?? null,
      hashed: text('hashed'), entryUrl: text('entry-url'),
      entryLink: shown('entry-link')?.getAttribute('href') ?? null,
      hashLink: shown('hash-link')?.getAttribute('href') ?? null,
      buttons: nodes('increment').map(node => [!!node.closest('[inert]'), !!node.onclick]),
      homeCount: shown('pane-home')?.querySelector('[data-testid=count]')?.textContent ?? null,
      sheets: [...document.head.querySelectorAll('style')].filter(node =>
        node.textContent.includes('[data-route-pane][inert]{visibility:hidden}')).length,
      rows: nodes('paint-row').filter(node => !node.closest('[inert],[hidden]')).length,
      panes: ['start', 'home', 'away'].flatMap(name => nodes('pane-' + name).map(node =>
        [name, !!node.closest('[inert]'), getComputedStyle(node).visibility])),
    };
  });
}

async function drive(name, change = text => text, interruption, fixture = name) {
  const dir = join(root, fixture);
  const publication = await Bun.file(join(dir, 'publication.json')).json();
  if (!publication.accepted) return { publication };
  const site = join(dir, 'site');
  const table = await Bun.file(join(site, 'routes.json')).json();
  const address = addresses[name];
  const file = Bun.file(join(site, documentFor(table, address.split('#')[0]).document));
  const source = await file.text();
  const chunks = [];
  const requested = Promise.withResolvers(), release = Promise.withResolvers();
  let interrupt = interruption;
  const server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch(request) {
      const url = new URL(request.url);
      if (url.pathname.startsWith('/regions/')) {
        chunks.push(url.pathname);
        let code = await Bun.file(join(site, url.pathname)).text();
        if (interrupt && code.startsWith('const regionPaths=')) {
          const fault = interrupt;
          interrupt = null;
          requested.resolve();
          if (fault === 'refuse') return new Response('', {status: 503});
          if (fault === 'tamper') code = 'globalThis.tampered=true;' + code;
          else await release.promise;
        }
        return new Response(code, {headers: {'content-type': 'text/javascript'}});
      }
      const row = documentFor(table, url.pathname + url.search);
      const body = await Bun.file(join(site, row.document)).text();
      return new Response(change(body), {
        status: row.status ?? 200,
        headers: { 'content-type': 'text/html' },
      });
    },
  });
  const page = await browser.newPage();
  page.setDefaultTimeout(2500);
  const errors = [], inputErrors = [];
  page.on('pageerror', error => errors.push(error.message));
  const activeButton = name === 'duplicate-site' ? page.getByTestId('pane-home').getByTestId('increment')
    : page.locator('[data-testid=increment]:not([inert] *)');
  try {
    const entry = name === 'duplicate-site' ? '/' : address;
    const status = (await page.goto(new URL(entry, server.url).href)).status();
    if (name === 'duplicate-site') {
      // Opening Home from Start leaves a second copy of the same authored button.
      await page.getByTestId('home').click();
      await page.waitForURL(new URL(address, server.url).href);
    }
    const before = await frame(page);
    let after, direct, sameDocument, abandoned, handoffMs;
    try {
      if (covers(name)) {
        // A split page imports its navigation listener after DOMContentLoaded.
        if (source.includes('const regionPress=')) await page.evaluate('import(regionPress).then(() => {})');
        if (interruption) {
          await page.evaluate(() => {
            window.departure = navigation.navigate('/').finished.then(
              () => 'accepted', error => error.name + ': ' + error.message);
          });
          await requested.promise;
          if (interruption === 'abort') {
            await page.evaluate(() => navigation.navigate('#superseded').finished.then(() => null));
            release.resolve();
          }
          abandoned = {reason: await page.evaluate(() => window.departure), frame: await frame(page)};
          abandoned.errors = errors.splice(0);
          if (interruption === 'refuse') {
            interrupt = 'tamper';
            const message = await page.evaluate(() => navigation.navigate('/').finished
              .then(() => 'accepted', error => error.message));
            expect(interrupt).toBeNull();
            expect(message).toMatch(/^Region fetch failed: regions\//);
            expect(await page.evaluate(() => !!globalThis.tampered)).toBe(false);
            expect(await frame(page)).toEqual(before);
            // WebKit also reports the rejected module as a page error.
            expect(errors.splice(0)).toEqual(engine === 'webkit'
              ? ['Cannot load script due to integrity mismatch'] : []);
          }
        }
        const original = await page.evaluateHandle(() => document);
        const started = performance.now();
        await page.getByTestId('start').click();
        await page.waitForURL(new URL('/', server.url).href);
        await page.evaluate(() => globalThis.navigation?.transition?.finished);
        after = await frame(page);
        handoffMs = performance.now() - started;
        sameDocument = await original.evaluate(documentBefore => documentBefore === document).catch(() => false);
        await page.goto(server.url.href);
        direct = await frame(page);
      } else if (name === 'href-identity') {
        await page.getByTestId('entry-link').click();
        after = await frame(page);
      } else if (before.buttons.some(([inert]) => !inert)) {
        await activeButton.click();
        after = await frame(page);
      }
    } catch (error) {
      inputErrors.push(error.message.split('\n')[0]);
    }
    return {
      publication: { accepted: true }, status, bytes: file.size,
      split: source.includes('regionState={'),
      inlineBytes: [...source.matchAll(/<script[^>]*>([\s\S]*?)<\/script>/g)]
        .reduce((sum, [, code]) => sum + Buffer.byteLength(code), 0),
      before, after, direct, sameDocument, fetched: chunks.length, errors, inputErrors, abandoned, handoffMs,
    };
  } finally {
    release.resolve();
    await page.close();
    server.stop(true);
  }
}

function failures(name, reading) {
  if (!reading.publication.accepted) {
    const findings = reading.publication.findings.filter(finding => finding.severity === 'error');
    if (fragmentCases.has(name) && findings.length === 1 &&
        findings[0].id === 'web.static-required' &&
        findings[0].message === 'A keyed stack view needs fragment-aware route sessions' &&
        findings[0].fixes.some(fix => fix.title === 'Remove the fragment read or use a literal fragment link')) return [];
    return ['publication'];
  }
  const { status, before, after, direct, sameDocument, split, errors, inputErrors } = reading;
  const missed = [];
  if (status !== 200 || before.address + before.hash !== addresses[name]) missed.push('entry');
  if (errors.length) missed.push('page error');
  if (inputErrors.length) missed.push('input');
  switch (name) {
    case 'visit-href':
      if (before.href !== '/') missed.push('permalink');
      if (after?.count !== '1') missed.push('increment');
      break;
    case 'duplicate-site':
      if (before.route !== 'home' || before.homeCount !== '0') missed.push('home entry');
      if (before.buttons.length !== 2 || before.buttons.filter(([inert]) => inert).length !== 1) missed.push('covered copy');
      if (after?.homeCount !== '1') missed.push('increment');
      break;
    case 'query-shell':
      if (before.route !== 'home' || before.home !== 'Home row') missed.push('home entry');
      if (before.query !== 'blue') missed.push('query');
      break;
    case 'query-link':
      if (before.query !== 'blue') missed.push('query');
      if (before.home !== null) missed.push('covered home row');
      if (after?.count !== '1') missed.push('increment');
      break;
    case 'row-key':
      if (before.row !== 'Row' || after?.row !== 'Row') missed.push('row');
      if (before.count !== '0' || after?.count !== '0') missed.push('refused key write');
      break;
    case 'covering-guard':
    case 'covering-css':
    case 'covering-8':
    case 'covering-64':
      if (before.route !== 'home' || after?.route !== 'start') missed.push('navigation');
      if (split && !sameDocument) missed.push('handoff');
      if (name === 'covering-css' && !split) missed.push('split');
      if (!after?.panes.some(([name, inert, paint]) => name === 'start' && !inert && paint === 'visible')
          || !after?.panes.some(([name, inert, paint]) => name === 'home' && inert && paint === 'hidden')
          || JSON.stringify(after?.panes) !== JSON.stringify(direct?.panes)) missed.push('pane paint');
      if (after?.sheets !== 1 || direct?.sheets !== 1) missed.push('one stylesheet');
      if (['covering-8', 'covering-64'].includes(name) &&
          (before.rows !== 0 || after?.rows !== Number(name.slice(9)) ||
           after?.rows !== direct?.rows)) missed.push('retained rows');
      break;
    case 'derive-alias':
    case 'string-key':
    case 'covered-original':
      if (before.route !== 'start' || after?.count !== '1') missed.push('increment');
      break;
    case 'hash-minimal':
      if (before.query !== '1') missed.push('query');
      // The shared fragment check also applies to a document with no local press.
    case 'hash-view':
      if (before.hashed !== 'hashed') missed.push('fragment text');
      break;
    case 'href-minimal':
      if (before.hashLink !== 'x') missed.push('fragment link');
      if (before.entryLink !== '/detail#2') missed.push('visit identity link');
      break;
    case 'href-identity':
      if (before.entryLink !== '/detail#3') missed.push('visit identity link');
      if (after?.hash !== '#3') missed.push('link destination');
      break;
    case 'href-slot':
      if (before.hashLink !== '#x-0') missed.push('fragment link');
      if (after?.count !== '1') missed.push('increment');
      break;
  }
  return missed;
}

for (const name of Object.keys(addresses)) {
  test(name, async () => {
    const reading = await drive(name);
    const missed = failures(name, reading);
    console.info('KEYED_STACK=' + JSON.stringify({ name, ...reading, failures: missed }));
    expect(missed).toEqual([]);
  });
}

const seeds = [
  ['visit-href', '()=>items[1][2]', '()=>missingVisit[1][2]', 'page error', /missingVisit/],
  ['duplicate-site', 'node.onclick=row.press?node._door:null;',
    "(row.press&&row.attrs['data-testid']==='increment'?r.querySelector('[data-testid=increment]'):node).onclick=row.press?node._door:null;",
    'increment'],
  ['query-shell', 'each(nav[1],', 'each((void 0)[1],', 'page error', /undefined/],
  ['query-link', '(routeTop()[2],"q")', '(routeTop()[2],"")', 'query'],
  ['row-key', "if(typeof value==='number'&&!Number.isFinite(value))", "if(name!=='key'&&typeof value==='number'&&!Number.isFinite(value))",
    'refused key write'],
  ['href-identity', '((routeTop()[2]+"#")+String(routeTop()[0]))', '((routeTop()[2]+"#")+String(0))',
    'visit identity link'],
  ['covering-css', 'regionState.needsCover=true;', '', 'pane paint'],
  ['covering-64', 'regionState.needsCover=true;',
    "regionState.needsCover=true;document.head.insertAdjacentHTML('beforeend','<style>[data-route-pane][inert]{visibility:hidden}</style>');",
    'one stylesheet'],
];
for (const [name, from, to, missed, pageError] of seeds) {
  test(`the ${name} check refuses its behavior mutation`, async () => {
    let applied = 0;
    const reading = await drive(name, source => {
      const count = source.split(from).length - 1;
      if (count !== 1) return source;
      applied++;
      return source.replace(from, to);
    });
    expect(applied).toBe(1);
    expect(reading.inputErrors).toEqual([]);
    expect(failures(name, reading)).toContain(missed);
    if (pageError) expect(reading.errors.join('\n')).toMatch(pageError);
    else expect(reading.errors).toEqual([]);
    console.info('KEYED_STACK_SEED=' + JSON.stringify({ name, failures: failures(name, reading), errors: reading.errors }));
  });
}

for (const [interruption, reason] of [['refuse', /dynamically imported module|Importing a module script failed/i], ['abort', /AbortError/]]) {
  test(`an interrupted handoff leaves source styles unchanged (${interruption})`, async () => {
    const reading = await drive('covering-css', undefined, interruption);
    expect(reading.abandoned?.reason).toMatch(reason);
    expect(reading.abandoned.frame).toEqual({
      ...reading.before, hash: interruption === 'abort' ? '#superseded' : '',
    });
    const notification = interruption === 'abort' ? /^(Navigation was aborted|The operation was aborted\.?|AbortError)$/ : reason;
    expect(reading.abandoned.errors.filter(error => !notification.test(error.trim()))).toEqual([]);
    expect(reading.inputErrors).toEqual([]);
    expect(failures('covering-css', reading)).toEqual([]);
    console.info('KEYED_STACK_INTERRUPTION=' + JSON.stringify({ interruption, ...reading.abandoned, sheetsOnRetry: reading.after.sheets }));
  }, 10000);
}

for (const [name, missed] of [['hash-view', 'fragment text'], ['href-slot', 'fragment link']]) {
  test(`the ${name} check refuses a publication with a frozen fragment`, async () => {
    const reading = await drive(name, undefined, undefined, name + '-seed');
    expect(reading.publication.accepted).toBe(true);
    expect(failures(name, reading)).toEqual([missed]);
    console.info('KEYED_STACK_SEED=' + JSON.stringify({name, failures: failures(name, reading)}));
  });
}
