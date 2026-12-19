import { afterAll, beforeAll, describe, expect, test } from 'bun:test';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';

const sizes = [8, 64, 512];
const layouts = ['covered', 'visible'];
const engine = process.env.EXACT_PUSH_BROWSER ?? 'chromium';
// The arriving pane has eight nodes. Allow fixed work for the enclosing
// shell and the two tab roots, and require zero retained membership reads.
const bound = {turns: 1, capture: 17, retire: 24, reads: 32, writes: 24, compares: 16, members: 0};
const fixture = 'apps/web-fixture/turn-shop/push-retained';

function once(source, pattern, edit) {
  const matches = [...source.matchAll(new RegExp(pattern, pattern.flags + 'g'))];
  if (matches.length !== 1) throw Error(`push probe needs one ${pattern}, found ${matches.length}`);
  return source.replace(pattern, edit);
}

function instrument(source) {
  const count = key => match => match + `r.pushWork.${key}++;`;
  const state = JSON.stringify({...Object.fromEntries(Object.keys(bound).map(key => [key, 0])), ms: 0});
  source = once(source, /const r=document.currentScript.parentElement;/, match => match + `r.pushWork=${state};`);
  source = once(source, /function turn\(body\)\{/, match => match + `r.pushWork.turns++;const started=performance.now();try{`);
  source = once(source, /return verdict;}\n/, match => match.replace('}', '}finally{r.pushWork.ms+=performance.now()-started;} }'));
  source = once(source, /function scopeCapture\([^)]*\)\{/, count('capture'));
  source = once(source, /function walk\(a,b\)\{/, count('retire'));
  source = once(source, /function kept\([^)]*\)\{/, count('reads'));
  source = once(source, /bindingCache.set\(identity,\{inputs,value,scope:captured.scope\}\);/, count('writes'));
  source = once(source, /for\(const row of rows\)\{(?=let node=old\.get\(row.key\);|\$work\.patchRows\+\+;if\(row\.group\)\{let unit=old\.get\(row.key\);)/, count('compares'));
  return once(source, /const next=members\([^)]*\),live=new Set\(next\),removed=old.members.filter\(key=>!live.has\(key\)\);/,
    match => match + 'r.pushWork.members+=old.members.length+next.length;');
}

const workFailures = (row, limits) => Object.keys(limits).filter(key => row[key] > limits[key]);
const failures = row => workFailures(row, bound);
let temp, browser, visible;
const publications = new Map();
let exact;

function variant(name, adjust, base = fixture) {
  const dir = resolve(temp, name);
  mkdirSync(dir);
  copyFileSync(resolve(fixture, 'app.json'), resolve(dir, 'app.json'));
  writeFileSync(resolve(dir, 'app.contract'), adjust(readFileSync(resolve(base, 'app.contract'), 'utf8')));
  return dir;
}

function publish(layout, app, mode, publisher = exact, root = temp) {
  const flags = mode === 'development' ? ['--dev'] : [];
  const out = resolve(root, layout + '-' + mode);
  if (root === temp || !existsSync(resolve(out, 'routes.json'))) {
    const run = Bun.spawnSync([publisher, '--static-web', 'build', app, '--out', out, ...flags, '--json']);
    if (run.exitCode) throw Error(run.stdout.toString() + run.stderr.toString());
  }
  const routes = JSON.parse(readFileSync(resolve(out, 'routes.json'), 'utf8'));
  return {
    home: readFileSync(resolve(out, 'index.html'), 'utf8'),
    detail: readFileSync(resolve(out, routes.find(row => row.pattern === '/detail/:id').document), 'utf8'),
  };
}

describe('routed push work', () => {
  beforeAll(async () => {
    temp = mkdtempSync(resolve(tmpdir(), 'retained-push-'));
    exact = process.env.EXACT_PUSH_PUBLISHER ?? tool(resolve(import.meta.dir, '../..'), 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
    visible = variant('visible', source => {
      const unkeyed = once(source, /^          column navigationKey=[^\n]+$/m, () => '          column:');
      const nested = once(unkeyed, /        for visit in tab\.stack[\s\S]*?(?=\ncomponent ListRow)/,
        block => '        if size >= 8:\n' + block.split('\n').map(line => line ? '  ' + line : line).join('\n'));
      return once(once(nested, /for group in/, () => 'for group, index in'),
        /\$\{group\}\.\$\{item\}/, () => '${index + 1}.${item}');
    });
    for (const [layout, app] of [['covered', fixture], ['visible', visible]]) {
      for (const mode of ['release', 'development']) {
        const document = publish(layout, app, mode);
        if (mode === 'development') document.home = instrument(document.home);
        publications.set(layout + '-' + mode, document);
      }
    }
    // The depth fixture builds a full stack before the timed push.
    browser = await suiteBrowser(engine, engine === 'firefox'
      ? {firefoxUserPrefs: {'dom.navigation.navigationRateLimit.count': 1024}}
      : {});
  }, 120000);

  afterAll(async () => {
    await browser?.close();
    if (temp) rmSync(temp, {recursive: true, force: true});
  });

  async function push(layout, size, publication, {cold = false, text = '0', nodes = 8} = {}) {
    const server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: request => {
      const document = new URL(request.url).pathname === '/detail/0' ? publication.detail : publication.home;
      return new Response(document, {headers: {'content-type': 'text/html'}});
    }});
    let page;
    try {
      page = await browser.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.goto(server.url.href);
      for (let n = 8; n < size; n *= 8) await page.getByTestId('grow').click();
      expect(await page.locator('[data-testid^="row-"]').count()).toBe(size);
      const note = page.getByTestId('note-0');
      await note.fill('Kept');
      await note.evaluate(node => { node.acceptedBeforePush = true; });
      await page.evaluate(() => {
        if (document.body.pushWork) {
          for (const key of Object.keys(document.body.pushWork)) document.body.pushWork[key] = 0;
        }
      });
      await page.getByTestId('row-0').click();
      await page.waitForURL('**/detail/0');
      const work = await page.evaluate(() => document.body.pushWork);
      const details = page.getByTestId('detail');
      const expected = text + '\n1.1\n1.2\n2.1\n2.2';
      expect(await details.innerText()).toBe(expected);
      if (cold) {
        const opened = await page.context().newPage();
        try {
          await opened.goto(new URL('/detail/0', server.url).href);
          expect(await opened.getByTestId('detail').innerText()).toBe(expected);
        } finally {
          await opened.close();
        }
      }
      expect(await note.evaluate(node => !!node.closest('[inert]'))).toBe(layout === 'covered');
      expect(await note.evaluate(node => node.acceptedBeforePush)).toBe(true);
      const newNodes = await details.evaluate(node => 1 + node.querySelectorAll('*').length);
      expect(newNodes).toBe(nodes);
      await page.goBack();
      await page.waitForURL(server.url.href);
      await note.waitFor({state: 'visible'});
      expect(await note.inputValue()).toBe('Kept');
      expect(await note.evaluate(node => !!node.closest('[inert]'))).toBe(false);
      expect(errors).toEqual([]);
      return {layout, size, newNodes, ...work};
    } finally {
      await page?.context().close();
      server.stop(true);
    }
  }

  test('a push prepares and compares work bounded by the arriving pane', async () => {
    const rows = [];
    for (const layout of layouts) {
      for (const size of sizes) rows.push(await push(layout, size, publications.get(layout + '-development')));
    }
    console.info('PUSH_COUNTS=' + JSON.stringify(rows));
    expect(rows.map(failures)).toEqual(rows.map(() => []));
    for (const layout of layouts) {
      const counts = rows.filter(row => row.layout === layout).map(row => Object.keys(bound).map(key => row[key]));
      expect(counts).toEqual(counts.map(() => counts[0]));
    }
  }, 60000);

  test('release push preserves the list and Back restores its edited row', async () => {
    for (const layout of layouts) {
      for (const size of sizes) await push(layout, size, publications.get(layout + '-release'), {cold: size === sizes[0]});
    }
  }, 60000);

  test('retaining the unread tab frame fails the same work bound', async () => {
    for (const layout of layouts) {
      const document = publications.get(layout + '-development');
      const home = layout === 'covered'
        ? once(document.home, /each\(items\[0\]\[1\],j\d+,j\d+,\[k,\[\],\]\)/,
          match => match.replace('[k,[],]', '[k,items]'))
        : once(document.home, /each\(items\[1\]\[1\]\.map\(\(v,i\)=>\[v,i\]\),j\d+,j\d+,\[k,\[\[\],indices\]\]\)/,
          match => match.replace('[[],indices]', '[items,indices]'));
      const row = await push(layout, sizes.at(-1), {...document, home});
      console.info('PUSH_SEED=' + JSON.stringify(row));
      expect(failures(row)).toEqual(layout === 'covered'
        ? ['members'] : ['capture', 'retire', 'reads', 'writes', 'compares']);
    }
  }, 60000);

  // Each page has its own history and server. Let every probe clean up before reporting an error.
  async function together(jobs) {
    const outcomes = await Promise.allSettled(jobs.map(run => run()));
    return outcomes.map(outcome => {
      if (outcome.status === 'rejected') throw outcome.reason;
      return outcome.value;
    });
  }

  async function deepPush(depth, publication) {
    const server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: () => new Response(publication.home,
      {headers: {'content-type': 'text/html'}})});
    let page;
    try {
      page = await browser.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.goto(server.url.href);
      const note = page.getByTestId('note-0');
      await note.fill('Kept across visits');
      // WebKit permits 100 history writes in a 30-second window. Make every
      // preparatory push through the native API and leave room for the probe.
      const batch = engine === 'webkit' ? 96 : depth;
      for (let remaining = depth - 1; remaining > 0; remaining -= batch) {
        await page.evaluate(count => {
          const button = document.querySelector('[data-testid=arrive]');
          for (let n = 0; n < count; n++) button.click();
        }, Math.min(batch, remaining));
        if (remaining > batch) await Bun.sleep(30500);
      }
      const retained = await page.evaluate(() => {
        if (document.body.pushWork) {
          for (const key of Object.keys(document.body.pushWork)) document.body.pushWork[key] = 0;
        }
        return document.querySelectorAll('[data-testid=detail]').length;
      }, depth);
      expect(retained).toBe(depth - 1);
      await page.waitForURL('**/detail/' + (depth - 1));
      await page.getByTestId('arrive').click();
      await page.waitForURL('**/detail/' + depth);
      const work = await page.evaluate(() => document.body.pushWork);
      const details = page.locator('[data-testid=detail]:not([inert] *)');
      expect(await details.innerText()).toBe(depth + '\n1.1\n1.2\n2.1\n2.2');
      await page.goBack();
      await page.waitForURL('**/detail/' + (depth - 1));
      expect(await details.innerText()).toBe((depth - 1) + '\n1.1\n1.2\n2.1\n2.2');
      expect(await note.inputValue()).toBe('Kept across visits');
      expect(errors).toEqual([]);
      return {depth, ...work};
    } finally {
      await page?.context().close();
      server.stop(true);
    }
  }

  test('only panes whose visibility changes prepare a new scope on push', async () => {
    const app = variant('retained-visits', source => {
      const action = [
        '  state sequence = 0',
        '  action arrive:',
        '    let destination = sequence + 1',
        '    sequence = destination',
        '    nav = push(nav, path("detail", `${destination}`))',
      ].join('\n');
      const actions = once(source, /  action open/, match => action + '\n' + match);
      return once(actions, /    main navigationKey=[^\n]+/, match =>
        match + '\n      button press=arrive testId="arrive":\n        text "Open next"');
    });
    // With the arriving pane and visibility changes fixed, each retained
    // visit adds at most one kept read, retirement check and DOM comparison.
    const over = row => {
      const limits = {...bound, capture: 20, writes: 24,
        reads: row.depth + 21, retire: row.depth + 15, compares: row.depth + 12};
      return workFailures(row, limits);
    };
    const release = publish('retained-visits', app, 'release');
    const dev = publish('retained-visits', app, 'development');
    dev.home = instrument(dev.home);
    const measured = sizes.map(depth => () => deepPush(depth, dev));
    const jobs = [...measured, ...sizes.map(depth => () => deepPush(depth, release))];
    if (!process.env.EXACT_PUSH_CONTROL) {
      const home = once(dev.home, /\(items\[0\]\[0\]===routeTop\(\)\[0\]\)/, () => 'nav');
      const extra = once(dev.home, /kept\('n3',k,\[bindingVersions\[2\],s0,\(items\[0\]\[0\]===routeTop\(\)\[0\]\),items\],j\d+\)/,
        read => '(' + read + ',' + read + ')');
      jobs.push(() => deepPush(sizes.at(-1), {...dev, home}), () => deepPush(sizes.at(-1), {...dev, home: extra}));
    }
    const results = await together(jobs);
    const rows = results.slice(0, sizes.length);
    console.info('PUSH_VISITS=' + JSON.stringify(rows));
    expect(rows.map(over)).toEqual(rows.map(() => []));
    expect(rows.map(({capture, writes}) => [capture, writes])).toEqual(rows.map(() => [rows[0].capture, rows[0].writes]));
    if (!process.env.EXACT_PUSH_CONTROL) {
      const [seed, repeated] = results.slice(2 * sizes.length);
      console.info('PUSH_VISIBILITY_SEED=' + JSON.stringify(seed));
      expect(over(seed)).toEqual(['capture', 'retire', 'reads', 'writes']);
      console.info('PUSH_READ_SEED=' + JSON.stringify(repeated));
      expect(over(repeated)).toEqual(['reads']);
    }
  }, engine === 'webkit' ? 240000 : 60000);

  test('a descendant can still read the full tab frame', async () => {
    const marker = '[k,[],]';
    const app = variant('tab-reader', source => once(source, /text visit\.params\.id/,
      match => match + '\n                text tab.name\n                text "' + marker + '"'));
    for (const mode of ['release', 'development']) {
      const document = publish('tab-reader', app, mode);
      await push('covered', 8, document, {cold: true, text: '0\nhome\n' + marker, nodes: 10});
    }
  }, 60000);

  async function opened(document, observe, options) {
    const server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: request => new Response(
      new URL(request.url).pathname === '/detail/0' ? document.detail : document.home,
      {headers: {'content-type': 'text/html'}})});
    let page;
    try {
      page = await browser.newPage(options);
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.goto(server.url.href);
      return await observe(page, server.url, errors);
    } finally {
      await page?.context().close();
      server.stop(true);
    }
  }

  function turnFixture(layout) {
    return variant('pane-turns-' + layout, source => {
      source = once(source, /^  tab other "\/other"$/m, line =>
        line + ':\n    otherDetail "/other/:id"');
      source = once(source, /^  action grow:$/m, line => [
        '  action swap:',
        '    nav = replace(nav, "/detail/1")',
        '  action refuse:',
        '    nav = replace(nav, "/detail/2")',
        '  action pick(name: string):',
        '    nav = select(nav, name)',
        '  action openOther(id: number):',
        '    nav = push(nav, path("otherDetail", `${id}`))',
        line,
      ].join('\n'));
      source = once(source, /^    main navigationKey=[^\n]+$/m, line => [
        line,
        '      button press=swap testId="replace":',
        '        text "Replace"',
        '      button press=refuse testId="refuse":',
        '        text "Refuse"',
        '      button press=pick("home") testId="select-home":',
        '        text "Home"',
        '      button press=pick("other") testId="select-other":',
        '        text "Other"',
        '      button press=openOther(0) testId="other-first":',
        '        text "Open other first"',
        '      button press=openOther(1) testId="other-next":',
        '        text "Open other next"',
      ].join('\n'));
      source = once(source, /^( +)text visit\.params\.id$/m, (line, indent) =>
        line + '\n' + indent + 'for rejected in range(visit.params.id == "2" ? -1 : 0) key=rejected:\n'
          + indent + '  text rejected.toString()');
      return once(source, /^( +)column(?: navigationKey=[^\n]+)?:\n( +)if visit\.name == "home":$/m,
        (_, indent, child) => indent + 'column '
          + (layout === 'covered' ? 'navigationKey=`${visit.id}` ' : '')
          + 'testId=`pane-${visit.id}`:\n'
          + child + 'text visit.name\n'
          + child + 'if visit.name == "otherDetail":\n'
          + child + '  text visit.params.id\n'
          + child + 'if visit.name == "home":');
    }, layout === 'covered' ? fixture : visible);
  }

  const paneSteps = [
    ['initial', null, '/', 2],
    ['push home', 'row-0', '/detail/0', 3],
    ['replace', 'replace', '/detail/1', 3],
    ['back', 'back', '/', 2],
    ['forward', 'forward', '/detail/1', 3],
    ['refused replace', 'refuse', '/detail/1', 3],
    ['select other', 'select-other', '/other', 3],
    ['push other', 'other-first', '/other/0', 4],
    ['return home', 'select-home', '/detail/1', 4],
    ['return other', 'select-other', '/other/0', 4],
    ['push after switching', 'other-next', '/other/1', 5],
  ];

  function paneSnapshot(page) {
    return page.evaluate(() => Array.from(document.querySelectorAll('[data-testid^="pane-"]'), node => [
      node.dataset.testid,
      node.hasAttribute('inert'),
      node.getClientRects().length > 0 && getComputedStyle(node).visibility === 'visible',
      node.textContent,
    ]));
  }

  async function paneJourney(publication, mode) {
    return opened(publication, async (page, server, errors) => {
      const rows = [];
      const entry = () => page.evaluate(() => [history.length, navigation.currentEntry?.getState()?.router]);
      for (const [step, action, path, count] of paneSteps) {
        const refused = action === 'refuse';
        const before = refused ? await entry() : null;
        if (action === 'back') await page.goBack();
        else if (action === 'forward') await page.goForward();
        else if (action) await page.getByTestId(action).click();
        await page.waitForURL(new URL(path, server).href);
        await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
        const panes = await paneSnapshot(page);
        expect(panes.length).toBe(count);
        if (refused) {
          if (mode === 'development') expect(await page.evaluate(() => document.body.exact.verdict)).toBe('CommitRefused');
          expect(await entry()).toEqual(before);
          expect(panes).toEqual(rows.at(-1)[1]);
        }
        rows.push([step, panes]);
      }
      expect(errors).toEqual([]);
      return rows;
    });
  }

  test('every pane matches trunk through replace, traversal, refusal and tab changes', async () => {
    const trunk = process.env.EXACT_PUSH_TRUNK_PUBLISHER;
    const root = process.env.EXACT_PUSH_TRUNK_PUBLICATIONS ?? temp;
    const snapshots = [];
    const frozen = JSON.parse(readFileSync(new URL('./turn-push-panes.json', import.meta.url)));
    for (const layout of layouts) {
      const app = turnFixture(layout);
      for (const mode of ['release', 'development']) {
        const key = layout + '-' + mode;
        const reference = trunk && publish('trunk-' + layout, app, mode, trunk, root);
        const expected = reference ? {
          cold: await opened(reference, paneSnapshot, {javaScriptEnabled: false}),
          steps: await paneJourney(reference, mode),
        } : frozen[layout];
        if (reference) {
          console.info('PUSH_TURN_TRUNK=' + JSON.stringify([key, expected]));
          expect(expected, key + ': frozen trunk observation').toEqual(frozen[layout]);
        }
        const publication = publish('turns-' + layout, app, mode);
        const cold = await opened(publication, paneSnapshot, {javaScriptEnabled: false});
        const actual = await paneJourney(publication, mode);
        snapshots.push({key, expected, actual, cold});
      }
    }
    for (const {key, expected, actual, cold} of snapshots) {
      expect(cold, key + ': before activation').toEqual(expected.cold);
      const shown = panes => panes.filter(([, , visible]) => visible);
      expect(shown(cold), key + ': activation preserves shown panes').toEqual(shown(actual[0][1]));
      for (const [index, [step, panes]] of actual.entries()) {
        expect([step, panes], key + ': ' + step).toEqual(expected.steps[index]);
      }
    }
  }, 120000);

  const tabReaders = [
    ['component prop', ['ReadTab(name=tab.name)'], [
      'component ReadTab:',
      '  props:',
      '    name: string',
      '  view:',
      '    text name testId="tab-read"',
    ]],
    ['derive', ['ReadTab(name=tab.name)'], [
      'component ReadTab:',
      '  props:',
      '    name: string',
      '  derive label = `${name}`',
      '  view:',
      '    text label testId="tab-read"',
    ]],
    ['nested list key', ['for label in ["home"] key=tab.name:', '  text label testId="tab-read"'], []],
  ];

  for (const [kind, view, component] of tabReaders) {
    test('a tab read through a ' + kind + ' survives a push', async () => {
      const id = 'tab-read-' + kind.replaceAll(' ', '-');
      const app = variant(id, source => once(source, /^                text visit\.params\.id$/m,
        line => [line, ...view.map(row => '                ' + row)].join('\n'))
        + '\n' + component.join('\n') + '\n');
      async function read(publication) {
        return opened(publication, async (page, _server, errors) => {
          expect(await page.getByTestId('row-0').count()).toBe(1);
          expect(errors).toEqual([]);
          await page.getByTestId('row-0').click();
          return page.evaluate(nested => {
            const text = document.querySelector('[data-testid=tab-read]');
            const key = text?.dataset.k;
            return [location.pathname, text?.textContent ?? null,
              nested ? !!key && JSON.parse(key.slice(key.indexOf('['))).at(-1)[1] === '"home":0' : null,
              document.body.exact?.verdict ?? null];
          }, kind === 'nested list key');
        });
      }
      for (const mode of ['release', 'development']) {
        const publication = publish(id, app, mode);
        const expected = ['/detail/0', 'home', kind === 'nested list key' ? true : null];
        const actual = await read(publication);
        expect(actual.slice(0, 3)).toEqual(expected);
        if (process.env.EXACT_PUSH_CONTROL) continue;
        const home = once(publication.home, /each\(items\[0\]\[1\],j\d+,j\d+,\[k,items\]\)/,
          match => match.replace('[k,items]', '[k,[],]'));
        const seeded = await read({...publication, home});
        console.info('PUSH_TAB_READ_SEED=' + JSON.stringify({kind, mode, seeded}));
        expect(seeded.slice(0, 3)).not.toEqual(expected);
        expect(seeded).toEqual(['/', null, kind === 'nested list key' ? false : null,
          mode === 'development' ? 'CommitRefused' : null]);
      }
    }, 60000);
  }

  test('one numeric split pane limits visibility narrowing for both pane sites', async () => {
    const source = `routes nav:
  tab home "/":
    detail "/detail/:id"
  tab other "/other"
  notfound
component App:
  state count = 0
  action arrive:
    nav = push(nav, "/detail/0")
  action increment:
    count = count + 1
  view:
    main navigationKey=\`\${top(nav).id}\` navigationBack="back":
      button press=arrive testId="split-push":
        text "Push"
      button press=increment:
        text count.toString()
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          if visit.name == "home":
            column navigationKey=\`\${visit.id}\`WIDTH testId="side-pane":
              text "Side"
          column navigationKey=\`\${visit.id}\` testId="plain-pane":
            text visit.name
`;
    for (const width of ['none', '400']) {
      const id = 'split-' + width;
      const app = variant(id, () => once(source, /WIDTH/, () => width === '400' ? ' navigationSplit="400"' : ''));
      for (const mode of ['release', 'development']) {
        const publication = publish(id, app, mode);
        const read = [...publication.home.matchAll(/kept\('n\d+',k,\[([^\n]*?)\],j\d+\)/g)]
          .map(match => match[1]);
        const selected = read.filter(deps => deps.includes('===routeTop()[0]')).length;
        const router = read.filter(deps => /(?:^|,)nav(?:,|$)/.test(deps)).length;
        console.info('PUSH_SPLIT_LIMIT=' + JSON.stringify({mode, width, selected, router}));
        // A numeric split opts the entire plan out, including the plain pane.
        expect([selected, router]).toEqual(width === '400' ? [0, 3] : [2, 1]);
        await opened(publication, async (page, server, errors) => {
          await page.getByTestId('split-push').click();
          await page.waitForURL(new URL('/detail/0', server).href);
          const top = page.locator('[data-testid=plain-pane]:not([inert])');
          expect(await top.innerText()).toBe('detail');
          expect(errors).toEqual([]);
        });
      }
    }
  }, 60000);

  test('a flat view adopts the visit supplied by its row', async () => {
    const app = variant('flat-visit', () => `routes nav:
  tab home "/":
    detail "/detail/:id"
  tab other "/other"
  notfound render=build

component App:
  action navigate:
    nav = push(nav, path("detail", "0"))
  view:
    main navigationKey=\`\${top(nav).id}\` navigate=navigate:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          column navigationKey=\`\${visit.id}\` testId=\`pane-\${visit.name}\`:
            text visit.name
`);
    const adopt = document => opened(document, async (page, _url, errors) => {
      if (errors.length) throw Error('Visit adoption: ' + errors.join('; '));
      const panes = await page.getByTestId(/^pane-/).evaluateAll(nodes =>
        nodes.map(node => [node.dataset.testid, node.textContent]));
      expect(panes).toEqual([['pane-home', 'home'], ['pane-other', '']]);
    });
    for (const mode of ['release', 'development']) {
      const document = publish('flat-visit', app, mode);
      await adopt(document);
      if (mode === 'development' && !process.env.EXACT_PUSH_CONTROL) {
        const home = once(document.home, /\(v1\[0\]===routeTop\(\)\[0\]\)/,
          () => '(items[0][0]===routeTop()[0])');
        await expect(adopt({...document, home})).rejects.toThrow(
          /Visit adoption: (items is not defined|Can't find variable: items)/);
      }
    }
  }, 60000);

  test('a visit composes an inherited mode in the tab scope', async () => {
    const app = variant('tab-mode', source => once(source,
      /^        for visit in tab\.stack[\s\S]*?(?=\ncomponent ListRow:)/m,
      block => '        column -exact-mode=(tab.name == "home" ? "density=roomy" : "density=compact"):\n'
        + once(block, /column navigationKey=[^\n]+/,
          () => 'column -exact-mode="tone=strong" testId=`pane-${visit.name}`:').replace(/^./gm, '  $&')));
    writeFileSync(resolve(app, 'app.forma'), `forma pins

axes
  density = compact | roomy
  tone = quiet | strong

theme
  space = 4px
    when density=roomy: 8px
`);
    const adopts = document => opened(document, async (page, url, errors) => {
      if (errors.length) throw Error('Inherited mode: ' + errors.join('; '));
      const mode = (page, name) => page.getByTestId('pane-' + name).getAttribute('data-exact-mode');
      expect(await mode(page, 'home')).toBe('density=roomy tone=strong');
      expect(await mode(page, 'other')).toBe('density=compact tone=strong');
      await page.getByTestId('row-0').click();
      await page.waitForURL('**/detail/0');
      expect(await mode(page, 'detail')).toBe('density=roomy tone=strong');
      const cold = await page.context().newPage();
      await cold.goto(new URL('/detail/0', url).href);
      expect(await mode(cold, 'detail')).toBe(await mode(page, 'detail'));
      expect(errors).toEqual([]);
    });
    for (const mode of ['release', 'development']) {
      const document = publish('tab-mode', app, mode);
      await adopts(document);
      if (mode === 'development' && !process.env.EXACT_PUSH_CONTROL) {
        const home = once(document.home, /each\(items\[0\]\[1\],j\d+,j\d+,\[k,items\]\)/,
          match => match.replace('[k,items]', '[k,[],]'));
        await expect(adopts({...document, home})).rejects.toThrow(/Inherited mode: .*undefined/);
      }
    }
  }, 60000);

  function navigateCachedPane(document, viewport = false, size = 8) {
    return opened(document, async (page, url, errors) => {
      const home = page.getByTestId('note-0');
      const detail = page.getByTestId('detail');
      const covered = node => node.evaluate(element => !!element.closest('[inert]'));
      if (viewport) expect(await page.getByTestId('viewport').innerText()).toBe(String(page.viewportSize().width));
      expect(await covered(home)).toBe(false);
      for (let n = 8; n < size; n *= 8) await page.getByTestId('grow').click();
      expect(await page.locator('[data-testid^="row-"]').count()).toBe(size);
      await home.fill('Kept');
      await page.evaluate(() => {
        if (document.body.pushWork) {
          for (const key of Object.keys(document.body.pushWork)) document.body.pushWork[key] = 0;
        }
      });
      await page.getByTestId('row-0').click();
      await page.waitForURL('**/detail/0');
      await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
      const work = await page.evaluate(() => document.body.pushWork);
      if (!await covered(home)) throw Error('The cached Home pane remains interactive after push');
      expect(await covered(detail)).toBe(false);
      const cold = await page.context().newPage();
      await cold.goto(new URL('/detail/0', url).href);
      expect(await cold.getByTestId('detail').innerText()).toBe(await detail.innerText());
      await cold.close();
      await page.goBack();
      await page.waitForURL(url.href);
      expect(await covered(home)).toBe(false);
      expect(await home.inputValue()).toBe('Kept');
      await page.goForward();
      await page.waitForURL('**/detail/0');
      expect(await covered(home)).toBe(true);
      expect(await covered(detail)).toBe(false);
      expect(errors).toEqual([]);
      return {size, ...work};
    });
  }

  async function checkCachedPane(document, mode, viewport, inputs) {
    if (mode === 'development') document.home = instrument(document.home);
    const jobs = sizes.map(size => () => navigateCachedPane(document, viewport, size));
    if (mode === 'development' && !process.env.EXACT_PUSH_CONTROL) {
      const reread = once(document.home, /each\(items\[0\]\[1\],j\d+,j\d+,\[k,\[\],\]\)/,
        match => match.replace('[k,[],]', '[k,items]'));
      const home = once(document.home, inputs, match => match.replace('nav,', ''));
      jobs.push(
        () => navigateCachedPane({...document, home: reread}, viewport, sizes.at(-1)),
        () => expect(navigateCachedPane({...document, home}, viewport)).rejects.toThrow('The cached Home pane remains interactive'),
      );
    }
    const results = await together(jobs);
    if (mode === 'release') return;
    const rows = results.slice(0, sizes.length);
    // The wrappers add fixed cache and DOM visits. Covering the outgoing
    // pane still does no membership work for the retained list.
    const limits = {turns: 1, capture: 24, retire: 28, reads: 34, writes: 30, compares: 24, members: 0};
    console.info('PUSH_CACHE_COUNTS=' + JSON.stringify({viewport, rows}));
    expect(rows.map(row => row.turns)).toEqual(rows.map(() => 1));
    expect(rows.map(row => workFailures(row, limits))).toEqual(rows.map(() => []));
    const counts = rows.map(row => Object.keys(limits).map(key => row[key]));
    expect(counts).toEqual(counts.map(() => counts[0]));
    if (process.env.EXACT_PUSH_CONTROL) return;
    const seed = results[sizes.length];
    console.info('PUSH_CACHE_SEED=' + JSON.stringify({viewport, seed}));
    expect(workFailures(seed, limits)).toEqual(['members']);
  }

  for (const mode of ['release', 'development']) test(`a cached viewport list refreshes a contained pane on push and traversal (${mode})`, async () => {
    const app = variant('viewport-visit-app-' + mode, source => {
      const viewport = 'type Window = { width: number }\n\n' + once(source, /^component App:\n/m,
        match => match + '  resource viewport = exactViewport() as shape Window\n');
      const read = once(viewport, /^      for tab /m,
        match => '      text `\${viewport.width}` testId="viewport"\n' + match);
      return once(read, /^          column navigationKey=[\s\S]*?(?=\ncomponent ListRow:)/m,
        block => '          for copy in [0] key=copy:\n' + block.replace(/^./gm, '  $&'));
    });
    await checkCachedPane(publish('viewport-visit', app, mode), mode, true,
      /viewportList\(2,k,\[bindingVersions\[1\],nav,s0,items\]/);
  }, 60000);

  for (const mode of ['release', 'development']) test(`a pinned tabpanel refreshes a contained pane on push and traversal (${mode})`, async () => {
    const app = variant('pinned-panel-app-' + mode, source => once(source,
      /^          column navigationKey=[\s\S]*?(?=\ncomponent ListRow:)/m,
      block => `          row role="tablist":
            button role="tab" aria-controls="panel" press=grow:
              text "Show"
          column role="tabpanel" id="panel" -exact-mode=(size >= 8 ? "density=roomy" : "density=compact"):
` + block.replace(/^./gm, '  $&')));
    writeFileSync(resolve(app, 'app.forma'), `forma pins

axes
  density = compact | roomy

theme
  space = 4px
    when density=roomy: 8px
`);
    await checkCachedPane(publish('pinned-panel', app, mode), mode, false,
      /kept\('o4',k,\[bindingVersions\[1\],nav,s0,items\]/);
  }, 60000);

  test('a conditional above the tab leaves the visible push work bounded', async () => {
    const app = variant('conditional-tabs', source => {
      const unkeyed = once(source, /^          column navigationKey=[^\n]+$/m, () => '          column:');
      const wrapped = once(unkeyed, /^      for tab in nav\.tabs[\s\S]*?(?=\ncomponent ListRow)/m,
        block => '      if size >= 8:\n' + block.replace(/^./gm, '  $&'));
      return once(once(wrapped, /for group in/, () => 'for group, index in'),
        /\$\{group\}\.\$\{item\}/, () => '${index + 1}.${item}');
    });
    for (const mode of ['development', 'release']) {
      const document = publish('conditional-tabs', app, mode);
      if (mode === 'development') document.home = instrument(document.home);
      const rows = [];
      for (const size of sizes) rows.push(await push('visible', size, document, {cold: size === sizes[0]}));
      if (mode === 'release') continue;
      console.info('PUSH_CONDITIONAL_COUNTS=' + JSON.stringify(rows));
      expect(rows.map(failures)).toEqual(rows.map(() => []));
      const counts = rows.map(row => Object.keys(bound).map(key => row[key]));
      expect(counts).toEqual(counts.map(() => counts[0]));

      if (process.env.EXACT_PUSH_CONTROL) continue;
      const home = once(document.home, /each\(items\[0\]\[1\]\.map\(\(v,i\)=>\[v,i\]\),j\d+,j\d+,\[k,\[\[\],indices\]\]\)/,
        match => match.replace('[[],indices]', '[items,indices]'));
      const seed = await push('visible', sizes.at(-1), {...document, home});
      console.info('PUSH_CONDITIONAL_SEED=' + JSON.stringify(seed));
      expect(failures(seed)).toEqual(['capture', 'retire', 'reads', 'writes', 'compares']);
    }
  }, 60000);

  test('a pane that reads the router needs no separate selected bit', async () => {
    const app = variant('router-reader', source => once(source, /text visit\.params\.id/,
      match => match + '\n                text tab.name\n                text top(nav).url'));
    const bit = '(items[0][0]===routeTop()[0])';
    const check = document => {
      if (document.home.includes(bit)) throw Error('The pane already reads the router: extra selected bit');
    };
    for (const mode of ['release', 'development']) {
      const document = publish('router-reader', app, mode);
      if (mode === 'development') document.home = instrument(document.home);
      const actual = await push('covered', 8, document, {cold: true, text: '0\nhome\n/detail/0', nodes: 10});
      if (mode !== 'development') continue;
      check(document);

      if (process.env.EXACT_PUSH_CONTROL) continue;
      const home = once(document.home, /kept\('n\d+',k,\[bindingVersions\[1\],s0,nav,items\]/,
        match => match.replace(',items]', ',' + bit + ',items]'));
      const seeded = await push('covered', 8, {...document, home}, {text: '0\nhome\n/detail/0', nodes: 10});
      const counts = row => Object.keys(bound).map(key => row[key]);
      expect(counts(seeded)).toEqual(counts(actual));
      expect(() => check({...document, home})).toThrow('extra selected bit');
    }
  }, 60000);

  test('a press argument can be the only read of the tab', async () => {
    const app = variant('handler-tab-reader', source => {
      const action = once(source, /^  action grow/m, match =>
        '  state chosen = "None"\n  action choose(name: string):\n    chosen = name\n' + match);
      const value = once(action, /^      for tab /m,
        match => '      text chosen testId="chosen"\n' + match);
      return once(value, /^              button press=grow/m,
        match => '              button press=choose(tab.name) testId="choose":\n'
          + '                text "Choose tab"\n' + match);
    });
    const chooses = document => opened(document, async (page, _url, errors) => {
      expect(errors).toEqual([]);
      const output = page.getByTestId('chosen');
      expect(await output.innerText()).toBe('None');
      await page.getByTestId('choose').click();
      const name = await output.innerText();
      if (name !== 'home') throw Error('Tab argument displayed ' + name + ' after press');
      expect(errors).toEqual([]);
    });
    for (const mode of ['release', 'development']) {
      const document = publish('handler-tab-reader', app, mode);
      await chooses(document);
      if (mode === 'development' && !process.env.EXACT_PUSH_CONTROL) {
        const home = once(document.home, /each\(items\[0\]\[1\],j\d+,j\d+,\[k,items\]\)/,
          match => match.replace('[k,items]', '[k,[],]'));
        await expect(chooses({...document, home})).rejects.toThrow('Tab argument displayed None after press');
      }
    }
  }, 60000);
});
