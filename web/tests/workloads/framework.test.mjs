import {expect, test} from 'bun:test';
import {full, suite} from './browser.mjs';
import './inbox.mjs';
import './pressure-cases.mjs';

test('typing torture preserves composition, selection, suggestions and a large document', async () => {
  await suite.run('editor', async page => {
    const {call, evaluate} = page;
    await evaluate("node('editor').focus()");
    const prefix = 'An editable paragraph with punctuation.\n'.repeat(full ? 2500 : 250);
    const insert = text => call('Input.insertText', {text});
    await insert(prefix);
    await page.frame();
    const initialPaste = await evaluate('report(true)');
    await evaluate(`{
      const preview = node('preview').firstChild;
      function anchor(text) {
        const range = document.createRange(), start = text.length - 1;
        range.setStart(text, start);
        range.setEnd(text, start + 1);
        return range;
      }
      globalThis.endOfPreview = anchor(preview);
      const seed = preview.cloneNode();
      globalThis.replaced = anchor(seed);
      seed.data = seed.data + '!';
    }`);
    expect(await evaluate("String(replaced)")).toBe('');
    const burst = 'Quick edits 👋🏽 ';
    for (const symbol of burst) await insert(symbol);
    for (const text of ['と', 'とう', 'とうきょう']) {
      await call('Input.imeSetComposition', {text, selectionStart: text.length, selectionEnd: text.length});
      expect(await evaluate("node('editor').value.endsWith(" + JSON.stringify(text) + ")")).toBe(true);
    }
    await insert('東京');
    const value = prefix + burst + '東京';
    expect(await evaluate("text('suggestion')")).toBe('東京');
    await evaluate("node('editor').setSelectionRange(3, 11)");
    await insert('revised');
    const edited = value.slice(0, 3) + 'revised' + value.slice(11);
    expect(await evaluate("node('editor').value")).toBe(edited);
    expect(await evaluate("text('preview')")).toBe(edited + ' …');
    expect(await evaluate("String(endOfPreview)")).toBe('…');
    expect(await evaluate("[document.activeElement === node('editor'), node('editor').selectionStart, node('editor').selectionEnd]"))
      .toEqual([true, 10, 10]);
    expect(await evaluate("getComputedStyle(node('preview')).fontWeight")).toBe('700');
    return {characters: edited.length, initialPaste};
  });
}, 30000);

test('filtered suggestions retain duplicate keys without copying instance state', async () => {
  for (const rowCount of [8, 64]) {
    await suite.run('editor', async ({evaluate}) => {
      const result = await evaluate(`(() => {
        const field = node('editor'), copy = window.structuredClone;
        const rows = () => Array.from(document.querySelectorAll('[data-testid=suggestion]'));
        const edit = value => {
          field.value = value;
          field.dispatchEvent(new InputEvent('input', {bubbles:true}));
          return rows();
        };
        let copies = 0;
        window.structuredClone = (...args) => { copies++; return copy(...args); };
        try {
          field.focus();
          structuredClone({});
          const seed = copies;
          copies = 0;
          const first = edit('東京'), second = edit('a東京');
          const retained = second.length === first.length && first.every((n, i) =>
            n === second[i] && n.textContent === '東京');
          const keys = new Set(second.map(n => n.dataset.k)).size;
          const removed = !edit('a').length && first.every(n => !n.isConnected);
          const restored = edit('東京').length;
          return {seed, copies, keys, retained, removed, restored};
        } finally {
          window.structuredClone = copy;
        }
      })()`);
      expect(result).toEqual({seed:1, copies:0, keys:rowCount, retained:true, removed:true, restored:rowCount});
      return result;
    }, {rowCount});
  }
}, 30000);

test('spreadsheet recalculates a formula chain with 100 times as many retained cells', async () => {
  await suite.run('sheet', async ({evaluate, click}) => {
    const readings = [];
    for (const [id, size] of [['small', 1000], ['large', 100000]]) {
      await click(id);
      expect(await evaluate("text('size')")).toBe(String(size));
      await evaluate(`{
        globalThis.writes = 0;
        globalThis.observer = new MutationObserver(changes => writes += changes.length);
        observer.observe(node('window'), {subtree:true, childList:true, characterData:true, attributes:true});
        Object.assign(document.body.turnWork, {turns:0, derives:{}, bindings:0});
      }`);
      await click('edit');
      const amount = readings.length + 2;
      expect(await evaluate("text('summary')")).toBe([amount, 20 * amount, 2 * amount, 22 * amount, 5000 - 22 * amount].join(','));
      expect(await evaluate("node('window').children.length")).toBe(10);
      expect(await evaluate("text('cell-11')")).toBe('11');
      const counts = await evaluate(`(() => {
        observer.disconnect();
        const {turns, derives, bindings} = document.body.turnWork;
        return {turns, derives, bindings, writes};
      })()`);
      expect(counts.writes).toBe(0);
      expect(counts.turns).toBe(1);
      expect(Object.values(counts.derives)).toEqual([1, 1, 1, 1]);
      expect(counts.bindings).toBe(1);
      readings.push(counts);
    }
    expect(readings[1]).toEqual(readings[0]);
    return {counts: readings};
  }, {dev: true});
}, 30000);

async function checkDetailRows(evaluate) {
  expect(await evaluate(`(() => {
    const rows = Array.from(node('detail').children).slice(-32);
    const doors = nodes => nodes.filter(n => typeof n._door === 'function').length;
    return [rows.length, doors(rows), doors([...rows, node('close')])];
  })()`)).toEqual([32, 0, 1]);
}

test('Back restores a keyed opener without copying all its siblings', async () => {
  const transform = source => source.replace(
    '      button press=open testId="open"\n        text "Open"',
    '      scroll testId="master" height=120 width=480\n' +
    '        for i in range(64) key=i\n' +
    '          button press=open testId=`open-${i}` height=30 flex-shrink=0\n' +
    '            text `Open item ${i}`');
  await suite.run('routes', async ({evaluate, click, wait, frame}) => {
    const seed = await evaluate(`(() => {
      const pane = node('master'), rows = pane.children, from = Array.from;
      const dataset = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'dataset').get;
      globalThis.rowReads = 0;
      for (const button of rows) Object.defineProperty(button, 'dataset', {
        get() { rowReads++; return dataset.call(this); }
      });
      globalThis.rowCopies = 0;
      Array.from = function(items, ...args) {
        if (items === rows) rowCopies++;
        return from.call(this, items, ...args);
      };
      Array.from(rows, button => button.dataset.k);
      return [rowCopies, rowReads];
    })()`);
    expect(seed).toEqual([1, 64]);
    for (const id of ['open-0', 'open-63']) {
      await frame();
      await evaluate(`globalThis.openerNode=node('${id}');openerNode.scrollIntoView({block:'nearest'})`);
      const top = await evaluate("node('master').scrollTop");
      await click(id);
      await checkDetailRows(evaluate);
      const saved = await evaluate('navigation.entries().at(-2).getState().scroll.nodes.map(row=>row[2])');
      expect(saved).toEqual([top]);
      await evaluate(`{
        node('draft').focus();
        if (openerNode === node('open-63')) {
          const key = openerNode.dataset.k;
          const decoy = document.createElement('button');
          decoy.dataset.k = key;
          node('open-0').append(decoy);
          node('master').append(decoy.cloneNode());
        }
        rowCopies = rowReads = 0;
      }`);
      await click('close');
      await wait("location.pathname==='/'&&!node('detail')");
      expect(await evaluate('[document.activeElement===openerNode, rowCopies]')).toEqual([true, 0]);
      expect(await evaluate('rowReads')).toBeLessThanOrEqual(10);
    }
    return {seed};
  }, {transform});
}, 30000);

test('Back restores the opener pane before the next frame and honours intervening scroll input', async () => {
  const transform = source => source +
    '      scroll testId="pane" width=120 height=80\n' +
    '        text "Page" height=640 width=840 flex-shrink=0\n';
  await suite.run('routes', async ({evaluate, click, wait, frame}) => {
    await evaluate(`{
      history.scrollRestoration = 'manual';
      globalThis.placements = [];
      navigation.addEventListener('currententrychange', event => {
        if (event.navigationType !== 'traverse') return;
        const pane = node('pane');
        placements.push([pane.scrollLeft, pane.scrollTop]);
        pane.scrollTo(24, 32);
        if (nextInput) pane.dispatchEvent(new Event(nextInput, {bubbles:true}));
      });
    }`);
    for (const input of [null, 'wheel', 'touchmove']) {
      await evaluate(`globalThis.nextInput=${JSON.stringify(input)};node('pane').scrollTo(50,340)`);
      await click('open');
      await wait("node('pane').scrollTop===0");
      await click('close');
      await wait("location.pathname==='/'&&!node('detail')");
      expect(await evaluate('placements.at(-1)')).toEqual([50, 340]);
      await frame();
      expect(await evaluate("[node('pane').scrollLeft,node('pane').scrollTop]"))
        .toEqual(input ? [24, 32] : [50, 340]);
    }
    return {placements: await evaluate('placements')};
  }, {transform});
}, 30000);

test('history keeps independent offsets for repeated scrollers at one site', async () => {
  const transform = source => source +
    '      for i in range(3) key=i\n' +
    '        scroll testId=`pane-${i}` height=60\n' +
    '          text "Page" height=480 flex-shrink=0\n';
  await suite.run('routes', async ({evaluate, click, wait}) => {
    await evaluate(`{
      node('pane-0').scrollTop = 75;
      node('pane-1').scrollTop = 120;
      node('pane-1').inert = true;
      node('pane-2').scrollTop = 210;
    }`);
    await click('open');
    const saved = await evaluate('navigation.entries().at(-2).getState().scroll.nodes.map(row=>row[2])');
    expect(saved).toEqual([75, 210]);
    await click('close');
    await wait("location.pathname==='/'&&!node('detail')");
    await wait("node('pane-0').scrollTop===75 && node('pane-2').scrollTop===210");
    return {saved};
  }, {transform});
}, 30000);

test('navigation pinball retires old screens and restores the URL and stack', async () => {
  await suite.run('routes', async ({call, evaluate, click, frame}) => {
    const rounds = full ? 1000 : 20;
    const memory = [];
    let burstStart;
    let interrupted = 0;
    await evaluate(`{
      globalThis.departed = [];
      globalThis.copies = 0;
      const clone = window.structuredClone;
      window.structuredClone = (...args) => { copies++; return clone(...args); };
    }`);
    for (let i = 1; i <= rounds; i++) {
      // Keep bursts below the browser's history update throttle on a long run.
      if ((i - 1) % 150 === 0) {
        if (burstStart !== undefined) await Bun.sleep(Math.max(0, burstStart + 11000 - performance.now()));
        burstStart = performance.now();
      }
      await click('open');
      expect(await evaluate(`[text('route'), location.pathname, text('depth'), node('draft').value,
          node('detail').lastElementChild.textContent]`))
        .toEqual(['/items/' + i, '/items/' + i, '2', '', 'Item ' + i + ', row 31']);
      if (i === 1) {
        await checkDetailRows(evaluate);
      }
      await evaluate(`{
        departed.push(new WeakRef(node('detail')));
        node('draft').focus();
      }`);
      await call('Input.insertText', {text: 'draft ' + i});
      if (i % 2 === 0) {
        await frame();
        if (await evaluate("node('route').getAnimations().some(a => a.playState === 'running')")) interrupted++;
      }
      await click('close');
      expect(await evaluate("[text('route'), location.pathname, text('depth'), !!node('detail')]"))
        .toEqual(['/', '/', '1', false]);
      if (i === rounds / 2 || i === rounds) {
        await frame();
        await call('HeapProfiler.collectGarbage');
        memory.push(await call('Memory.getDOMCounters'));
        expect(await evaluate('departed.slice(0, -1).filter(ref => ref.deref()).length')).toBe(0);
      }
    }
    expect(interrupted).toBeGreaterThan(0);
    expect(await evaluate("copies")).toBe(0);
    expect(await evaluate("structuredClone({}); copies")).toBe(1);
    return {rounds, interrupted, memory};
  });
}, full ? 180000 : 30000);

async function feed(page, count, paced) {
  const {evaluate, click} = page;
  await evaluate(`{
    globalThis.sent = 0;
    globalThis.dispatchMs = 0;
    globalThis.started = performance.now();
    globalThis.atClick = [];
    node('mark').addEventListener('click', () => atClick.push(sent));
    function push() {
      const field = node('feed');
      const limit = Math.min(sent + 100, ${count});
      const startBatch = performance.now();
      while (sent < limit) {
        field.value = ++sent;
        field.dispatchEvent(new InputEvent('input', {bubbles: true}));
      }
      dispatchMs += performance.now() - startBatch;
      if (text('receipt') !== sent + ',' + sent || text('quote-7') !== String(sent + 7)) {
        errors.push('Missing dashboard update at ' + sent);
      }
      if (sent < ${count}) setTimeout(push, ${paced} ? Math.max(0, started + sent / 10 - performance.now()) : 0);
      else globalThis.elapsed = performance.now() - started;
    }
    push();
  }`);
  if (paced) {
    for (const threshold of [100, 3000, 6000]) {
      await page.wait('sent >= ' + threshold);
      await click('mark');
    }
  }
  await page.wait('sent === ' + count);
  expect(await evaluate("text('receipt')")).toBe(count + ',' + count);
  expect(await evaluate("text('quote-7')")).toBe(String(count + 7));
}

test('a refused opening address leaves no page-show work on the dashboard', async () => {
  const entry = '/?_context=%2Fother';
  await suite.run('dashboard', async ({evaluate}) => {
    expect(JSON.parse(await evaluate('document.body.innerText'))).toEqual({
      reason: 'Placement', detail: 'other', fix: 'choose a context allowed by the destination',
    });
    await evaluate("dispatchEvent(new PageTransitionEvent('pageshow', {persisted: true}))");
    expect(await evaluate('location.pathname + location.search')).toBe(entry);
    expect(await evaluate('node("feed") === null')).toBe(true);
  }, {entry, refusal: true});
});

test('live dashboard processes 10,000 updates at a target of 10 kHz during interaction', async () => {
  await suite.run('dashboard', async page => {
    await feed(page, 10000, true);
    expect(await page.evaluate("text('clicks')")).toBe('3');
    const samples = await page.evaluate('atClick');
    expect(samples.length).toBe(3);
    expect(samples[0]).toBeLessThan(10000);
    const [elapsedMs, dispatchMs] = await page.evaluate('[elapsed, dispatchMs]');
    return {atClick: samples, elapsedMs, dispatchMs};
  });
}, 30000);

test('uncapped dashboard counts every input and measures interaction latency separately', async () => {
  for (const interaction of [false, true]) {
    await suite.run('dashboard', async ({evaluate}) => {
      // No timer, frame delay or driver round trip in the timed loop.
      const trial = await evaluate(`(() => {
        const field = node('feed'), mark = node('mark');
        const latencies = [];
        let clicks = 0, dispatchMs = 0;
        const start = performance.now();
        for (let end = 100; end <= 10000; end += 100) {
          const before = performance.now();
          for (let n = end - 99; n <= end; n++) {
            field.value = String(n);
            field.dispatchEvent(new InputEvent('input', {bubbles: true}));
          }
          dispatchMs += performance.now() - before;
          const tap = ${interaction} || end === 100 || end === 3000 || end === 6000;
          const sent = performance.now();
          if (tap) {
            mark.click();
            clicks++;
          }
          if (text('receipt') !== end + ',' + end || text('quote-7') !== String(end + 7)
              || text('clicks') !== String(clicks)) {
            throw Error('Wrong dashboard result at ' + end);
          }
          if (${interaction}) latencies.push(performance.now() - sent);
        }
        return {elapsedMs: performance.now() - start, dispatchMs, clicks, latencies};
      })()`);
      expect(trial.clicks).toBe(interaction ? 100 : 3);
      expect(trial.elapsedMs).toBeGreaterThan(0);
      expect(trial.latencies.length).toBe(interaction ? 100 : 0);
      return {name: interaction ? 'dashboard-interaction' : 'dashboard-uncapped',
        samples: 10000, batches: 100, ...trial,
        eventsPerSec: 10000000 / trial.elapsedMs,
        p95Ms: interaction ? [...trial.latencies].sort((a, b) => a - b)[94] : undefined};
    });
  }
}, 60000);

test('fixed quotes share keys and static attributes while the current text changes', async () => {
  for (const rowCount of [8, 64]) {
    for (const kind of ['plain', 'dynamic', 'skipped']) {
      const dynamic = kind === 'dynamic', skipped = kind === 'skipped';
      const transform = source => {
        if (dynamic) return source.replace('testId=`quote-${i}`', 'testId=`quote-${i}` aria-label=`Price ${tick + i}`');
        if (skipped) return source.replace('`${tick + i}`', '`${i < 0 ? tick + i : i}`');
        return source;
      };
      await suite.run('dashboard', async ({evaluate}) => {
        const result = await evaluate(`(() => {
          const feed = node('feed'), quote = node('quote-0'), first = quote.firstChild;
          const original = quote._row.attrs;
          const read = quote.getAttribute;
          const from = Array.from;
          const get = Map.prototype.get, keys = Object.keys;
          let reads = 0, ranges = 0, lookups = 0, bindings = 0, arrays = 0;
          Object.keys = function(value) {
            if (value?.['data-testid']) arrays++;
            return keys(value);
          };
          Map.prototype.get = function(key) {
            if (key === 0) lookups++;
            if (typeof key === 'string' && key.startsWith('binding:')) bindings++;
            return get.call(this, key);
          };
          quote.getAttribute = function(name) {
            reads++;
            return read.call(this, name);
          };
          Array.from = function(items, ...args) {
            if (items.length === ${rowCount} && Object.keys(items).join() === 'length') ranges++;
            return from.call(this, items, ...args);
          };
          const update = value => {
            feed.value = value;
            feed.dispatchEvent(new InputEvent('input', {bubbles:true}));
            if (text('receipt') !== value + ',' + value ||
                text('quote-${rowCount - 1}') !== String((${skipped} ? 0 : value) + ${rowCount - 1}))
              throw Error('Stale quote after edit ' + value);
          };
          try {
            update(1);
            update(2);
            const work = [reads, ranges, lookups, arrays, bindings];
            new Map().get(0);
            new Map().get('binding:extra|');
            Object.keys(quote._row.attrs);
            quote.getAttribute('data-testid');
            Array.from({length:${rowCount}});
            return {work, seeded:[reads,ranges,lookups,arrays,bindings], same:quote._row.attrs === original,
              retained:quote.firstChild === first && first.data === (${skipped} ? '0' : '2'),
              label:read.call(quote, 'aria-label')};
          } finally {
            Object.keys = keys;
            Map.prototype.get = get;
            delete quote.getAttribute;
            Array.from = from;
          }
        })()`);
        expect(result.retained).toBe(true);
        expect(result.same).toBe(!dynamic);
        expect(result.label).toBe(dynamic ? 'Price 2' : null);
        expect(result.work[1]).toBe(0);
        expect(result.work.slice(3)).toEqual([0, 0]);
        // Per edit the receipt reads the derive once and all quotes share one more read.
        expect(result.work[2]).toBe(skipped ? 2 : 4);
        if (!dynamic) expect(result.work[0]).toBe(0);
        expect(result.seeded).toEqual(result.work.map(count => count + 1));
        return {rowCount, kind, ...result};
      }, {rowCount, transform});
    }
  }
}, 30000);

test('a fixed dashboard changes text without rebuilding write pairs or resetting handlers', async () => {
  await suite.run('dashboard', async ({evaluate}) => {
    const result = await evaluate(`(() => {
      const feed = node('feed'), quote = node('quote-0');
      const send = value => {
        feed.value = value;
        feed.dispatchEvent(new InputEvent('input', {bubbles:true}));
      };
      send('1');
      const get = Map.prototype.get, push = Array.prototype.push;
      const counts = {keys:0, ranges:0, pairs:0, handlers:0};
      Object.defineProperty(quote, 'onclick', {configurable:true, set(){ counts.handlers++; }});
      Map.prototype.get = function(key) {
        if (key === 'range:0') counts.ranges++;
        if (key === 'range:0|' || key === 'n1|') counts.keys++;
        return get.call(this, key);
      };
      Array.prototype.push = function(...args) {
        const [entry] = args;
        if (Array.isArray(entry) && entry.length === 2 && entry[0] === 0 && entry[1] === '21')
          counts.pairs++;
        return push.apply(this, args);
      };
      try {
        send('21');
        const work = {...counts};
        quote.onclick = null;
        new Map().get('n1|');
        new Map().get('range:0');
        [].push([0, '21']);
        return {work, seeded:counts, quote:quote.textContent, receipt:node('receipt').textContent};
      } finally {
        Array.prototype.push = push;
        Map.prototype.get = get;
        delete quote.onclick;
      }
    })()`);
    expect(result).toEqual({
      work:{keys:0, ranges:1, pairs:0, handlers:0},
      seeded:{keys:1, ranges:2, pairs:1, handlers:1},
      quote:'21', receipt:'21,2',
    });
  });
}, 30000);

test('a refused dashboard edit restores every slot before the next click and edit', async () => {
  await suite.run('dashboard', async ({evaluate}) => {
    const result = await evaluate(`(() => {
      const feed = node('feed');
      const state = () => [feed.value, node('receipt').textContent, node('quote-0').textContent, node('clicks').textContent];
      const send = value => {
        feed.value = value;
        feed.dispatchEvent(new InputEvent('input', {bubbles:true}));
        return state();
      };
      const accepted = send('2'), refused = send('3');
      node('mark').click();
      return [accepted, refused, state(), send('4')];
    })()`);
    expect(result).toEqual([
      ['2', '-1,1', '-1', '0'], ['2', '-1,1', '-1', '0'],
      ['2', '-1,1', '-1', '1'], ['4', '1,2', '1', '1'],
    ]);
  }, {transform: source => source.replace('case some(n) => n', 'case some(n) => 1 / (n - 3)')});
}, 30000);

test('a fixed dashboard next to changing keys keeps the two lists independent', async () => {
  const extra = '      for j in range(2) key=j + clicks\n        text `${tick + j}` testId=`moving-${j}`\n';
  await suite.run('dashboard', async ({evaluate}) => {
    const result = await evaluate(`(() => {
      const feed = node('feed'), first = node('quote-0'), attrs = first._row.attrs;
      const update = value => {
        feed.value = value;
        feed.dispatchEvent(new InputEvent('input', {bubbles:true}));
        return [first.textContent, node('moving-0').textContent, node('moving-1').textContent];
      };
      const before = update('6'), second = node('moving-1');
      node('mark').click();
      const after = update('17');
      return [before, after, first === node('quote-0'), first._row.attrs === attrs,
        second === node('moving-0'), node('receipt').textContent];
    })()`);
    expect(result).toEqual([['6','6','7'], ['17','17','18'], true, true, true, '17,2']);
  }, {transform: source => source + extra});
}, 30000);

test('changing a second leaf input keeps the independent receipt calculation', async () => {
  await suite.run('dashboard', async ({evaluate}) => {
    const result = await evaluate(`(() => {
      const receipt = node('receipt'), feed = node('feed');
      feed.value = '12';
      feed.dispatchEvent(new InputEvent('input', {bubbles:true}));
      const get = Map.prototype.get;
      let reads = 0;
      Map.prototype.get = function(key) {
        if (key === 0) reads++;
        return get.call(this, key);
      };
      try {
        node('mark').click();
        return [receipt.textContent, receipt.getAttribute('aria-label'), reads];
      } finally {
        Map.prototype.get = get;
      }
    })()`);
    expect(result).toEqual(['12,1', 'Marks 1', 0]);
  }, {transform: source => source.replace('testId="receipt"', 'testId="receipt" aria-label=`Marks ${clicks}`')});
}, 30000);

test('dashboard uses the existing order and reconciles a changed suffix', async () => {
  for (const quoteCount of [8, 64]) {
    await suite.run('dashboard', async ({evaluate, wait}) => {
      expect(await evaluate('location.search + location.hash')).toBe('#market');
      await evaluate("location.hash = 'watchlist'");
      await evaluate('history.back()');
      await wait("location.hash === '#market'");
      const result = await evaluate(`(() => {
        const feed = node('feed'), parent = feed.parentElement;
        const quotes = Array.from({length:${quoteCount}}, (_, i) => node('quote-' + i));
        const childList = Object.getOwnPropertyDescriptor(Element.prototype, 'children').get;
        const step = (n, sweep = false) => {
          let scans = 0;
          Object.defineProperty(parent, 'children', {configurable:true, get() {
            scans++;
            return childList.call(this);
          }});
          try {
            if (sweep) Array.from(parent.children);
            feed.value = n;
            feed.dispatchEvent(new InputEvent('input', {bubbles:true}));
          } finally {
            delete parent.children;
          }
          const visible = Array.from(parent.querySelectorAll('[data-testid^=quote-]'));
          if (visible.length !== quotes.length || visible.some((q, i) =>
              q.dataset.testid !== 'quote-' + i || q.textContent !== String(n + i)))
            throw Error('Incorrect quote order or text at step ' + n);
          return scans;
        };
        feed.focus();
        const seed = step(1, true);
        const stable = step(2);
        const last = quotes.at(-1), previous = quotes.at(-2);
        parent.insertBefore(last, previous);
        const swapped = step(3);
        const restored = previous.nextElementSibling === last;
        previous.remove();
        step(4);
        const extra = parent.appendChild(last.cloneNode(true));
        const tail = parent.appendChild(extra.cloneNode(true));
        let reads = 0;
        const data = extra.dataset, get = extra.getAttribute.bind(extra);
        Object.defineProperty(extra, 'dataset', {get() { reads++; return data; }});
        extra.getAttribute = name => {
          if (name === 'data-k') reads++;
          return get(name);
        };
        const dropped = step(5);
        return {seed, stable, swapped, restored, dropped, reads,
          clean: !extra.isConnected && !tail.isConnected, resumed: step(6),
          focused: document.activeElement === feed, retained: quotes[0] === node('quote-0')};
      })()`);
      expect(result.seed).toBeGreaterThan(0);
      expect(result).toMatchObject({stable: 0, swapped: 0, dropped: 0, reads: 0,
        resumed: 0, restored: true, clean: true,
        focused: true, retained: true});
      return {quoteCount, ...result};
    }, {rowCount: quoteCount, entry: '/?ref=external#market'});
  }
}, 30000);

test('do nothing leaves a busy dashboard quiet', async () => {
  await suite.run('dashboard', async page => {
    await feed(page, 1000, false);
    await page.frame();
    expect(await page.evaluate('wakes')).toBeGreaterThan(0);
    await page.evaluate(`{
      globalThis.wakes = 0;
      globalThis.changes = 0;
      new MutationObserver(rows => changes += rows.length).observe(document.body,
        {attributes:true, childList:true, characterData:true, subtree:true});
    }`);
    const before = await page.metrics();
    const idleMs = full ? 300000 : 500;
    await Bun.sleep(idleMs);
    const after = await page.metrics();
    expect(await page.evaluate("[wakes, changes, text('receipt')]")).toEqual([0, 0, '1000,1000']);
    expect(after.LayoutCount - before.LayoutCount).toBe(0);
    return {idleMs, idleTaskMs: (after.TaskDuration - before.TaskDuration) * 1000,
      idleScriptMs: (after.ScriptDuration - before.ScriptDuration) * 1000};
  }, {idle: true});
}, full ? 330000 : 30000);

test('resize chaos preserves a focused edit across wrapping and keyboard-sized viewports', async () => {
  await suite.run('reflow', async ({call, evaluate, wait, size, frame}) => {
    await evaluate(`{
      const content = node('content');
      globalThis.rows = Array.from(content.children);
      const container = node('draft').parentElement;
      const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children').get;
      globalThis.scans = 0;
      Object.defineProperty(container, 'children', {configurable:true, get() {
        scans++;
        return children.call(this);
      }});
      const clone = window.structuredClone;
      globalThis.copies = 0;
      window.structuredClone = (...args) => { copies++; return clone(...args); };
      node('draft').focus();
    }`);
    expect(await evaluate('rows.length')).toBe(48);
    expect(await evaluate("node('draft').parentElement.children; scans")).toBe(1);
    expect(await evaluate("getComputedStyle(node('content')).fontSize")).toBe('16px');
    await call('Input.insertText', {text: 'reflow 東京'});
    expect(await evaluate("getComputedStyle(node('content')).fontSize")).toBe('24px');
    await evaluate("node('draft').setSelectionRange(2, 5)");
    const sizes = [[800, 640], [640, 360], [639, 360], [360, 800], [360, 380], [320, 568]];
    const rounds = full ? 20 : 2;
    for (let i = 0; i < rounds; i++) {
      const heights = [];
      for (const [width, height] of sizes) {
        await size(width, height);
        await wait(`text('size') === '${width},${height}'`);
        await frame();
        expect(await evaluate(`[text('layout'), document.activeElement === node('draft'),
          node('draft').selectionStart, node('draft').selectionEnd, text('preview'),
          document.documentElement.scrollWidth <= innerWidth]`))
          .toEqual([width >= 640 ? 'Wide' : 'Narrow', true, 2, 5, 'reflow 東京', true]);
        heights.push(await evaluate("node('content').offsetHeight"));
      }
      expect(heights.at(-1)).toBeGreaterThan(heights[0]);
    }
    expect(await evaluate("scans")).toBe(1);
    expect(await evaluate(`rows.every((row, i) => row === node('content').children[i])`)).toBe(true);
    expect(await evaluate('copies')).toBe(0);
    expect(await evaluate('structuredClone({}); copies')).toBe(1);
    return {resizes: rounds * sizes.length};
  });
}, 30000);

test('two copies in one page isolate drafts, edits and teardown', async () => {
  await suite.run('editor', async ({evaluate, wait, call}) => {
    await wait("frames[0].node('editor').oninput && !!frames[1].node('editor').oninput");
    for (const [index, value] of ['first', 'second'].entries()) {
      await evaluate(`frames[${index}].node('editor').focus()`);
      await call('Input.insertText', {text: value});
    }
    expect(await evaluate(`[0,1].map(i => [frames[i].text('preview'), frames[i].text('edits'), frames[i].errors])`))
      .toEqual([['first …', '1', []], ['second …', '1', []]]);
    await evaluate("frames[1].afterPaint()");
    const removedCopy = await evaluate('frames[1].report()');
    await evaluate("document.querySelectorAll('iframe')[1].remove(); frames[0].node('editor').focus()");
    await call('Input.insertText', {text: '!'});
    expect(await evaluate("[frames[0].text('preview'), frames[0].text('edits'), frames[0].errors]"))
      .toEqual(['first! …', '2', []]);
    await evaluate("frames[0].afterPaint()");
    return {removedCopy, survivingCopy: await evaluate('frames[0].report()')};
  }, {twins: true});
}, 30000);

test('kill and resume reopens the last committed note across save interruptions', async () => {
  let stored = 'original';
  const requests = [];
  let pending;
  async function api(request) {
    if (request.method === 'GET') return Response.json({title: stored});
    if (request.method !== 'PATCH') return new Response('', {status: 405});
    const {title} = await request.json();
    requests.push(title);
    if (title !== 'before commit') stored = title;
    if (title !== 'confirmed') {
      pending = Promise.withResolvers();
      await pending.promise;
    }
    return Response.json({title});
  }
  await suite.run('save', async (page, restart) => {
    try {
      for (const [stage, expected] of [['draft', 'original'], ['before commit', 'original'],
        ['after commit', 'after commit'], ['confirmed', 'confirmed']]) {
        await page.wait("text('stored') === " + JSON.stringify(stored));
        await page.evaluate("node('draft').focus()");
        await page.call('Input.insertText', {text: stage});
        await page.frame();
        await page.call('Page.setWebLifecycleState', {state: 'frozen'});
        await page.call('Page.setWebLifecycleState', {state: 'active'});
        expect(await page.evaluate("node('draft').value")).toBe(stage);
        if (stage !== 'draft') {
          await page.click('save');
          if (stage === 'confirmed') {
            await page.wait("text('confirmed') === 'confirmed' && text('stored') === 'confirmed'");
          } else {
            await page.wait("text('pending') === 'true'");
            const limit = performance.now() + 3000;
            while (!pending && performance.now() < limit) await Bun.sleep(10);
            expect(requests.at(-1)).toBe(stage);
            expect(pending).toBeDefined();
          }
        }
        // Discard this target while the response is held, then start a fresh runtime.
        page = await restart();
        pending?.resolve();
        pending = undefined;
        await page.wait("text('stored') === " + JSON.stringify(expected));
        expect(await page.evaluate("[text('confirmed'), text('pending'), node('draft').value]"))
          .toEqual(['Unsaved', 'false', '']);
      }
      expect(requests).toEqual(['before commit', 'after commit', 'confirmed']);
      return {restarts: 4};
    } finally {
      pending?.resolve();
    }
  }, {api});
}, 45000);

test('a late reply cannot overwrite a newer save or prevent recovery after a bad reply', async () => {
  let stored = 'original';
  await suite.run('save', async ({evaluate, wait, click, frame}) => {
    await wait("text('stored') === 'original'");
    await evaluate(`{
      const request = window.fetch;
      globalThis.writes = [];
      // Deliver a reply even after cancellation, as if transport completion
      // had already been queued when the newer request took its place.
      window.fetch = (url, options) => {
        if (options.method !== 'PATCH') return request(url, options);
        const {promise, resolve} = Promise.withResolvers();
        writes.push({signal: options.signal, title: JSON.parse(options.body).title,
          reply: body => resolve(Response.json(body))});
        return promise;
      };
    }`);
    async function save(title) {
      await evaluate(`{
        const input = node('draft');
        input.value = ${JSON.stringify(title)};
        input.dispatchEvent(new InputEvent('input', {bubbles: true}));
      }`);
      await click('save');
      expect(await evaluate("[writes.at(-1).title, text('pending')]")).toEqual([title, 'true']);
    }
    await save('old');
    await save('new');
    expect(await evaluate('writes.map(w => w.signal.aborted)')).toEqual([true, false]);
    stored = 'new';
    await evaluate("writes[1].reply({title: 'new'})");
    await wait("text('stored') === 'new' && text('confirmed') === 'new'");
    await evaluate("writes[0].reply({title: 'old'})");
    await frame();
    expect(await evaluate("[text('confirmed'), text('pending')]")).toEqual(['new', 'false']);
    await save('bad');
    await evaluate('writes[2].reply({title: 7})');
    await wait("text('pending') === 'false'");
    expect(await evaluate("text('stored')")).toBe('new');
    await save('recovered');
    stored = 'recovered';
    await evaluate("writes[3].reply({title: 'recovered'})");
    await wait("text('stored') === 'recovered' && text('confirmed') === 'recovered'");
    expect(await evaluate("writes.length")).toBe(4);
    return {name: 'save-recovery'};
  }, {api: () => Response.json({title: stored})});
}, 30000);

function completedVisits(action, seed) {
  let count = 0;
  const values = Map.prototype.values, entries = Set.prototype[Symbol.iterator];
  function* countEntries(all) {
    for (const entry of all) {
      if (entry?.capability && entry.status !== 'Pending' && entry.status !== 'Subscribed') count++;
      yield entry;
    }
  }
  try {
    Map.prototype.values = function() { return countEntries(values.call(this)); };
    Set.prototype[Symbol.iterator] = function() { return countEntries(entries.call(this)); };
    if (seed) Array.from(new Map([[0, {capability:{}, status:'Consumed'}]]).values());
    action();
    return count;
  } finally {
    Map.prototype.values = values;
    Set.prototype[Symbol.iterator] = entries;
  }
}

test('inbox load examines no completed or cancelled searches on the next edit', async () => {
  await suite.run('pressure', async ({evaluate}) => {
    const readings = await evaluate(`(async () => {
      const edit = value => {
        const input = node('search');
        input.value = value;
        input.dispatchEvent(new InputEvent('input', {bubbles:true}));
      };
      const examined = seed => (${completedVisits.toString()})(() => node('deliver').click(), seed);
      const readings = [];
      let sent = 0;
      window.fetch = async url => {
        sent++;
        return Response.json({term:new URL(url, location.href).searchParams.get('q')});
      };
      for (const size of [8, 64]) {
        while (sent < size) {
          const before = sent;
          edit('1');
          edit('19');
          if (sent !== before + 2) throw Error('missing search');
          const until = performance.now() + 2000;
          while (text('remote') !== '19') {
            if (performance.now() > until) throw Error('stale search');
            await new Promise(resolve => setTimeout(resolve, 0));
          }
          edit('');
        }
        readings.push([sent, examined(false), examined(true)]);
      }
      return readings;
    })()`);
    expect(readings).toEqual([[8, 0, 1], [64, 0, 1]]);
    return {name:'search-history', readings};
  });
}, 30000);

test('an edit after repeated saves examines no completed requests', async () => {
  await suite.run('save', async ({evaluate, wait}) => {
    await wait("text('stored') === 'original'");
    const readings = await evaluate(`(async () => {
      let title = 'original', sent = 0;
      window.fetch = async (url, options) => {
        if (options.method === 'PATCH') {
          title = JSON.parse(options.body).title;
          sent++;
        }
        return Response.json({title});
      };
      const edit = value => {
        const input = node('draft');
        input.value = value;
        input.dispatchEvent(new InputEvent('input', {bubbles:true}));
      };
      const examined = seed => (${completedVisits.toString()})(() => edit('later'), seed);
      const readings = [];
      for (const size of [8, 64]) {
        for (let i = sent + 1; i <= size; i++) {
          edit('note ' + i);
          node('save').click();
          const until = performance.now() + 2000;
          while (text('stored') !== 'note ' + i) {
            if (performance.now() > until) throw Error('missing refresh ' + i);
            await new Promise(resolve => setTimeout(resolve, 0));
          }
        }
        readings.push([sent, examined(false), examined(true)]);
      }
      return readings;
    })()`);
    expect(readings).toEqual([[8, 0, 1], [64, 0, 1]]);
    return {name: 'save-history', readings};
  }, {api: () => Response.json({title: 'original'})});
}, 30000);

async function touch(page, type, points = []) {
  const touchPoints = points.map(([x, y], id) => ({x, y, id}));
  await page.call('Input.dispatchTouchEvent', {type, touchPoints});
}

async function drag(page, x, y, dx, dy, cancel = false) {
  await touch(page, 'touchStart', [[x, y]]);
  for (let step = 1; step <= 8; step++) {
    await touch(page, 'touchMove', [[x + step * dx / 8, y + step * dy / 8]]);
  }
  // Stop the finger before release so momentum does not enter the next gesture.
  await Bun.sleep(130);
  await touch(page, cancel ? 'touchCancel' : 'touchEnd');
  await page.frame();
}

test('gesture wrestling assigns diagonal swipes, cancellation and dismissal to the right target', async () => {
  await suite.run('gestures', async page => {
    const read = () => page.evaluate(`[node('carousel').scrollLeft, node('page').scrollTop,
      node('sheet').offsetHeight, text('receipt')]`);
    expect(await read()).toEqual([0, 0, 480, '0,0,480']);
    await drag(page, 270, 300, -170, -10);
    const [horizontal, vertical, height, receipt] = await read();
    expect(horizontal).toBeGreaterThan(60);
    expect([vertical, height, receipt]).toEqual([0, 480, '0,0,480']);
    await drag(page, 210, 320, -10, -128);
    const [left, top, sheet, counts] = await read();
    expect(top).toBeGreaterThan(60);
    expect([left, sheet, counts]).toEqual([horizontal, 480, '0,0,480']);
    await drag(page, 160, 180, 0, 180, true);
    expect(await read()).toEqual([left, top, 480, '0,0,480']);
    await drag(page, 160, 180, 0, 180);
    expect(await page.evaluate("[node('sheet').offsetHeight, text('receipt')]")).toEqual([0, '1,0,0']);
  }, {mobile: true});
}, 30000);

test('a fixed dashboard and a selectable board update in the same turn', async () => {
  const extra = '      for i in range(8) key=i\n        text `${i + selected}` testId=`quote-${i}`\n';
  await suite.run('board', async ({evaluate}) => {
    const result = await evaluate(`(() => {
      node('shrink').click();
      const first = node('quote-0'), tile = node('tile-3');
      tile.click();
      const selected = [first.textContent, text('quote-7'), getComputedStyle(tile).backgroundColor];
      node('tile-4').click();
      return [selected, first === node('quote-0'), first.textContent, text('quote-7'),
        getComputedStyle(tile).backgroundColor];
    })()`);
    expect(result).toEqual([['3', '10', 'rgb(255, 0, 0)'], true, '4', '11', 'rgb(0, 0, 255)']);
  }, {transform: source => source + extra});
}, 30000);

test('infinite canvas pans and pinches a 4096-object board and hits the displayed object', async () => {
  await suite.run('board', async page => {
    const heap = async () => {
      await page.call('HeapProfiler.collectGarbage');
      return (await page.call('Runtime.getHeapUsage')).usedSize;
    };
    const before = await heap();
    await page.click('load');
    await page.frame();
    expect(await page.evaluate("document.querySelectorAll('[data-testid^=tile-]').length")).toBe(4096);
    await drag(page, 480, 400, -240, -200);
    const [x, y, origin] = await page.evaluate("[node('board').scrollLeft, node('board').scrollTop, text('origin')]");
    expect(x).toBeGreaterThan(80);
    expect(y).toBeGreaterThan(80);
    expect(Number(origin)).toBe(Math.floor(x / 64) + Math.floor(y / 64) * 64);
    await touch(page, 'touchStart', [[220, 240], [320, 240]]);
    for (let step = 1; step <= 6; step++) {
      await touch(page, 'touchMove', [[220 - step * 8, 240], [320 + step * 8, 240]]);
    }
    await touch(page, 'touchEnd');
    // A pinch can keep translating the visual viewport after both fingers lift.
    const scale = await page.evaluate(`new Promise(resolve => {
      let previous, still = 0;
      function sample() {
        const {offsetLeft, offsetTop, scale} = visualViewport;
        const position = [offsetLeft, offsetTop, scale, node('board').scrollTop, node('board').scrollLeft].join();
        still = position === previous ? still + 1 : 0;
        previous = position;
        if (still >= 6) resolve(scale);
        else requestAnimationFrame(sample);
      }
      requestAnimationFrame(sample);
    })`);
    expect(scale).toBeGreaterThan(1.2);
    const point = await page.evaluate(`(() => {
      const board = node('board');
      const rect = board.getBoundingClientRect();
      const {offsetLeft, offsetTop} = visualViewport;
      const col = Math.floor((board.scrollLeft + offsetLeft + 140 - rect.left) / 64);
      const row = Math.floor((board.scrollTop + offsetTop + 140 - rect.top) / 64);
      return {id: row * 64 + col,
        x: col * 64 + 32 - board.scrollLeft + rect.left - offsetLeft,
        y: row * 64 + 32 - board.scrollTop + rect.top - offsetTop};
    })()`);
    await touch(page, 'touchStart', [[point.x, point.y]]);
    await touch(page, 'touchEnd');
    await page.frame();
    expect(await page.evaluate("text('selected')")).toBe(String(point.id));
    const clickHandlerMs = await page.evaluate(`(async () => {
      const tiles = node('board').firstElementChild.children;
      const samples = [];
      for (let id = 0; id < 24; id++) {
        const tile = tiles[id];
        const start = performance.now();
        tile.click();
        samples.push(performance.now() - start);
        if (text('selected') !== String(id) || getComputedStyle(tile).backgroundColor !== 'rgb(255, 0, 0)')
          throw Error('Selection did not commit synchronously at ' + id);
        await afterPaint();
      }
      samples.sort((a, b) => a - b);
      return [samples[11], samples[22]];
    })()`);
    const retainedBytes = (await heap()) - before;
    const measure = async count => {
      const selection = await page.evaluate(`(() => {
        const grid = node('board').firstElementChild;
        const tiles = Array.from(grid.children);
        if (tiles.length !== ${count}) throw Error('Incorrect grid size');
        const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
        const getAttribute = Element.prototype.getAttribute;
        const clone = window.structuredClone;
        const read = (id, sweep = false) => {
          let scans = 0, clones = 0;
          window.structuredClone = (...args) => {
            clones++;
            return clone(...args);
          };
          const touched = new Set();
          Object.defineProperty(grid, 'children', {configurable: true, get() {
            scans++;
            return children.get.call(grid);
          }});
          Element.prototype.getAttribute = function(name) {
            if (this.parentElement === grid) touched.add(this);
            return getAttribute.call(this, name);
          };
          try {
            if (sweep) {
              Array.from(grid.children);
              structuredClone({});
            }
            tiles[id].click();
          } finally {
            window.structuredClone = clone;
            delete grid.children;
            Element.prototype.getAttribute = getAttribute;
          }
          const red = tiles.filter(tile => tile.style.backgroundColor === 'red' ||
            tile.style.backgroundColor === 'rgb(255, 0, 0)');
          if (red.length !== 1 || red[0] !== tiles[id] || text('selected') !== String(id))
            throw Error('Stale selection at tile ' + id);
          return {scans, clones, touched: touched.size};
        };
        const last = tiles.length - 1;
        return [read(last, true), read(0), read(last), read(last)];
      })()`);
      const bounded = ({scans, touched}) => scans === 0 && touched <= 2;
      expect(bounded(selection[0])).toBe(false);
      expect(selection[0].clones).toBeGreaterThan(0);
      expect(selection.slice(1).map(read => read.clones)).toEqual([0, 0, 0]);
      expect(selection.slice(1).every(bounded)).toBe(true);
      expect(selection[3].touched).toBe(0);
      return selection.slice(1);
    };
    const large = await measure(4096);
    const retained = await page.evaluate(`(() => {
      const first = node('tile-0'), last = node('tile-4094');
      first.focus({preventScroll: true});
      let reads = 0;
      const data = last.dataset, get = last.getAttribute.bind(last);
      Object.defineProperty(last, 'dataset', {get() { reads++; return data; }});
      last.getAttribute = name => {
        if (name === 'data-k') reads++;
        return get(name);
      };
      node('shrink').click();
      last.click();
      return [reads, node('tile-0') === first, document.activeElement === first, last.isConnected,
        first._row != null || first.firstElementChild._row != null];
    })()`);
    expect(retained).toEqual([0, true, true, false, false]);
    expect(await page.evaluate("text('selected')")).toBe('4095');
    const small = await measure(64);
    await page.evaluate("node('load').click()");
    expect(await page.evaluate("node('board').firstElementChild.children.length")).toBe(4096);
    expect(await page.evaluate("getComputedStyle(node('tile-63')).backgroundColor")).toBe('rgb(255, 0, 0)');
    expect(await page.evaluate("getComputedStyle(node('tile-4095')).backgroundColor")).toBe('rgb(0, 0, 255)');
    return {scale, selected: point.id, small, large, clickHandlerMs, retainedBytes};
  }, {mobile: true});
}, 30000);
