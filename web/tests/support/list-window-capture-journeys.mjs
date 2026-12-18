import { expect, test } from 'bun:test';
import { once, rejectionMessage } from './differential.mjs';

export const journeys = new Map([
  ['-entry-pixel', ['element']],
  ['-entry-tab', ['element']],
  ['-entry-hidden', ['element']],
  ['-quiet-index', ['element']],
  ['-quiet-index-large', ['element']],
  ['-document-fraction', ['document']],
  ['-document-origin', ['document']],
  ['-closing-width', ['element']],
  ['-large-header', ['document']],
  ['-shared-heights', ['element']],
  ['-shrunk-inset', ['element']],
  ['-unreachable-row', ['element']],
]);

const templateText = '/*control.retry-before*//*control.retry-after*//*control.capture-node*//*control.retry-identity*/';

export function journeySource(source, selection, port) {
  if (!journeys.has(selection)) return source;
  const tab = selection === '-entry-tab', shared = selection === '-shared-heights';
  const width = selection === '-closing-width';
  const height = {
    '-document-fraction': '22.4',
    '-large-header': '400',
  }[selection] ?? '0';
  const style = port === 'element' ? 'height=200 overflow-y="auto"' :
    'max-height="none"';
  const rowHeight = {
    '-closing-width': '(metrics.width < 400 ? 40 : 100)',
    '-entry-hidden': '(reverse && id < 10 ? 90 : (id == 159 ? 41 : 40))',
    '-shared-heights': '(top(nav).name == "again" ? 100 : 40)',
    '-shrunk-inset': '(id == 10 ? (short ? 20 : 100) : 100)',
  }[selection] ?? '(id == 159 ? 41 : 40)';
  const state = [
    '  state count = ' + (selection === '-quiet-index-large' ? 1280 : 160),
    '  state added = 0', '  state short = false',
    '  state reverse = false', '  state shown = true', '  state edited = false',
    '  state swapped = false', '  state other = false',
    '  action change(id: number):',
    '    if id == 0:', '      reverse = !reverse',
    '    elif id == 1:', '      shown = !shown',
    '    elif id == 2:', '      added = added + 12',
    '    elif id == 3:', '      short = true',
    '    elif id == 4:', '      edited = true',
    '    elif id == 5:', '      swapped = true',
    '    elif id == 6:', '      other = true',
    '    elif id == 8:', '      count = 51', '      added = 20',
    '    elif id == 9:', '      added = 10',
    '    elif id == 10:', '      added = 1',
  ];
  const buttons = [
    'row height=24:',
    '  for command in range(11) key=command:',
    '    button press=change(command) testId=`change-${command}`:',
    '      text `${command}`',
    '  link href="/detail" testId="detail-link":',
    '    text "Detail"',
    '  link href="#later" testId="later":',
    '    text "Later"',
    ...(selection.startsWith('-quiet-index') ? [
      `  text "${templateText}" display="none" testId="template-text"`,
    ] : []),
    ...(tab ? ['  link href="/other" testId="other":', '    text "Other"'] : []),
  ];
  const rows = 'range((other ? count + (reverse ? 1 : 0) : count) + added).map(i => reverse ? count - i - 1 : (swapped && i >= count + added - 2 ? 2 * (count + added) - 3 - i : i) - added)';
  const list = [
    'if shown:',
    `  list virtualized=true estimated-item-height=${selection === '-shrunk-inset' ? 100 : 40} listStyle="none" display="block" ${style} testId="list"${width ? ' width=(metrics.width < 400 ? 340 : 420)' : ''}:`,
    `    for id in ${rows} key=id:`,
    `      row height=${rowHeight} overflow="hidden" testId=\`row-\${id}\`:`,
    '        text (edited && id == 100 ? "Edited" : `${id}`)',
  ];
  const indent = (lines, depth) => lines.map(line => ' '.repeat(depth) + line);
  const view = tab ? [
    '      for tab in nav.tabs key=tab.name:',
    '        for visit in tab.stack key=visit.id:',
    '          column navigationKey=`${visit.id}`:',
    '            if visit.name == "list":',
    ...indent(buttons.concat(list), 14),
    '            else:',
    '              text "Away" testId="away"',
  ] : [
    '      if top(nav).name == "detail":',
    ...indent(buttons, 8),
    '        text "Away" testId="away"',
    '      else:',
    ...indent(buttons, 8),
    ...(height === '0' ? [] : ['        if !short:', `          view height=${height}`]),
    ...(selection === '-document-origin' ? ['        column margin-top=-48:', ...indent(list, 10)] : indent(list, 8)),
  ];
  const header = once(source.slice(0, source.indexOf('component App:')), '  notfound render=build\n', '');
  return [
    tab ? once(header, '  list "/"\n  detail "/detail"', '  tab list "/":\n    detail "/detail"\n  tab other "/other"') :
      shared ? once(header, '  detail "/detail"', '  detail "/detail"\n  again "/again"') : header,
    ...(width ? ['type Metrics = { width: number }'] : []),
    'component App:',
    ...(width ? ['  resource metrics = exactViewport() as shape Metrics'] : []),
    ...state,
    '  action follow(url: string):', '    nav = go(nav, url)',
    '  view:',
    '    main navigationKey=`${top(nav).id}` navigate=follow:',
    ...view,
    '',
  ].join('\n');
}

const readOnly = process.env.EXACT_WINDOW_COMPARE === 'main';
const frames = (page, count = 3) => page.evaluate(count => new Promise(resolve => {
  const next = () => --count ? requestAnimationFrame(next) : resolve();
  requestAnimationFrame(next);
}), count);
const list = page => page.getByTestId('list');
const click = (page, id) => page.getByTestId(id).evaluate(button => button.click());
const change = (page, id) => click(page, 'change-' + id);
const entry = page => page.evaluate(() => navigation.currentEntry.key);
const recorded = (page, key) => page.evaluate(key => navigation.entries()
  .find(entry => entry.key === key).getState()?.scroll, key);
const pixel = record => record?.nodes.find(([, , y]) => y)?.[2];
const wait = page => page.evaluate(() => window.captureJourney.waiting());
const go = (page, path) => page.evaluate(path => navigation.navigate(path).finished.then(() => {}), path);
async function back(page, key) {
  if (key) await page.evaluate(key => navigation.traverseTo(key).finished.then(() => {}), key);
  else await page.goBack();
  await list(page).waitFor();
}
const read = (page, port = 'element', sliver = 0) => list(page).evaluate((node, [port, sliver]) => {
  const edge = port === 'document' ? 0 : node.getBoundingClientRect().top + node.clientTop;
  const pixel = port === 'document' ? scrollY : node.scrollTop;
  for (const row of node.querySelectorAll('[data-testid^="row-"]')) {
    const rect = row.getBoundingClientRect();
    if (rect.bottom > edge + sliver) return { row: row.dataset.testid, inset: edge - rect.top, pixel };
  }
  return { pixel };
}, [port, sliver]);
const position = (page, y, port) => list(page).evaluate((node, [y, port]) => {
  if (port === 'document') scrollTo(0, scrollY + node.firstElementChild.getBoundingClientRect().top + y);
  else node.scrollTop = y;
}, [y, port]);
async function place(page, y, port = 'element') {
  await position(page, y, port);
  await frames(page, 4);
  return read(page, port);
}
const trace = (check, data) => console.info('CAPTURE_JOURNEY=' + JSON.stringify({ check, ...data }));
function check(actual, expected, reason) {
  if (!readOnly) expect(actual, reason).toEqual(expected);
}

function probe(html) {
  return once(html, 'function windowRows(node,row){', `
window.captureJourney={
  waiting:()=>routeScrollWaiting!==null,
  state:node=>windowLists.get(node),
  quiet(node, id){
    const state=windowLists.get(node), request=requestAnimationFrame;
    const old=state.next, mutations=[];
    const observer=new MutationObserver(records=>mutations.push(...records.map(record=>record.type)));
    requestAnimationFrame=apply=>request(stamp=>{
      apply(stamp);
      window.quietFirst={waiting:this.waiting(), current:state.indexed===state.next, newRows:old!==state.next};
      state.queue();
    });
    try{routeScrollRestore(true);}
    finally{requestAnimationFrame=request;}
    document.querySelector('[data-testid=change-'+id+']').click();
    cancelAnimationFrame(state.frame);
    state.frame=0;
    observer.observe(r,{subtree:true,childList:true,attributes:true,characterData:true});
    return mutations;
  },
};
function windowRows(node,row){`);
}

async function leaveAgain(page, tab) {
  const before = await place(page, 404);
  await go(page, '/detail');
  await back(page);
  await frames(page, 6);
  const backFirst = await read(page);
  expect(before.row).toBe('row-10');
  expect(backFirst).toEqual(before);
  const key = await entry(page);
  await change(page, 0);
  await frames(page, 5);
  const reversed = await read(page);
  expect(reversed.pixel).not.toBe(before.pixel);
  await list(page).evaluate(node => { window.departingList = node; });
  await click(page, tab ? 'other' : 'later');
  await page.waitForURL(url => tab ? url.pathname === '/other' : url.hash === '#later');
  const saved = pixel(await recorded(page, key));
  const { retained, sample } = await page.evaluate(() => ({
    retained: window.departingList.isConnected,
    sample: window.captureJourney.state(window.departingList)?.heights?.leading,
  }));
  await back(page);
  await frames(page, 6);
  const after = await read(page);
  trace(tab ? 'S1b' : 'S1a', { before, backFirst, reversed, saved, after, retained, sample: sample?.slice(1) });
  expect(retained).toBe(true);
  check(sample?.[0], key, 'a mounted list stamps the departing entry');
  check(sample?.[3], reversed.pixel, 'the table sample uses the captured pixel');
  expect(saved).toBe(reversed.pixel);
  check(after, reversed, 'the second departure restores its own leading row and pixel');
}

async function hiddenBeforeDetail(page) {
  const before = await place(page, 404), key = await entry(page);
  await click(page, 'later');
  await page.waitForURL(url => url.hash === '#later');
  await change(page, 0);
  await frames(page, 6);
  const reversed = await place(page, before.pixel);
  expect(reversed.row).not.toBe(before.row);
  expect(reversed.pixel).toBe(before.pixel);
  await list(page).evaluate(node => { window.hiddenTable = window.captureJourney.state(node).heights; });
  await change(page, 1);
  await list(page).waitFor({ state: 'detached' });
  await go(page, '/detail');
  await change(page, 0);
  await change(page, 1);
  await back(page, key);
  await frames(page, 6);
  const after = await read(page);
  const sample = await page.evaluate(key => {
    const sample = window.hiddenTable?.leading;
    return { matches: sample?.[0] === key, inset: sample?.[2], pixel: sample?.[3] };
  }, key);
  trace('S2', { before, reversed, recorded: pixel(await recorded(page, key)), after, sample });
  check(after.row, before.row, 'hiding the list preserves the sample from the last capture that saw it');
  check(after.inset, before.inset, 'the first entry restores the original inset');
  check(sample, { matches: true, inset: before.inset, pixel: before.pixel },
    'closing retains the sample captured with the first entry');
}

async function quietIndex(page, id, size) {
  expect(await page.getByTestId('template-text').textContent()).toBe(templateText);
  const before = await place(page, 404);
  await go(page, '/detail');
  await back(page);
  await frames(page, 5);
  await list(page).evaluate((node, { id, size }) => {
    if (size) window.bandRetryWork = { advanced: 0, retries: 0, start: performance.now() };
    window.quietMutations = window.captureJourney.quiet(node, id);
  }, { id, size });
  await frames(page, 6);
  const afterSix = await list(page).evaluate(node => ({
    first: window.quietFirst, mutations: window.quietMutations.slice(),
    current: window.captureJourney.state(node).indexed === window.captureJourney.state(node).next,
    waiting: window.captureJourney.waiting(), pixel: node.scrollTop,
  }));
  if (size) {
    const count = await list(page).evaluate(node => {
      const { advanced, retries, start } = window.bandRetryWork;
      delete window.bandRetryWork;
      return { rows: window.captureJourney.state(node).next.length, advanced, retries, ms: performance.now() - start };
    });
    trace('band retry work', count);
    expect(count.rows).toBe(size);
    expect(count.advanced).toBe(1);
    expect(count.retries, 'one new index can request at most one band retry').toBe(1);
  }
  await list(page).evaluate(node => {
    node.tabIndex = -1;
    node.focus({ preventScroll: true });
  });
  await page.keyboard.press('End');
  await page.waitForFunction(() => {
    const port = document.querySelector('[data-testid=list]');
    const state = window.captureJourney.state(port);
    return state.measured(state.next.at(-1).key) && port.scrollTop === port.scrollHeight - port.clientHeight;
  });
  const bottom = await list(page).evaluate(node => node.scrollHeight - node.clientHeight);
  const end = await read(page);
  await list(page).evaluate(node => node.setAttribute('data-change', 'unrelated'));
  await frames(page, 6);
  const afterChange = await read(page);
  const key = await entry(page);
  await go(page, '/detail');
  const leaving = pixel(await recorded(page, key));
  trace('S3' + ['a', 'b', 'c'][id - 4], { before, afterSix, bottom, end, afterChange, leaving });
  if (!readOnly) {
    expect(afterSix.first).toEqual({ waiting: true, current: false, newRows: true });
    expect(afterSix.current).toBe(true);
    expect(afterSix.mutations).toEqual([]);
  }
  check(afterSix.waiting, false, 'a quiet band ends the route wait within six frames');
  check(end.pixel, bottom, 'End reaches the bottom');
  check(afterChange.pixel, bottom, 'End survives an unrelated document change');
  check(leaving, bottom, 'departure records the End position');
}

async function fractionalDocument(page, index, dpr) {
  expect(await page.evaluate(() => devicePixelRatio)).toBe(dpr);
  const before = await place(page, index * 40 + 1, 'document');
  await go(page, '/detail');
  await change(page, 2);
  await back(page);
  await frames(page, 6);
  const after = await read(page, 'document', 0.5);
  const pending = await wait(page);
  trace('S4', { dpr, index, before, after, waiting: pending });
  expect(before.row).toBe('row-' + index);
  check(after.row, before.row, 'the fractional document port restores the sampled row');
  check(after.pixel, before.pixel + 480, 'the sampled row moves by twelve row heights');
  check(pending, false, 'the fractional document position satisfies the restore');
}

async function documentOrigin(page) {
  const geometry = await list(page).evaluate(node => ({
    y: scrollY, rail: node.firstElementChild.getBoundingClientRect().top,
  }));
  expect(geometry.y).toBe(0);
  expect(geometry.rail).toBeLessThan(0);
  await go(page, '/detail');
  await change(page, 2);
  await back(page);
  await frames(page, 6);
  const after = await read(page, 'document');
  trace('S5', { geometry, after });
  check(after.pixel, 0, 'the document stays at its own origin');
}

function closeAfterWidthDelivery() {
  const Native = ResizeObserver;
  window.ResizeObserver = class extends Native {
    constructor(callback) {
      super((entries, observer) => {
        callback(entries, observer);
        if (!window.closeAtWidth) return;
        const entry = entries.find(entry => entry.target.dataset.testid === 'list' && entry.contentRect.width === 340);
        if (!entry) return;
        const state = window.captureJourney.state(entry.target);
        window.widthAtClose = { width: state.heights?.width, height: state.heights?.get(state.next[0].key) };
        window.closeAtWidth = false;
        document.querySelector('[data-testid=detail-link]').click();
      });
    }
  };
}
async function closeWithNewWidth(page) {
  await place(page, 104);
  await list(page).evaluate(() => { window.closeAtWidth = true; });
  await page.setViewportSize({ width: 340, height: 480 });
  await page.waitForURL('**/detail');
  await back(page);
  await frames(page, 6);
  const after = await read(page);
  const measured = await list(page).evaluate(node => {
    const state = window.captureJourney.state(node);
    return { before: window.widthAtClose, actual: node.clientWidth, kept: state.heights?.width,
      stale: state.heights && [...state.heights.values()].some(height => height === 100),
      first: node.querySelector('[data-testid^=row-]')?.getBoundingClientRect().height };
  });
  trace('S6', { after, measured });
  if (!readOnly) expect(measured.before.height).toBe(100);
  check(measured.before.width, 420, 'closing before a clearing band keeps the old measurement width');
  check(measured.kept, 340, 'the reopened list measures at its new width');
  check(measured.stale, false, 'old heights are absent after the new width is measured');
  check(after, { pixel: 44, row: 'row-1', inset: 4 }, 'the list settles using the new width');
}

async function headerLimit(page, prepend) {
  // The fixture controls occupy 24 px both before and after the change.
  const before = await place(page, 404, 'document');
  await go(page, '/detail');
  await change(page, 3);
  if (prepend) await change(page, 9);
  await back(page);
  await frames(page, 6);
  const after = await read(page, 'document');
  trace('S7', { prepend, before, after });
  // Difference placement retains the old document inset. A 400 px header
  // change moves it by ten 40 px rows, whether or not ten rows were added.
  check(after, { row: 'row-20', inset: 4, pixel: prepend ? 1228 : 828 },
    'a change above the rail moves the restored position by its height');
}

async function sharedVisits(page) {
  const before = await place(page, 404), key = await entry(page);
  await list(page).evaluate(node => { window.firstWindow = node; });
  await go(page, '/again');
  const shared = await list(page).evaluate(node => node === window.firstWindow);
  expect(shared).toBe(true);
  for (let y = 4; y < 1004; y += 150) await place(page, y);
  const second = await place(page, 1004), again = await entry(page);
  expect(before).toMatchObject({ row: 'row-10', inset: 4 });
  expect(second).toMatchObject({ row: 'row-10', inset: 4 });
  await go(page, '/detail');
  for (const [target, expected] of [[key, before], [again, second], [key, before], [again, second]]) {
    await back(page, target);
    await frames(page, 6);
    const after = await read(page), waiting = await wait(page);
    trace('S8', { expected, after, shared, waiting });
    check(after, expected, 'Back and Forward restore the saved row, inset and offset');
    check(waiting, false, 'the visit finishes its restore');
  }
}

async function insetLimit(page, prepend) {
  const before = await place(page, 1050);
  await go(page, '/detail');
  await change(page, 3);
  if (prepend) await change(page, 10);
  await back(page);
  await frames(page, 6);
  const after = await read(page);
  trace('S9', { prepend, before, after });
  expect(before).toMatchObject({ row: 'row-10', inset: 50 });
  // The requested inset stays 50 px, which is 30 px into the following row.
  check(after, { row: 'row-11', inset: 30, pixel: prepend ? 1150 : 1050 },
    'an inset is not reduced to the height of a row that shrank');
}

async function unreachable(page, wheel) {
  const before = await place(page, 2004);
  await go(page, '/detail');
  await change(page, 8);
  await back(page);
  await frames(page, 6);
  const after = await read(page), waiting = await wait(page);
  if (wheel) {
    await page.mouse.move(100, 100);
    await page.mouse.wheel(0, 10);
    await frames(page);
  }
  const afterWheel = await wait(page);
  await list(page).evaluate(node => {
    node.tabIndex = -1;
    node.focus({ preventScroll: true });
  });
  await page.keyboard.press('Home');
  await frames(page, 25);
  const home = await read(page);
  await list(page).evaluate(node => node.setAttribute('data-unrelated', 'changed'));
  await frames(page, 6);
  const changed = await read(page), finalWait = await wait(page);
  trace('S10', { wheel, before, after, waiting, afterWheel, home, changed, finalWait });
  const end = { pixel: 2640, row: 'row-46', inset: 0 };
  const origin = { pixel: 0, row: 'row--20', inset: 0 };
  check(after, end, 'the unreachable row leaves the port at its end');
  check(waiting, true, 'the unreachable row keeps the restore open');
  check(afterWheel, !wheel, 'a wheel ends the wait');
  check(home, wheel ? origin : end, 'Home stays at the origin after the wheel');
  check(changed, home, 'an unrelated change preserves the settled row');
  check(finalWait, !wheel, 'the wait stays in its last state');
}

export function registerCaptureJourneys({ withPage, changeDocument, engine }) {
  if (engine !== 'chromium') return;
  const run = (selection, mode, journey, dpr, setup, seed) => {
    const port = journeys.get(selection)[0];
    changeDocument(port + '-' + mode + selection, '-probe', html => probe(seed ? seed(html) : html));
    return withPage(port, mode, journey, selection + '-probe', setup, '', dpr);
  };
  const stamp = 'if(a!==void 0)s.heights.leading=a&&[key,...a];';
  const retry = 'i!==state.indexed&&routeScrollWaiting===historyEntry().key&&routeScrollRestore(true);';
  if (!readOnly) {
    for (const [name, selection, journey, anchor, replacement, reason] of [
      ['fragment capture', '-entry-pixel', page => leaveAgain(page, false), stamp, '',
        'a mounted list stamps the departing entry'],
      ['retained tab capture', '-entry-tab', page => leaveAgain(page, true), stamp, '',
        'a mounted list stamps the departing entry'],
      ['capture before hiding', '-entry-hidden', hiddenBeforeDetail, stamp, '',
        'closing retains the sample captured with the first entry'],
      ['retry on a quiet band', '-quiet-index', page => quietIndex(page, 4), retry, '',
        'a quiet band ends the route wait within six frames'],
      ['the document origin guard', '-document-origin', documentOrigin,
        'state.leading=offset>0&&scrollY>0&&rows[start]', 'state.leading=offset>0&&rows[start]',
        'the document stays at its own origin'],
    ]) {
      test(`seed rejects losing ${name}`, async () => {
        const result = run(selection, 'release', journey, 1, undefined, html => once(html, anchor, replacement));
        expect(await rejectionMessage(result)).toMatch(reason);
      });
    }
    const retryWork = (size, extra = false) => {
      const selection = size === 160 ? '-quiet-index' : '-quiet-index-large';
      const counted = 'if(window.bandRetryWork&&i!==state.indexed)window.bandRetryWork.advanced++;';
      const call = 'if(window.bandRetryWork)window.bandRetryWork.retries++;routeScrollRestore(true);';
      const replacement = counted +
        'if(i!==state.indexed&&routeScrollWaiting===historyEntry().key){' + call + (extra ? call : '') + '}';
      return run(selection, 'development', page => quietIndex(page, 4, size), 1, undefined,
        html => once(html, retry, replacement));
    };
    for (const size of [160, 1280]) test(`a quiet band bounds restore retries with ${size} rows`, () => retryWork(size));
    test('seed rejects a second band retry for one new index', async () => {
      expect(await rejectionMessage(retryWork(160, true))).toMatch('one new index can request at most one band retry');
    });
  }
  for (const mode of readOnly ? ['release'] : ['release', 'development']) {
    test(`S1a second departure by fragment ${mode}`, () => run('-entry-pixel', mode,
      page => leaveAgain(page, false)));
    test(`S1b second departure by retained tab ${mode}`, () => run('-entry-tab', mode,
      page => leaveAgain(page, true)));
    test(`S2 hidden before a later departure ${mode}`, () => run('-entry-hidden', mode, hiddenBeforeDetail));
    for (const [leg, id] of [['a', 4], ['b', 5], ['c', 6]]) {
      test(`S3${leg} a quiet index resumes the wait ${mode}`, () => run('-quiet-index', mode,
        page => quietIndex(page, id)));
    }
    for (const dpr of [1, 1.5]) for (let index = 1; index <= 20; index++) {
      test(`S4 document fraction ${mode} DPR ${dpr} row ${index}`, () =>
        run('-document-fraction', mode, page => fractionalDocument(page, index, dpr), dpr));
    }
    test(`S5 negative rail at the document origin ${mode}`, () => run('-document-origin', mode, documentOrigin));
    test(`S6 close before the first band at the new width ${mode}`, () =>
      run('-closing-width', mode, closeWithNewWidth, 1, closeAfterWidthDelivery));
    for (const prepend of [false, true]) {
      test(`S7 header limit ${mode} prepend ${prepend}`, () => run('-large-header', mode, page => headerLimit(page, prepend)));
      test(`S9 inset limit ${mode} prepend ${prepend}`, () => run('-shrunk-inset', mode, page => insetLimit(page, prepend)));
    }
    test(`S8 shared table across two visits ${mode}`, () => run('-shared-heights', mode, sharedVisits));
    for (const wheel of [false, true]) test(`S10 unreachable restored row ${mode} wheel ${wheel}`, () =>
      run('-unreachable-row', mode, page => unreachable(page, wheel)));
  }
}
