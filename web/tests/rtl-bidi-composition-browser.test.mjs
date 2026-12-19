import {afterAll, afterEach, beforeAll, beforeEach, describe, expect, test} from 'bun:test';
import {copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {within} from '../../tools/browser/paths.mjs';
import {fixtureReady, webPublisher} from './support/browser.mjs';

const modes = ['release', 'development'];
const kinds = ['input', 'textarea'];
const frames = 'new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))';

const INITIAL_TEXT = 'مرحبا 123';
const INSERT_OFFSET = 6;
const MARKED_TEXT = 'عالم web ';
const EXPECTED_MARKED = 'مرحبا عالم web 123';
const SERVER_REWRITE = 'مرحبا Server 123';
const COMMIT_TEXT = 'سلام ';
const EXPECTED_COMMITTED = 'مرحبا سلام 123';
const PREFIX_TEXT = 'שלום ';
const POST_COMMIT_TEXT = PREFIX_TEXT + EXPECTED_COMMITTED;
const HEBREW_MARKED = 'שלום ';
const EXPECTED_HEBREW = `${PREFIX_TEXT}مرحبا سلام ${HEBREW_MARKED}123`;
const CANCEL_MARKED = 'اختبار';
const EXPECTED_CANCEL_MARKED = `${PREFIX_TEXT}مرحبا سلام ${HEBREW_MARKED}${CANCEL_MARKED}123`;

const OVERWRITE_CARRIED_CARET = SERVER_REWRITE.indexOf('123');

function edit(value, caret, deliveries) {
  return {value, start: caret, end: caret, model: value, lastDelivered: value, deliveries};
}

function once(source, from, to) {
  const parts = source.split(from);
  if (parts.length !== 2) {
    throw Error(`Expected exactly one mutation anchor (${parts.length - 1} found): ${from}`);
  }
  return parts[0] + to + parts[1];
}

async function expectSeedRefusal(run, expected, label) {
  let caught = null;
  try {
    await run();
  } catch (error) {
    caught = error;
  }
  expect(caught, label).toBeTruthy();
  expect(caught.message, label).toBe(expected);
  return caught.message;
}

function bidiFieldSource(tag) {
  return `component App:
  state draft = ${JSON.stringify(INITIAL_TEXT)}
  state serverRewrites = 0
  state deliveries = 0
  state lastDelivered = ""
  action onInput(v: string):
    draft = v
    lastDelivered = v
    deliveries = deliveries + 1
  action serverRewrite:
    draft = ${JSON.stringify(SERVER_REWRITE)}
    serverRewrites = serverRewrites + 1
  action prependHebrew:
    draft = ${JSON.stringify(PREFIX_TEXT)} + draft
  view:
    column width=360:
      ${tag} id="field" direction="rtl" value=draft input=onInput aria-label="BiDi Draft" testId="bidi-field"
      button press=serverRewrite retainFocus=true testId="server-rewrite":
        text "Rewrite"
      button press=prependHebrew retainFocus=true testId="prepend-hebrew":
        text "Prepend"
      text draft testId="model-draft"
      text \`\${serverRewrites}\` testId="rewrites"
      text \`\${deliveries}\` testId="deliveries"
      text lastDelivered testId="last-delivered"
`;
}

describe('web RTL and BiDi IME composition refusal', () => {
  const products = new Map();
  let temp, publisher, browser;

  async function publish(kind, mode) {
    const dir = mkdtempSync(join(temp, `${kind}-${mode}-`));
    const out = join(dir, 'site');
    copyFileSync('apps/hello/app.json', join(dir, 'app.json'));
    writeFileSync(join(dir, 'app.contract'), bidiFieldSource(kind));
    const args = ['--static-web', 'build', dir, '--out', out, '--json'];
    if (mode === 'development') args.push('--dev');
    const cmd = Bun.spawn([publisher, ...args], {stdout: 'pipe', stderr: 'pipe'});
    const [stdout, stderr, status] = await Promise.all([
      new Response(cmd.stdout).text(),
      new Response(cmd.stderr).text(),
      cmd.exited,
    ]);
    expect(status, `static-web build failed (${kind}/${mode}): ${stderr || stdout}`).toBe(0);
    const result = JSON.parse(stdout);
    const messages = result.findings.map(f => f.message).join('\n');
    expect(result.findings, messages).toEqual([]);
    expect(existsSync(join(out, 'provenance.json')), `${kind}/${mode} provenance.json`).toBe(mode === 'development');
    return {kind, mode, out, html: readFileSync(join(out, 'index.html'), 'utf8')};
  }

  beforeAll(async () => {
    publisher = webPublisher();
    temp = mkdtempSync(resolve(tmpdir(), 'exact-rtl-bidi-'));
    for (const kind of kinds) {
      for (const mode of modes) {
        products.set(`${kind}/${mode}`, await publish(kind, mode));
      }
    }
  }, 120000);

  beforeEach(async () => {
    browser = await cdpBrowser();
  }, 60000);

  afterEach(async () => {
    await browser?.close();
    browser = null;
  });

  afterAll(() => {
    if (temp) rmSync(temp, {recursive: true, force: true});
  });

  async function withPage(product, run, mutate = html => html) {
    const html = mutate(product.html);
    const failedResponses = [];
    const server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      fetch(req) {
        const pathname = new URL(req.url).pathname;
        if (pathname === '/' || pathname === '/index.html') {
          return new Response(html, {headers: {'content-type': 'text/html; charset=utf-8'}});
        }
        if (pathname === '/favicon.ico') return new Response(null, {status: 204});
        const candidate = resolve(product.out, pathname.slice(1));
        if (!within(product.out, candidate)) {
          failedResponses.push(`403 ${pathname}`);
          return new Response(null, {status: 403});
        }
        const file = Bun.file(candidate);
        return file.exists().then(exists => {
          if (exists) return new Response(file);
          failedResponses.push(`404 ${pathname}`);
          return new Response(null, {status: 404});
        });
      },
    });
    let targetId;
    try {
      const page = await browser.page();
      targetId = page.targetId;
      const send = (method, params = {}) => browser.cdp.send(method, params, page.sessionId);
      const evaluate = async expression => {
        const response = await send('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
        if (response.exceptionDetails) throw Error(JSON.stringify(response.exceptionDetails));
        return response.result.value;
      };
      const clickTestId = async testId => {
        const rect = await evaluate(`(() => {
          const el = get(${JSON.stringify(testId)});
          if (!el) return null;
          const r = el.getBoundingClientRect();
          return {x: r.left + r.width / 2, y: r.top + r.height / 2, width: r.width, height: r.height};
        })()`);
        if (!rect || rect.width <= 0 || rect.height <= 0) {
          throw Error(`Element ${testId} has empty bounding rect: ${JSON.stringify(rect)}`);
        }
        const point = {x: rect.x, y: rect.y};
        await send('Input.dispatchMouseEvent', {type: 'mouseMoved', ...point});
        for (const type of ['mousePressed', 'mouseReleased']) {
          const buttons = type === 'mousePressed' ? 1 : 0;
          await send('Input.dispatchMouseEvent', {type, ...point, button: 'left', buttons, clickCount: 1});
        }
      };
      const snapshot = async () => {
        await evaluate(frames);
        const state = await evaluate(`(() => {
          const f = get('bidi-field');
          return {
            errors,
            localName: f.localName,
            focused: document.activeElement === f,
            direction: getComputedStyle(f).direction,
            parentDirection: getComputedStyle(f.parentElement).direction,
            value: f.value,
            start: f.selectionStart,
            end: f.selectionEnd,
            selDir: f.selectionDirection,
            model: get('model-draft').textContent,
            rewrites: Number(get('rewrites').textContent),
            deliveries: Number(get('deliveries').textContent),
            lastDelivered: get('last-delivered').textContent,
          };
        })()`);
        expect(state.errors, 'unexpected page error').toEqual([]);
        expect(failedResponses, 'unexpected HTTP failure').toEqual([]);
        expect(state, `${product.kind}/${product.mode}`).toMatchObject({
          localName: product.kind,
          focused: true,
          direction: 'rtl',
          parentDirection: 'ltr',
        });
        return state;
      };
      await send('Page.enable');
      await send('Runtime.enable');
      await send('Emulation.setDeviceMetricsOverride', {
        width: 480,
        height: 360,
        deviceScaleFactor: 1,
        mobile: false,
      });
      await send('Page.addScriptToEvaluateOnNewDocument', {
        source: `globalThis.errors = [];
          addEventListener('error', e => errors.push(e.message === 'Uncaught ' ? String(e.error) : e.message));
          addEventListener('unhandledrejection', e => errors.push(String(e.reason)));
          globalThis.get = id => document.querySelector('[data-testid="' + id + '"]');`,
      });
      await send('Page.navigate', {url: server.url.href});
      const targetOrigin = JSON.stringify(server.url.origin);
      await fixtureReady(
        {evaluate},
        'rtl-bidi-composition',
        `location.origin === ${targetOrigin} && typeof get === 'function' && document.readyState === 'complete' && !!get('bidi-field') && !!get('server-rewrite')`,
      );
      await run({evaluate, send, clickTestId, snapshot});
    } finally {
      try {
        if (targetId) await browser.cdp.send('Target.closeTarget', {targetId});
      } finally {
        await server.stop(true);
      }
    }
  }

  async function verifyMidCompositionProtection(product, mutate) {
    const {kind, mode} = product;
    await withPage(
      product,
      async ({evaluate, send, clickTestId, snapshot}) => {
        const compose = text => send('Input.imeSetComposition', {
          text, selectionStart: text.length, selectionEnd: text.length,
        });
        await evaluate(`(() => {
          const f = get('bidi-field');
          f.focus();
          f.setSelectionRange(${INSERT_OFFSET}, ${INSERT_OFFSET}, 'forward');
        })()`);
        expect(await snapshot()).toMatchObject({
          ...edit(INITIAL_TEXT, INSERT_OFFSET, 0),
          rewrites: 0,
          lastDelivered: '',
        });

        await compose(MARKED_TEXT);
        const marked = edit(EXPECTED_MARKED, INSERT_OFFSET + MARKED_TEXT.length, 1);
        expect(await snapshot()).toMatchObject(marked);

        await clickTestId('server-rewrite');
        await fixtureReady({evaluate}, 'mid-composition rewrite', "get('rewrites')?.textContent === '1'");

        const duringRewrite = await snapshot();
        if (
          duringRewrite.rewrites === 1 &&
          duringRewrite.value === SERVER_REWRITE &&
          duringRewrite.model === SERVER_REWRITE
        ) {
          throw Error(
            `mixed-direction composition overwritten during active IME: value=${duringRewrite.value} sel=${duringRewrite.start}:${duringRewrite.end} (${kind}/${mode})`,
          );
        }
        expect(duringRewrite).toMatchObject({...marked, model: SERVER_REWRITE, rewrites: 1});

        await send('Input.insertText', {text: COMMIT_TEXT});

        const committedEnd = INSERT_OFFSET + COMMIT_TEXT.length;
        const afterCommit = await snapshot();
        if (
          afterCommit.value === EXPECTED_COMMITTED &&
          afterCommit.model === EXPECTED_COMMITTED &&
          afterCommit.deliveries > 2
        ) {
          throw Error(
            `mixed-direction compositionend repeated delivery: value=${afterCommit.value} deliveries=${afterCommit.deliveries} (${kind}/${mode})`,
          );
        }
        expect(afterCommit).toMatchObject(edit(EXPECTED_COMMITTED, committedEnd, 2));

        const postCommitCaret = committedEnd + PREFIX_TEXT.length;
        await clickTestId('prepend-hebrew');
        await fixtureReady(
          {evaluate},
          'post-commit rewrite',
          `get('model-draft')?.textContent === ${JSON.stringify(POST_COMMIT_TEXT)}`,
        );
        const afterCommitRewrite = await snapshot();
        if (
          afterCommitRewrite.model === POST_COMMIT_TEXT &&
          afterCommitRewrite.value === EXPECTED_COMMITTED
        ) {
          throw Error(
            `mixed-direction commit left composition guard active: value=${afterCommitRewrite.value} model=${afterCommitRewrite.model} (${kind}/${mode})`,
          );
        }
        expect(afterCommitRewrite).toMatchObject({
          ...edit(POST_COMMIT_TEXT, postCommitCaret, 2),
          lastDelivered: EXPECTED_COMMITTED,
        });

        await compose(HEBREW_MARKED);
        const hebrewEnd = postCommitCaret + HEBREW_MARKED.length;
        const hebrew = edit(EXPECTED_HEBREW, hebrewEnd, 3);
        expect(await snapshot()).toMatchObject(hebrew);
        await send('Input.insertText', {text: HEBREW_MARKED});
        expect(await snapshot()).toMatchObject(hebrew);

        await compose(CANCEL_MARKED);
        expect(await snapshot()).toMatchObject(edit(EXPECTED_CANCEL_MARKED, hebrewEnd + CANCEL_MARKED.length, 4));
        await compose('');
        expect(await snapshot()).toMatchObject({...hebrew, deliveries: 5});

        const postCancelText = PREFIX_TEXT + EXPECTED_HEBREW;
        await clickTestId('prepend-hebrew');
        await fixtureReady(
          {evaluate},
          'post-cancel rewrite',
          `get('model-draft')?.textContent === ${JSON.stringify(postCancelText)}`,
        );
        expect(await snapshot()).toMatchObject({
          ...edit(postCancelText, hebrewEnd + PREFIX_TEXT.length, 5),
          lastDelivered: EXPECTED_HEBREW,
        });
      },
      mutate,
    );
  }

  async function verifyBidiSelectionCarry(product, mutate) {
    const {kind, mode} = product;
    await withPage(
      product,
      async ({evaluate, clickTestId, snapshot}) => {
        await clickTestId('server-rewrite');
        await fixtureReady({evaluate}, 'seed server rewrite', "get('rewrites')?.textContent === '1'");
        const selStart = SERVER_REWRITE.indexOf('Server');
        const selEnd = selStart + 'Server'.length;
        await evaluate(`(() => {
          const f = get('bidi-field');
          f.focus();
          f.setSelectionRange(${selStart}, ${selEnd}, 'backward');
        })()`);
        const before = await snapshot();
        expect(before).toMatchObject({
          value: SERVER_REWRITE,
          start: selStart,
          end: selEnd,
          selDir: 'backward',
          model: SERVER_REWRITE,
          rewrites: 1,
        });
        expect(before.value.slice(before.start, before.end)).toBe('Server');

        await clickTestId('prepend-hebrew');
        await fixtureReady(
          {evaluate},
          'hebrew prefix rewrite',
          `get('model-draft')?.textContent === ${JSON.stringify(PREFIX_TEXT + SERVER_REWRITE)}`,
        );

        const expectedText = PREFIX_TEXT + SERVER_REWRITE;
        const expectedStart = selStart + PREFIX_TEXT.length;
        const expectedEnd = selEnd + PREFIX_TEXT.length;
        const after = await snapshot();
        if (
          after.value === expectedText &&
          after.model === expectedText &&
          after.start === expectedText.length &&
          after.end === expectedText.length &&
          after.selDir !== 'backward'
        ) {
          throw Error(
            `mixed-direction selection clobbered on rewrite: sel=${after.start}:${after.end}:${after.selDir} expected=${expectedStart}:${expectedEnd}:backward (${kind}/${mode})`,
          );
        }
        expect(after).toMatchObject({
          value: expectedText,
          start: expectedStart,
          end: expectedEnd,
          selDir: 'backward',
          model: expectedText,
        });
        expect(after.value.slice(after.start, after.end)).toBe('Server');
      },
      mutate,
    );
  }

  test('active RTL and BiDi IME composition resists mid-composition overwrite, duplicate commit delivery, and stuck composing state', async () => {
    // Latin text in the incoming rewrite alone must not trigger the seed.
    const overwriteSeed = html =>
      once(
        html,
        'function controlRepair(n,write=false){if(n.composing||n._hold){',
        'function controlRepair(n,write=false){if((n.composing&&!/[A-Za-z]/.test(n.value))||n._hold){',
      );
    const repeatDeliverySeed = html =>
      once(html, 'if(n.composing){if(n._heard===p.value)return;n._heard=p.value;}', 'if(n.composing){}');
    const stuckComposingSeed = html => once(html, 'n.composing=false;', 'n.composing=!!e.data;');
    let releaseWitness = null;
    for (const kind of kinds) {
      for (const mode of modes) {
        const product = products.get(`${kind}/${mode}`);
        await verifyMidCompositionProtection(product);
        const message = await expectSeedRefusal(
          () => verifyMidCompositionProtection(product, overwriteSeed),
          `mixed-direction composition overwritten during active IME: value=${SERVER_REWRITE} sel=${OVERWRITE_CARRIED_CARET}:${OVERWRITE_CARRIED_CARET} (${kind}/${mode})`,
          `mid-composition overwrite seed (${kind}/${mode})`,
        );
        if (kind === 'input' && mode === 'release') releaseWitness = message;
        await expectSeedRefusal(
          () => verifyMidCompositionProtection(product, repeatDeliverySeed),
          `mixed-direction compositionend repeated delivery: value=${EXPECTED_COMMITTED} deliveries=3 (${kind}/${mode})`,
          `duplicate compositionend delivery seed (${kind}/${mode})`,
        );
        await expectSeedRefusal(
          () => verifyMidCompositionProtection(product, stuckComposingSeed),
          `mixed-direction commit left composition guard active: value=${EXPECTED_COMMITTED} model=${POST_COMMIT_TEXT} (${kind}/${mode})`,
          `stuck composing guard seed (${kind}/${mode})`,
        );
      }
    }
    console.info(`seed refused: bidi-repair-overwrites-composition :: ${releaseWitness}`);
  }, 60000);

  test('mixed-direction RTL selection survives reactive Hebrew prefix rewrite and refuses dropped selection carry', async () => {
    const mutate = html =>
      once(
        html,
        'n.setSelectionRange(carry(selectionStart),carry(selectionEnd),selectionDirection);',
        "n.setSelectionRange(n.value.length,n.value.length,'forward');",
      );
    const expectedText = PREFIX_TEXT + SERVER_REWRITE;
    for (const kind of kinds) {
      for (const mode of modes) {
        const product = products.get(`${kind}/${mode}`);
        await verifyBidiSelectionCarry(product);
        await expectSeedRefusal(
          () => verifyBidiSelectionCarry(product, mutate),
          `mixed-direction selection clobbered on rewrite: sel=${expectedText.length}:${expectedText.length}:forward expected=11:17:backward (${kind}/${mode})`,
          `selection carry seed (${kind}/${mode})`,
        );
      }
    }
  }, 60000);
});
