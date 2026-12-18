import { expect, test } from 'bun:test';
import { once, rejectionMessage } from './differential.mjs';

const frames = (page, count = 3) => page.evaluate(count => new Promise(resolve => {
  const frame = () => --count ? requestAnimationFrame(frame) : resolve();
  requestAnimationFrame(frame);
}), count);
const click = (page, id) => page.getByTestId(id).evaluate(node => node.click());
const at = (page, path) => page.waitForURL(url => url.pathname === path);
const go = async (page, path) => {
  await page.evaluate(path => navigation.navigate(path).finished.then(() => {}), path);
  await at(page, path);
};
const back = async page => {
  await page.goBack();
  await at(page, '/');
  await page.getByTestId('list').waitFor();
  await frames(page);
};
const traverse = async (page, key) => {
  await page.evaluate(key => navigation.traverseTo(key).finished.then(() => {}), key);
  await at(page, '/');
  await frames(page);
};
const entry = page => page.evaluate(() => navigation.currentEntry.key);
const record = (page, key) => page.evaluate(key =>
  navigation.entries().find(e => e.key === key)?.getState()?.scroll ?? null, key);
const pixel = scroll => scroll?.nodes.find(([, , top]) => top > 0)?.[2];
const waiting = page => page.evaluate(() => window.listCapture.waiting());
const isRow = (after, before, message) => expect(after.row, message).toBe(before.row);

function leading(list, port, edgeSliver = 0) {
  const edge = port === 'document' ? 0 : list.getBoundingClientRect().top + list.clientTop;
  const pixel = port === 'document' ? scrollY : list.scrollTop;
  for (const row of list.querySelectorAll('[data-testid*="row-"]')) {
    const rect = row.getBoundingClientRect();
    if (rect.bottom > edge + edgeSliver) return { row: row.dataset.testid, inset: edge - rect.top, pixel };
  }
  return { pixel };
}
const read = (page, port, id = 'list', edgeSliver = 0) => page.getByTestId(id).evaluate(
  (list, [source, port, edgeSliver]) => Function('return (' + source + ')')()(list, port, edgeSliver),
  [leading.toString(), port, edgeSliver]);
const scroll = (page, port, offset, id = 'list') => page.getByTestId(id).evaluate((node, [port, y]) => {
  if (port === 'document') scrollTo(0, y + node.firstElementChild.getBoundingClientRect().top + scrollY);
  else node.scrollTop = y;
}, [port, offset]);
async function place(page, port, index, pitch = 128, id = 'list') {
  for (let i = 0; i <= index; i += 2) {
    await scroll(page, port, i * pitch + 4, id);
    await frames(page);
  }
  return read(page, port, id);
}

function probe(html) {
  return once(html, 'function windowRows(node,row){', `
    window.listCapture={
      waiting:()=>routeScrollWaiting!==null,
      tables:()=>[...windowHeights.values()].map(table=>table.size),
      keptWidth:()=>[...windowHeights.values()].at(-1).width,
      state:node=>windowLists.get(node),
      restoreInFrame:()=>routeScrollRestore(true),
      writes(node){
        const descriptor=Object.getOwnPropertyDescriptor(Element.prototype,'scrollTop'),writes=[];
        const state=windowLists.get(node);
        Object.defineProperty(node,'scrollTop',{
          get(){return descriptor.get.call(this);},
          set(y){
            descriptor.set.call(this,y);
            writes.push({y,accepted:descriptor.get.call(this),current:state.indexed===state.next});
          },
        });
        return writes;
      },
    };
    function windowRows(node,row){`);
}

async function fraction(page, dpr) {
  expect(await page.evaluate(() => devicePixelRatio)).toBe(dpr);
  await place(page, 'element', 10, 40.5);
  await scroll(page, 'element', 405);
  await frames(page);
  const before = await read(page, 'element');
  expect(before.row).toBe('row-10');
  await go(page, '/detail');
  await click(page, 'change');
  const pending = await page.evaluate(() => new Promise(resolve => {
    navigation.addEventListener('navigatesuccess', () => {
      let left = 6;
      const frame = () => --left ? requestAnimationFrame(frame) : resolve(window.listCapture.waiting());
      requestAnimationFrame(frame);
    }, { once: true });
    history.back();
  }));
  // A browser can leave up to one pixel of the preceding row visible after rounding.
  const after = await read(page, 'element', 'list', 1);
  const list = page.getByTestId('list');
  await list.evaluate(node => { node.tabIndex = -1; node.focus({ preventScroll: true }); });
  await page.keyboard.press('End');
  const reached = await page.waitForFunction(() => {
    const node = document.querySelector('[data-testid=list]');
    return Math.abs(node.scrollTop - (node.scrollHeight - node.clientHeight)) < 1;
  }, undefined, { timeout: 3000 }).then(() => true, () => false);
  await frames(page);
  const end = await list.evaluate(node => node.scrollTop);
  await list.evaluate(node => node.setAttribute('data-unrelated', 'changed'));
  await frames(page, 6);
  const afterMutation = await list.evaluate(node => node.scrollTop);
  const key = await entry(page);
  await go(page, '/detail');
  const recorded = pixel(await record(page, key));
  console.log(JSON.stringify({ check: 'fractional restore', dpr, before, after, pending, reached, end, afterMutation, recorded }));
  isRow(after, before, 'within one pixel the leading row is the one left');
  expect(Math.abs(after.inset - before.inset), 'leading inset is within one pixel').toBeLessThanOrEqual(1);
  expect(pending, 'the wait clears within six frames of traversal').toBe(false);
  expect(reached, 'End reaches the bottom').toBe(true);
  expect(afterMutation, 'End survives an unrelated mutation').toBe(end);
  expect(recorded, 'departure records the End position').toBe(end);
}

async function entryAtSamePixel(page, shared) {
  const first = await place(page, 'element', 10);
  const key = await entry(page);
  if (shared) {
    await page.getByTestId('list').evaluate(node => { window.firstList = node; });
    await go(page, '/again');
    expect(await page.getByTestId('list').evaluate(node => node === window.firstList)).toBe(true);
  } else {
    await click(page, 'later');
    await page.waitForURL(url => url.hash === '#later');
  }
  const laterKey = await entry(page);
  expect(laterKey).not.toBe(key);
  await click(page, 'reverse');
  const later = await place(page, 'element', 10);
  expect(later.row).not.toBe(first.row);
  expect(later.pixel).toBe(first.pixel);
  await go(page, '/detail');
  expect(pixel(await record(page, key))).toBe(first.pixel);
  expect(pixel(await record(page, laterKey))).toBe(first.pixel);
  await click(page, 'reverse-away');
  await traverse(page, key);
  const after = await read(page, 'element');
  console.log(JSON.stringify({ check: 'entry match', shared, first, later, after }));
  isRow(after, first, 'the first entry restores its own row');
}

async function rotation(page) {
  const sizes = [];
  for (let i = 0; i < 20; i++) {
    await place(page, 'element', 4);
    await go(page, '/detail');
    sizes.push(...await page.evaluate(() => window.listCapture.tables()));
    await click(page, 'change');
    await back(page);
  }
  const max = Math.max(...sizes);
  console.log(JSON.stringify({ check: 'key rotation', rotations: 20, max }));
  expect(max).toBeGreaterThan(0);
  // This fixture has 60 rows at each close.
  expect(max, 'a closing table holds at most its row count').toBeLessThanOrEqual(60);
}

async function deliveries(page) {
  const before = await place(page, 'element', 10);
  await go(page, '/detail');
  await click(page, 'empty');
  await back(page);
  expect(await waiting(page), 'empty content leaves a pending pixel').toBe(true);
  await click(page, 'few');
  await frames(page);
  expect(await waiting(page), 'a partial delivery leaves a pending pixel').toBe(true);
  await click(page, 'all');
  await frames(page, 6);
  const after = await read(page, 'element');
  const heights = await page.getByTestId('list').evaluate(node => {
    const { rows, heights } = window.listCapture.state(node);
    return heights.get(rows[10].key);
  });
  console.log(JSON.stringify({ check: 'two deliveries', before, after, heights }));
  expect(after).toEqual(before);
  expect(heights, 'the delivered leading row keeps its measured height').toBe(128);
  expect(await waiting(page)).toBe(false);
}

async function resizedAway(page) {
  const before = await place(page, 'element', 20);
  const width = await page.getByTestId('list').evaluate(node => node.clientWidth);
  await go(page, '/detail');
  const keptWidth = await page.evaluate(() => window.listCapture.keptWidth());
  await page.setViewportSize({ width: width - 80, height: 480 });
  await page.evaluate(() => {
    const native = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop');
    window.widthWrites = [];
    Object.defineProperty(Element.prototype, 'scrollTop', {
      ...native,
      set(y) {
        if (y && this.dataset?.testid === 'list') window.widthWrites.push({
          y, width: window.listCapture.state(this)?.heights?.width,
        });
        return native.set.call(this, y);
      },
    });
  });
  await back(page);
  await frames(page, 6);
  const after = await read(page, 'element');
  const writes = await page.evaluate(() => window.widthWrites);
  const newWidth = await page.getByTestId('list').evaluate((node, row) => {
    const heights = window.listCapture.state(node).heights;
    return { actual: node.clientWidth, measured: heights.width,
      stale: [...heights.values()].filter(height => height === 128).length,
      leading: node.querySelector(`[data-testid=${row}]`)?.getBoundingClientRect().height,
    };
  }, before.row);
  console.log(JSON.stringify({ check: 'changed width', before, after, width, keptWidth, newWidth, writes }));
  expect(keptWidth, 'the closing table retains the width it measured').toBe(width);
  expect(newWidth.stale, 'remeasurement drops the old width heights outside the band').toBe(0);
  isRow(after, before, 'the settled row survives a width change');
  // The first placement may use heights from the old width, until the port is measured.
  expect([width, width - 80], 'the first placement uses measurements associated with a port width')
    .toContain(writes[0]?.width);
  expect(newWidth).toEqual({ actual: width - 80, measured: width - 80, stale: 0, leading: 72 });
}

async function headerRemoved(page, prepend) {
  expect(await page.getByTestId('literal').textContent()).toBe('/*control.element-reached*/');
  const headerTop = () => page.getByTestId('list').evaluate(node =>
    node.firstElementChild.getBoundingClientRect().top + scrollY);
  const top = await headerTop();
  const before = await place(page, 'document', 10);
  await go(page, '/detail');
  await click(page, 'shorten');
  if (prepend) await click(page, 'change');
  await back(page);
  const after = await read(page, 'document');
  const change = top - await headerTop();
  console.log(JSON.stringify({ check: 'shortened header', prepend, before, after, change }));
  isRow(after, before, 'removing a header keeps the row left');
  // The inset changes by the amount the header moved the list.
  expect(change).toBe(40);
  expect(after.inset - before.inset, 'the header changes the inset by its own height').toBe(change);
}

async function origin(page, port) {
  const beside = port === 'document';
  const before = beside ? await place(page, 'element', 30, 128, 'inner') : null;
  const origin = () => beside ? page.evaluate(() => scrollY) :
    page.getByTestId('list').evaluate(node => node.scrollTop);
  expect(await origin()).toBe(0);
  await go(page, '/detail');
  await click(page, 'change');
  await back(page);
  expect(await origin(), 'an untouched port stays at its origin').toBe(0);
  if (beside) expect(await read(page, 'element', 'inner')).toEqual(before);
}

async function pendingIndex(page, interleaved) {
  const before = await place(page, 'element', 10);
  await go(page, '/detail');
  if (interleaved) await click(page, 'shrink');
  await back(page);
  if (interleaved) expect(await waiting(page), 'a short list leaves the position pending').toBe(true);
  await page.getByTestId('list').evaluate((list, interleaved) => {
    window.captureWrites = window.listCapture.writes(list);
    if (interleaved) {
      list.dispatchEvent(new Event('load'));
      document.querySelector('[data-testid=drop]').click();
    } else {
      window.listCapture.restoreInFrame();
      requestAnimationFrame(() => { window.directRestoreWaiting = window.listCapture.waiting(); });
      document.querySelector('[data-testid=prepend]').click();
    }
  }, interleaved);
  await frames(page, 6);
  const writes = await page.evaluate(() => window.captureWrites);
  const after = await read(page, 'element');
  const pending = await waiting(page);
  console.log(JSON.stringify({ check: 'pending index', interleaved, before, after, writes, pending }));
  expect(writes.find(write => write.y > 0), 'the first write uses the recorded pixel while the index is behind')
    .toMatchObject({ y: before.pixel, current: false });
  if (!interleaved) expect(await page.evaluate(() => window.directRestoreWaiting),
    'a frame restore with a stale index arms the wait').toBe(true);
  isRow(after, before, 'placement settles on the row left');
  expect(pending, 'the wait ends after placement').toBe(false);
}

async function immediateDeparture(page) {
  await place(page, 'element', 12);
  await go(page, '/detail');
  await back(page);
  const departure = await entry(page);
  const before = await page.getByTestId('list').evaluate(async (node, source) => {
    window.departingHeightTable = window.listCapture.state(node).heights;
    node.scrollTop += 128;
    const before = Function('return (' + source + ')')()(node, 'element');
    await navigation.navigate('/detail').finished;
    return before;
  }, leading.toString());
  const recorded = pixel(await record(page, departure));
  const sample = await page.evaluate(() => window.departingHeightTable.leading?.[3]);
  expect(recorded, 'the departing entry records the last scroll write').toBe(before.pixel);
  expect(sample, 'the band sample predates the last scroll write').toBeLessThan(recorded);
  await click(page, 'change');
  await page.evaluate(() => {
    const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop');
    const writes = window.departureRestoreWrites = [];
    Object.defineProperty(Element.prototype, 'scrollTop', {
      ...descriptor,
      set(y) {
        descriptor.set.call(this, y);
        if (this.dataset.testid === 'list') writes.push([y, descriptor.get.call(this)]);
      },
    });
  });
  await back(page);
  const after = await read(page, 'element');
  const writes = await page.evaluate(() => window.departureRestoreWrites);
  console.log(JSON.stringify({ check: 'immediate departure', before, recorded, sample, writes, after }));
  expect(writes.find(([requested]) => requested !== 0),
    'the first restore write places the departing entry’s recorded pixel').toEqual([recorded, recorded]);
}

export function registerCaptureCases({ withPage, changeDocument, engine }) {
  const run = (port, mode, selection, journey, dpr, seed, variant = '-probe') => {
    const suffix = '-capture-' + selection;
    changeDocument(port + '-' + mode + suffix, variant, html => probe(seed ? seed(html) : html));
    return withPage(port, mode, journey, suffix + variant, undefined, '', dpr);
  };
  if (engine === 'chromium') {
    const seeds = [
      ['exact equality on a fractional placement', 'fraction', page => fraction(page, 1),
        'Math.abs(node.scrollTop-y)>=1', 'node.scrollTop!==y', 'the wait clears within six frames'],
      ['a sample from a different entry', 'entries', page => entryAtSamePixel(page, false),
        'if(a?.[0]===key&&a[3]===y){', 'if(a&&a[3]===y){', 'the first entry restores its own row'],
      ['retaining absent keys at close', 'keys', rotation,
        'for(const key of state.heights.keys())if(!state.keys.has(key))state.heights.delete(key);',
        '', 'a closing table holds at most its row count'],
      ['placing a sampled origin', 'header', page => origin(page, 'element'),
        'state.leading=offset>0&&rows[start]', 'state.leading=offset>=0&&rows[start]',
        'an untouched port stays at its origin'],
      ['a lookup on a stale index', 'header', page => pendingIndex(page, false),
        'if(state.indexed!==state.next)return;', '', 'the first write uses the recorded pixel'],
    ];
    test('seed rejects losing the measured width at close', async () => {
      const forgetWidth = html => once(html,
        'abort.abort();observer.disconnect();cancelAnimationFrame(state.frame);',
        'delete state.heights.width;abort.abort();observer.disconnect();cancelAnimationFrame(state.frame);');
      expect(await rejectionMessage(run('element', 'release', 'width',
        resizedAway, 1, forgetWidth, '-forget-width'))).toMatch('the closing table retains the width it measured');
    });
    test('seed rejects skipping width invalidation on return', async () => {
      const skipWidth = html => once(html, 'if((heights.width??next)!==next)reset();', '');
      expect(await rejectionMessage(run('element', 'release', 'width', resizedAway, 1, skipWidth, '-skip-width')))
        .toMatch('remeasurement drops the old width heights outside the band');
    });
    for (const [index, [name, selection, journey, before, after, reason]] of seeds.entries()) {
      test(`seed rejects ${name}`, async () => {
        expect(await rejectionMessage(run('element', 'release', selection,
          journey, 1, html => once(html, before, after), '-seed-' + index))).toMatch(reason);
      });
    }
  }
  for (const mode of ['release', 'development']) {
    for (const dpr of [1, 1.5]) test(`fractional restore R1 ${mode} at DPR ${dpr}`, () =>
      run('element', mode, 'fraction', page => fraction(page, dpr), dpr));
    test(`immediate departure R9 ${mode}`, () => run('element', mode, 'header', immediateDeparture));
    if (engine !== 'chromium') continue;
    for (const [code, shared, selection] of [['R3', false, 'entries'], ['R4', true, 'shared']]) {
      test(`entry keyed restore ${code} ${mode}`, () =>
        run('element', mode, selection, page => entryAtSamePixel(page, shared)));
    }
    test(`closing heights R5 ${mode} through twenty rotations`, () => run('element', mode, 'keys', rotation));
    test(`closing heights R5 ${mode} through two deliveries`, () => run('element', mode, 'keys', deliveries));
    test(`kept width R5a ${mode} after a resize away`, () => run('element', mode, 'width', resizedAway));
    for (const prepend of [false, true]) test(`header inset R7 ${mode}, prepend ${prepend}`, () =>
      run('document', mode, 'header', page => headerRemoved(page, prepend)));
    for (const port of ['element', 'document']) test(`origin R7a ${mode} on the ${port} port`, () =>
      run(port, mode, port === 'element' ? 'header' : 'both', page => origin(page, port)));
    for (const interleaved of [false, true]) test(`prepared lookup R8 ${mode}, interleaved ${interleaved}`, () =>
      run('element', mode, interleaved ? 'interleaved' : 'header', page => pendingIndex(page, interleaved)));
  }
}
