import { expect, test } from 'bun:test';
import { once, rejectionMessage } from './differential.mjs';

export const keptHeightSelections = [
  '-kept', '-kept-second', '-kept-above', '-kept-leading', '-kept-prepended',
  '-kept-removed', '-kept-shared', '-kept-tab', '-kept-visits', '-kept-sensitive',
  '-kept-insert-inside', '-kept-remove-above', '-kept-late', '-kept-writes', '-kept-no-reach',
  '-kept-pruned', '-kept-write-sequence',
];

export function keptHeightSource(source, selection) {
  if (!keptHeightSelections.includes(selection)) return source;
  source = once(source, 'state count = 0', 'state count = 60');
  source = once(source, 'estimated-item-height=96', 'estimated-item-height=64');
  source = once(source, 'row height=96 gap=8',
    'row height=(position == 0 ? 131 : 132) overflow="hidden" gap=8');
  source = once(source, 'height=96 flex=1', 'height="100%" flex=1');
  if (['-kept-writes', '-kept-late', '-kept-no-reach', '-kept-write-sequence'].includes(selection)) {
    source = once(source, ' overflow="hidden" gap=8', ' gap=8');
  }
  if (selection === '-kept-write-sequence') {
    source = once(source, 'estimated-item-height=64', 'estimated-item-height=132');
    return once(source, '(position == 0 ? 131 : 132)', '(position == 59 ? 131 : 132)');
  }
  if (selection === '-kept-no-reach') return once(source, ' reachend=reached reach-margin="0px"', '');
  if (selection === '-kept-pruned') {
    source = once(source, '  state count = 60', '  state barHeight = "40px"\n  state count = 60');
    source = once(source, '          row height=40', '          row height=barHeight');
    const list = source.slice(source.indexOf('          list virtualized='));
    return once(source, list, '          if false:\n' + list.trimEnd().split('\n').map(line => '  ' + line).join('\n') + '\n');
  }
  const branch = '      if top(nav).name == "detail"';
  if (selection === '-kept-second' || selection === '-kept-visits') {
    source = once(source, '  detail "/detail"', selection === '-kept-second'
      ? '  detail "/detail"\n  again "/again"'
      : '  detail "/detail"\n  visit "/visits/:id" render=request');
    if (selection === '-kept-second') source = once(source, '          row height=40:',
      '          row height=40:\n            link href="/again" testId="again":\n              text "Second list"');
    const at = source.indexOf(branch);
    return once(source, source.slice(at), [
      '      for visitId in [top(nav).id] key=visitId:',
      ...source.slice(at).trimEnd().split('\n').map(line => '  ' + line), '',
    ].join('\n'));
  }
  if (selection === '-kept-shared') {
    const at = source.indexOf('      else:\n        column');
    return once(source, source.slice(at), source.slice(at).split('\n').slice(1)
      .map(line => line.slice(2)).join('\n'));
  }
  if (selection === '-kept-sensitive') {
    return once(source, '            text `${edges}` testId="edges"',
      '            input type="password" aria-label="Password"\n            text `${edges}` testId="edges"');
  }
  if (selection === '-kept' || selection === '-kept-tab' || selection === '-kept-writes') return source;
  const resized = selection === '-kept-above' ? 18 : 30;
  let action = 'changeRows';
  if (selection === '-kept-prepended') {
    action = 'prepend';
  } else if (selection === '-kept-insert-inside' || selection === '-kept-remove-above') {
    const rows = selection === '-kept-insert-inside'
      ? 'range(count + (changed ? 12 : 0)).map(i => changed && i >= 6 ? (i < 18 ? i - 18 : i - 12) : i)'
      : 'range(count).filter(i => !changed || i < 6 || i >= 18)';
    source = once(source, '  action fill(rows: number)',
      '  state changed = false\n  action changeRows:\n    changed = true\n  action fill(rows: number)');
    source = once(source, 'range(count + prepended)', rows);
  } else if (selection === '-kept-late') {
    source = once(source, '  action fill(rows: number)',
      '  action changeRows:\n    prepended = 12\n    count = 31\n  action fill(rows: number)');
  } else if (selection === '-kept-removed') {
    source = once(source, '  action fill(rows: number)',
      '  state changed = false\n  action changeRows:\n    changed = true\n    count = 44\n  action fill(rows: number)');
    source = once(source, 'range(count + prepended)',
      'range(count + prepended).filter(i => !changed || i != 30)');
  } else {
    source = once(source, '  action fill(rows: number)',
      '  state changed = false\n  action changeRows:\n    changed = true\n  action fill(rows: number)');
    source = once(source, '(position == 0 ? 131 : 132)',
      `(changed && position == ${resized} ? 212 : (position == 0 ? 131 : 132))`);
  }
  return once(source, '        text "Details" testId="detail"', [
    '        column height=40:', '          text "Details" testId="detail"',
    `          button press=${action} testId="change":`, '            text "Change rows"',
  ].join('\n'));
}

function readLeading(list, port) {
  const top = port === 'document' ? 0 : list.getBoundingClientRect().top + list.clientTop;
  for (const row of list.querySelectorAll('[data-testid^=row-]')) {
    const rect = row.getBoundingClientRect();
    if (rect.bottom > top) return {
      key: row.dataset.testid,
      within: top - rect.top,
      pixel: port === 'document' ? scrollY : list.scrollTop,
    };
  }
}

function leading(page, port) {
  return page.getByTestId('list').evaluate((list, [source, port]) =>
    Function('return (' + source + ')')()(list, port), [readLeading.toString(), port]);
}

async function armTraversalSamples(page, port) {
  await page.evaluate(([source, port]) => {
    const read = Function('return (' + source + ')')();
    window.traversalSamples = new Promise(resolve => {
      function receipt(event) {
        if (event.type === 'currententrychange') {
          if (event.navigationType !== 'traverse') return;
          navigation.removeEventListener('currententrychange', receipt);
        }
        let frame = 0;
        const positions = [];
        const tick = () => {
          frame++;
          if (frame === 3 || frame === 6) {
            const list = document.querySelector('[data-testid=list]');
            positions.push(list && read(list, port));
          }
          if (frame === 6) resolve(positions);
          else requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      }
      if (window.navigation) navigation.addEventListener('currententrychange', receipt);
      else addEventListener('popstate', receipt, { once: true });
    });
  }, [readLeading.toString(), port]);
}

function indexedRow(page, i) {
  return page.getByTestId('row-' + i).evaluate(node => {
    const slot = node.parentElement;
    return [node.getBoundingClientRect().height,
      parseFloat(slot.nextElementSibling.style.top) - parseFloat(slot.style.top)];
  });
}

function holdMeasurements() {
  const Native = ResizeObserver;
  let held = false;
  const pending = [];
  window.holdRows = () => { held = true; };
  window.heldRows = () => pending.length;
  window.releaseRows = () => {
    held = false;
    for (const deliver of pending.splice(0)) deliver();
  };
  window.ResizeObserver = class extends Native {
    constructor(callback) {
      super((entries, observer) => {
        const rows = held ? entries.filter(entry => entry.target.parentElement?.dataset.k === 'window-rail') : [];
        if (rows.length) pending.push(() => callback(rows, observer));
        callback(rows.length ? entries.filter(entry => !rows.includes(entry)) : entries, observer);
      });
    }
  };
}

export function registerKeptHeights({ withPage, changeDocument, click, frames, scroll, engine }) {
  const on = (page, path) => page.waitForURL(url => url.pathname === path);
  const back = async (page, path = '/') => {
    await page.goBack();
    await on(page, path);
    await page.getByTestId('list').waitFor();
  };
  const depart = async (page, key) => {
    await click(page, 'detail-' + key.slice(4));
    await on(page, '/detail');
    await page.getByTestId('detail').waitFor();
  };
  const prepare = async (page, port, wanted = 30, inset = wanted === 0 ? 12 : 13) => {
    for (let i = 0; i <= wanted; i += 3) {
      await scroll(page, port, i * 132 + 12);
      await frames(page);
    }
    const position = await leading(page, port);
    expect(position, 'departure row and its pixels').toEqual({
      key: 'row-' + wanted, within: inset,
      pixel: wanted * 132 + 12 + (port === 'document' ? 40 : 0),
    });
    return position;
  };
  const samples = async (page, port) => {
    await frames(page);
    const three = await leading(page, port);
    await frames(page);
    return [three, await leading(page, port)];
  };
  const lands = async (page, port, expected) => {
    expect(await samples(page, port), 'three and six frames restore the recorded row and pixels')
      .toEqual([expected, expected]);
  };
  const landsOnRow = async (page, port, expected, armed = false) => {
    const positions = armed ? await page.evaluate(() => window.traversalSamples) : await samples(page, port);
    expect(positions.map(({ key, within }) => [key, within]), 'the recorded leading row and its pixels')
      .toEqual(Array.from({ length: 2 }, () => [expected.key, expected.within]));
    expect(positions[1].pixel).toBe(positions[0].pixel);
  };

  for (const mode of ['release', 'development']) {
    for (const port of ['element', 'document']) test(`kept heights ${mode} Back on the ${port} port`, () =>
      withPage(port, mode, async page => {
        const before = await prepare(page, port);
        await depart(page, before.key);
        await back(page);
        await lands(page, port, before);
      }, '-kept'));

    test(`kept heights ${mode} Back Forward Back to each recorded visit`, () =>
      withPage('element', mode, async page => {
        const first = await prepare(page, 'element');
        await page.getByTestId('list').evaluate(node => { window.previousList = node; });
        await click(page, 'again');
        await on(page, '/again');
        expect(await page.getByTestId('list').evaluate(node => node !== window.previousList)).toBe(true);
        const second = await prepare(page, 'element', 42);
        await back(page);
        await lands(page, 'element', first);
        await page.goForward();
        await on(page, '/again');
        await lands(page, 'element', second);
        await back(page);
        await lands(page, 'element', first);
      }, '-kept-second'));
  }

  for (const arrival of ['reload', 'Back into a new document']) test(`awaited ${arrival} restores measured rows by key`, async () => {
    // A new document has measured nothing and restores the saved pixel over estimated rows.
    expect(await rejectionMessage(withPage('element', 'release', async page => {
      const before = await prepare(page, 'element');
      await depart(page, before.key);
      await back(page);
      await lands(page, 'element', before);
      const saved = await page.evaluate(() => navigation.currentEntry.getState()?.scroll?.nodes.map(([, , y]) => y));
      expect(saved, 'the entry has the departure pixel before replacing the document').toContain(before.pixel);
      await page.addInitScript(countPositionWrites, true);
      const oldDocument = await page.evaluate(() => performance.timeOrigin);
      if (arrival === 'reload') await page.reload();
      else {
        await page.evaluate(() => addEventListener('unload', () => {}));
        await page.goto(new URL('/detail', page.url()).href);
        await back(page);
      }
      await page.getByTestId('list').waitFor();
      expect(await page.evaluate(() => performance.timeOrigin)).not.toBe(oldDocument);
      const positions = await samples(page, 'element');
      const writes = await page.evaluate(() => window.positionWrites);
      for (const [kind, value] of writes) {
        const y = kind === 'element scrollTo' ? value.top : kind === 'scrollTop' ? value : 0;
        if (y) expect(y, 'fresh measurements keep the saved pixel').toBe(before.pixel);
      }
      expect(positions.map(position => position.pixel), 'reload restores the saved pixel')
        .toEqual([before.pixel, before.pixel]);
      expect(positions.map(position => position.key), 'reload restores the same measured item')
        .toEqual([before.key, before.key]);
    }, '-kept'))).toMatch('reload restores the same measured item');
  });

  const afterPrepend = (port, suffix = '') =>
    withPage(port, 'release', async page => {
      const before = await prepare(page, port);
      await depart(page, before.key);
      await click(page, 'change');
      await armTraversalSamples(page, port);
      await back(page);
      await landsOnRow(page, port, before, true);
      expect(await page.locator('[aria-setsize]').first().getAttribute('aria-setsize')).toBe('72');
    }, '-kept-prepended' + suffix);

  for (const port of ['element', 'document']) test(`kept row survives a prepend on the ${port} port`, () =>
    afterPrepend(port));

  if (engine !== 'chromium') return;

  test('a pruned measured list selects neither heights nor a route placement reader', () => {
    changeDocument('document-release-kept-pruned', '-check', html => {
      const omit = source => expect(source, 'no measured-window restore ships for a pruned list')
        .not.toMatch(/windowRestore\(|const windowHeights=/);
      omit(html);
      for (const code of ['function windowRestore(){}', 'const windowHeights=new Map();'])
        expect(() => omit(once(html, '</body>', `<script>${code}</script></body>`))).toThrow('no measured-window restore');
      return html;
    });
    return withPage('document', 'release', async page => {
      expect(await page.getByTestId('list').count()).toBe(0);
      await page.evaluate(() => navigation.navigate('/detail').finished.then(() => {}));
      await page.getByTestId('detail').waitFor();
      await page.goBack();
      await on(page, '/');
      await page.getByTestId('fill-24').waitFor();
      expect(await page.getByTestId('list').count()).toBe(0);
    }, '-kept-pruned-check');
  });

  test('seed catches the session writing pixels after a prepend', async () => {
    for (const [port, use] of [['element', 'const next=windowRestore(windowLists.get(node),entry.key,y);if(next===undefined)waiting=true;else y=next;'],
      ['document', 'else if(top===recorded)top=windowRestore(list,entry.key,top);']]) {
      changeDocument(port + '-release-kept-prepended', '-pixels', html => once(html, use, ''));
      expect(await rejectionMessage(afterPrepend(port, '-pixels'))).toMatch('the recorded leading row and its pixels');
    }
  });

  for (const [suffix, row] of [['above', 18], ['leading', 30]]) {
    test(`kept heights correct a stale ${suffix} row when mounted`, () =>
      withPage('element', 'release', async page => {
        const before = await prepare(page, 'element');
        await depart(page, before.key);
        await click(page, 'change');
        await back(page);
        await lands(page, 'element', before);
        if (row === 18) {
          expect(await page.getByTestId('row-18').count()).toBe(0);
          await page.evaluate(() => { location.hash = 'row-18'; });
          await page.getByTestId('row-18').waitFor();
          await frames(page);
        }
        expect(await indexedRow(page, row)).toEqual([212, 212]);
      }, '-kept-' + suffix));
  }

  test('kept heights restore pixels when the recorded row is removed', () =>
    withPage('element', 'release', async page => {
      const before = await prepare(page, 'element');
      await depart(page, before.key);
      await click(page, 'change');
      await back(page);
      await lands(page, 'element', { key: 'row-31', within: 13, pixel: before.pixel });
      expect(await page.locator('[aria-setsize]').first().getAttribute('aria-setsize')).toBe('43');
    }, '-kept-removed'));

  const changeAbove = (fixture, suffix = '') =>
    withPage('element', 'release', async page => {
      const before = await prepare(page, 'element');
      await depart(page, before.key);
      await click(page, 'change');
      await armTraversalSamples(page, 'element');
      await back(page);
      await landsOnRow(page, 'element', before, true);
    }, '-kept-' + fixture + suffix);

  for (const fixture of ['insert-inside', 'remove-above']) test(`kept row survives ${fixture} while away`, () =>
    changeAbove(fixture));

  test('seed catches pixel restoration after interior row changes', async () => {
    for (const fixture of ['insert-inside', 'remove-above']) {
      changeDocument('element-release-kept-' + fixture, '-pixels', html => once(html,
        'const next=windowRestore(windowLists.get(node),entry.key,y);if(next===undefined)waiting=true;else y=next;', ''));
      expect(await rejectionMessage(changeAbove(fixture, '-pixels'))).toMatch('the recorded leading row and its pixels');
    }
  });

  const earlierEntry = (suffix = '') =>
    withPage('element', 'release', async page => {
      const first = await prepare(page, 'element');
      const entry = await page.evaluate(() => {
        const {key} = navigation.currentEntry;
        location.hash = 'later';
        return key;
      });
      await page.waitForURL(url => url.hash === '#later');
      const later = await prepare(page, 'element', 42);
      await depart(page, later.key);
      const entries = await page.evaluate(key => navigation.entries()
        .filter(e => e.key === key || new URL(e.url).hash === '#later').map(e => {
          const {scroll, router} = e.getState();
          return [router.stack.at(-1)[0], scroll.nodes.find(([, , y]) => y > 0)[2]];
        }), entry);
      expect(entries).toEqual([[entries[0][0], first.pixel], [entries[0][0], later.pixel]]);
      await page.evaluate(key => navigation.traverseTo(key).finished.then(() => {}), entry);
      await on(page, '/');
      await lands(page, 'element', first);
    }, '-kept' + suffix);

  // K12 uses different pixels. R3 isolates the entry key at equal pixels.
  test('K12 restores entries at different pixels within one visit (R3 covers equal pixels)', () => earlierEntry());
  test('K12 seed catches using a sample without checking the record at a different pixel', async () => {
    changeDocument('element-release-kept', '-no-offset-match', html => once(html,
      'if(a?.[0]===key&&a[3]===y){', 'if(a){'));
    expect(await rejectionMessage(earlierEntry('-no-offset-match')))
      .toMatch('three and six frames restore the recorded row and pixels');
  });

  function countPositionWrites(record = false) {
    window.positionWrites = record ? [] : null;
    for (const property of ['scrollTop', 'scrollLeft']) {
      const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, property);
      Object.defineProperty(Element.prototype, property, {
        ...descriptor,
        set(value) {
          if (this.matches('[data-testid=list]')) window.positionWrites?.push([property, value]);
          return descriptor.set.call(this, value);
        },
      });
    }
    const documentScroll = window.scrollTo, elementScroll = Element.prototype.scrollTo;
    window.scrollTo = function (...args) {
      window.positionWrites?.push(['document scrollTo', ...args]);
      return documentScroll.apply(this, args);
    };
    Element.prototype.scrollTo = function (...args) {
      if (this.matches('[data-testid=list]')) window.positionWrites?.push(['element scrollTo', ...args]);
      return elementScroll.apply(this, args);
    };
    window.startPlacementAtOrigin = () => {
      if (window.positionWrites || !window.armPlacementWrites) return;
      window.armPlacementWrites = false;
      documentScroll.call(window, 0, 0);
      window.positionWrites = [];
    };
  }

  const positionWrites = async (port, mode, seed = false) => {
    const name = seed ? '-extra-write' : '-position-writes';
    changeDocument(port + '-' + mode + '-kept-write-sequence', name, html => {
      if (seed) html = once(html, 'node.scrollLeft=x;node.scrollTop=y;',
        'node.scrollLeft=x;node.scrollTop=y;if(restore)windowLists.get(node)?.move(y);');
      return once(html, /return;let waiting(?:=false)?;/,
        '$&if(restore)window.startPlacementAtOrigin();');
    });
    let reading;
    await withPage(port, mode, async page => {
      const before = await prepare(page, port, 6, 12);
      await depart(page, before.key);
      await frames(page);
      await page.evaluate(() => { window.armPlacementWrites = true; });
      await back(page);
      const positions = await samples(page, port);
      reading = {
        writes: await page.evaluate(() => window.positionWrites),
        pixels: positions.map(position => position.pixel), recorded: before.pixel,
      };
    }, '-kept-write-sequence' + name, countPositionWrites);
    console.log(JSON.stringify({ port, mode, seed, ...reading }));
    return reading;
  };
  // Both ports first reset to the origin. The restored position is written
  // by the element scroller or the document, respectively.
  const mainWrites = {
    element: [['scrollLeft', 0], ['scrollTop', 0], ['scrollLeft', 0], ['scrollTop', 804]],
    document: [['scrollLeft', 0], ['scrollTop', 0], ['scrollLeft', 0], ['scrollTop', 0],
      ['document scrollTo', {left: 0, top: 844, behavior: 'instant'}]],
  };
  const sameWrites = (port, { writes, pixels, recorded }) => {
    expect(writes, 'same rows use the full position-write sequence').toEqual(mainWrites[port]);
    expect(pixels, 'same rows settle at the saved offset').toEqual([recorded, recorded]);
  };
  const comparing = process.env.EXACT_WINDOW_COMPARE === 'main';
  for (const mode of comparing ? ['release'] : ['release', 'development']) {
    test('kept rows match the position-write sequence/' + mode, async () => {
      for (const port of ['element', 'document']) sameWrites(port, await positionWrites(port, mode));
    });
    if (!comparing) test('seed catches a redundant write from the window writer/' + mode, async () => {
      const extra = await positionWrites('element', mode, true);
      expect(extra.writes.at(-1)).toEqual(['element scrollTo', {top: 804, behavior: 'instant'}]);
      expect(() => sameWrites('element', extra)).toThrow('same rows use the full position-write sequence');
    });
  }

  const lateRows = (mode, order, seed = '') => {
    const suffix = '-late-' + (seed || order);
    changeDocument('element-' + mode + '-kept-late', '-' + (seed || order), html => {
      const probe = once(html, 'function windowRows(node,row){', `
        window.waitingForPosition=()=>routeScrollWaiting!==null;
        window.armLateWrites=node=>{
          const descriptor=Object.getOwnPropertyDescriptor(Element.prototype,'scrollTop');
          const state=windowLists.get(node),writes=window.lateWrites=[];
          Object.defineProperty(node,'scrollTop',{
            get(){return descriptor.get.call(this);},
            set(y){
              descriptor.set.call(this,y);
              if(y>0)writes.push({y,accepted:descriptor.get.call(this),current:state.indexed===state.next});
            },
          });
          return state;
        };
        function windowRows(node,row){`);
      if (seed === 'old-comparison') return once(once(probe,
        'const next=windowRestore(windowLists.get(node),entry.key,y);', 'const originalY=y;const next=windowRestore(windowLists.get(node),entry.key,y);'),
        'node.scrollLeft=x;node.scrollTop=y;if(node.scrollLeft!==x||Math.abs(node.scrollTop-y)>=1)',
        'node.scrollLeft=x;node.scrollTop=y;if(node.scrollLeft!==x||Math.abs(node.scrollTop-originalY)>=1)');
      if (seed === 'finish-on-pixel') return once(probe,
        'if(next===undefined)waiting=true;else y=next;', 'y=next??y;');
      if (seed === 'ignore-wheel') return once(probe,
        "addEventListener('wheel',scrollCancel,{passive:true});", '');
      return probe;
    });
    return withPage('element', mode, async page => {
      const before = await prepare(page, 'element');
      const waiting = () => page.evaluate(() => window.waitingForPosition());
      await depart(page, before.key);
      await click(page, 'change');
      await back(page);
      await frames(page);
      expect(await waiting(), 'the abbreviated list waits for the translated offset').toBe(true);
      const [y, max] = await page.getByTestId('list').evaluate(node => [node.scrollTop, node.scrollHeight - node.clientHeight]);
      expect(y, 'the abbreviated list stops at its current end').toBe(max);
      if (order === 'wheel') {
        await page.mouse.move(200, 220);
        await page.evaluate(() => addEventListener('wheel', () => { window.wheeled = true; }, { once: true }));
        await page.mouse.wheel(0, -320);
        await page.waitForFunction(() => window.wheeled);
        await frames(page);
        expect(await waiting(), 'a wheel cancels the pending placement').toBe(false);
        await page.waitForFunction(y => document.querySelector('[data-testid=list]').scrollTop < y, y);
        await click(page, 'fill-84');
        for (const row of await samples(page, 'element')) expect(row.key).not.toBe(before.key);
        return;
      }
      await page.getByTestId('list').evaluate((node, order) => {
        const state = window.armLateWrites(node);
        const deliver = () => document.querySelector('[data-testid=fill-84]').click();
        if (order === 'native') return deliver();
        if (order === 'after') deliver();
        const native = window.requestAnimationFrame;
        window.requestAnimationFrame = apply => native(stamp => {
          apply(stamp);
          window.firstRetryWaiting = window.waitingForPosition();
          if (order === 'before') state.queue();
        });
        try {
          node.dispatchEvent(new Event('load'));
        } finally {
          window.requestAnimationFrame = native;
        }
        if (order === 'before') {
          deliver();
          // Hold the scheduled band until the earlier retry has actually written.
          cancelAnimationFrame(state.frame);
          state.frame = 0;
        }
      }, order);
      const positions = await samples(page, 'element');
      const { writes, firstRetryWaiting } = await page.evaluate(() => ({
        writes: window.lateWrites, firstRetryWaiting: window.firstRetryWaiting,
      }));
      const pending = await waiting();
      console.log(JSON.stringify({ check: 'late rows', mode, order, seed, before, positions, writes, firstRetryWaiting, pending }));
      if (order !== 'native') {
        expect(writes[0]?.current, 'the first retry sees the requested index schedule').toBe(order === 'after');
      }
      if (order === 'before') {
        expect(writes[0], 'the first retry writes the recorded pixel')
          .toEqual({ y: before.pixel, accepted: before.pixel, current: false });
      }
      expect(positions.map(({ key, within }) => [key, within]), 'late delivery restores row 30 and its inset')
        .toEqual([[before.key, before.within], [before.key, before.within]]);
      if (order === 'before') expect(firstRetryWaiting, 'a pixel written with a stale index stays pending').toBe(true);
      expect(pending, 'the translated position satisfies the pending placement').toBe(false);
    }, '-kept' + suffix);
  };
  for (const mode of ['release', 'development']) {
    for (const order of ['before', 'after', 'native', 'wheel']) test(`late rows K14 ${mode} ${order}`, () => lateRows(mode, order));
  }
  test('seed catches checking the old offset after writing the translated one', async () => {
    expect(await rejectionMessage(lateRows('release', 'after', 'old-comparison')))
      .toMatch('the translated position satisfies the pending placement');
  });
  test('seed catches finishing before the late index reaches the rows', async () => {
    expect(await rejectionMessage(lateRows('release', 'before', 'finish-on-pixel')))
      .toMatch('late delivery restores row 30 and its inset');
  });
  test('seed catches a translated placement that survives a wheel', async () => {
    expect(await rejectionMessage(lateRows('release', 'wheel', 'ignore-wheel')))
      .toMatch('a wheel cancels the pending placement');
  });

  const stamp = 'if(a!==void 0)s.heights.leading=a&&[key,...a];';
  const teardown = (port, mode, seed = '') => {
    const suffix = '-teardown' + seed;
    changeDocument(port + '-' + mode + '-kept', suffix, html => {
      if (seed) html = once(html, stamp, 'if(a!==void 0)s.heights.leading=a&&[key,...a.slice(0,2),0];');
      return once(html, 'function windowRows(node,row){', `
      window.keptPosition=node=>{
        const state=windowLists.get(node);
        return {key:state?.rows?.[state.start]?.key,read:()=>{
          if(typeof windowHeights==='undefined')return;
          return [...windowHeights.values()][0]?.leading;
        },connected:()=>node.isConnected,removedCheck:()=>windowBand(node,state)};
      };
      function windowRows(node,row){`);
    });
    return withPage(port, mode, async page => {
      const before = await prepare(page, port);
      const extent = await page.evaluate(() => document.scrollingElement.scrollHeight);
      await page.getByTestId('list').evaluate(node => { window.lastList = window.keptPosition(node); window.departingKey = navigation.currentEntry.key; });
      await depart(page, before.key);
      const after = await page.evaluate(() => {
        const {key, read, connected, removedCheck} = window.lastList;
        const leading = read();
        removedCheck();
        return {key, leading, entryKey: window.departingKey, later: read(), y: scrollY, connected: connected(),
          extent: document.scrollingElement.scrollHeight};
      });
      expect(after.y, 'the detail reset finishes at the origin').toBe(0);
      expect(after.connected, 'the last band belongs to a removed node').toBe(false);
      if (port === 'document') expect(after.extent, 'the departing document shrinks').toBeLessThan(extent);
      expect(after.leading?.slice(0, 4), 'capture keeps the departing entry, leading row, inset and list offset through close')
        .toEqual([after.entryKey, after.key, before.within, before.pixel - (port === 'document' ? 40 : 0)]);
      expect(after.later, 'a band pass on the removed node leaves its record alone').toEqual(after.leading);
      await back(page);
      await lands(page, port, before);
    }, '-kept' + suffix);
  };
  for (const mode of ['release', 'development']) {
    for (const port of ['element', 'document']) test(`K15 capture keeps the last band through close on the ${port} port in ${mode}`, () =>
      teardown(port, mode));
  }
  test('K15 seed catches capturing the reset position', async () => {
    expect(await rejectionMessage(teardown('element', 'release', '-reset')))
      .toMatch('capture keeps the departing entry, leading row, inset and list offset through close');
  });

  const captureCost = (port, size, extra = false) => {
    const suffix = '-capture-work-' + size + (extra ? '-extra' : '');
    changeDocument(port + '-development-kept', suffix, html => {
      const counted = 'if(window.captureWork)window.captureWork.visits++;' + stamp;
      return once(once(html, stamp, extra ? counted + counted : counted), 'function windowRows(node,row){', `
        window.measureCapture=node=>{
          const candidates=routeScrollers().length,rows=windowLists.get(node).next.length;
          const work=window.captureWork={visits:0};
          const start=performance.now();
          try{routeCapture();}
          finally{delete window.captureWork;}
          return {candidates,rows,visits:work.visits,ms:performance.now()-start};
        };
        function windowRows(node,row){`);
    });
    return withPage(port, 'development', async page => {
      await click(page, 'fill-' + size);
      await prepare(page, port, 12);
      const work = await page.getByTestId('list').evaluate(node => window.measureCapture(node));
      console.log(JSON.stringify({ port, size, capture: work }));
      expect(work.rows).toBe(size);
      expect(work.candidates).toBeGreaterThan(0);
      expect(work.visits, 'capture inspects each scroller once').toBe(work.candidates);
    }, '-kept' + suffix);
  };
  test('capture work follows scrollers on both ports independently of list size', async () => {
    for (const port of ['element', 'document']) {
      for (const size of [24, 840]) await captureCost(port, size);
    }
  });
  test('seed catches a second sample lookup in the capture walk', async () => {
    expect(await rejectionMessage(captureCost('element', 24, true))).toMatch('capture inspects each scroller once');
  });

  const reachAfterBack = (held, suffix) =>
    withPage('element', 'release', async page => {
      await prepare(page, 'element', 51);
      const move = async y => {
        await scroll(page, 'element', y);
        await frames(page);
      };
      await move(100000);
      const reports = () => page.getByTestId('edges').textContent();
      expect(await reports()).toBe('1');
      const before = await leading(page, 'element');
      await depart(page, before.key);
      if (held) await page.evaluate(() => window.holdRows());
      await back(page);
      await lands(page, 'element', before);
      expect(await reports(), 'Back restores the end without a new approach').toBe('1');
      await move(0);
      await move(100000);
      if (held) {
        expect(await page.evaluate(() => window.heldRows())).toBeGreaterThan(0);
        expect(await reports(), 'kept tail height cannot report an end').toBe('1');
        await page.evaluate(() => window.releaseRows());
        await frames(page);
      }
      expect(await reports(), 'fresh tail height reports an end once').toBe('2');
    }, suffix, held ? holdMeasurements : undefined);

  for (const held of [false, true]) {
    test(`kept heights require a fresh measurement for reachend (${held ? 'held' : 'native'})`, () =>
      reachAfterBack(held, '-kept'));
  }

  for (const [name, anchor, mutation, mismatch] of [
    ['kept-tail', 'state.measured=key=>fresh.has(key);', 'state.measured=key=>heights.has(key);', 'kept tail height cannot report an end'],
    ['absent-tail', '(b!==0||!w.slots.has(len-1))', 'b!==0', 'fresh tail height reports an end once'],
  ]) test('seed refuses an incorrect end report after Back/' + name, async () => {
    changeDocument('element-release-kept', '-' + name, html => once(html, anchor, mutation));
    expect(await rejectionMessage(reachAfterBack(true, '-kept-' + name))).toContain(mismatch);
  });

  function countWarmMount(html, seed) {
    const warm = 'if(state.reuse){state.reuse=0;state.revise(rows);}';
    if (!html.includes(warm)) return html;
    return once(html, warm, `if(state.reuse){
      const t=performance.now(),kept=state.reuse,work=node.windowRowWork;
      const {reindexed,prefix}=work;
      state.reuse=0;
      state.revise(rows);
      ${seed ? 'state.markKeys(changed);state.revise(rows);' : ''}
      window.warmMount={size:rows.length,kept,discoveries:work.discovered,
        reindexes:work.reindexed-reindexed,prefix:work.prefix-prefix,ms:performance.now()-t};
    }`);
  }

  const countMount = (port, size, seed = false) => {
    const suffix = '-kept-count-' + size + (seed ? '-seed' : '');
    changeDocument(port + '-development-kept', suffix.slice('-kept'.length), html => countWarmMount(html, seed));
    return withPage(port, 'development', async page => {
      await click(page, 'fill-' + size);
      await frames(page);
      const before = await prepare(page, port, 12);
      await depart(page, before.key);
      await back(page);
      const work = await page.evaluate(() => window.warmMount);
      expect(work?.size, 'the remount indexes the returned list').toBe(size);
      expect(work.kept).toBeGreaterThan(0);
      expect(work.discoveries, 'one discovery per incoming row').toBe(size);
      expect(work.reindexes, 'at most one warm index visit per incoming row').toBeLessThanOrEqual(size);
      expect(work.prefix, 'one prefix update per matching kept height at each index level')
        .toBeLessThanOrEqual(work.kept * (1 + Math.floor(Math.log2(size))));
      console.log(JSON.stringify({port, size, warmMount: work}));
      await lands(page, port, before);
    }, suffix);
  };

  test('kept heights bound warm indexing at two sizes on each port', async () => {
    for (const port of ['element', 'document']) {
      for (const size of [24, 840]) await countMount(port, size);
    }
  });

  test('seed catches a second warm index pass', async () => {
    expect(await rejectionMessage(countMount('element', 24, true)))
      .toMatch('at most one warm index visit per incoming row');
  });

  const closeCost = (port, size, seed = false) => {
    const suffix = '-close-' + size + (seed ? '-extra' : '');
    changeDocument(port + '-development-kept', suffix, html => {
      if (seed) html = once(html, 'abort.abort();observer.disconnect();cancelAnimationFrame(state.frame);',
        'for(const key of state.heights.keys())if(!state.keys.has(key))state.heights.delete(key);abort.abort();observer.disconnect();cancelAnimationFrame(state.frame);');
      return once(html, 'windowLists.set(node,state);', `
        windowLists.set(node,state);
        const close=state.close,table=state.heights;
        state.close=()=>{
          const started=performance.now(),before=table.size,keys=table.keys;
          let visits=0;
          table.keys=function*(){for(const key of keys.call(table)){visits++;yield key;}};
          try{close();}
          finally{delete table.keys;}
          window.closeCost={visits,before,kept:table.size,ms:performance.now()-started};
        };`);
    });
    return withPage(port, 'development', async page => {
      await click(page, 'fill-' + size);
      await frames(page);
      const before = await prepare(page, port, 12);
      await depart(page, before.key);
      const work = await page.evaluate(() => window.closeCost);
      expect(work.before).toBeGreaterThan(0);
      // A close visits each pre-existing measured key once, regardless of the number of rows.
      expect(work.visits, 'a close visits each kept height once').toBe(work.before);
      expect(work.kept).toBeLessThanOrEqual(size);
      console.log(JSON.stringify({ port, size, close: work }));
    }, '-kept' + suffix);
  };

  test('closing height work is bounded by the measured table on both ports', async () => {
    for (const port of ['element', 'document']) {
      for (const size of [24, 840]) await closeCost(port, size);
    }
  });
  test('seed catches a second visit to kept heights at close', async () => {
    expect(await rejectionMessage(closeCost('element', 24, true)))
      .toMatch('a close visits each kept height once');
  });

  const placementWork = (port, size, fixture, seed = false) => {
    const name = '-placement-' + size + (seed ? '-twice' : '');
    changeDocument(port + '-development' + fixture, name, html => {
      const countCalls = once(html, 'function windowRestore(state,key,y){', `function windowRestore(state,key,y){
        if(window.placementWork)window.placementWork.calls++;`);
      const countOffsets = once(countCalls, 'function windowOffset({keys,offsetAt},key,within){', `
        function windowOffset({keys,offsetAt},key,within){window.rowOffsets=(window.rowOffsets??0)+1;`);
      return once(countOffsets, 'const next=windowOffset(state,a[1],a[2]);', `
        const start=performance.now(), offsets=window.rowOffsets??0, work=state.node.windowRowWork;
        const prefix=work.prefix;
        const next=windowOffset(state,a[1],a[2]);
        ${seed ? 'windowOffset(state,a[1],a[2]);' : ''}
        window.placementWork?.samples.push({ offsets:window.rowOffsets-offsets,
          prefix:work.prefix-prefix, ms:performance.now()-start });`);
    });
    return withPage(port, 'development', async page => {
      await click(page, 'fill-' + size);
      await frames(page);
      const before = await prepare(page, port, 12);
      await depart(page, before.key);
      await page.evaluate(() => { window.placementWork = { calls: 0, samples: [] }; });
      await back(page);
      await lands(page, port, before);
      const { calls, samples } = await page.evaluate(() => window.placementWork);
      expect(samples.length).toBeGreaterThan(0);
      expect(samples.length).toBeLessThanOrEqual(calls);
      expect(samples.reduce((total, item) => total + item.offsets, 0), 'at most one keyed offset per matching restore')
        .toBeLessThanOrEqual(samples.length);
      const bound = 1 + Math.floor(Math.log2(size));
      expect(samples.every(item => item.prefix <= bound), 'each matching restore reads one prefix').toBe(true);
      console.log(JSON.stringify({ port, size, reach: fixture === '-kept-writes', calls, samples }));
    }, fixture + name);
  };

  test('kept rows bound translation on each port with and without reach', async () => {
    for (const port of ['element', 'document']) {
      for (const fixture of ['-kept-writes', '-kept-no-reach']) {
        for (const size of [24, 840]) await placementWork(port, size, fixture);
      }
    }
  });
  test('seed catches two keyed offsets per restore', async () => {
    expect(await rejectionMessage(placementWork('element', 24, '-kept-writes', true)))
      .toMatch('at most one keyed offset per matching restore');
  });

  const staysMounted = (suffix, leave) =>
    withPage('element', 'release', async page => {
      const before = await prepare(page, 'element');
      const list = page.getByTestId('list');
      await list.evaluate(node => { window.previousList = node; });
      const sameList = () => list.evaluate(node => node === window.previousList);
      await leave(page, before.key);
      expect(await sameList()).toBe(true);
      await back(page);
      expect(await sameList()).toBe(true);
      await lands(page, 'element', before);
    }, suffix);

  test('kept heights leave the shared list mounted across routes', () =>
    staysMounted('-kept-shared', depart));
  test('kept heights leave a measured tab list mounted and positioned', () =>
    staysMounted('-kept-tab', async page => {
      await page.evaluate(() => navigation.navigate('/other').finished.then(() => {}));
      await on(page, '/other');
    }));

  test('kept heights restore a visit with a sensitive field', () =>
    withPage('element', 'release', async page => {
      const before = await prepare(page, 'element');
      await depart(page, before.key);
      await back(page);
      await lands(page, 'element', before);
    }, '-kept-sensitive'));

  const exposeTables = html => once(html, 'function windowRows(node,row){',
    'window.heightTables=()=>typeof windowHeights==="undefined"?undefined:[...windowHeights].map(([key,rows])=>[key,rows.size]);\nfunction windowRows(node,row){');
  const visitBound = suffix =>
    withPage('element', 'release', async page => {
      const open = i => page.evaluate(i => navigation.navigate('/visits/' + i).finished.then(() => {}), i);
      const read = () => page.evaluate(() => ({
        key: navigation.currentEntry.key,
        visit: navigation.currentEntry.getState().router.stack.at(-1)[0],
        tables: window.heightTables?.(),
      }));
      const visits = [];
      const original = await page.evaluate(() => performance.timeOrigin);
      for (let i = 0; i < 33; i++) {
        if (i) await open(i);
        await page.getByTestId('row-0').waitFor();
        await frames(page);
        const receipt = await read();
        expect(receipt.tables?.length, 'height table count after each mounted visit').toBe(Math.min(i + 1, 32));
        expect(JSON.parse(receipt.tables.at(-1)[0])[0]).toBe(receipt.visit);
        expect(receipt.tables.at(-1)[1]).toBeGreaterThan(0);
        visits.push(receipt);
      }
      const retained = visits.at(-1).tables.map(([key]) => JSON.parse(key)[0]);
      expect(retained).toEqual(visits.slice(1).map(visit => visit.visit));
      await page.evaluate(key => navigation.traverseTo(key).finished.then(() => {}), visits[2].key);
      await page.getByTestId('row-0').waitFor();
      await frames(page);
      const promoted = (await read()).tables;
      const newest = visits.at(-1).tables;
      expect(promoted, 'a used height table is newest').toEqual([newest[0], ...newest.slice(2), newest[1]]);
      expect(await page.evaluate(() => performance.timeOrigin)).toBe(original);
    }, suffix);

  test('kept heights bound thirty-three visits and promote a reused table', () => {
    changeDocument('element-release-kept-visits', '-probe', exposeTables);
    return visitBound('-kept-visits-probe');
  });

  test('seed catches an unbounded height table holder', async () => {
    changeDocument('element-release-kept-visits', '-unbounded', html => exposeTables(once(html,
      'if(windowHeights.size===32)windowHeights.delete(windowHeights.keys().next().value);', '')));
    expect(await rejectionMessage(visitBound('-kept-visits-unbounded')))
      .toMatch('height table count after each mounted visit');
  });

  test('seed catches a height table reused without promotion', async () => {
    changeDocument('element-release-kept-visits', '-unordered', html => exposeTables(once(html,
      'windowHeights.delete(key);', '')));
    expect(await rejectionMessage(visitBound('-kept-visits-unordered')))
      .toMatch('a used height table is newest');
  });

  test('height tables and entry records survive a refused turn and an aborted navigation', () => {
    changeDocument('element-release-kept-second', '-probe', html => once(exposeTables(html),
      'function windowRows(node,row){',
      'window.refusal=()=>verdict;window.capturePosition=()=>routeCapture();window.heightContents=()=>typeof windowHeights==="undefined"?undefined:[...windowHeights].map(([key,rows])=>[key,[...rows],rows.leading]);\nfunction windowRows(node,row){'));
    return withPage('element', 'release', async page => {
      const position = await prepare(page, 'element');
      const snapshot = () => page.evaluate(() => ({
        entry: navigation.currentEntry.key, records: navigation.entries().map(entry => entry.getState()),
        tables: window.heightContents(), stores: [localStorage.length, sessionStorage.length],
        literal: document.querySelector('[data-testid=literal]').textContent,
      }));
      const before = await snapshot();
      expect(before.tables).toHaveLength(1);
      expect(before.literal).toBe('/*control.window-children*/');
      expect(before.stores).toEqual([0, 0]);
      await click(page, 'refuse');
      expect(await page.evaluate(() => window.refusal())).toBe('CommitRefused');
      expect(await snapshot()).toEqual(before);
      // The existing navigation listener records the outgoing position even if the browser refuses the move.
      await page.evaluate(() => window.capturePosition());
      const captured = await snapshot();
      expect(await page.evaluate(async () => {
        navigation.addEventListener('navigate', event => event.preventDefault(), { once: true });
        const navigationResult = navigation.navigate('/again');
        navigationResult.committed.catch(() => {});
        return navigationResult.finished.then(() => 'Accepted', error => error.name);
      })).toBe('AbortError');
      expect(await snapshot()).toEqual(captured);
      await lands(page, 'element', position);
    }, '-kept-second-probe');
  });

  test('kept heights isolate visits to the same route', () =>
    withPage('element', 'release', async page => {
      const open = i => page.evaluate(i => navigation.navigate('/visits/' + i).finished.then(() => {}), i);
      const extent = () => page.locator('[data-k=window-rail]').evaluate(rail => rail.offsetHeight);
      await open(1);
      await lands(page, 'element', { key: 'row-0', within: 0, pixel: 0 });
      const coldExtent = await extent();
      const before = await prepare(page, 'element');
      await open(2);
      await page.getByTestId('row-0').waitFor();
      await lands(page, 'element', { key: 'row-0', within: 0, pixel: 0 });
      expect(await extent(), 'the second visit starts from estimates').toBe(coldExtent);
      await back(page, '/visits/1');
      await lands(page, 'element', before);
      expect(await extent()).toBeGreaterThan(coldExtent);
    }, '-kept-visits'));

}
