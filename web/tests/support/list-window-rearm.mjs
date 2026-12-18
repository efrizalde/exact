import { expect, test } from 'bun:test';
import { once } from './differential.mjs';

export function rearmSource(source, selection, port) {
  const size = selection === '-rearm-proven' ? '50' : '(position == 0 ? 49 : 50)';
  const maximum = selection === '-rearm-ordinary' ? ' max-height=50' : '';
  const scroller = port === 'element' ? 'height=100 overflow-y="auto"' : 'max-height="none"';
  return source.slice(0, source.indexOf('component App')) + [
    'component App:',
    '  state kind = 8',
    '  state edges = 0',
    '  action edit(nextKind: number):',
    '    kind = nextKind',
    '  action reached:',
    '    edges = edges + 1',
    '  action follow(url: string):',
    '    nav = go(nav, url)',
    '  view:',
    '    main navigationKey=`${top(nav).id}` navigate=follow:',
    '      if top(nav).name == "detail":',
    '        text "Details"',
    '      else:',
    '        column:',
    '          row height=40:',
    '            for i in range(10) key=i:',
    '              button press=edit(i) testId=`edit-${i}`:',
    '                text `${i}`',
    '            text `${edges}` testId="edges"',
    '            text `${kind}` testId="kind"',
    `          list virtualized=true estimated-item-height=50 listStyle="none" display="block" ${scroller} reachend=reached reach-margin="150px" testId="list":`,
    '            for position in range(kind >= 7 ? (kind == 9 ? 4 : 0) : (kind == 1 || kind == 2 || kind == 3 ? 13 : (kind == 5 ? 11 : 12))) key=(kind == 1 ? position - 1 : (kind == 2 && position == 12 ? 11 : (kind == 2 && position == 11 ? 12 : (kind == 6 && position == 11 ? 13 : position)))):',
    `              row height=${size}${maximum} overflow="hidden" testId=\`row-\${position}\`:`,
    '                text `${position}`',
    ...(selection === '-rearm-forward' ? ['          view height=500'] : []),
    '',
  ].join('\n');
}

const rearmCounts = [2, 2, 2, 2, 1, 1, 2];

async function rearmCase(page, port, frames, scenario, selection, { goTo, portGeometry, coalesced }) {
  await page.setViewportSize({ width: 420, height: port === 'document' ? 100 : 160 });
  await frames(page);
  const sample = () => portGeometry(page, port);
  const land = async offset => {
    await goTo(page, port, offset);
    await frames(page);
  };
  const edit = async kind => {
    await page.getByTestId('edit-' + kind).evaluate(button => button.click());
    await frames(page);
    expect(await page.getByTestId('kind').textContent()).toBe(String(kind));
  };
  await edit(0);
  const start = await sample();
  expect(Boolean(start.rail), 'the fixture selects the intended scroller').toBe(selection !== '-rearm-ordinary');
  expect(start.edges, 'the list begins outside the end band').toBe(0);
  const forward = selection === '-rearm-forward';
  await land(forward ? start.railStart + start.rail - start.height : 1e6);
  const first = await sample();
  expect(first.edges, 'the first settled end reports once').toBe(1);
  if (coalesced) {
    await page.evaluate(() => {
      document.querySelector('[data-testid=edit-7]').click();
      document.querySelector('[data-testid=edit-9]').click();
    });
    await frames(page);
    expect(await page.getByTestId('kind').textContent()).toBe('9');
  } else await edit(scenario);
  if (!coalesced && (scenario === 4 || scenario === 7)) {
    const interim = await sample();
    expect(interim.edges, 'zero rows or an empty list add no report').toBe(1);
    if (scenario === 7) {
      expect(interim.shown, 'the empty list presents no rows').toBe(0);
      await edit(9);
    } else {
      await page.evaluate(() => { window.holdScrollEnd = true; });
      await land(forward ? first.offset + 350 : 0);
      const outside = await sample();
      if (forward) expect(outside.tail?.bottom, 'the reader has passed the measured tail').toBeLessThan(-150);
      expect(outside.edges, 'leaving the band adds no report').toBe(1);
      await land(forward ? first.offset : 1e6);
    }
  }
  const after = await sample();
  console.info('WINDOW_REARM=' + JSON.stringify({ port, scenario, selection, coalesced, start, first, after }));
  expect(after.edges, 'R' + scenario + ' settled report count').toBe(rearmCounts[scenario - 1]);
  await frames(page);
  expect((await sample()).edges, 'the settled end stays spent').toBe(after.edges);
}

async function preserveSpentEnd(page, port, { frames, goTo, portGeometry, replyUrl }) {
  const press = id => page.getByTestId(id).evaluate(button => button.click());
  const offered = Promise.withResolvers();
  await page.route(replyUrl, offered.resolve);
  await press('fill-84');
  await frames(page);
  await goTo(page, port, 1e6);
  await frames(page);
  const before = await portGeometry(page, port);
  expect(before.edges, 'the real tail has already reported').toBe(1);

  await press('refuse');
  await frames(page);
  expect(await portGeometry(page, port), 'a refused turn preserves the spent end').toEqual(before);

  await press('request');
  const stale = await offered.promise;
  const failure = page.waitForEvent('requestfailed', request => request.url() === replyUrl);
  await press('cancel');
  expect((await failure).failure()?.errorText).toMatch(/abort|cancel/i);
  await stale.fulfill({ json: { rows: 12 }, headers: { 'access-control-allow-origin': '*' } }).catch(() => {});
  await frames(page);
  expect(await portGeometry(page, port), 'an aborted reply preserves the spent end').toEqual(before);
}

export function registerRearmCases({ withPage, frames, portGeometry, goTo, changeDocument, failure, holdScrollEnd, neverReport, alwaysReport, replyUrl }) {
  const open = (page, port, scenario, selection, coalesced = false) =>
    rearmCase(page, port, frames, scenario, selection, { goTo, portGeometry, coalesced });
  for (const mode of ['release', 'development']) for (const port of ['element', 'document']) {
    test(`${port} ${mode} refusal and abort preserve the spent end`, () =>
      withPage(port, mode, page => preserveSpentEnd(page, port, { frames, goTo, portGeometry, replyUrl }), '-network'));

    for (const selection of ['-rearm-measured', '-rearm-proven', '-rearm-ordinary']) {
      if (selection === '-rearm-ordinary' && port === 'document') continue;
      for (const scenario of [1, 2, 3, 4, 5, 6, 7]) test(`end rearm R${scenario} ${port} ${mode} ${selection}`, () =>
        withPage(port, mode, page => open(page, port, scenario, selection), selection, holdScrollEnd));
      if (selection !== '-rearm-ordinary') test(`end rearm R7 from two accepted turns in one task ${port} ${mode} ${selection}`, () =>
        withPage(port, mode, page => open(page, port, 7, selection, true), selection, holdScrollEnd));
    }
  }
  for (const mode of ['release', 'development']) test(`end rearm R4 after leaving forward in a held gesture ${mode}`, () =>
    withPage('document', mode, page => open(page, 'document', 4, '-rearm-forward'), '-rearm-forward', holdScrollEnd));
  test('the forward exit acceptance refuses an end left spent during a gesture', async () => {
    changeDocument('document-release-rearm-forward', '-forward-spent', html => once(html, '||b?.bottom<=top-before', ''));
    expect(await failure(withPage('document', 'release', page => open(page, 'document', 4, '-rearm-forward'),
      '-rearm-forward-forward-spent', holdScrollEnd))).toMatch(/R4 settled report count[\s\S]+Received: 1\b/);
  });
  const pageRule = 'if(!len||keys.get(before.at(-1)?.key)<len-(len<=before.length))state.arm=true;';
  const countLookups = (html, walk) => once(html, pageRule,
    'const lookup=key=>{node.endPageLookups=(node.endPageLookups??0)+1;return keys.get(key);};' +
    (walk ? 'for(const row of before)lookup(row.key);' : '') + pageRule.replace('keys.get', 'lookup'));
  const appendLookups = async (page, port, size) => {
    if (port === 'element') await page.getByTestId('list').evaluate(list => { list.style.height = '120px'; });
    else await page.setViewportSize({ width: 420, height: 120 });
    await page.getByTestId('fill-' + size).evaluate(button => button.click());
    await frames(page);
    const count = () => page.getByTestId('list').evaluate(list => list.endPageLookups ?? 0);
    const before = await count(), started = performance.now();
    await page.getByTestId('append').evaluate(button => button.click());
    await frames(page);
    const lookups = await count() - before;
    console.info('WINDOW_PAGE_WORK=' + JSON.stringify({ port, size, lookups, ms: performance.now() - started }));
    expect(lookups, 'the append looks up the former tail').toBeGreaterThan(0);
    expect(lookups, 'each accepted page looks up at most one retained tail').toBeLessThanOrEqual(1);
  };
  for (const [fixture, sizes] of [['-approach-short', [8, 64, 4096]], ['-network', [24, 840]]])
    for (const port of ['element', 'document']) test(`accepted page work ${fixture} ${port}`, async () => {
      changeDocument(port + '-development' + fixture, '-count-lookups', html => countLookups(html, false));
      for (const size of sizes) await withPage(port, 'development', page => appendLookups(page, port, size),
        fixture + '-count-lookups');
    });
  test('accepted page work refuses a retained key walk', async () => {
    changeDocument('element-development-approach-short', '-walk-lookups', html => countLookups(html, true));
    expect(await failure(withPage('element', 'development', page => appendLookups(page, 'element', 64),
      '-approach-short-walk-lookups'))).toMatch(/each accepted page looks up at most one retained tail[\s\S]+Received: 65\b/);
  });
  const exitRule = 'if(!within&&(b!==0||!w.slots.has(len-1))&&(w.scrolling!==1||b?.bottom<=top-before))armed=true;';
  const tailAlone = 'if(!len||before.at(-1)?.key!==rows.at(-1)?.key)state.arm=true;';
  const tailOrCount = 'if(!len||before.at(-1)?.key!==rows.at(-1)?.key||len>before.length)state.arm=true;';
  for (const [scenario, anchor, old] of [
    [1, pageRule, tailAlone],
    [2, pageRule, tailAlone],
    [3, pageRule, 'if(!len||keys.get(before.at(-1)?.key)===len-1&&len>before.length)state.arm=true;'],
    [4, exitRule, ''],
    [5, pageRule, tailOrCount],
    [6, pageRule, tailOrCount],
    [7, pageRule, pageRule.replace('!len||', '')],
  ]) test(`the R${scenario} acceptance refuses changed, silent and unconditional reports`, async () => {
    for (const [name, change, reading] of [
      ['old', html => once(html, anchor, old), `R${scenario} settled report count[\\s\\S]+Received: ${3 - rearmCounts[scenario - 1]}\\b`],
      ['silent', neverReport, 'the first settled end reports once'],
      ['unconditional', alwaysReport, 'the list begins outside the end band'],
    ]) {
      const suffix = `-R${scenario}-${name}`;
      changeDocument('element-release-rearm-measured', suffix, change);
      expect(await failure(withPage('element', 'release', page => open(page, 'element', scenario, '-rearm-measured', scenario === 7),
        '-rearm-measured' + suffix, holdScrollEnd))).toMatch(new RegExp(reading));
    }
  });
}
