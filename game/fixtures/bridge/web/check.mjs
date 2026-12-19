import '../../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { checkPage } from '../../../web/tests/page.mjs';

async function check(browser, origin, profile) {
  const page = await browser.newPage();
  await page.addInitScript(() => {
    window.holdAck = new URLSearchParams(location.search).has('holdAck'); window.acks = []; window.packets = []; window.inputs = []; window.ackCount = 0; window.ackRecords = []; window.terminated = 0; window.rawId = 900000;
    const Base = window.Worker;
    window.Worker = class extends Base {
      constructor(...args) { super(...args); window.bridgeWorker = this; this.addEventListener('message', e => { if (e.data.type === 'published') window.packets.push(e.data); }); }
      postMessage(message, ...args) {
        if (message.type === 'publishedAck') { window.ackCount++; window.ackRecords.push(window.mounted?.records.length ?? -1); }
        if (message.type === 'input') window.inputs.push(message.kind.name);
        if (message.type === 'stop' && window.stallStop) return;
        if (message.type === 'publishedAck' && window.holdAck) { window.acks.push([message, args]); return; }
        if (message.type === 'input' && message.kind.name === 'Message' && window.corruptNext) { window.corruptNext = false; message = { ...message, kind: { name: 'Message', 0: { ...message.kind[0], payload: [] } } }; }
        super.postMessage(message, ...args);
      }
      terminate() { window.terminated++; super.terminate(); }
      acknowledge() { window.holdAck = false; for (const [message, args] of window.acks.splice(0)) super.postMessage(message, ...args); }
    };
  });
  await page.route('**/*', async route => {
    if (route.request().resourceType() !== 'document') return route.continue();
    const response = await route.fetch(), body = (await response.text()).replace("window.game = open", "window.published = []; window.messages = []; window.game = open").replace('onPublish(name, value) {', 'onPublish(name, value) { if (window.throwPublish) throw Error("publication callback failed"); window.published.push([name, value]);').replace('onMessage(topic, value) {', 'onMessage(topic, value) { window.messages.push([topic, value]);').replace('onError(error) {', 'onError(error) { if (window.throwError) throw Error("error callback failed");');
    await route.fulfill({ response, body });
  });
  const open = async names => { await page.goto(`${origin}/?held&automatic&names=${names}`); await page.evaluate(() => window.game); };
  const call = (method, ...args) => page.evaluate(async ({ method, args }) => (await window.game)[method](...args), { method, args });
  const raw = (type, data = {}) => page.evaluate(({ type, data }) => new Promise((resolve, reject) => {
    const worker = window.bridgeWorker, id = ++window.rawId;
    const reply = event => { if (event.data.type !== 'reply' || event.data.id !== id) return; worker.removeEventListener('message', reply); event.data.error ? reject(Error(event.data.error)) : resolve(event.data.result); };
    worker.addEventListener('message', reply); worker.postMessage({ type, id, ...data });
  }), { type, data });
  try {
    const missingEmbed = await page.goto(`${origin}/embed.html?held&names=1`);
    assert.equal(missingEmbed.status(), 200, 'the build serves the app-owned mounted page');
    await page.evaluate(() => window.mounted.game.ready);
    const manifest = await page.evaluate(() => fetch('./bridge.json').then(response => response.json()));
    assert.equal(manifest.command, 'commands');
    assert(manifest.files.includes('embed.mjs') && manifest.files.includes('fixture.wasm'), 'the manifest lists what a mount serves');
    assert.deepEqual(manifest.publications.payload.limits, [{ field: 'items', items: 256 }, { field: 'text', bytes: 4096 }]);
    assert.equal(manifest.publications.wide.plain.fields.wallet.fields.coins.type, 'number');
    assert.equal(manifest.publications.detailed.plain, null);
    assert.equal(manifest.publications.pair.plain, null);
    assert.equal(await page.locator('#mounted-count').textContent(), 'Count: 0', 'mount delivers the first whole record before ready');
    assert.deepEqual(await page.evaluate(() => window.ackRecords), [1], 'the first packet is acknowledged after its record call');
    const members = ['close', ...(profile === 'development' ? ['onFrame'] : []), 'post', 'ready', 'renderScale', 'send'];
    assert.deepEqual(await page.evaluate(() => Object.keys(window.mounted.game).sort()), members);
    const posted = await page.evaluate(() => { const value = window.mounted.game.post('add 7'); return [typeof value, value === true]; });
    assert.deepEqual(posted, ['boolean', true], 'post returns in its task'); await raw('barrier'); await raw('advance', { n: 1 }); const mountedDraw = await raw('draw', { phase: 1 });
    const mountedHash = (await raw('state')).hash;
    await page.evaluate(() => new Promise(requestAnimationFrame));
    assert.equal(await page.locator('#mounted-count').textContent(), 'Count: 7', 'post reaches the next tick as the declared command');
    for (const rate of [60, 120]) {
      await page.goto(`${origin}/embed.html?held&automatic&every=1&names=32`); await page.evaluate(() => window.mounted.game.ready);
      for (let frame = 0; frame < 8; frame++) { await raw('advance', { n: rate / 60 }); await raw('draw', { phase: 1 }); await page.evaluate(() => new Promise(requestAnimationFrame));
        assert(await page.evaluate(expected => Object.values(window.mounted.records.at(-1)[0]).every(value => value.count === expected && value.moves === 0), (frame + 1) * rate / 60), 'each frame reads every latest value');
      }
      const records = await page.evaluate(() => window.mounted.records);
      assert.equal(records.length, 9, `${rate} ticks a second calls once a frame plus attach`);
      assert.equal(Object.keys(records.at(-1)[0]).length, 32);
      assert(Object.values(records.at(-1)[0]).every(value => value.count === 8 * rate / 60 && value.moves === 0), 'the final record holds every latest value');
      assert(records.every(([, sequence], i) => sequence === i + 1), 'record sequences increase by one');
    }
    await page.goto(`${origin}/embed.html?held&automatic&every=1&names=32&slow`); await page.evaluate(() => window.mounted.game.ready);
    for (let frame = 0; frame < 2; frame++) { await raw('advance', { n: 1 }); await raw('draw', { phase: 1 }); await page.evaluate(() => new Promise(requestAnimationFrame)); }
    assert.equal(await page.evaluate(() => window.packets.length), await page.evaluate(() => window.mounted.records.length), 'a slow record call holds one worker packet and packets equal calls');
    assert(await page.evaluate(() => window.ackRecords.every((calls, index) => calls === index + 1)), 'every slow packet is acknowledged after its call');
    await page.goto(`${origin}/embed.html?held&names=1`); await page.evaluate(() => window.mounted.game.ready);
    for (let frame = 0; frame < 10; frame++) { await raw('advance', { n: 60 }); await raw('draw', { phase: 1 }); }
    assert.equal(await page.evaluate(() => window.mounted.records.length), 1, 'ten simulated seconds at rest call no record');
    await page.goto(`${origin}/embed.html?held&large=1&names=1`); await page.evaluate(() => window.mounted.game.ready);
    assert.match((await page.evaluate(() => window.mounted.errors)).join('\n'), /payload: field items.*257 items.*256/);
    assert.equal(await page.evaluate(() => window.mounted.records[0][0].payload), undefined, 'refused publication leaves the record unchanged');
    await page.goto(`${origin}/embed.html?held&large=2&names=1`); await page.evaluate(() => window.mounted.game.ready);
    assert.match((await page.evaluate(() => window.mounted.errors)).join('\n'), /payload: field text.*4097 bytes.*4096/);
    await page.goto(`${origin}/embed.html?held&large=3&names=1`); await page.evaluate(() => window.mounted.game.ready);
    const limitValue = await page.evaluate(() => ({ payload: window.mounted.records[0][0].payload, errors: window.mounted.errors }));
    assert.equal(limitValue.payload?.items.length, 256, `values cross at their limits: ${limitValue.errors.join('; ')}`);
    await page.goto(`${origin}/embed.html?held&wide=9007199254740991&names=1`); await page.evaluate(() => window.mounted.game.ready);
    assert.equal(await page.evaluate(() => window.mounted.records[0][0].wide.wallet.coins), Number.MAX_SAFE_INTEGER, 'a 64-bit integer at the plain limit is a number');
    await page.goto(`${origin}/embed.html?held&wide=9007199254740992&names=1`); await page.evaluate(() => window.mounted.game.ready);
    assert.match((await page.evaluate(() => window.mounted.errors)).join('\n'), /wide\.wallet\.coins.*2\^53/);
    assert.equal(await page.evaluate(() => window.mounted.records[0][0].wide), undefined, 'an unsafe 64-bit integer leaves the prior plain value out');
    await page.goto(`${origin}/embed.html?held&paused&names=1`); await page.evaluate(() => window.mounted.game.ready);
    await page.evaluate(() => { for (let n = 0; n < 65; n++) window.mounted.game.post('add 1'); });
    await page.waitForFunction(() => window.mounted.refused.some(error => error.includes('64 messages')));
    await page.goto(`${origin}/embed.html?held&names=1`); await page.evaluate(() => window.mounted.game.ready);
    await page.focus('#mounted-add'); await page.keyboard.press('Space'); await raw('barrier'); await raw('advance', { n: 1 }); await raw('draw', { phase: 1 }); await page.evaluate(() => new Promise(requestAnimationFrame));
    assert.equal(await page.locator('#mounted-count').textContent(), 'Count: 7', 'Space activates the focused button once and is not a game action');
    await page.fill('#mounted-field', 'ddd'); await raw('advance', { n: 1 }); await raw('draw', { phase: 1 });
    assert.equal(await page.locator('#mounted-field').inputValue(), 'ddd', 'typing in a field is the field’s input');
    await page.route('**/fixture.wasm', async route => { await new Promise(resolve => setTimeout(resolve, 500)); await route.continue(); });
    await page.goto(`${origin}/embed.html?held&names=1`);
    await page.evaluate(() => window.mounted.game.post('add 7'));
    assert.equal(await page.evaluate(() => window.inputs.length), 0, 'a post before ready reaches no tick');
    assert.match((await page.evaluate(() => window.mounted.refused)).join('\n'), /not ready/);
    assert.equal(await page.evaluate(() => { const first = window.mounted.game.close(); window.mounted.game.close(); return typeof first; }), 'undefined', 'close returns in its task and is idempotent');
    assert.equal(await page.evaluate(() => window.mounted.game.ready), false, 'close during startup settles ready as cancelled');
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => window.terminated), 1, 'a startup close ends its worker within 250 ms');
    await page.unroute('**/fixture.wasm');
    await page.goto(`${origin}/embed.html?held&names=1`); await page.evaluate(() => window.mounted.game.ready);
    assert.equal(await page.evaluate(() => { window.stallStop = true; return window.mounted.game.close(); }), undefined, 'close does not await a stalled worker');
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => window.terminated), 1, 'a stalled worker is ended after the stop deadline');
    await page.goto(`${origin}/?held&names=1`); await page.evaluate(() => window.game);
    await call('send', 'commands', 'add 7'); await call('advance', 1); const ownedDraw = await call('draw', 1);
    assert.deepEqual([ownedDraw.digest, (await call('state')).hash], [mountedDraw.digest, mountedHash], 'a command through either page has equal recording and hash');
    await page.goto(`${origin}/?held&paused&names=1`); await page.evaluate(() => window.game);
    await page.evaluate(async () => { const game = await window.game; for (let n = 0; n < 64; n++) await game.send('add', { amount: 1 }); for (let n = 0; n < 10; n++) await game.advance(1); });
    const full = await page.evaluate(async () => { try { (await window.game).send('add', { amount: 1 }); return 'accepted'; } catch (e) { return e.message; } });
    assert.match(full, /64 messages/, 'a paused worker retains all 64 reservations');
    await raw('input', { at: 0, kind: { name: 'Arguments', 0: [1, 120, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] } });
    await call('advance', 1); await call('send', 'add', { amount: 1 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 65', 'unpaused consumption returns the credits');
    await page.goto(`${origin}/?held&large=1&names=1`); await page.evaluate(() => window.game);
    const payload = () => page.evaluate(() => window.published.find(([name]) => name === 'payload')?.[1]);
    assert.equal(await payload(), undefined);
    assert.match(await page.locator('#error').textContent(), /payload: field items.*257 items.*256/);
    const large = await call('save');
    await page.evaluate(() => window.published = []); await call('load', large);
    assert.equal(await payload(), undefined, 'an over-capacity restored publication does not cross');
    await page.goto(`${origin}/?held&large=2&names=1`); await page.evaluate(() => window.game);
    assert.match(await page.locator('#error').textContent(), /payload: field text.*4097 bytes.*4096/);
    await page.goto(`${origin}/?held&large=3&names=1`); await page.evaluate(() => window.game);
    assert.deepEqual(await payload(), { items: Array(256).fill(7), text: 'x'.repeat(4096) }, 'each capacity crosses at its limit');
    await open(1);
    const acks = await page.evaluate(() => window.ackCount);
    await page.evaluate(async () => {
      window.throwPublish = window.throwError = true;
      const game = await window.game;
      await game.send('add', { amount: 1 }); await game.advance(1); await game.draw(1).catch(() => {});
      await game.barrier();
      window.throwPublish = window.throwError = false;
    });
    assert.equal(await page.evaluate(() => window.ackCount), acks + 1, 'throwing callbacks still acknowledge their packet');
    await call('send', 'add', { amount: 1 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 2', 'bridge delivery continues after both callbacks throw');
    for (const names of [1, 32]) {
      await open(names);
      assert.equal(await page.evaluate(() => window.published.length), names, 'every current value at attach');
      for (let tick = 0; tick < 600; tick++) { await call('advance', 1); await call('draw', 1); }
      assert.equal(await page.evaluate(() => window.published.length), 6 * names, 'five changes and one attach per name');
    }
    await open(1);
    const save = await call('save');
    await call('load', save);
    assert.equal(await page.evaluate(() => window.published.length), 2, 'equal-byte load must restate');
    const bad = await page.evaluate(async () => { try { (await window.game).send('add', { amount: 'wrong' }); } catch (e) { return e.message; } return 'accepted'; });
    assert.match(bad, /add:.*fix:/, 'wrong shape refused with topic before worker');
    await page.click('#add'); await call('barrier'); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 7');
    assert.deepEqual(await page.evaluate(() => window.messages), [['added', { amount: 7 }]]);
    await call('load', save);
    assert.equal(await page.locator('#count').textContent(), 'Count: 0', 'load publishes before another tick');
    const keySave = await call('save');
    await page.focus('canvas'); await page.keyboard.down('KeyD'); await call('barrier'); await call('advance', 10); await page.keyboard.up('KeyD'); await call('barrier'); await call('advance', 1);
    const keyHash = (await call('state')).hash;
    await call('load', keySave); await call('press', 'move'); await call('advance', 10); await call('release', 'move'); await call('advance', 1);
    assert.equal((await call('state')).hash, keyHash, 'page action is keyboard input');
    await call('load', save); await page.focus('canvas'); await page.keyboard.down('KeyD'); await call('barrier'); await call('advance', 2);
    await page.click('#add'); await call('barrier'); await call('advance', 3); await call('draw', 1);
    assert.equal(await page.evaluate(() => window.published.at(-1)[1].moves), 5, 'held key survives HUD focus');
    await page.keyboard.up('KeyD'); await call('barrier');
    await page.reload(); await page.evaluate(() => window.game); await call('load', save);
    assert.equal(await page.locator('#count').textContent(), 'Count: 0', 'new page is right on load');
    const moves = () => page.evaluate(() => window.published.filter(([name, value]) => name === 'count' && value !== null).at(-1)[1].moves);
    for (const device of ['button', 'key']) {
      await open(1); await page.focus('canvas');
      if (device === 'button') await call('press', 'move'); else { await page.keyboard.down('KeyD'); await call('barrier'); }
      await call('advance', 1); const held = await call('save');
      if (device === 'button') await call('release', 'move'); else { await page.keyboard.up('KeyD'); await call('barrier'); }
      await call('advance', 1); await call('load', held); await call('advance', 2); await call('draw', 1);
      assert.equal(await moves(), 1, `${device}: a released hold stays released after load`);
    }
    await open(1); const empty = await call('save'); await call('press', 'move'); await call('advance', 1);
    await call('load', empty); await call('advance', 2); await call('draw', 1);
    assert.equal(await moves(), 2, 'a current button hold is reapplied to an unheld save'); await call('release', 'move');
    for (const tag of ['input', 'textarea', 'select', 'div']) {
      await open(1);
      await page.evaluate(tag => { const e = document.createElement(tag); e.id = 'editor'; if (tag === 'div') e.contentEditable = 'true'; document.querySelector('main').append(e); e.focus(); }, tag);
      if (tag === 'select') await page.locator('#editor').evaluate(e => e.append(new Option('a'), new Option('d')));
      // A separate blur before focusing an editable div would release the page button too.
      const focusEditor = () => page.locator('#editor').evaluate(e => e.focus());
      await page.keyboard.type('d'); await call('barrier'); await call('advance', 1); await call('draw', 1);
      assert.equal(await moves(), 0, `${tag}: typing does not press an action`);
      assert.equal(await page.locator('#editor').evaluate(e => e.value ?? e.textContent), 'd');
      await page.focus('canvas'); await page.keyboard.down('KeyD'); await call('barrier'); await call('advance', 1);
      await focusEditor(); await call('barrier'); await call('advance', 1); await call('draw', 1);
      assert.equal(await moves(), 1, `${tag}: movement stops before keyup`);
      await page.focus('canvas'); await page.keyboard.down('KeyD'); await page.keyboard.up('KeyD'); await call('barrier');
      assert.deepEqual(await page.evaluate(() => window.inputs), ['Pressed', 'Released'], `${tag}: repeat and physical up add no edges`);
      await call('press', 'move');
      await focusEditor();
      assert.deepEqual(await page.evaluate(() => window.inputs), ['Pressed', 'Released', 'Pressed'], `${tag}: the page button still holds the action`);
      await call('release', 'move');
    }
    await open(1); await call('press', 'button-only'); await call('advance', 1); await call('release', 'button-only'); await call('advance', 1); await call('draw', 1);
    assert.equal(await moves(), 1, 'an action needs no physical binding');
    await open(1); const visible = await call('save');
    await call('send', 'add', { amount: -1 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), ''); const hidden = await call('save');
    await call('send', 'add', { amount: 1 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 0', 'equal bytes return after a withdrawal');
    await call('load', hidden); assert.equal(await page.locator('#count').textContent(), '', 'load withdraws an absent name');
    await call('load', visible);
    const malformed = await page.evaluate(async () => { window.corruptNext = true; try { await (await window.game).send('add', { amount: 7 }); } catch (e) { return e.message; } });
    assert.match(malformed, /add:.*fix:/); assert.match(await page.locator('#error').textContent(), /add:.*fix:/);
    await call('send', 'add', { amount: 7 }); await call('advance', 1); await call('draw', 1);
    assert.equal(await page.locator('#count').textContent(), 'Count: 7', 'malformed raw input does not poison the worker');
    await page.goto(`${origin}/?held&names=1&holdAck`); await page.evaluate(() => window.game);
    await page.evaluate(async () => { const game = await window.game; for (let n = 0; n < 1000; n++) { await game.send('add', { amount: 1 }); await game.advance(1); await game.draw(1); } });
    assert.equal(await page.evaluate(() => window.packets.length), 1, 'a busy page holds one outstanding packet');
    await page.evaluate(() => window.bridgeWorker.acknowledge()); await call('barrier');
    assert.equal(await page.evaluate(() => window.packets.length), 2, 'one packet catches up after acknowledgement');
    assert.equal(await page.locator('#count').textContent(), 'Count: 1000');
    assert.match(await page.locator('#error').textContent(), /lost.*message deliveries/);
    return { callbacks: [6, 192], ticks: 600, changesWhileUnacknowledged: 1000, wrongShape: 'refused', heldAcrossHud: 5 };

  } finally { await page.close(); }
}
await checkPage('host-count', { check, summary: results => ({ results }) });
