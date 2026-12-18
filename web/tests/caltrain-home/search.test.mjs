import { expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { tool } from '../../../tools/browser/paths.mjs';
import { published } from '../adoption/sequences/reference.mjs';
import { serve } from './support.mjs';

const publication = process.env.EXACT_CALTRAIN_SITE;
// The reference publisher's binary, in a run that names one.
const reference = process.env.EXACT_CALTRAIN_REFERENCE;
const search = page => page.getByTestId('station-search');
const matches = page => page.getByTestId('stations-screen').getByText('Matches', {exact:true});
const values = async page => [await search(page).inputValue(), await matches(page).count(),
  await page.getByTestId('stations-screen').getByTestId('station-paloalto').count()];

async function drive(run, {cache = false, entry = '/stations'} = {}) {
  const site = serve(join(publication, 'release'), false, true);
  const browser = await suiteBrowser('chromium', cache ?
    {needs:['bfcache'], ignoreDefaultArgs:['--disable-back-forward-cache']} : {});
  try {
    const page = await browser.newPage();
    const faults = [];
    page.on('pageerror', error => faults.push(error.message));
    page.setDefaultTimeout(4000);
    await page.goto(new URL(entry, site.url).href, {waitUntil:'load'});
    await run(page);
    expect(faults).toEqual([]);
  } finally {
    await browser.close();
    site.stop(true);
  }
}

const modes = ['release','development'];
// The staged app published by one publisher: each mode's directory and admission verdicts.
async function publish(publisher) {
  const work = mkdtempSync(join(tmpdir(), 'caltrain-admission-'));
  const built = {close: () => rmSync(work, {recursive:true})};
  try {
    for (const mode of modes) {
      const dir = join(work, mode), args = ['--static-web','build',join(publication,'app'),'--out',dir,'--json'];
      if (mode === 'development') args.push('--dev');
      const child = Bun.spawn([publisher, ...args], {stdout:'pipe', stderr:'pipe'});
      const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
      if (code) throw Error(mode + ': ' + out + err);
      built[mode] = {dir, needs: JSON.parse(out).result.control_needs};
    }
  } catch (error) { built.close(); throw error; }
  return built;
}

// The search field is under the route stack's `for`, so every document of this page is
// outside admission to ordered early input (LLP 1172.011.000 §9). The publisher refuses it by
// that clause's name, and text entered before the page's script arrives is delivered as the
// reference publisher's page delivers it. Both publishers link activation's adoption by one
// fact of a document's markup, so their agreement cannot say that choice is right; each
// document says it here. `stations/index.html` mounts the field and its script names every
// part of adoption; `index.html` and `404.html` mount no control and name none. The seeds of
// that choice are the publisher's: the fact forced each way in
// `seeded_reference_writer_adopts_only_what_its_cold_document_mounts`.
const adoption = ['controlEarly','controlActivate','controlRelease','_hold'];
const scriptOf = text => text.slice(text.lastIndexOf('<script'));
function adopts(text) {
  const script = text.lastIndexOf('<script');
  return [/<(input|select|textarea)[\s>]/.test(text.slice(0, script)), adoption.filter(part => text.slice(script).includes(part))];
}

// The names say what a document that mounts no control lost, not that it lost nothing else.
// The three documents are one program, so the script of a document that mounts no control is
// the script of the one that mounts the field with adoption's spans taken out, and nothing
// more: the two declarations and the hold's test whole, the cold row's branch, the hold and
// the debt in the repair, each store of either, and activation's call. A span that is absent
// or repeated fails here; so do the seeds in the row, which take the editor or the history
// return out of such a document as well and still name no part of adoption.
function close(script, open) {
  let depth = 0;
  for (let at = open; at < script.length; at++) {
    if (script[at] === '{') depth++;
    else if (script[at] === '}' && !--depth) return at + 1;
  }
  throw Error('unclosed brace at ' + open);
}
// The one span that starts with `head`, which ends at an opening brace, through its closing brace.
function block(script, head) {
  const at = script.indexOf(head);
  if (at < 0 || script.indexOf(head, at + 1) >= 0) throw Error('needs exactly one ' + head);
  return [at, close(script, at + head.length - 1)];
}
function swap(script, from, to, count) {
  const parts = script.split(from);
  if (parts.length - 1 !== count) throw Error(`needs ${count} of ${from}, found ${parts.length - 1}`);
  return parts.join(to);
}
function withoutAdoption(script, mode) {
  for (const head of ['function controlRelease(n){', 'let controlEarly=[];function controlActivate(){', 'if(n._hold&&!e._early){']) {
    const [at, end] = block(script, head);
    script = script.slice(0, at) + script.slice(end);
  }
  // A row found in the cold markup is listed for adoption; any other is published as it mounts.
  const [at, listed] = block(script, 'if(controlEarly&&!fresh){');
  if (!script.startsWith('else{', listed)) throw Error('the cold row has no fresh branch');
  const end = close(script, listed + 4);
  script = script.slice(0, at) + script.slice(listed + 5, end - 1) + script.slice(end);
  script = swap(script, 'if(n.composing||n._hold){if(write)n._owed=true;return}', 'if(n.composing)return;', 1);
  for (const [store, count] of [['n._hold=false;',2],['n._owed=false;',2],['c._hold=false;c._owed=false;',1]]) script = swap(script, store, '', count);
  if (mode === 'release') return swap(script, 'controlActivate();', '', 1);
  // A development page that resumes a session records the cold models where it does not activate.
  script = swap(script, 'if(!globalThis.exactSessionCold){turn(', 'if(!globalThis.exactSessionCold)turn(', 1);
  return swap(script, 'controlActivate();}else{for(const [n,v]of controlEarly)n.model=v;controlEarly=null;}', '', 1);
}
const lost = {
  editor: script => { const [at, end] = block(script, 'function controlEditor(n){'); return script.slice(0, at) + script.slice(end); },
  'history return': script => {
    const [at, end] = block(script, "addEventListener('pageshow',e=>{");
    if (!script.startsWith(');', end)) throw Error('the history return is one listener');
    return script.slice(0, at) + script.slice(end + 2);
  },
};
test.skipIf(!publication)('a repeated search field keeps every document outside admission', async () => {
  const built = await publish(tool(resolve(import.meta.dir, '../../..'), 'exact', ['-p','exact-cli','--bin','exact']));
  try {
    for (const mode of modes) {
      expect(Object.entries(built[mode].needs).map(([file, {early_input:verdict}]) =>
        [mode, file, verdict.class, verdict.clause, verdict.awaited.split(':')[0]]))
        .toEqual(['404.html','index.html','stations/index.html'].map(file =>
          [mode, file, 'repeated-control', 'a bound control is repeated', 'early-control-interference']));
      // The rows below drive this publication.
      expect([mode, published(built[mode].dir)]).toEqual([mode, published(join(publication, mode))]);
      const read = file => readFileSync(join(publication, mode, file), 'utf8');
      expect(['404.html','index.html','stations/index.html'].map(file => [mode, file, ...adopts(read(file))]))
        .toEqual([[mode, '404.html', false, []], [mode, 'index.html', false, []], [mode, 'stations/index.html', true, adoption]]);
      // A cold page with covered panes carries this rule in its sheet. Home installs
      // the same rule on activation. Each document needs exactly one copy.
      const activation = file => {
        const html = read(file), script = scriptOf(html);
        const cover = '@layer{:where([data-route-pane=""][inert]){visibility:hidden}[data-route-pane]{transition-behavior:normal!important}[data-route-pane=""][inert]{clip-path:polygon(0 0)!important}}';
        expect(html.split(cover)).toHaveLength(2);
        if (file !== 'index.html') {
          expect(script).not.toContain(cover);
          return script;
        }
        return swap(script, `document.head.insertAdjacentHTML('afterbegin','<style>${cover}</style>');`, '', 1);
      };
      const expected = withoutAdoption(activation('stations/index.html'), mode);
      for (const file of ['404.html','index.html']) {
        const script = activation(file);
        expect([mode, file, script === expected]).toEqual([mode, file, true]);
        for (const [part, lose] of Object.entries(lost)) {
          const seeded = lose(script);
          expect([mode, file, part, seeded.length < script.length, adopts(seeded)[1], seeded === expected])
            .toEqual([mode, file, part, true, [], false]);
        }
      }
    }
  } finally { built.close(); }
// The time covers building the publisher.
}, 600_000);

// Outside admission the publication is the reference publisher's, byte for byte, in both
// modes: this tree's publisher built without the admitted writer, which links adoption by
// the same fact. A run that names that publisher's binary compares every published file.
test.skipIf(!publication || !reference)('the publication outside admission is the reference publisher\'s byte for byte', async () => {
  const built = await publish(reference);
  try {
    for (const mode of modes) expect([mode, published(built[mode].dir)]).toEqual([mode, published(join(publication, mode))]);
  } finally { built.close(); }
}, 120_000);

async function mark(cdp, text) {
  await cdp.send('Input.imeSetComposition', {text,selectionStart:text.length,selectionEnd:text.length});
}

test.skipIf(!publication)('an open picker filters marked text, replaces it, and restores the list on cancellation', async () => {
  await drive(async page => {
    const cdp = await page.context().newCDPSession(page);
    await search(page).focus();
    await mark(cdp,'Palo');
    expect(await values(page)).toEqual(['Palo',1,1]);
    await mark(cdp,'nonstation');
    expect(await values(page)).toEqual(['nonstation',1,0]);
    await mark(cdp,'');
    expect(await matches(page).count()).toBe(0);
    await mark(cdp,'Pal');
    await cdp.send('Input.insertText',{text:'Palo'});
    expect(await values(page)).toEqual(['Palo',1,1]);
    await page.keyboard.press('End');
    expect(await page.getByTestId('search-hint').textContent()).toContain('End');
    await page.keyboard.press('Tab');
    expect(await page.getByTestId('search-hint').count()).toBe(0);
  });
});

for (const cached of [false,true]) {
  test.skipIf(!publication)(`history returns to the ${cached ? 'retained' : 'recreated'} picker`, async () => {
    await drive(async page => {
      await search(page).fill('Palo');
      await page.evaluate(() => {
        globalThis.originalDocument = true;
        addEventListener('pageshow', event => globalThis.cacheReturn = event.persisted);
      });
      const next = new URL('/outside', page.url()).href;
      await page.goto(next);
      await page.goBack({waitUntil:'commit'});
      if (cached) await page.waitForFunction(() => globalThis.cacheReturn);
      else await page.waitForLoadState('load');
      expect(await page.evaluate(() => !!globalThis.originalDocument)).toBe(cached);
      expect(await values(page)).toEqual(['Palo',1,1]);
    }, {cache:cached});
  });
}

function refuseFilter() {
  const lower = String.prototype.toLowerCase;
  String.prototype.toLowerCase = function() {
    if (String(this) === 'refuse') {
      globalThis.refusalSeen = true;
      throw Error('refuse station filter');
    }
    return lower.call(this);
  };
}

test.skipIf(!publication)('a refused station filter repairs its field and accepts the next edit', async () => {
  await drive(async page => {
    await search(page).fill('Palo');
    await page.evaluate(refuseFilter);
    await search(page).fill('refuse');
    expect(await page.evaluate(() => globalThis.refusalSeen)).toBe(true);
    expect(await values(page)).toEqual(['Palo',1,1]);
    await search(page).fill('nonstation');
    expect(await values(page)).toEqual(['nonstation',1,0]);
  });
});

test.skipIf(!publication)('the removed picker ignores a late input and composition end', async () => {
  await drive(async page => {
    const stale = await search(page).elementHandle();
    await page.getByTestId('station-paloalto').first().click();
    expect(await stale.evaluate(n => n.isConnected)).toBe(false);
    await stale.evaluate(n => {
      n.value='Palo';
      n.dispatchEvent(new InputEvent('input'));
      n.dispatchEvent(new CompositionEvent('compositionend',{data:'Palo'}));
    });
    await page.getByTestId('change-station').click();
    expect(await matches(page).count()).toBe(0);
    expect(await search(page).inputValue()).toBe('');
  });
});

for (const closed of ['disabled','inert']) {
  test.skipIf(!publication)(`the picker drops an input delivered under ${closed}`, async () => {
    await drive(async page => {
      await search(page).fill('Palo');
      await search(page).evaluate((n, kind) => {
        const owner = kind === 'disabled' ? n : n.parentElement;
        owner[kind] = true;
        n.value = 'nonstation';
        n.dispatchEvent(new InputEvent('input',{bubbles:true}));
        owner[kind] = false;
      }, closed);
      expect(await values(page)).toEqual(['Palo',1,1]);
    });
  });
}

for (const entry of ['/', '/404.html']) {
  test.skipIf(!publication)(`the first station field mounted from ${entry} filters marked text`, async () => {
    await drive(async page => {
      expect(await search(page).count()).toBe(0);
      await page.evaluate(() => { globalThis.startingDocument = document; });
      if (entry === '/') await page.getByTestId('change-station').click();
      else await page.evaluate(() => {
        const link = document.createElement('a');
        link.href = '/stations';
        document.body.append(link);
        link.click();
      });
      await search(page).focus();
      expect(await page.evaluate(() => document === globalThis.startingDocument)).toBe(true);
      const cdp = await page.context().newCDPSession(page);
      await mark(cdp,'Palo');
      expect(await values(page)).toEqual(['Palo',1,1]);
      await mark(cdp,'');
      expect(await values(page)).toEqual(['',0,2]);
    }, {entry});
  });
}

test.skipIf(!publication)('cancelling marked text after replacing a selection filters the retained prefix', async () => {
  await drive(async page => {
    const cdp = await page.context().newCDPSession(page);
    await search(page).fill('Palo Alto');
    await search(page).evaluate(n => n.setSelectionRange(4,9));
    await mark(cdp,'ZZZ');
    expect(await values(page)).toEqual(['PaloZZZ',1,0]);
    await mark(cdp,'');
    expect(await values(page)).toEqual(['Palo',1,1]);
  });
});

test.skipIf(!publication)('a restored search whose filter refuses returns to the accepted query', async () => {
  await drive(async page => {
    await search(page).fill('refuse');
    expect(await values(page)).toEqual(['refuse',1,0]);
    await page.addInitScript(refuseFilter);
    await page.goto(new URL('/outside',page.url()).href);
    await page.goBack({waitUntil:'load'});
    expect(await page.evaluate(() => globalThis.refusalSeen)).toBe(true);
    expect(await values(page)).toEqual(['',0,2]);
  });
});

test.skipIf(!publication)('a refusing marked edit stays visible until the composition ends', async () => {
  await drive(async page => {
    const cdp = await page.context().newCDPSession(page);
    await search(page).focus();
    await page.evaluate(refuseFilter);
    await mark(cdp,'refuse');
    expect(await page.evaluate(() => globalThis.refusalSeen)).toBe(true);
    expect(await values(page)).toEqual(['refuse',0,2]);
    await cdp.send('Input.insertText',{text:'refuse'});
    expect(await values(page)).toEqual(['',0,2]);
  });
});

test.skipIf(!publication)('Back works on the first press while the station search has focus', async () => {
  await drive(async page => {
    await page.setViewportSize({width:390, height:844});
    await page.getByTestId('change-station').click();
    await search(page).fill('Palo');
    await page.getByTestId('search-hint').waitFor();
    await page.getByTestId('stations-back').click();
    await page.waitForURL(new URL('/', page.url()).href);
  }, {entry:'/'});
});
