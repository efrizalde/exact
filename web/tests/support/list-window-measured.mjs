import { expect, test } from 'bun:test';
import { once, rejectionMessage as failure } from './differential.mjs';
import { rearmSource, registerRearmCases } from './list-window-rearm.mjs';

const portHeight = 725;
const growingEdgeEstimate = 330;
const growingEdgePage = 12;
const authoredMarkers = 'b.top<top+port+after /*control.observe-approach*/ /*control.approached*/ /*control.reset-rail*/';

const deepSelections = ['-deep', '-deep-no-edge'];
const travelSelections = ['-anchor-travel', '-anchor-travel-ordinary'];
export const measuredSelections = [
  ...deepSelections, ...travelSelections, '-deep-first', '-deep-mixed',
  '-deep-ordinary', '-deep-first-ordinary', '-deep-mixed-ordinary',
  '-approach-tall', '-approach-short', '-approach-ordinary',
  '-approach-retry', '-approach-retry-ordinary',
  '-rearm-measured', '-rearm-proven', '-rearm-ordinary', '-rearm-forward', '-scroll-before-append', '-retry-next-gesture',
  '-growing-edge', '-edge-short-page', '-edge-long-page', '-edge-short-settled',
];

function travelSource(source, ordinary, port) {
  if (port === 'element') source = once(source, 'height=480 overflow-y="auto"', 'height=100 overflow-y="auto"');
  source = once(source, 'state count = 0', 'state count = 10');
  source = once(source, 'prepended = prepended + 12', 'prepended = prepended + 1');
  const maximum = ordinary ? ' max-height=400' : '';
  source = once(source, 'row height=96 gap=8', `row height=(position == 5 ? 400 : 100)${maximum} overflow="hidden" gap=8`);
  source = once(source, 'height=96 flex=1', 'height="100%" flex=1');
  return once(source, 'estimated-item-height=96', 'estimated-item-height=100');
}

function railOrderingSource(source, selection, port) {
  if (port === 'element') source = once(source, 'height=480 overflow-y="auto"', 'height=100 overflow-y="auto"');
  source = once(source, 'state count = 0', 'state count = ' + (selection === '-scroll-before-append' ? 20 : 22));
  source = once(source, 'count = count + 12', 'count = count + 2');
  source = once(source, 'estimated-item-height=96', 'estimated-item-height=50');
  source = once(source, 'reach-margin="0px"', 'reach-margin="100px"');
  const height = selection === '-scroll-before-append' ? '(position == 20 ? 500 : 50)' : '(position == 20 ? 650 : 50)';
  source = once(source, 'row height=96 gap=8', `row height=${height} overflow="hidden" gap=8`);
  source = once(source, 'height=96 flex=1', 'height="100%" flex=1');
  if (selection === '-retry-next-gesture') {
    source = once(source, '  state edges = 0', '  state edges = 0\n  state allowed = 0');
    source = once(source, '    edges = edges + 1', '    edges = edges + 1\n    allowed = allowed / allowed\n  action enable\n    allowed = 1');
    source = once(source, '            text `${edges}` testId="edges"',
      '            text `${edges}` testId="edges"\n            button press=enable testId="enable"\n              text "Enable"');
  }
  return source;
}

export function measuredSource(source, selection, port) {
  if (selection.startsWith('-rearm-')) return rearmSource(source, selection, port);
  if (selection === '-scroll-before-append' || selection === '-retry-next-gesture') return railOrderingSource(source, selection, port);
  if (travelSelections.includes(selection)) return travelSource(source, selection.endsWith('-ordinary'), port);
  if (selection.startsWith('-edge-')) {
    if (port === 'element') source = once(source, 'height=480 overflow-y="auto"', 'height=725 overflow-y="auto"');
    else source = once(source, 'max-height="none"', 'max-height="none" width=1000');
    source = once(source, 'state count = 0', 'state count = 12');
    if (selection !== '-edge-long-page') source = once(source, 'count = count + 12', 'count = count + 2');
    source = once(source, 'estimated-item-height=96', 'estimated-item-height=250');
    source = once(source, 'reach-margin="0px"', 'reach-margin="100%"');
    const height = selection === '-edge-short-settled' ? '250' : '(position < 12 ? 250 : 896)';
    source = once(source, 'row height=96 gap=8', `row height=(position == 0 ? 249 : ${height}) overflow="hidden" gap=8`);
    return once(source, 'height=96 flex=1', 'height="100%" flex=1');
  }
  if (selection === '-growing-edge') {
    if (port === 'element') source = once(source, 'height=480 overflow-y="auto"', 'height=725 overflow-y="auto"');
    else source = once(source, 'max-height="none"', 'max-height="none" width=1000');
    source = once(source, 'state count = 0', `state count = ${growingEdgePage}`);
    source = once(source, 'edges = edges + 1', `edges = edges + 1\n    count = count + ${growingEdgePage}`);
    source = once(source, 'estimated-item-height=96', `estimated-item-height=${growingEdgeEstimate}`);
    source = once(source, 'reach-margin="0px"', 'reach-margin="100%"');
    source = once(source, 'row height=96 gap=8', 'row height=(position == 0 ? 895 : 896) overflow="hidden" gap=8');
    return once(source, 'height=96 flex=1', 'height=876 flex=1');
  }
  if (!measuredSelections.includes(selection)) return source;
  const deep = selection.startsWith('-deep');
  const ordinary = selection.endsWith('-ordinary');
  const first = selection.startsWith('-deep-first');
  if (port === 'element') source = once(source, 'height=480 overflow-y="auto"', 'height=725 overflow-y="auto"');
  if (deep || selection === '-approach-short') source = once(source, '            button press=fill(840) testId="fill-840"', [
    ...[8, 64, 4096].flatMap(size => [
      `            button press=fill(${size}) testId="fill-${size}"`, `              text "${size}"`,
    ]),
    '            button press=fill(840) testId="fill-840"',
  ].join('\n'));
  source = once(source, 'estimated-item-height=96', 'estimated-item-height=' + (first ? 1 : 64));
  if (!deep) source = once(source, 'reach-margin="0px"', 'reach-margin="100%"');
  if (selection === '-deep-no-edge') source = once(source, ' reachend=reached reach-margin="0px"', '');
  if (selection === '-approach-tall') {
    source = once(source, '        text "Details" testId="detail"',
      '        text "Details" testId="detail"\n        text `${edges}` testId="detail-edges"');
    source = once(source, '/*control.window-children*/', authoredMarkers);
  }
  if (selection.startsWith('-approach-retry')) {
    source = once(source, '  state edges = 0', '  state edges = 0\n  state allowed = 0');
    source = once(source, '    edges = edges + 1', '    edges = edges + 1\n    allowed = allowed / allowed\n  action enable\n    allowed = 1');
    source = once(source, '            text `${edges}` testId="edges"',
      '            text `${edges}` testId="edges"\n            button press=enable testId="enable"\n              text "Enable"');
  }
  const height = first ? '(position == 0 ? 1200 : 64)' : deep ? '(position == 2 ? 1200 : 64)' :
    selection === '-approach-short' ? '(position == 0 ? 33 : 32)' : '(position == 0 ? 875 : 876)';
  const maximum = ordinary ? ` max-height=${deep ? 1200 : 876}` : '';
  source = once(source, 'row height=96 gap=8', `row height=${height}${maximum} overflow="hidden" gap=8`);
  source = once(source, 'height=96 flex=1', 'height="100%" flex=1');
  if (selection.startsWith('-deep-mixed')) source = source.trimEnd() + '\n' + [
    '          list virtualized=true listStyle="none" height=100 overflow-y="auto" testId="proven"',
    '            for position in range(count) key=position',
    '              row height=64',
    '                text `${position}`',
    '',
  ].join('\n');
  return source;
}

function portGeometry(page, port) {
  return page.evaluate(port => {
    const list = document.querySelector('[data-testid=list]');
    const isDocument = port === 'document';
    const scroller = isDocument ? document.scrollingElement : list;
    const rail = list.querySelector('[data-k=window-rail]');
    const top = isDocument ? 0 : list.getBoundingClientRect().top + list.clientTop;
    const rows = Array.from(list.querySelectorAll('[data-testid^=row-]'), node => {
      const rect = node.getBoundingClientRect();
      return { key: node.dataset.testid, top: rect.top - top, bottom: rect.bottom - top };
    });
    const leading = rows.find(row => row.top <= 0 && row.bottom > 0);
    return {
      offset: scroller.scrollTop, extent: scroller.scrollHeight, height: scroller.clientHeight,
      rail: rail?.offsetHeight, leading, tail: rows.at(-1), shown: rows.length,
      railStart: isDocument && rail ? rail.getBoundingClientRect().top + scroller.scrollTop : 0,
      edges: Number(document.querySelector('[data-testid=edges]').textContent),
    };
  }, port);
}

async function leadingRow(page, port) {
  return (await portGeometry(page, port)).leading;
}

async function prepare(page, port, count = 84) {
  await page.setViewportSize({ width: 420, height: port === 'document' ? portHeight : portHeight + 40 });
  await page.getByTestId('fill-' + count).evaluate(button => button.click());
  await page.getByTestId('row-0').waitFor();
}

function goTo(page, port, offset, settle = false) {
  return page.evaluate(([port, offset, settle]) => {
    const scroller = port === 'document' ? document.scrollingElement : document.querySelector('[data-testid=list]');
    const before = settle && scroller.scrollTop;
    scroller.scrollTo({ top: offset, behavior: 'instant' });
    if (settle && scroller.scrollTop !== before) {
      const owner = port === 'document' ? document : scroller;
      return new Promise(resolve => owner.addEventListener('scrollend', () => resolve(), { once: true }));
    }
  }, [port, offset, settle]);
}

function scrollSteps(page, port, distance, finish = false) {
  return page.getByTestId('list').evaluate(async (list, { port, distance, finish }) => {
    const target = port === 'document' ? document.scrollingElement : list;
    const start = target.scrollTop;
    for (let moved = 0; moved < distance;) {
      moved = Math.min(moved + 115, distance);
      if (finish && moved === distance) window.holdScrollEnd = false;
      target.scrollTop = start + moved;
      await new Promise(requestAnimationFrame);
    }
  }, { port, distance, finish });
}

async function loadFixtureFont(page) {
  await page.evaluate(async () => {
    const loading = new Promise(resolve => document.fonts.addEventListener('loading', resolve, { once: true }));
    const face = new FontFace('Window approach fixture', 'url(/window-fixture-font.ttf)');
    document.fonts.add(face);
    await Promise.all([loading, face.load()]);
    await document.fonts.ready;
    if (face.status !== 'loaded') throw Error('The fixture font did not load');
  });
}

// Firefox limits travel per packet. WebKit can animate one packet over several frames.
async function pulseWheel(page, port, distance, step) {
  await page.evaluate(() => {
    window.trustedWheel = false;
    // Chromium can clamp the wheel delta to an older rail height before a passive listener runs.
    document.addEventListener('wheel', event => { window.trustedWheel = event.isTrusted; }, { capture: true, once: true, passive: false });
  });
  await wheel(page, port, distance, { step });
  expect(await page.evaluate(() => window.trustedWheel), 'the browser delivered trusted wheel input').toBe(true);
}

const endOfRail = view => view.railStart + view.rail - view.height;

async function startGrowingRail(page, port, step, viewport = 900) {
  await page.setViewportSize({ width: 1280, height: port === 'document' ? portHeight : viewport });
  await page.getByTestId('row-0').waitFor();
  // Wheel over the document beside the list. An overflowing provisional slot can scroll
  // inside the list before the document gets the input.
  await page.mouse.move(port === 'document' ? 1240 : 150, 220);
  await pulseWheel(page, port, 1440, step);
}

async function releaseGrowingMeasurements(page, port, priorReports, keepScrolling = false) {
  // The pending edge check sees the measured tail before the band publishes the rail.
  const reports = await page.getByTestId('list').evaluate((list, { port, keepScrolling }) => {
    if (!keepScrolling) {
      window.holdScrollEnd = false;
      (port === 'document' ? document : list).dispatchEvent(new Event('scrollend'));
    }
    return new Promise(resolve => requestAnimationFrame(() => {
      const reports = Number(document.querySelector('[data-testid=edges]').textContent);
      window.releaseRowMeasurements();
      resolve(reports);
    }));
  }, { port, keepScrolling });
  expect(reports - priorReports, 'there is no report immediately before releasing measurements').toBe(0);
}

async function growingEdge(page, port, frames, engine, { short, held } = {}) {
  const step = engine === 'firefox' ? 600 : undefined;
  const probe = name => port === 'document' && page.getByTestId('list').evaluate((list, name) => {
    const s = window.readWindowState(list);
    return { name, a: s.a, y: s.y, scroll: s.scrolling, offset: s.offset, h:s.height, n:s.total,
      frame: Boolean(s.frame), measured: s.measured(s.rows.at(-1).key),
      scrollTop: document.scrollingElement.scrollTop, scrollY, top: s.rail.getBoundingClientRect().top };
  }, name).then(s => console.log(JSON.stringify(s)));
  await startGrowingRail(page, port, step);
  for (let i = 0; i < (short ? 1 : 3); i++) {
    let before = await portGeometry(page, port);
    if (held) {
      await page.evaluate(() => { window.holdRowMeasurements = true; });
      await goTo(page, port, endOfRail(before) - before.height - 350, true);
      await frames(page);
      before = await portGeometry(page, port);
      await page.evaluate(() => { window.holdScrollEnd = true; });
    }
    await probe('before wheel ' + i);
    expect(before.edges, 'the setup has not reported another edge').toBe(i);
    const distance = (endOfRail(before) - before.offset) / (short ? 2 : 1);
    expect(distance, 'the gesture starts before the end of the rail').toBeGreaterThan(0);
    await pulseWheel(page, port, distance, step);
    if (held) {
      await probe('after wheel ' + i);
      const reached = await portGeometry(page, port);
      if (port === 'document') {
        expect(reached.offset, 'the wheel moves the document port down the rail').toBeGreaterThan(before.offset);
        expect(reached.offset - reached.railStart, 'trusted travel reaches the old document rail margin')
          .toBeGreaterThanOrEqual(before.rail - 2 * before.height);
      } else {
        expect(reached.offset, 'trusted travel reaches the old rail end').toBe(endOfRail(before));
      }
      await releaseGrowingMeasurements(page, port, i);
    }
    await frames(page);
    const after = await portGeometry(page, port);
    await probe('after release ' + i);
    console.info('WINDOW_GROWING_EDGE=' + JSON.stringify({ i, short, port, before, after }));
    if (short) {
      expect(after.rail, 'the short gesture also measures taller rows').toBeGreaterThan(before.rail);
      expect(after.offset + 2 * after.height, 'the short gesture stays well clear of the tail')
        .toBeLessThan(after.extent - after.height);
    } else if (!i) {
      const added = (after.edges - before.edges) * growingEdgePage * growingEdgeEstimate;
      const measured = after.rail - added;
      expect(measured, 'measurement grows the first approached rail by a third').toBeGreaterThanOrEqual(4 * before.rail / 3);
      expect(after.offset + after.height, 'one gesture stays short of the measured end').toBeLessThan(measured + after.railStart);
    }
    const approach = ['first', 'second', 'third'][i];
    expect(after.edges - before.edges, short ? 'short travel reports no end' : `the ${approach} approach reports one end`)
      .toBe(short ? 0 : 1);
  }
}

async function deepReset(page, port, frames, kind, { input, shorter, size = 84, native, first, ordinary } = {}) {
  await prepare(page, port, size);
  if (size !== 84) {
    await page.setViewportSize({ width: 420, height: port === 'document' ? 120 : 160 });
    if (port === 'element') await page.getByTestId('list').evaluate(list => { list.style.height = '120px'; });
  }
  const key = first ? 'row-0' : 'row-2';
  const row = page.getByTestId(key);
  await row.waitFor();
  await frames(page);
  const rowTop = await row.evaluate((node, port) => {
    const list = node.closest('[data-testid=list]');
    return node.getBoundingClientRect().top + (port === 'document' ? scrollY : list.scrollTop - list.getBoundingClientRect().top - list.clientTop);
  }, port);
  await goTo(page, port, rowTop + 1024);
  await frames(page);
  const before = await leadingRow(page, port);
  expect(before?.key, 'the setup scrolls into the deep row').toBe(key);
  expect(before?.top).toBe(-1024);
  const work = () => page.getByTestId('list').evaluate(list => list.windowRowWork ?? null);
  const width = () => page.getByTestId('list').evaluate(list => list.clientWidth);
  const workBefore = await work();
  const started = performance.now();
  if (kind === 'width' && !native) await page.evaluate(() => { window.holdRowMeasurements = true; });
  if (shorter) await page.addStyleTag({ content: '[data-testid=row-2]{height:800px !important}' });
  if (kind === 'width') {
    const beforeWidth = await width();
    if (port === 'document') await page.setViewportSize({ width: 405, height: size === 84 ? portHeight : 120 });
    else await page.getByTestId('list').evaluate(list => { list.style.width = (list.clientWidth - 15) + 'px'; });
    expect(beforeWidth - await width(), 'the port narrows by one scrollbar width').toBe(15);
  } else await loadFixtureFont(page);
  await frames(page);
  let wanted = shorter ? { key, top: -799 } : before;
  if (kind === 'width' && !native) {
    const provisional = await leadingRow(page, port);
    expect(provisional?.key, 'the reset keeps the deep row while its height is unknown').toBe(key);
    const depth = ordinary ? 1024 : first ? 0 : 63;
    expect(provisional?.top, 'the provisional row clamps to its estimate').toBe(0 - depth);
    if (input === 'wheel' || input === 'pixel') {
      const distance = input === 'pixel' ? 1 : 30;
      await page.mouse.move(150, 220);
      await pulseWheel(page, port, -distance);
      const moved = await leadingRow(page, port);
      expect(moved?.key, 'the wheel stays within the provisional row').toBe(key);
      expect(moved?.top, 'the reset yields to the real wheel').toBe(distance - depth);
      wanted = moved;
    } else if (input === 'press') {
      await page.evaluate(() => document.addEventListener('mousedown', event => event.preventDefault(), { once: true }));
      await page.mouse.move(2, 42);
      await page.mouse.down();
      await page.mouse.up();
      wanted = provisional;
    } else if (input === 'focus') {
      await page.getByTestId('card-4').evaluate(node => node.focus({ preventScroll: true }));
      wanted = provisional;
    }
    await page.evaluate(() => { window.releaseRowMeasurements(); });
  }
  await frames(page);
  const after = await leadingRow(page, port);
  expect(after?.key, 'the measurement reset preserves the leading row').toBe(wanted.key);
  expect(Math.abs(after.top - wanted.top), input ? 'remeasurement keeps the input offset' :
    'the measurement reset preserves the offset').toBeLessThanOrEqual(1);
  const workAfter = await work();
  if (workBefore) {
    const delta = Object.fromEntries(Object.keys(workBefore).map(key => [key, workAfter[key] - workBefore[key]]));
    delta.corrections = (workAfter.corrections ?? 0) - (workBefore.corrections ?? 0);
    expect(delta.resetChecks, 'at most one reset check per band pass').toBeLessThanOrEqual(delta.frames);
    expect(delta.corrections, 'at most one scroll correction per band pass').toBeLessThanOrEqual(delta.frames);
    if (size !== 84) console.info('WINDOW_RESET_WORK=' + JSON.stringify({ size, port, ...delta, ms: performance.now() - started }));
  }
}

function pauseRowMeasurements() {
  const Native = ResizeObserver, held = [];
  window.releaseRowMeasurements = () => {
    window.holdRowMeasurements = false;
    for (const release of held.splice(0)) release();
  };
  window.ResizeObserver = class extends Native {
    constructor(callback) {
      super((entries, observer) => {
        const heldRow = window.holdRowMeasurements;
        const isRow = entry => entry.target.parentElement?.dataset.k === 'window-rail' &&
          (heldRow === true || entry.target.firstElementChild?.dataset.testid === heldRow);
        const rows = entries.filter(isRow), other = entries.filter(entry => !isRow(entry));
        if (!window.holdRowMeasurements || !rows.length) callback(entries, observer);
        else {
          if (other.length) callback(other, observer);
          held.push(() => callback(rows, observer));
        }
      });
    }
  };
}

async function beforeApproach(page, port, frames, ordinary, distance, first) {
  if (ordinary) {
    const view = await portGeometry(page, port);
    await goTo(page, port, view.extent - 2 * portHeight - distance + 100);
    await frames(page);
    return;
  }
  if (first) {
    await goTo(page, port, 12 * 876);
    await frames(page);
  }
  for (let tries = 0; tries < 8; tries++) {
    const view = await portGeometry(page, port);
    const remaining = view.extent - view.offset - 2 * portHeight;
    if (remaining > 0 && remaining <= distance) return;
    await goTo(page, port, view.extent - 2 * portHeight - distance + 160);
    await frames(page);
  }
}

async function wheelApproach(page, port, frames, engine, {
  short = false, ordinary = false, approaches = 3, change, pause,
} = {}) {
  await prepare(page, port, short ? 84 : 24);
  await frames(page);
  if (!short && !ordinary) expect(await page.getByTestId('literal').textContent()).toBe(authoredMarkers);
  const distance = 3 * portHeight;
  if (change) {
    await page.evaluate(() => { window.holdScrollEnd = true; });
    await goTo(page, port, 1);
    await frames(page);
    const lead = await portGeometry(page, port);
    expect(lead.offset).toBe(1);
    expect(lead.edges, 'the first part of the gesture is short of the end').toBe(0);
    if (change === 'append') await page.getByTestId('append').evaluate(button => button.click());
    else if (change === 'font') await loadFixtureFont(page);
    else await page.getByTestId('list').evaluate(list => { list.style.width = (list.clientWidth - 15) + 'px'; });
    await frames(page);
  } else await page.mouse.move(150, 220);
  for (let pageNumber = 0; pageNumber < (short ? 1 : approaches); pageNumber++) {
    if (ordinary) {
      const view = await portGeometry(page, port);
      expect(view.shown, 'the ordinary reference keeps its complete DOM').toBe(24 + (Number(change === 'append') + pageNumber) * 12);
    }
    if (!short) await beforeApproach(page, port, frames, ordinary, distance, !change && pageNumber === 0);
    const before = await portGeometry(page, port);
    const positioned = change === 'append' && !ordinary;
    const travel = positioned ? Math.max(distance, before.extent - before.height - before.offset) : distance;
    expect(before.edges, positioned ? 'the authored positioning reaches the appended rail' : 'the edge has not reported before the approach')
      .toBe(pageNumber + Number(positioned));
    if (!short) {
      expect(before.offset + 2 * portHeight, 'the approach starts outside the published margin')
        .toBeLessThan(before.extent);
      expect(before.offset + travel + 2 * portHeight, 'one wheel reaches the published margin')
        .toBeGreaterThanOrEqual(before.extent);
    }
    const started = performance.now();
    let heldBeforeLastScroll, heldInPause = 0;
    if (change) await scrollSteps(page, port, travel);
    else ({ heldBeforeLastScroll, heldInPause } = await wheel(page, port, short ? 30 : travel, short ? {} : { engine, pause }));
    await frames(page);
    const after = await portGeometry(page, port);
    console.info('WINDOW_APPROACH=' + JSON.stringify({ port, short, ordinary, pageNumber, before, after, heldBeforeLastScroll, heldInPause, ms:performance.now() - started }));
    expect(after.edges, short ? 'a short row does not report early' : 'one wheel reports the approached edge')
      .toBe(short ? 0 : pageNumber + 1);
    if (pause && engine === 'webkit') {
      expect(heldInPause, 'the pause ends native scrolling before the next wheel send').toBeGreaterThanOrEqual(1);
    }
    if (!short) {
      expect(after.leading, 'the approach has a leading row').toBeDefined();
      await page.getByTestId('append').evaluate(button => button.click());
      await frames(page);
      const appended = await portGeometry(page, port);
      expect(appended.edges, 'one report per approach').toBe(pageNumber + 1);
      expect(appended.leading, 'an append keeps the leading row and offset').toEqual(after.leading);
    }
  }
}

function holdScrollEnd() {
  document.addEventListener('scrollend', event => {
    if (window.holdScrollEnd) event.stopImmediatePropagation();
  }, true);
}

// A large scroll runs the band before paint, without requesting a frame.
function holdGrowingBand(html) {
  const start = 'const run=()=>{';
  const probe = once(html, start, start + `
    if (window.holdWindowBand) {
      window.releaseWindowBand = () => { window.holdWindowBand = false; run(); };
      return;
    }`);
  return once(probe, 'const windowLists=new WeakMap();',
    'const windowLists=new WeakMap();window.readWindowState=list=>windowLists.get(list);');
}

function growingBandDocument(changeDocument, mode, name, change = html => html, port = 'element') {
  changeDocument(port + '-' + mode + '-growing-edge', name, html => change(holdGrowingBand(html)));
}

async function shortStop(page, frames, engine, resize) {
  const port = 'element';
  const list = page.getByTestId('list');
  const step = engine === 'firefox' ? 600 : undefined;
  await startGrowingRail(page, port, step, 1250);
  const setup = await portGeometry(page, port);
  await page.evaluate(() => { window.holdRowMeasurements = true; });
  const stop = setup.rail - 2 * setup.height - 120;
  await goTo(page, port, 0, true);
  await frames(page);
  await goTo(page, port, stop - 600, true);
  await frames(page);
  await page.evaluate(() => { window.holdScrollEnd = true; });
  await pulseWheel(page, port, 600, step);
  const before = await portGeometry(page, port);
  expect(before.offset).toBe(stop);
  expect(before.offset + 2 * before.height).toBeLessThan(before.rail);
  expect(before.edges, 'short travel has not reported before measurement').toBe(0);
  const held = await list.evaluate(list => {
    const state = window.readWindowState(list);
    const width = list.clientWidth;
    window.holdWindowBand = true;
    window.holdScrollEnd = false;
    list.dispatchEvent(new Event('scrollend'));
    window.releaseRowMeasurements();
    return { approach: Boolean(state.a), frame: Boolean(state.frame), scrolling: state.scrolling, width };
  });
  expect(held, 'the short approach ends with a band pending')
    .toMatchObject({ approach: true, frame: true, scrolling: false });
  await frames(page);
  if (resize) {
    await list.evaluate(list => { list.style.height = '990px'; });
    const taller = await portGeometry(page, port);
    expect(taller.height).toBe(990);
    expect(await list.evaluate(list => list.clientWidth)).toBe(held.width);
    expect(taller.offset + 2 * taller.height).toBeGreaterThan(taller.rail);
  }
  await list.evaluate(() => window.releaseWindowBand());
  await frames(page);
  const after = await portGeometry(page, port);
  const approach = await list.evaluate(list => Boolean(window.readWindowState(list).a));
  console.info('WINDOW_SHORT_STOP=' + JSON.stringify({ resize, before, after, approach }));
  expect(after.rail, 'the held band publishes the measured extent').toBeGreaterThan(before.rail);
  expect(after.edges, 'a height change cannot report a short stop').toBe(0);
  expect(approach, 'a short stop leaves no approach after publication').toBe(false);
}

async function shortUnmeasuredStop(page, frames, engine) {
  const port = 'element';
  const list = page.getByTestId('list');
  await startGrowingRail(page, port, engine === 'firefox' ? 600 : undefined);
  await page.evaluate(() => { window.holdScrollEnd = true; });
  await pulseWheel(page, port, 60);
  await list.evaluate(list => {
    window.holdScrollEnd = false;
    list.dispatchEvent(new Event('scrollend'));
  });
  await frames(page);
  const state = await list.evaluate(list => {
    const state = window.readWindowState(list);
    return { approach: Boolean(state.a), measured: state.measured(state.rows.at(-1).key), scrolling: state.scrolling };
  });
  expect(state.measured).toBe(false);
  expect(state.scrolling).toBe(false);
  expect((await portGeometry(page, port)).edges).toBe(0);
  expect(state.approach, 'short travel expires even while the tail is unmeasured').toBe(false);
}

async function explicitOffset(page, port, frames, engine) {
  await startGrowingRail(page, port, engine === 'firefox' ? 600 : undefined);
  const setup = await portGeometry(page, port);
  const end = endOfRail(setup);
  await page.evaluate(() => { window.holdRowMeasurements = true; });
  await goTo(page, port, 0, true);
  await frames(page);
  await goTo(page, port, end - 2 * setup.height, true);
  await frames(page);
  const before = await portGeometry(page, port);
  expect(before.offset + 2 * before.height, 'the setup is outside the approached band').toBeLessThan(setup.railStart + setup.rail);
  const state = await page.getByTestId('list').evaluate(list => {
    const state = window.readWindowState(list);
    return {
      published: state.rows === state.next, scrolling: Boolean(state.scrolling),
      measured: state.measured(state.rows.at(-1).key), reached: Boolean(state.near(state.height, state.height)),
    };
  });
  expect(state, 'the final write starts outside the band with the tail outstanding')
    .toEqual({ published: true, scrolling: false, measured: false, reached: false });
  await page.evaluate(() => { window.explicitFinalOffset = true; });
  await goTo(page, port, end);
  await frames(page);
  expect((await portGeometry(page, port)).offset, 'the script lands at the estimated end').toBe(end);
  await releaseGrowingMeasurements(page, port, 0);
  await frames(page);
  const after = await portGeometry(page, port);
  expect(after.rail - after.edges * growingEdgePage * growingEdgeEstimate, 'measurement lengthens the original rail')
    .toBeGreaterThan(before.rail);
  expect(after.edges, 'an explicit offset can report the measured end').toBe(1);
}

async function edgeSequence(page, port, frames, scenario, settlesInside = false) {
  const list = page.getByTestId('list');
  const sample = () => portGeometry(page, port);
  const move = async offset => {
    await goTo(page, port, offset);
    await frames(page);
    expect((await sample()).offset, 'the scroll offset is delivered').toBe(offset);
  };
  const finish = () => list.evaluate((list, port) =>
    (port === 'document' ? document : list).dispatchEvent(new Event('scrollend')), port);
  await page.setViewportSize({ width: 1280, height: port === 'document' ? portHeight : 900 });
  await frames(page);
  const initial = await sample();
  await move(endOfRail(initial) - initial.height - 400);
  expect((await sample()).edges, 'the setup remains outside the measured band').toBe(0);
  await page.evaluate(() => { window.holdScrollEnd = true; });
  await move(endOfRail(initial));
  await frames(page);
  const first = await sample();
  expect(first.edges, 'the first measured approach reports the end').toBe(1);
  if (scenario === 'S6') {
    await page.getByTestId(first.leading.key.replace('row-', 'detail-')).evaluate(link => link.click());
    await page.getByTestId('detail').waitFor();
    await page.goBack();
    await page.getByTestId(first.tail.key).waitFor();
    await frames(page);
    const restored = await sample();
    expect(restored.offset, 'Back restores the previous offset').toBe(first.offset);
    console.info('WINDOW_EDGE_SEQUENCE=' + JSON.stringify({ scenario, port, reports: restored.edges, first, after: restored }));
    expect(restored.edges, 'S6 settled report count after Back').toBe(1);
    await move(endOfRail(initial) - initial.height - 400);
    await move(first.offset);
    expect((await sample()).edges, 'a fresh approach after Back reports once').toBe(2);
    return;
  }
  await page.evaluate(hold => {
    window.holdRowMeasurements = true;
    window.holdWindowBand = hold;
  }, scenario === 'S9');
  await page.getByTestId('append').evaluate(button => button.click());
  await frames(page);
  const appended = await sample();
  const oldBand = endOfRail(first) - first.height;
  const band = endOfRail(appended) - appended.height;
  const moveAway = distance => move(first.offset - distance);
  if (['S1', 'S2', 'S3', 'S7'].includes(scenario)) {
    expect(first.offset - 1, 'one pixel stays within the appended rail band').toBeGreaterThan(band);
    if (scenario === 'S7') {
      const width = await list.evaluate(list => list.clientWidth);
      await page.setViewportSize({ width: 1210, height: port === 'document' ? portHeight : 900 });
      await list.evaluate(list => { list.style.maxWidth = '975px'; });
      await frames(page);
      expect(await list.evaluate(list => list.clientWidth), 'the measured window resets at a narrower width').toBeLessThan(width);
    }
    if (scenario === 'S3') {
      await page.evaluate(() => { window.holdScrollEnd = false; });
      await finish();
      await frames(page);
    }
    if (scenario !== 'S1') {
      await moveAway(1);
      await move(first.offset);
    }
  } else if (scenario === 'return') {
    await move(band - 20);
    await move(first.offset);
  } else if (scenario === 'S8') {
    await page.evaluate(() => {
      document.documentElement.style.overflowAnchor = 'none';
      document.body.style.overflowAnchor = 'none';
      document.querySelector('[data-testid=fill-24]').parentElement.style.flexShrink = '0';
    });
    await move(band + 6);
    await move(band - 14);
    await page.getByTestId('fill-24').evaluate(button => { button.parentElement.style.height = '25px'; });
    await frames(page);
    const collapsed = await sample();
    expect(collapsed.offset, 'the document does not scroll during collapse').toBe(band - 14);
    expect(collapsed.railStart, 'collapse moves the list 15 pixels toward the port').toBe(appended.railStart - 15);
  } else if (scenario === 'S11') {
    await move(band - 200);
    await page.evaluate(() => { window.holdScrollEnd = false; });
    await finish();
    await frames(page);
    await page.evaluate(() => { window.holdScrollEnd = true; });
    await move(band - 40);
    await list.evaluate(list => { list.style.height = '625px'; });
    await frames(page);
    await move(band + 1);
    await list.evaluate(list => { list.style.height = '725px'; });
    await frames(page);
  } else {
    if (scenario !== 'S10') {
      await moveAway(scenario === 'S5' ? 1 : first.height + 30);
      expect((await sample()).offset > oldBand, 'the retreat is classified by the old band').toBe(scenario === 'S5');
    }
    if (scenario === 'S9') {
      const [pending, retreat] = await list.evaluate(list => {
        const state = window.readWindowState(list);
        return [state.rows !== state.next && Boolean(window.releaseWindowBand), state.a?.o ?? null];
      });
      expect(pending, 'the retreat arrives before band publication').toBe(true);
      expect(retreat, 'S9 records the retreat before the band changes').toBe((await sample()).offset - appended.railStart);
      await page.evaluate(() => window.releaseWindowBand());
      await frames(page);
    }
    const end = endOfRail(await sample());
    await move(end);
    if (scenario === 'S10') await move(end - 1);
  }
  await releaseGrowingMeasurements(page, port, 1, true);
  await frames(page);
  const after = await sample();
  console.info('WINDOW_EDGE_SEQUENCE=' + JSON.stringify({ scenario, port, settlesInside, reports: after.edges, first, appended, after }));
  expect(after.edges, scenario + ' settled report count').toBe(settlesInside || ['S4', 'S5', 'S9', 'S10', 'return'].includes(scenario) ? 2 : 1);
}

async function approachWork(page, port, frames, size) {
  await prepare(page, port, size);
  await page.setViewportSize({ width: 420, height: port === 'document' ? 120 : 160 });
  if (port === 'element') await page.getByTestId('list').evaluate(list => { list.style.height = '120px'; });
  await frames(page);
  const list = page.getByTestId('list');
  await list.evaluate((list, port) => {
    (port === 'document' ? document : list).addEventListener('scroll', () => { list.endScrollEvents = (list.endScrollEvents ?? 0) + 1; });
  }, port);
  const read = () => list.evaluate(list => ({ ...list.windowRowWork, events: list.endScrollEvents }));
  await page.mouse.move(150, 85);
  async function count(phase, distance) {
    const before = await read(), started = performance.now();
    await wheel(page, port, distance);
    await frames(page);
    const after = await read();
    const delta = key => (after[key] ?? 0) - (before[key] ?? 0);
    const bands = delta('frames'), observations = delta('endObservations');
    const pins = delta('endPins'), checks = delta('endChecks');
    const events = delta('events'), samples = delta('endMoves');
    expect(samples, 'the measured edge samples scroll events').toBeGreaterThan(0);
    expect(samples, 'at most one end sample per delivered scroll event').toBeLessThanOrEqual(events);
    expect(observations, 'the measured edge observes actual scroll travel').toBeGreaterThan(0);
    expect(observations, 'at most one end observation per band pass').toBeLessThanOrEqual(bands);
    expect(pins, 'at most one end pin query per band pass').toBeLessThanOrEqual(bands);
    expect(checks, 'at most one end check per band pass and one already queued').toBeLessThanOrEqual(bands + 1);
    if (phase === 'tail') expect(checks, 'the realized tail checks the published margin').toBeGreaterThan(0);
    console.info('WINDOW_END_WORK=' + JSON.stringify({ port, size, phase, events, samples, bands, observations, pins, checks, ms:performance.now() - started }));
  }
  await count('lead', 30);
  for (let i = 0; i < 2; i++) {
    // The tail sample starts a new gesture after the setup scroll has ended.
    await goTo(page, port, 1e9, true);
    await frames(page);
  }
  const tail = `row-${size - 1}`;
  expect((await portGeometry(page, port)).tail?.key, 'the real tail is laid out for the work check').toBe(tail);
  await page.addStyleTag({ content: `[data-testid=${tail}]{transform:translateY(400px)}` });
  await frames(page);
  await count('tail', -15);
}

async function unreadyTail(page, frames, engine, retire) {
  const port = 'element', tail = 'row-23';
  await prepare(page, port, 24);
  await frames(page);
  await goTo(page, port, 12 * 876);
  await frames(page);
  await page.evaluate(tail => { window.holdRowMeasurements = tail; }, tail);
  await page.mouse.move(150, 220);
  await wheel(page, port, 3 * portHeight, { engine });
  await frames(page);
  const held = await portGeometry(page, port);
  expect(held.edges, 'an unmeasured real tail cannot report the approach').toBe(0);
  expect(held.tail?.key, 'the approached real tail is realized').toBe(tail);
  await page.getByTestId('refuse').evaluate(button => button.click());
  await frames(page);
  expect(await portGeometry(page, port), 'a refused turn preserves the waiting tail and lead').toEqual(held);
  if (retire) {
    await page.getByTestId(held.leading.key.replace('row-', 'detail-')).evaluate(link => link.click());
    await page.getByTestId('detail').waitFor();
    await page.evaluate(() => window.releaseRowMeasurements());
    await frames(page);
    expect(await page.getByTestId('detail-edges').textContent(), 'a retired window cannot report a held approach').toBe('0');
  } else {
    await page.getByTestId('append').evaluate(button => button.click());
    await page.evaluate(() => window.releaseRowMeasurements());
    await frames(page);
    const after = await portGeometry(page, port);
    expect(after.edges, 'a replaced tail cannot report a held approach').toBe(0);
    expect(after.leading, 'replacing the held tail preserves the leading row and offset').toEqual(held.leading);
  }
}

async function wheel(page, port, distance, { engine, pause = 0, step = Math.abs(distance) } = {}) {
  const paced = Boolean(engine && engine !== 'chromium');
  let heldInPause = 0;
  try {
    await page.evaluate(({ port, paced }) => {
      const target = port === 'document' ? document.scrollingElement : document.querySelector('[data-testid=list]');
      const start = target.scrollTop;
      const owner = port === 'document' ? document : target;
      let previous = start, moved = false, settled = 0, passes = 0;
      let heldEnds = 0, heldBeforeLastScroll = 0;
      let frame, endTimeout, lastActivity;
      const observe = () => {
        moved ||= target.scrollTop !== start;
        heldBeforeLastScroll += heldEnds;
        heldEnds = 0;
        if (paced) {
          lastActivity = performance.now();
          settled = 0;
          clearTimeout(endTimeout);
          endTimeout = undefined;
        }
      };
      const observeEnd = event => {
        if (event.target === owner && window.holdScrollEnd) heldEnds++;
      };
      const cleanup = window.wheelCleanup = () => {
        cancelAnimationFrame(frame);
        clearTimeout(endTimeout);
        owner.removeEventListener('scroll', observe);
        if (paced) {
          window.removeEventListener('scrollend', observeEnd, true);
          window.holdScrollEnd = false;
        }
        delete window.wheelHeld;
        delete window.wheelSettled;
        delete window.wheelCleanup;
      };
      owner.addEventListener('scroll', observe);
      if (paced) {
        // Capture the native end before the document can stop it.
        window.addEventListener('scrollend', observeEnd, true);
        window.holdScrollEnd = true;
        window.wheelHeld = () => moved ? heldEnds : 0;
      }
      window.wheelSettled = () => new Promise(resolve => {
        if (paced) lastActivity = performance.now();
        const finish = () => {
          cleanup();
          if (paced && heldEnds) owner.dispatchEvent(new Event('scrollend'));
          resolve({ moved, heldBeforeLastScroll });
        };
        const sample = () => {
          if (target.scrollTop !== previous) {
            previous = target.scrollTop;
            moved = true;
            settled = 0;
            clearTimeout(endTimeout);
            endTimeout = undefined;
          } else {
            const quiet = (moved || paced) && ++settled >= 6;
            const ready = (moved && quiet) || (++passes >= 90 && (!paced || !moved));
            if (ready && (!paced || (quiet && performance.now() - lastActivity >= 150))) {
              if (!paced || heldEnds) {
                finish();
                return;
              }
              endTimeout ??= setTimeout(() => {
                endTimeout = undefined;
                if (target.scrollTop === previous) finish();
              }, 500);
            }
          }
          frame = requestAnimationFrame(sample);
        };
        frame = requestAnimationFrame(sample);
      });
    }, { port, paced });
    if (engine === 'chromium') {
      const session = await page.context().newCDPSession(page);
      try {
        await session.send('Input.synthesizeScrollGesture', {
          x: 150, y: 220, yDistance: -distance, speed: 2300, gestureSourceType: 'mouse',
        });
      } finally {
        await session.detach();
      }
    } else if (paced) {
      const started = performance.now();
      // A WebKit document can lose wheel packets while the rail grows.
      const packet = engine === 'webkit' && port === 'document' && !pause ? distance : 115;
      for (let sent = 0; sent < distance; sent += packet) {
        // Keep absolute packet times so the pause reproduces the delayed send and burst from the 1,082 ms wheel.
        if (pause > 0 && sent >= distance / 2 && sent - packet < distance / 2) {
          // WebKit may finish the preceding packet before this task resumes.
          await Bun.sleep(pause);
          if (engine === 'webkit') await page.waitForFunction(() => window.wheelHeld(), null, { timeout: 2500 });
          heldInPause = await page.evaluate(() => window.wheelHeld());
        }
        const wait = started + (sent / packet) * 50 - performance.now();
        if (wait > 0) await Bun.sleep(wait);
        await page.mouse.wheel(0, Math.min(packet, distance - sent));
      }
    } else {
      for (let left = Math.abs(distance); left > 0; left -= step) {
        await page.mouse.wheel(0, Math.sign(distance) * Math.min(step, left));
      }
    }
    const reading = await page.evaluate(() => window.wheelSettled());
    expect(reading.moved, 'the trusted wheel moves the scroll port').toBe(true);
    return { ...reading, heldInPause };
  } finally {
    await page.evaluate(() => window.wheelCleanup?.()).catch(() => {});
  }
}

async function correctionTravel(page, frames, ordinary, idle = false, step, hold = false) {
  const port = 'element';
  const short = idle && await page.addStyleTag({ content: '[data-testid=row-5]{height:100px !important}' });
  await page.mouse.move(150, 80);
  if (hold) await page.evaluate(() => { window.holdScrollEnd = true; });
  await pulseWheel(page, port, 600, step);
  await frames(page);
  if (short) {
    const uncorrected = await portGeometry(page, port);
    expect(uncorrected.offset).toBe(600);
    expect(uncorrected.edges).toBe(0);
    await short.evaluate(node => node.remove());
    await frames(page);
  }
  const corrected = await portGeometry(page, port);
  console.info('WINDOW_CORRECTION_TRAVEL=' + JSON.stringify({ ordinary, idle, corrected }));
  // A stepped pulse measures each row as it enters, so the window owes no correction and
  // matches the ordinary list.
  const plainWheel = (ordinary || step) && !idle;
  expect(corrected.leading?.key, JSON.stringify(corrected)).toBe(plainWheel ? 'row-5' : 'row-6');
  expect(corrected.leading?.top).toBe(plainWheel ? -100 : 0);
  expect(corrected.offset).toBe(plainWheel ? 600 : 900);
  expect(corrected.shown === 10).toBe(ordinary);
  expect(corrected.edges, 'an anchor correction cannot report the end').toBe(0);
  if (hold) await page.getByTestId('list').evaluate(list => {
    window.holdScrollEnd = false;
    list.dispatchEvent(new Event('scrollend'));
  });
  // Chromium on Linux clamps one packet to the extent before the newly visible tail mounts.
  await pulseWheel(page, port, 600, idle && process.platform === 'linux' ? 100 : step);
  await frames(page);
  const end = await portGeometry(page, port);
  expect(end.leading?.key, JSON.stringify(end)).toBe('row-9');
  expect(end.edges, 'the actual end still reports once').toBe(1);
}

async function scrollBeforeAppend(page, port, frames) {
  await page.setViewportSize({ width: 420, height: port === 'document' ? 100 : 160 });
  await frames(page);
  const initial = await portGeometry(page, port);
  await goTo(page, port, initial.railStart + 750);
  await frames(page);
  const before = await portGeometry(page, port);
  expect(before.edges, 'the reader starts short of the old band').toBe(0);
  const positions = await page.evaluate(({ port, start }) => {
    const scroller = port === 'document' ? document.scrollingElement : document.querySelector('[data-testid=list]');
    const list = document.querySelector('[data-testid=list]');
    const rail = list.querySelector('[data-k=window-rail]');
    scroller.scrollTop = start + 900;
    const old = [scroller.scrollTop, rail.offsetHeight];
    document.querySelector('[data-testid=append]').click();
    return [old, [scroller.scrollTop, rail.offsetHeight]];
  }, { port, start: initial.railStart });
  await frames(page);
  const after = await portGeometry(page, port);
  console.info('WINDOW_SCROLL_APPEND=' + JSON.stringify({ port, before, positions, after }));
  expect(positions[0], 'the movement lands against the old rail').toEqual([initial.railStart + 900, 1000]);
  expect(positions[1], 'the append presents a longer rail in the same task').toEqual([initial.railStart + 900, 1100]);
  expect(after.rail, 'the appended page measures much taller').toBeGreaterThan(1400);
  expect(after.edges, 'travel on the old rail does not report the appended page').toBe(0);
  await goTo(page, port, endOfRail(after));
  await frames(page);
  expect((await portGeometry(page, port)).edges, 'new travel reports the appended page').toBe(1);
}

async function refusalAttempts(page) {
  await page.getByTestId('list').evaluate(list => {
    window.endAttempts = [];
    let invoke = list._eventRun;
    Object.defineProperty(list, '_eventRun', {
      get: () => event => {
        const result = invoke(event);
        window.endAttempts.push(result);
        return result;
      },
      set: run => { invoke = run; },
    });
  });
}
async function retryNextGesture(page, port, frames) {
  await page.setViewportSize({ width: 420, height: port === 'document' ? 100 : 160 });
  await frames(page);
  const initial = await portGeometry(page, port);
  expect(initial.rail, 'the tall row is still at its estimate').toBe(1100);
  const sample = () => portGeometry(page, port);
  await refusalAttempts(page);
  await goTo(page, port, initial.railStart + 750, true);
  await frames(page);
  await page.evaluate(() => { window.holdScrollEnd = true; });
  await goTo(page, port, initial.railStart + 950);
  await frames(page);
  await page.evaluate(() => window.releaseRowMeasurements());
  await frames(page);
  const refused = await sample();
  const attempts = await page.evaluate(() => window.endAttempts);
  console.info('WINDOW_REFUSED_CROSSING=' + JSON.stringify({ port, initial, refused, attempts }));
  expect(refused.edges).toBe(0);
  expect(attempts, 'the first gesture genuinely refuses the report').toContain('CommitRefused');
  expect(refused.rail, 'measurement grows the rail beyond the saved crossing').toBeGreaterThan(1500);
  await page.getByTestId('list').evaluate((list, port) => {
    window.holdScrollEnd = false;
    (port === 'document' ? document : list).dispatchEvent(new Event('scrollend'));
    window.holdScrollEnd = true;
  }, port);
  await goTo(page, port, refused.offset - 25);
  await frames(page);
  await page.getByTestId('enable').evaluate(button => button.click());
  await frames(page);
  const enabled = await sample();
  expect(refused.tail?.top, 'the measured tail is far beyond the refused gesture').toBeGreaterThan(300);
  console.info('WINDOW_NEW_GESTURE=' + JSON.stringify({ port, initial, refused, enabled, attempts }));
  expect(enabled.offset, 'the second gesture retreats').toBe(refused.offset - 25);
  expect(enabled.edges, 'enabling after retreat does not revive the previous crossing').toBe(0);
  await goTo(page, port, endOfRail(enabled));
  await frames(page);
  expect((await sample()).edges, 'the current rail can still report after a new approach').toBe(1);
}

async function prependAtEnd(page, port, frames) {
  if (port === 'document') await page.setViewportSize({ width: 420, height: 100 });
  await frames(page);
  expect((await portGeometry(page, port)).edges, 'a prepend check starts outside the end').toBe(0);
  for (let i = 0; i < 2; i++) {
    await goTo(page, port, 1e9);
    await frames(page);
  }
  const before = await portGeometry(page, port);
  expect(before.leading?.key).toBe('row-9');
  expect(before.edges, 'the first approach reports once before prepending').toBe(1);
  await page.getByTestId('prepend').evaluate(button => button.click());
  await frames(page);
  const after = await portGeometry(page, port);
  const tail = after.tail;
  expect(tail, 'the same tail stays in the same place after prepending').toEqual(before.tail);
  console.info('WINDOW_PREPEND_END=' + JSON.stringify({ port, before, after }));
  expect(after.edges, 'growth around the retained tail in the band rearms it').toBe(2);
}

async function jumpToEnd(page, port, frames, kind, observe = false) {
  await prepare(page, port, 24);
  if (kind === 'held append') {
    await page.evaluate(() => { window.holdScrollEnd = true; });
    await goTo(page, port, 1);
  }
  await frames(page);
  expect((await portGeometry(page, port)).edges, 'the app has not reported before its scroll').toBe(0);
  if (kind === 'fragment') {
    await page.evaluate(() => { location.hash = 'row-23'; });
  } else {
    const landed = await page.evaluate(port => {
      document.querySelector('[data-testid=append]').click();
      const target = port === 'document' ? document.scrollingElement : document.querySelector('[data-testid=list]');
      target.scrollTop = target.scrollHeight;
      return { actual: target.scrollTop, end: target.scrollHeight - target.clientHeight };
    }, port);
    expect(landed.actual, 'the accepted append can be scrolled before the next frame').toBe(landed.end);
  }
  await frames(page);
  const view = await portGeometry(page, port);
  console.info('WINDOW_JUMP_END=' + JSON.stringify({ port, kind, view }));
  if (observe) expect(await page.evaluate(() => window.sampledAppend), 'the scroll samples the appended rail before paint').toBe(true);
  if (kind === 'fragment') expect(view.leading?.key).toBe('row-23');
  expect(view.edges, 'an end landing reports the visible end').toBe(1);
}

async function widthApproach(page, port, frames, kind = 'direct') {
  await prepare(page, port, 24);
  await frames(page);
  await page.evaluate(() => { window.holdScrollEnd = true; });
  await goTo(page, port, kind === 'not-fit' ? 1200 : 1);
  await frames(page);
  const before = await portGeometry(page, port);
  if (kind === 'not-fit') expect(before.offset - before.railStart + before.height,
    'the viewport exceeds the reset estimate').toBeGreaterThan(24 * 64);
  const list = page.getByTestId('list');
  const width = await list.evaluate(list => {
    const width = list.clientWidth;
    list.style.width = (width - 15) + 'px';
    return width;
  });
  await frames(page);
  const resized = await portGeometry(page, port);
  expect(await list.evaluate(list => list.clientWidth)).toBe(width - 15);
  if (kind !== 'not-fit') expect(resized.offset, 'the width reset keeps the platform offset').toBe(before.offset);
  expect(resized.edges, 'width alone does not report the end').toBe(0);
  const distance = endOfRail(resized) - resized.offset;
  if (kind === 'direct') await goTo(page, port, endOfRail(resized));
  else if (kind === 'not-fit') await scrollSteps(page, port, distance);
  else {
    expect(distance, 'the wheel begins outside the margin').toBeGreaterThan(resized.height);
    await page.mouse.move(port === 'document' ? 410 : 150, 220);
    await pulseWheel(page, port, distance, 115);
  }
  await frames(page);
  const after = await portGeometry(page, port);
  console.info('WINDOW_WIDTH_END=' + JSON.stringify({ port, kind, before, resized, after }));
  expect(after.offset, 'physical travel follows the width reset').toBeGreaterThan(resized.offset);
  if (kind === 'stepped') expect(after.rail, 'measurements change the rail during the stepped approach').not.toBe(resized.rail);
  expect(after.edges, 'travel after the width reset reports once').toBe(1);
}

async function refusedApproach(page, port, frames, ordinary) {
  const distance = 3 * portHeight;
  await prepare(page, port, 24);
  await frames(page);
  await beforeApproach(page, port, frames, ordinary, distance, true);
  await refusalAttempts(page);
  await page.evaluate(() => { window.holdScrollEnd = true; });
  await scrollSteps(page, port, distance, true);
  await frames(page);
  const before = await portGeometry(page, port);
  const attempts = await page.evaluate(() => window.endAttempts);
  expect(before.edges).toBe(0);
  expect(attempts.length, 'the first gesture attempts a real report').toBeGreaterThan(0);
  expect([...new Set(attempts)]).toEqual(['CommitRefused']);
  await page.getByTestId('enable').evaluate(button => button.click());
  await frames(page);
  const enabled = await portGeometry(page, port);
  console.info('WINDOW_RETRY_END=' + JSON.stringify({ port, attempts, before, enabled }));
  expect(enabled.offset, 'enabling preserves the platform offset').toBe(before.offset);
  expect(enabled.edges, 'handler enable retries without another scroll').toBe(1);
  await goTo(page, port, enabled.offset + 30);
  await frames(page);
  expect((await portGeometry(page, port)).edges, 'acceptance spends the retried approach').toBe(1);
}

function observeMixedPlacement() {
  const Native = ResizeObserver;
  window.placement = [];
  window.ResizeObserver = class extends Native {
    constructor(callback) {
      super((entries, observer) => {
        const first = entries.find(entry => entry.target.firstElementChild?.dataset.testid === 'row-0' &&
          entry.contentRect.height === 144)?.target;
        if (!first) return callback(entries, observer);
        const rail = first.parentElement, following = first.nextElementSibling;
        const before = [rail.style.height, following.style.top];
        callback(entries, observer);
        window.placement.push([before, [rail.style.height, following.style.top]]);
      });
    }
  };
}

async function mixedPlacement(page, frames, ordinary = false) {
  await prepare(page, 'element');
  await frames(page);
  expect(await page.getByTestId('proven').locator('[data-k=window-rail]').count()).toBe(1);
  const nextTop = () => page.getByTestId('row-1').evaluate(node =>
    node.getBoundingClientRect().top - node.closest('[data-testid=list]').getBoundingClientRect().top);
  const priorTop = await nextTop();
  await page.addStyleTag({ content: '[data-testid=row-0]{height:144px !important}' });
  await frames(page);
  expect(await nextTop()).toBe(priorTop + 80);
  if (ordinary) return;
  const [before, during] = (await page.evaluate(() => window.placement))[0];
  expect(before[1]).toBe('64px');
  expect(during[1], 'observer delivery places the next row').toBe('144px');
  expect(during[0], 'observer delivery keeps the previous rail extent').toBe(before[0]);
  const after = await page.getByTestId('list').locator('[data-k=window-rail]').evaluate(node => node.style.height);
  expect(parseFloat(after)).toBe(parseFloat(before[0]) + 80);
}

export function registerMeasuredCases({ withPage, frames, seed, changeDocument, engine, replyUrl }) {
  test('the leading band expands only during sustained scrolling', () =>
    withPage('element', 'release', async page => {
      await page.getByTestId('fill-84').click();
      await frames(page);
      const bands = await page.getByTestId('list').evaluate(list => {
        const scroll = new Event('scroll');
        function move(top) {
          list.scrollTop = top;
          list.dispatchEvent(scroll);
          const rows = list.querySelectorAll('[data-testid^=row-]');
          return [rows[0].dataset.testid, rows[rows.length - 1].dataset.testid];
        }
        return [move(192), move(384), move(192)];
      });
      expect(bands).toEqual([['row-1', 'row-8'], ['row-3', 'row-12'], ['row-0', 'row-7']]);
    }));

  const heldMeasurements = [pauseRowMeasurements, holdScrollEnd];
  // A first paint can measure the tall row before the refused crossing begins.
  const heldTail = [...heldMeasurements, () => { window.holdRowMeasurements = 'row-20'; }];
  function sequence(port, mode, scenario, change = html => html, suffix = '', settlesInside = false) {
    const short = ['S1', 'S2', 'S3', 'S6', 'S7', 'S8', 'return'].includes(scenario);
    const fixture = settlesInside ? '-edge-short-settled' : short ? '-edge-short-page' : '-edge-long-page';
    const name = '-' + scenario + suffix;
    changeDocument(port + '-' + mode + fixture, name, html => change(holdGrowingBand(html)));
    return withPage(port, mode, page => edgeSequence(page, port, frames, scenario, settlesInside), fixture + name, heldMeasurements);
  }
  for (const mode of ['release', 'development']) for (const port of ['element', 'document']) {
    test(`scroll before append ${port} ${mode}`, () =>
      withPage(port, mode, page => scrollBeforeAppend(page, port, frames), '-scroll-before-append'));
    test(`retry next gesture ${port} ${mode}`, () =>
      withPage(port, mode, page => retryNextGesture(page, port, frames), '-retry-next-gesture', heldTail));
    for (const kind of ['stepped', 'not-fit']) test(`width ${kind} crossing ${port} ${mode}`, () =>
      withPage(port, mode, page => widthApproach(page, port, frames, kind), '-approach-tall', holdScrollEnd));
  }
  for (const mode of ['release', 'development']) for (const port of ['element', 'document']) {
    for (const scenario of ['S1', 'S2', 'S3', 'S4', 'S5', 'S6', 'S7', 'S8', 'S9', 'S10', 'S11', 'return']) {
      if ((scenario === 'S8' && port !== 'document') || (scenario === 'S11' && port !== 'element')) continue;
      test(scenario === 'return' ? `${port} ${mode} a return to the measured end within one gesture` :
        `edge sequence ${scenario} on ${port} in ${mode}`, () => sequence(port, mode, scenario));
    }
  }
  for (const mode of ['release', 'development']) for (const port of ['element', 'document']) {
    for (const scenario of ['S1', 'S2', 'S3']) test(`edge sequence ${scenario} with a measured short page inside the band on ${port} in ${mode}`, () =>
      sequence(port, mode, scenario, undefined, '-settled', true));
  }
  for (const mode of ['release', 'development']) {
    for (const resize of [true, false]) test(`${mode} short stop ${resize ? 'stays short after a height change' : 'expires its approach'}`, () => {
      growingBandDocument(changeDocument, mode, '-held-band');
      return withPage('element', mode, page => shortStop(page, frames, engine, resize),
        '-growing-edge-held-band', heldMeasurements);
    });
    test(`${mode} short stop expires with an unmeasured tail`, () => {
      growingBandDocument(changeDocument, mode, '-held-band');
      return withPage('element', mode, page => shortUnmeasuredStop(page, frames, engine),
        '-growing-edge-held-band', heldMeasurements);
    });
    for (const port of ['element', 'document']) test(`${port} ${mode} an explicit offset can report the measured end`, () => {
      growingBandDocument(changeDocument, mode, '-held-band', undefined, port);
      return withPage(port, mode, page => explicitOffset(page, port, frames, engine),
        '-growing-edge-held-band', heldMeasurements);
    });
    test(`${mode} growing rail rejects short travel`, () =>
      withPage('element', mode, page => growingEdge(page, 'element', frames, engine, { short: true }), '-growing-edge'));
    for (const port of ['element', 'document']) test(`${port} ${mode} growing rail reports the first approach after held measurements`, () => {
      changeDocument(port + '-' + mode + '-growing-edge', '-probe', html => once(html,
        'const windowLists=new WeakMap();',
        'const windowLists=new WeakMap();window.readWindowState=list=>windowLists.get(list);'));
      return withPage(port, mode, page => growingEdge(page, port, frames, engine, { held: true }), '-growing-edge-probe', heldMeasurements);
    });
    if (engine === 'chromium') test(`${mode} growing rail reports the first approach with native timing`, () =>
      withPage('element', mode, page => growingEdge(page, 'element', frames, engine), '-growing-edge'));
    for (const selection of travelSelections) {
      const ordinary = selection.endsWith('-ordinary');
      test(`${mode} ${ordinary ? 'ordinary list' : 'measured window'} reports after actual travel`, () =>
        withPage('element', mode, page => correctionTravel(page, frames, ordinary, false, engine === 'chromium' ? undefined : 50), selection));
      if (engine === 'chromium') test(`${mode} ${ordinary ? 'ordinary list' : 'measured window'} idle resize never reports the end`, () =>
        withPage('element', mode, page => correctionTravel(page, frames, ordinary, true), selection));
    }
    for (const input of ['pixel', 'press', 'focus']) test(`${mode} deep reset yields to ${input} input`, () =>
      withPage('element', mode, page => deepReset(page, 'element', frames, 'width', { input }), '-deep', pauseRowMeasurements));
    test(`${mode} deep reset can restore from offset zero`, () =>
      withPage('element', mode, page => deepReset(page, 'element', frames, 'width', { first: true }),
        '-deep-first', pauseRowMeasurements));
    test(`${mode} mixed window places rows before publishing the rail`, () =>
      withPage('element', mode, page => mixedPlacement(page, frames), '-deep-mixed', observeMixedPlacement));
    for (const port of ['element', 'document']) {
      test(`${port} ${mode} rearms when prepending at the end`, () =>
        withPage(port, mode, page => prependAtEnd(page, port, frames), '-anchor-travel'));
      test(`${port} ${mode} reports the end after task scroll`, () =>
        withPage(port, mode, page => jumpToEnd(page, port, frames, 'task scroll'), '-approach-tall'));
      test(`${port} ${mode} retries a refused measured edge`, () =>
        withPage(port, mode, page => refusedApproach(page, port, frames, false), '-approach-retry', holdScrollEnd));
      test(`${port} ${mode} measured window approaches after append within a gesture`, () =>
        withPage(port, mode, page => wheelApproach(page, port, frames, engine, { approaches: 1, change: 'append' }),
          '-approach-tall', holdScrollEnd));
      test(`${port} ${mode} samples the accepted rail before mounting during a held gesture`, () =>
        withPage(port, mode, page => jumpToEnd(page, port, frames, 'held append'), '-approach-tall', holdScrollEnd));
      test(`${port} ${mode} measured window approaches after width reset within a gesture`, () =>
        withPage(port, mode, page => widthApproach(page, port, frames), '-approach-tall', holdScrollEnd));
    }
    test(`${mode} ordinary list rearms when prepending at the end`, () =>
      withPage('element', mode, page => prependAtEnd(page, 'element', frames), '-anchor-travel-ordinary'));
    if (engine === 'chromium') {
      for (const ordinary of [false, true]) {
        const fixture = ordinary ? '-approach-ordinary' : '-approach-tall';
        const name = ordinary ? 'ordinary list' : 'measured window';
        for (const change of ordinary ? ['append', 'width', 'font'] : ['font'])
          test(`${mode} ${name} approaches after ${change} within a gesture`, () =>
            withPage('element', mode, page => wheelApproach(page, 'element', frames, engine, { ordinary, approaches: 1, change }),
              fixture, holdScrollEnd));
        for (const kind of ordinary ? ['fragment', 'task scroll'] : ['fragment'])
          test(`${mode} ${name} reports the end after ${kind}`, () =>
            withPage('element', mode, page => jumpToEnd(page, 'element', frames, kind), fixture));
        if (ordinary) test(`${mode} ${name} retries a refused edge`, () =>
          withPage('element', mode, page => refusedApproach(page, 'element', frames, true),
            '-approach-retry-ordinary', holdScrollEnd));
      }
    }
    test(`${mode} ordinary list keeps its geometry after width, font and input`, async () => {
      for (const input of [undefined, 'pixel', 'press', 'focus']) await withPage('element', mode,
        page => deepReset(page, 'element', frames, 'width', { input, ordinary: true }), '-deep-ordinary', pauseRowMeasurements);
      await withPage('element', mode, page => deepReset(page, 'element', frames, 'font', { ordinary: true }), '-deep-ordinary');
      await withPage('element', mode, page => deepReset(page, 'element', frames, 'width', { first: true, ordinary: true }),
        '-deep-first-ordinary', pauseRowMeasurements);
      await withPage('element', mode, page => mixedPlacement(page, frames, true), '-deep-mixed-ordinary');
    });
  }
  const neverReport = html => once(html, 'if(within&&armed){armed=false;', 'if(false){armed=false;');
  const alwaysReport = html => once(html, 'if(within&&armed){armed=false;', 'if(true){armed=false;');
  registerRearmCases({ withPage, frames, portGeometry, goTo, changeDocument, failure, holdScrollEnd, neverReport, alwaysReport, replyUrl });
  const snapshot = 'if(d&&s.total&&node._edgeQueue)';
  const oldSnapshot = html => once(html, snapshot, snapshot.replace('&&node', '&&s.rows===s.next&&node'));
  for (const [name, fixture, run, old, oldReading, silentReading, repeatedReading] of [
    ['scroll before append', '-scroll-before-append', page => scrollBeforeAppend(page, 'element', frames),
      html => once(html, 'state.a=null;state.y=port.scrollTop;', 'state.a=null;'),
      'travel on the old rail does not report the appended page[\\s\\S]+Received: 1\\b', 'new travel reports the appended page', 'the reader starts short'],
    ['new gesture', '-retry-next-gesture', page => retryNextGesture(page, 'element', frames),
      html => once(html, 'let a=s.scrolling&&s.a', 'let a=s.a'),
      'enabling after retreat does not revive the previous crossing[\\s\\S]+Received: 1\\b', 'the first gesture genuinely refuses', 'Expected: 0'],
    ...['task scroll', 'held append'].map(kind => [kind, '-approach-tall',
      page => jumpToEnd(page, 'element', frames, kind, true), oldSnapshot,
      'the scroll samples the appended rail before paint[\\s\\S]+Received: false\\b',
      'an end landing reports the visible end', 'the app has not reported before its scroll']),
    ['retry', '-approach-retry', page => refusedApproach(page, 'element', frames, false),
      html => once(html, 'if(positions.length){state.a=null;state.y=port.scrollTop;}', 'state.a=null;'),
      'handler enable retries without another scroll[\\s\\S]+Received: 0\\b',
      'the first gesture attempts a real report', 'handler enable retries without another scroll|acceptance spends the retried approach'],
    ['width reset', '-approach-tall', page => widthApproach(page, 'element', frames),
      html => once(html, 'const n=next.length*pitch;if(node._edgeQueue&&actual+state.height<=n)state.publish(n,true);', ''),
      'travel after the width reset reports once[\\s\\S]+Received: 0\\b',
      'travel after the width reset reports once', 'width alone does not report the end'],
  ]) test(`the ${name} acceptance refuses the old, silent and unconditional reports`, async () => {
    const observe = old === oldSnapshot;
    const probe = html => observe ? once(html, 'onScroll(event);',
      'if(d&&s.rows!==s.next)window.sampledAppend=s.a?.n===s.total;onScroll(event);') : html;
    for (const [control, change, reading] of [
      ...(observe ? [['current', html => html]] : []),
      ['old', old, oldReading], ['silent', neverReport, silentReading], ['unconditional', alwaysReport, repeatedReading],
    ]) {
      const suffix = '-' + control + '-' + name.replaceAll(' ', '-');
      changeDocument('element-release' + fixture, suffix, html => change(probe(html)));
      const result = withPage('element', 'release', run, fixture + suffix, name === 'new gesture' ? heldTail : heldMeasurements);
      if (reading) expect(await failure(result)).toMatch(new RegExp(reading));
      else await result;
    }
  });
  const keepHeight = 'if(state.a.h!==height)state.a=null;';
  const bandStart = 'a.n>a.o+h+m&&';
  const minimum = 'a.o=Math.min(a.o,a.x+=d);';
  for (const [port, scenario, name, change, reading] of [
    ...['S2', 'S3', 'S7'].map(scenario =>
      ['element', scenario, 'start inside the band', html => once(html, bandStart, ''), 2]),
    ['element', 'S6', 'Back counts as travel', html => once(html, 'state.arm=false;', 'state.arm=true;'), 2],
    ['document', 'S8', 'relayout counts as travel',
      html => once(html, keepHeight, keepHeight + 'else state.a.x=actual;'), 2],
    ...['S9', 'S10'].map(scenario => ['element', scenario, 'spent approach',
      html => once(html, snapshot, snapshot.replace('if(', 'if((s.a||!s.scrolling)&&')), scenario === 'S9' ? null : 1]),
    ['element', 'S11', 'height revival', html => once(html, keepHeight, ''), 2],
    ['element', 'return', 'gesture origin', html => once(html, minimum, 'a.x+=d;'), 1],
  ]) test(`seed ${name} fails ${scenario} on ${port}`, async () => {
    const message = scenario === 'S9' ? 'S9 records the retreat before the band changes' : scenario + ' settled report count';
    expect(await failure(sequence(port, 'release', scenario, change, '-seed')))
      .toMatch(new RegExp(message + '[\\s\\S]+Received: ' + reading + '\\b'));
    expect(await failure(sequence(port, 'release', scenario, neverReport, '-never')))
      .toMatch(/the first measured approach reports the end[\s\S]+Received: 0\b/);
  });
  test('ignoring the final explicit write fails the measured end acceptance', async () => {
    const run = (name, change) => {
      growingBandDocument(changeDocument, 'release', name, change);
      return withPage('element', 'release', page => explicitOffset(page, 'element', frames, engine),
        '-growing-edge' + name, heldMeasurements);
    };
    const taken = /an explicit offset can report the measured end[\s\S]+Received: 0\b/;
    expect(await failure(run('-ignored-explicit-offset', html =>
      once(html, snapshot, snapshot.replace('if(', 'if(!globalThis.explicitFinalOffset&&'))))).toMatch(taken);
    expect(await failure(run('-no-explicit-report', neverReport))).toMatch(taken);
  });
  test('discarding the approach before publication fails the growing rail acceptance', async () => {
    const run = (name, change = html => html) => {
      // Exercise a queued frame even when a large scroll could publish immediately.
      changeDocument('element-release-growing-edge', name, html => change(once(html, 'onScroll(event);', 'queue();')));
      return withPage('element', 'release', page => growingEdge(page, 'element', frames, engine, { held: true }),
        '-growing-edge' + name, heldMeasurements);
    };
    const missed = /the first approach reports one end[\s\S]+Received: 0\b/;
    await run('-queued');
    expect(await failure(run('-clear', html => once(html, 'within||near&&(w.frame||!b)||w.scrolling', 'within||w.scrolling')))).toMatch(missed);
    expect(await failure(run('-never', neverReport))).toMatch(missed);
  });
  test('judging any pending approach by the new height fails the short stop acceptance', async () => {
    growingBandDocument(changeDocument, 'release', '-late-height', html => once(once(once(html,
      'within||near&&(w.frame||!b)||w.scrolling', 'within||w.frame||w.scrolling'),
      'a?.h===h&&', 'a&&'), keepHeight, ''));
    expect(await failure(withPage('element', 'release',
      page => shortStop(page, frames, engine, true), '-growing-edge-late-height', heldMeasurements)))
      .toMatch(/a height change cannot report a short stop[\s\S]+Received: 1\b/);
  });
  test('waiting for measurement before expiration fails the short stop acceptance', async () => {
    growingBandDocument(changeDocument, 'release', '-pending-tail', html => once(html,
      'const b=w.measured?.(last)===false?0:',
      'if(w.measured?.(last)===false)return;const b='));
    expect(await failure(withPage('element', 'release',
      page => shortUnmeasuredStop(page, frames, engine), '-growing-edge-pending-tail', heldMeasurements)))
      .toMatch(/short travel expires even while the tail is unmeasured[\s\S]+Received: true\b/);
  });
  for (const selection of deepSelections) {
    const reader = selection === '-deep' ? '' : ' without an edge reader';
    for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
      for (const kind of ['width', 'font']) {
        test(`${port} ${mode} deep reset after ${kind}${reader}`, async () => {
          await withPage(port, mode, page => deepReset(page, port, frames, kind), selection,
            kind === 'width' ? pauseRowMeasurements : undefined);
          if (kind === 'width') await withPage(port, mode,
          page => deepReset(page, port, frames, kind, { native: true }), selection);
        });
      }
      test(`${port} ${mode} deep reset yields to the person's wheel${reader}`, () =>
        withPage(port, mode, page => deepReset(page, port, frames, 'width', { input: 'wheel' }), selection, pauseRowMeasurements));
      test(`${port} ${mode} deep reset clamps to the new row height${reader}`, () =>
        withPage(port, mode, page => deepReset(page, port, frames, 'width', { shorter: true }), selection, pauseRowMeasurements));
    }
    for (const port of ['document', 'element']) test(`${port} deep reset work is bounded per band pass${reader}`, async () => {
      for (const size of [8, 64, 4096]) await withPage(port, 'development',
        page => deepReset(page, port, frames, 'width', { size }), selection, pauseRowMeasurements);
    });
  }
  test('carrying the full offset through a reset fails the deep row acceptance', async () => {
    const clamp = 'Math.min(depth,Math.max(0,(h??pitch)-1))';
    seed('element', 'release', 'unclamped-reset', clamp, 'depth', '-deep-no-edge');
    expect(await failure(withPage('element', 'release', page => deepReset(page, 'element', frames, 'width'),
      '-unclamped-reset', pauseRowMeasurements))).toMatch('the reset keeps the deep row');
  });
  test('restoring the deep offset over a wheel fails the input acceptance', async () => {
    const cancel = 'anchor.y!==y';
    seed('element', 'release', 'restored-over-wheel', cancel, 'false', '-deep-no-edge');
    expect(await failure(withPage('element', 'release', page => deepReset(page, 'element', frames, 'width', { input: 'wheel' }),
      '-restored-over-wheel', pauseRowMeasurements))).toMatch(/the reset yields to the real wheel|remeasurement keeps the input offset/);
  });
  for (const [input, anchor, replacement, refusal] of [
    ['pixel', 'anchor.y!==y', 'Math.abs(anchor.y-y)>1', 'the reset yields to the real wheel'],
    ['press', '()=>{anchor=undefined;state.pressed=true;}', '()=>{state.pressed=true;}', 'remeasurement keeps the input offset'],
    ['focus', "node.addEventListener('focusin',()=>{anchor=undefined;},{signal});", '', 'remeasurement keeps the input offset'],
  ]) test(`restoring the old depth over ${input} input fails the reset acceptance`, async () => {
    seed('element', 'release', 'old-depth-' + input, anchor, replacement, '-deep-no-edge');
    expect(await failure(withPage('element', 'release', page => deepReset(page, 'element', frames, 'width', { input }),
      '-old-depth-' + input, pauseRowMeasurements))).toMatch(refusal);
  });
  test('a retained row walk fails the reset work bound', async () => {
    const check = 'node.windowRowWork.resetChecks=(node.windowRowWork.resetChecks??0)+1;';
    seed('element', 'development', 'reset-row-walk', check, check + 'for(const row of rows)' + check, '-deep');
    expect(await failure(withPage('element', 'development', page => deepReset(page, 'element', frames, 'width', { size: 8 }),
      '-reset-row-walk', pauseRowMeasurements))).toContain('at most one reset check per band pass');
  });
  if (engine === 'chromium') test('programmatic travel fails the end acceptance', async () => {
    seed('element', 'release', 'count-correction-as-travel', 'state.y=port.scrollTop;if(anchor)anchor.y=state.y;', 'if(anchor)anchor.y=port.scrollTop;', '-anchor-travel');
    await withPage('element', 'release', page => correctionTravel(page, frames, false, false, undefined, true),
      '-anchor-travel', holdScrollEnd);
    expect(await failure(withPage('element', 'release', page => correctionTravel(page, frames, false, false, undefined, true),
      '-count-correction-as-travel', holdScrollEnd))).toMatch(/an anchor correction cannot report the end[\s\S]+Received: 1\b/);
  });
  if (engine === 'chromium') test('an idle scroll correction cannot start an end approach', async () => {
    seed('element', 'release', 'idle-approach', 'state.y=port.scrollTop;if(anchor)anchor.y=state.y;', 'if(anchor)anchor.y=port.scrollTop;', '-anchor-travel');
    expect(await failure(withPage('element', 'release', page => correctionTravel(page, frames, false, true),
      '-idle-approach'))).toMatch(/an anchor correction cannot report the end[\s\S]+Received: 1\b/);
  });
  test('publishing extent in resize delivery fails the mixed-window acceptance', async () => {
    seed('element', 'release', 'mixed-reconcile', 'if(placing){if(changed)for', 'if(placing&&!state.publish){if(changed)for', '-deep-mixed');
    expect(await failure(withPage('element', 'release', page => mixedPlacement(page, frames),
      '-mixed-reconcile', observeMixedPlacement))).toMatch('observer delivery keeps the previous rail extent');
  });
  test('discarding the anchor at zero fails the reset acceptance', async () => {
    seed('element', 'release', 'discard-zero', 'anchor.k!==key||anchor.y!==y', '!y||anchor.k!==key||anchor.y!==y', '-deep-first');
    expect(await failure(withPage('element', 'release', page => deepReset(page, 'element', frames, 'width', { first: true }),
      '-discard-zero', pauseRowMeasurements))).toMatch('the measurement reset preserves the offset');
  });
  for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
    test(`${port} ${mode} reports the approached tall edge`, () =>
      withPage(port, mode, page => wheelApproach(page, port, frames, engine), '-approach-tall', holdScrollEnd));
    test(`${port} ${mode} a short window does not report early`, () =>
      withPage(port, mode, page => wheelApproach(page, port, frames, engine, { short: true }), '-approach-short', holdScrollEnd));
  }
  if (engine !== 'chromium') test('element development a late wheel event stays one gesture', () =>
    withPage('element', 'development', page => wheelApproach(page, 'element', frames, engine, { approaches: 1, pause: 400 }),
      '-approach-tall', holdScrollEnd));
  for (const mode of ['release', 'development']) test(`${mode} ordinary list reports one edge per wheel approach`, () =>
    withPage('element', mode, page => wheelApproach(page, 'element', frames, engine, { ordinary: true }), '-approach-ordinary', holdScrollEnd));
  for (const mode of ['release', 'development']) for (const retire of [false, true]) {
    test(`${mode} measured approach waits for its real tail through ${retire ? 'retirement' : 'replacement'}`, () =>
      withPage('element', mode, page => unreadyTail(page, frames, engine, retire), '-approach-tall', heldMeasurements));
  }
  test('a guessed tail fails the measured edge acceptance', async () => {
    seed('element', 'release', 'guessed-tail', 'const b=w.measured?.(last)===false?0:', 'const b=', '-approach-tall');
    expect(await failure(withPage('element', 'release', page => unreadyTail(page, frames, engine, false),
      '-guessed-tail', heldMeasurements))).toContain('an unmeasured real tail cannot report the approach');
  });
  for (const port of ['document', 'element']) test(`${port} measured end observation work is bounded per band pass`, async () => {
    for (const size of [8, 64, 4096]) await withPage(port, 'development',
      page => approachWork(page, port, frames, size), '-approach-short');
  });
  for (const [name, anchor, replacement, actual] of [
    ['no snapshot fallback', '||near&&w.total>near', '', 0],
    ['live extent only', 'a.n<=a.x+h+m', 'state.total<=a.x+h+m', 0],
    ['arm twice', 'if(within&&armed){armed=false;', 'if(within&&armed){armed=!n._seedArmed;n._seedArmed=true;', 2],
  ]) test(`${name} fails the measured edge acceptance`, async () => {
    seed('element', 'release', name, anchor, replacement, '-approach-tall');
    const run = name => withPage('element', 'release',
      page => wheelApproach(page, 'element', frames, engine, { approaches: 1 }), name, holdScrollEnd);
    expect(await failure(run('-' + name))).toMatch(new RegExp(`one wheel reports the approached edge[\\s\\S]+Received: ${actual}\\b`));
    if (actual === 0) {
      changeDocument('element-release-approach-tall', '-never', neverReport);
      expect(await failure(run('-approach-tall-never'))).toMatch(/one wheel reports the approached edge[\s\S]+Received: 0\b/);
    }
  });
  test('a retained row walk fails the end scroll sample work bound', async () => {
    const anchor = 'node.windowRowWork.endMoves++;';
    seed('element', 'development', 'end-scroll-walk', anchor, anchor + 'for(const row of state.rows)' + anchor, '-approach-short');
    expect(await failure(withPage('element', 'development', page => approachWork(page, 'element', frames, 64),
      '-end-scroll-walk'))).toContain('at most one end sample per delivered scroll event');
  });
  test('a retained row walk fails the end observation work bound', async () => {
    const anchor = 'windowWork.endObservations=(windowWork.endObservations??0)+1;';
    seed('element', 'development', 'end-row-walk', anchor, anchor + 'for(const row of rows)' + anchor, '-approach-short');
    expect(await failure(withPage('element', 'development', page => approachWork(page, 'element', frames, 64),
      '-end-row-walk'))).toContain('at most one end observation per band pass');
  });
}
