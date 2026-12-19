import { afterAll, beforeAll, expect, test } from 'bun:test';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';
import { editActivation, exactlyOne, excludedVisits, guardedVisitInputs, pinModules, resourceValue, syntax } from './support/reply-script.mjs';

const sizes = [8, 64, 512];
const engine = process.env.EXACT_REPLY_BROWSER ?? 'chromium';
// One reply, a fixed tab bar and two returned strings. The enclosing path,
// both retained pane shells and the arriving labels fit within these limits.
const bound = {turns: 1, descriptors: 11, rows: 9, reads: 20, writes: 11, captures: 9, compares: 11};
const fixture = new URL('./fixtures/reply-visits.contract', import.meta.url);
let temp, browser, exact;

function once(source, pattern, edit) {
  const matches = [...source.matchAll(new RegExp(pattern, pattern.flags + 'g'))];
  if (matches.length !== 1) throw Error(`reply probe needs one ${pattern}, found ${matches.length}`);
  return source.replace(pattern, edit);
}

function instrument(html) {
  const init = JSON.stringify({...Object.fromEntries(Object.keys(bound).map(key => [key, 0])), ms: 0});
  const count = key => `if(r.replyWork)r.replyWork.${key}++;`;
  return editActivation(html, (nodes,root) => {
    const edits = [];
    const insert = (at, text) => edits.push([at, at, text]);
    const body = name => exactlyOne(nodes.filter(n => n.type === 'FunctionDeclaration' && n.id?.name === name),name).body;
    const declaration = (items,name) => exactlyOne(items.filter(n => n.type === 'VariableDeclaration'
      && n.declarations.some(d => d.id.name === name)), name + ' declaration');
    insert(root.end,`r.startReplyWork=()=>r.replyWork=${init};`);
    const turn = body('turn');
    insert(turn.start+1,`${count('turns')}const replyStarted=performance.now();try{`);
    insert(turn.end-1,'}finally{if(r.replyWork)r.replyWork.ms+=performance.now()-replyStarted;}');
    const kept = body('kept');
    insert(kept.start+1,count('reads'));
    insert(declaration(kept.body,'captured').start,count('descriptors'));
    const write = exactlyOne(kept.body.filter(n => n.type === 'ExpressionStatement' && n.expression.type === 'CallExpression'
      && n.expression.callee.object?.name === 'bindingCache' && n.expression.callee.property?.name === 'set'),'kept write');
    insert(write.start,count('writes'));
    insert(body('scopeCapture').start+1,count('captures'));
    insert(declaration([...syntax(body('each'))],'ordinal').start,count('rows'));
    const rows = exactlyOne(body('patch').body.filter(n => n.type === 'ForOfStatement' && n.right.name === 'rows'
      && n.left.declarations?.[0]?.id.name === 'row' && n.body.type === 'BlockStatement'),'patch row traversal');
    insert(rows.body.start+1,count('compares'));
    return edits;
  });
}

function maskPrefixMatch(html) {
  return editActivation(html, (nodes, root, source) => {
    const {test} = exactlyOne(guardedVisitInputs(nodes).filter(dep =>
      resourceValue(dep.alternate, 1) && excludedVisits(dep.test).includes('other')), 'shared reply input');
    const comparison = [...syntax(test)].find(node => node.type === 'BinaryExpression');
    const itemName = source.slice(comparison.left.start, comparison.left.end);
    return [[test.end, test.end, `||${itemName}==="homeDetail"`]];
  });
}

function refusePreparedReply(html, loseCache) {
  return editActivation(html, (nodes, root) => {
    const body = name => exactlyOne(nodes.filter(node => node.type === 'FunctionDeclaration'
      && node.id?.name === name), name).body;
    const split = root.id?.name === 'regionLibrary';
    const owner = split ? '$c.' : '';
    const scope = split ? root.body.start + 1 : root.end;
    const prepared = exactlyOne([...syntax(body(split ? 'regionTurn' : 'turn'))].filter(node => node.type === 'ExpressionStatement'
      && node.expression.left?.name === 'prepared' && node.expression.right?.callee?.name === 'view'), 'prepared reply view');
    const undo = exactlyOne(body('cacheRefuse').body.filter(node => node.type === 'IfStatement'), 'cache journal rollback');
    const restore = body('putBack');
    return [
      [scope,scope,`
        let replyBefore, replyRejected, replyRestored;
        document.body.armReplyRefusal=()=>replyBefore={
          bindings:new Map(${owner}bindingCache),locals:JSON.stringify([...${owner}routeLocals]),
          owners:${owner}routeLocals.size,scope:${owner}acceptedScope,value:${owner}resources[1].value,
        };
        document.body.readReplyRefusal=()=>({prepared:replyRejected,restored:replyRestored,error:turn.error?.message,verdict});
      `],
      [prepared.end,prepared.end,`
        if(replyBefore&&!replyRejected&&${owner}resources[1].value[0][0]==='First'){
          replyRejected={writes:cacheUndo.length,owners:${owner}routeLocals.size-replyBefore.owners};
          throw Error('Refuse prepared resource reply');
        }
      `],
      [restore.end-1,restore.end-1,`
        if(replyRejected&&!replyRestored)replyRestored={
          bindings:${owner}bindingCache.size===replyBefore.bindings.size&&
            [...replyBefore.bindings].every(([key,value])=>${owner}bindingCache.get(key)===value),
          locals:JSON.stringify([...${owner}routeLocals])===replyBefore.locals,
          scope:${owner}acceptedScope===replyBefore.scope,value:${owner}resources[1].value===replyBefore.value,
        };
      `],
      ...(loseCache ? [[undo.start,undo.start,'if(!replyRejected||replyRestored)']] : []),
    ];
  });
}

function publish({shared, mode, origin, wide, noTabs, stale, refusal}) {
  const app = resolve(temp, shared ? 'shared' : 'ordinary');
  mkdirSync(app, {recursive: true});
  copyFileSync(new URL('../../apps/web-fixture/turn-shop/push-retained/app.json', import.meta.url), resolve(app, 'app.json'));
  const out = mkdtempSync(resolve(temp, 'publication-')) + '/site';
  let src = readFileSync(fixture, 'utf8').replaceAll('http://127.0.0.1/', origin);
  if (wide) {
    // An opaque guard has the same outcome but keeps the full input set.
    src = once(src, /visit\.name\.startsWith\("homeDetail"\)/, match =>
      match + ' && visit.name.endsWith("")');
  }
  if (shared || refusal) {
    src = once(src, /^    main [^\n]+$/m, match =>
      match + '\n      text "prepared=view();" testId="authored-marker"' +
      (shared ? '\n      text (pending(answer) ? "Waiting" : "Ready") testId="status"' : ''));
  }
  if (shared) {
    src = once(src, /^              if visit\.name\.startsWith\("homeDetail"\):\n[\s\S]*?(?=\ncomponent ListRow)/m, () => '');
  } else {
    src = once(src, /^              if visit\.name\.startsWith\("home"\):\n[\s\S]*?(?=              if visit\.name == "home")/m, () => '');
  }
  if (noTabs) {
    src = once(src, /  tab home "\/":\n    homeDetail "\/detail"\n  tab other "\/other"\n/,
      () => '  home "/":\n    homeDetail "/detail"\n');
    src = once(src, /  action pick\(tab: string\):\n    nav = select\(nav, tab\)\n/, () => '');
    src = once(src, /      row role="tablist"[\s\S]*?for visit in tab\.stack key=visit\.id:\n([\s\S]*?)(?=\ncomponent ListRow)/,
      (_, body) => '      for visit in stack(nav) key=visit.id:\n' +
        body.split('\n').map(line => line.slice(4)).join('\n'));
  }
  if (refusal) src = once(src, /text label testId="answer"/, () => 'ListRow(id=1000)');
  writeFileSync(resolve(app, 'app.contract'), src);
  const run = Bun.spawnSync([exact, '--static-web', 'build', app, '--out', out, '--json', ...(mode === 'development' ? ['--dev'] : [])]);
  if (run.exitCode) throw Error(run.stdout.toString() + run.stderr.toString());
  const routes = JSON.parse(readFileSync(resolve(out, 'routes.json'), 'utf8'));
  const home = readFileSync(resolve(out, 'index.html'), 'utf8');
  const detail = readFileSync(resolve(out, routes.find(row => row.pattern === '/detail').document), 'utf8');
  const modules = new Map();
  function edit(source) {
    if (stale) source = maskPrefixMatch(source);
    if (refusal) source = refusePreparedReply(source, refusal === 'lose-cache');
    return mode === 'development' ? instrument(source) : source;
  }
  const pin = html => pinModules(html, out, modules, source =>
    source.includes('function regionLibrary(') ? edit(source) : source);
  const entry = pin(home);
  return {home: modules.size ? entry : edit(home), detail: pin(detail), modules};
}

beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'retained-reply-'));
  exact = process.env.EXACT_REPLY_PUBLISHER ?? tool(resolve(import.meta.dir, '../..'), 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
  browser = await suiteBrowser(engine);
}, 120000);

afterAll(async () => {
  await browser?.close();
  if (temp) rmSync(temp, {recursive: true, force: true});
});

async function deliver({size, mode, shared = false, wide = false, noTabs = false, cold = false, stale, refusal}) {
  const labels = ['First', 'Second'];
  let publication;
  const detailRequested = Promise.withResolvers(), detailReply = Promise.withResolvers();
  const server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const path = new URL(request.url).pathname;
    if (publication.modules.has(path)) return new Response(publication.modules.get(path), {headers: {'content-type':'text/javascript'}});
    switch (path) {
      case '/answers/catalogue': return Response.json({rows: Array.from({length: size}, (_, i) => i)});
      case '/answers/detail':
        detailRequested.resolve();
        return Response.json(await detailReply.promise);
      case '/detail': return new Response(publication.detail, {headers: {'content-type': 'text/html'}});
      default: return new Response(publication.home, {headers: {'content-type': 'text/html'}});
    }
  }});
  let page;
  try {
    publication = publish({shared, mode, origin:server.url.href, wide, noTabs, stale, refusal});
    page = await browser.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(server.url.href);
    const homeReader = page.getByTestId('shared-home').getByTestId('shared-answer');
    const detailReader = page.getByTestId('shared-homeDetail').getByTestId('shared-answer');
    if (shared) expect(await homeReader.allTextContents()).toEqual(['Old']);
    const note = page.getByTestId('note-0');
    await note.fill('Kept');
    expect(await page.locator('[data-testid^="note-"]').count()).toBe(size);
    await note.evaluate(node => { node.acceptedBeforeReply = true; });
    await page.getByTestId('open').click();
    await page.waitForURL('**/detail');
    await detailRequested.promise;
    expect(await page.getByTestId('status').innerText()).toBe('Waiting');
    expect(await note.evaluate(node => !!node.closest('[inert]'))).toBe(true);
    if (shared) expect(await detailReader.allTextContents()).toEqual(['Old']);
    await page.evaluate(() => {
      document.body.startReplyWork?.();
      document.body.armReplyRefusal?.();
    });
    detailReply.resolve({labels});
    await page.getByTestId('status').filter({hasText:'Ready'}).waitFor({state:'visible'});
    if (refusal) expect(await page.getByTestId('note-1000').count()).toBe(0);
    else if (!shared) expect(await page.getByTestId('answer').allTextContents()).toEqual(labels);
    expect(await page.getByTestId('status').innerText()).toBe('Ready');
    const detailLabels = shared ? await detailReader.allTextContents() : undefined;
    if (shared || refusal) expect(await page.getByTestId('authored-marker').textContent()).toBe('prepared=view();');
    const work = await page.evaluate(() => {
      const work = document.body.replyWork;
      delete document.body.replyWork;
      return work;
    });
    if (cold) {
      const opened = await page.context().newPage();
      try {
        await opened.goto(new URL('/detail', server.url).href);
        const publishedReader = shared ? 'shared-homeDetail' : 'detail';
        await opened.getByTestId('status').filter({hasText:'Ready'}).waitFor({state:'visible'});
        expect(await opened.getByTestId(publishedReader).innerText()).toBe(await page.getByTestId(publishedReader).innerText());
      } finally {
        await opened.close();
      }
    }
    await page.goBack();
    await page.waitForURL(server.url.href);
    expect(await note.inputValue()).toBe('Kept');
    expect(await note.evaluate(node => !!node.closest('[inert]'))).toBe(false);
    expect(await note.evaluate(node => node.acceptedBeforeReply)).toBe(true);
    const rollback = refusal ? await page.evaluate(() => document.body.readReplyRefusal()) : undefined;
    expect(errors).toEqual([]);
    return {size, ...work, homeLabels:shared ? await homeReader.allTextContents() : undefined,
      detailLabels, rollback};
  } finally {
    detailReply.resolve({labels});
    await page?.context().close();
    server.stop(true);
  }
}

function excess(work) {
  return Object.keys(bound).filter(counter => work[counter] > bound[counter]);
}

test('a detail reply bounds view work by its changed readers', async () => {
  const readings = [];
  for (const size of sizes) readings.push(await deliver({size, mode: 'development'}));
  console.info('REPLY_COUNTS=' + JSON.stringify(readings));
  expect(readings.map(excess)).toEqual(sizes.map(() => []));
  for (const counter of Object.keys(bound)) {
    expect(readings.map(row => row[counter]), counter).toEqual(sizes.map(() => readings[0][counter]));
  }
}, 60000);

test('a single stack also keeps its covered catalogue during a reply', async () => {
  const readings = [];
  for (const size of sizes) readings.push(await deliver({size, mode: 'development', noTabs: true}));
  console.info('REPLY_NO_TABS=' + JSON.stringify(readings));
  expect(readings.map(excess)).toEqual(sizes.map(() => []));
  for (const counter of Object.keys(bound)) {
    expect(readings.map(row => row[counter]), counter).toEqual(sizes.map(() => readings[0][counter]));
  }
  await deliver({size:64, mode:'release', noTabs:true, cold:true});
}, 60000);

test('conservative visit inputs cannot pass the same reply work check', async () => {
  for (const size of sizes) {
    const work = await deliver({size, mode: 'development', wide: true});
    console.info('REPLY_WIDE_SEED=' + JSON.stringify(work));
    expect(excess(work)).toContain('rows');
    expect(work.rows).toBe(bound.rows + size);
  }
}, 60000);

for (const mode of ['development', 'release']) {
  test(`${mode} gives both visit readers the reply and preserves the catalogue draft`, async () => {
    const options = {size:64, mode, shared:true};
    const values = ({homeLabels,detailLabels}) => [homeLabels,detailLabels];
    const accepted = [['First','Second'],['First','Second']];
    const check = row => expect(values(row)).toEqual(accepted);
    check(await deliver({...options, cold:true}));
    const result = await deliver({...options, stale:true});
    console.info('REPLY_STALE_SEED=' + JSON.stringify({mode,...result}));
    expect(values(result)).toEqual([accepted[0],['Old']]);
    expect(() => check(result)).toThrow();
  }, 30000);

  test(`${mode} restores accepted records after refusing a prepared reply`, async () => {
    const check = row => expect(row.restored).toEqual({bindings:true,locals:true,scope:true,value:true});
    for (const refusal of ['prepare', 'lose-cache']) {
      const {rollback} = await deliver({size:8, mode, refusal});
      console.info('REPLY_ROLLBACK=' + JSON.stringify({mode,refusal,...rollback}));
      expect(rollback.prepared.writes).toBeGreaterThan(0);
      expect(rollback.prepared.owners).toBe(2);
      expect(rollback.error).toBe('Refuse prepared resource reply');
      expect(rollback.verdict).toBe('Accepted');
      if (refusal === 'prepare') check(rollback);
      else {
        expect(rollback.restored).toEqual({bindings:false,locals:true,scope:true,value:true});
        expect(() => check(rollback)).toThrow();
      }
    }
  }, 30000);
}
