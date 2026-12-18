import {afterAll, afterEach, beforeAll, beforeEach, describe, expect, test} from 'bun:test';
import {copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {within} from '../../tools/browser/paths.mjs';
import {decodePng} from '../../tools/browser/png.mjs';
import {fixtureReady, webPublisher} from './support/browser.mjs';
import {once, rejectionMessage} from './support/differential.mjs';

const modes = ['release', 'development'];
const frames = 'new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))';

function pointInBox(x, y, box) {
  return x >= box.x && x <= box.x + box.width && y >= box.y && y <= box.y + box.height;
}

function assertSolidPatch(png, localX, localY, radius, [er, eg, eb], label) {
  const x0 = Math.max(0, Math.floor(localX) - radius);
  const y0 = Math.max(0, Math.floor(localY) - radius);
  const x1 = Math.min(png.width - 1, Math.floor(localX) + radius);
  const y1 = Math.min(png.height - 1, Math.floor(localY) + radius);
  expect(x1 - x0, `${label}: sampled patch width`).toBeGreaterThanOrEqual(radius * 2);
  expect(y1 - y0, `${label}: sampled patch height`).toBeGreaterThanOrEqual(radius * 2);
  for (let y = y0; y <= y1; y++) {
    for (let x = x0; x <= x1; x++) {
      const idx = (y * png.width + x) * 4;
      const r = png.data[idx];
      const g = png.data[idx + 1];
      const b = png.data[idx + 2];
      const a = png.data[idx + 3];
      if (Math.abs(r - er) > 4 || Math.abs(g - eg) > 4 || Math.abs(b - eb) > 4 || a !== 255) {
        throw Error(
          `${label}: pixel (${x},${y}) was rgba(${r},${g},${b},${a}), expected solid rgb(${er},${eg},${eb})`,
        );
      }
    }
  }
}

const dialogSource = `component App:
  state covered = 0
  state modal = 0
  action hitCovered:
    covered = covered + 1
  action hitModal:
    modal = modal + 1
  action openCover:
    showModal("cover-dialog")
  view:
    column position="relative" width=360 height=280:
      button press=hitCovered position="absolute" left=24 top=24 width=140 height=48 testId="covered-target":
        text "Covered"
      button press=openCover position="absolute" left=24 top=96 width=140 height=48 testId="open-modal":
        text "Open Modal"
      text \`\${covered}\` testId="covered-count"
      text \`\${modal}\` testId="modal-count"
      dialog id="cover-dialog" position="absolute" left=320 top=200 margin=0 testId="cover-dialog":
        column width=220 height=120:
          button press=hitModal width=140 height=44 testId="modal-action":
            text "Inside Modal"
          button commandfor="cover-dialog" command="close" width=140 height=44 testId="close-modal":
            text "Close Modal"
`;

const routeModalSource = `routes nav:
  tab home "/" render=build:
    sheet "/sheet" render=build
  notfound render=build
component App:
  state covered = 0
  state sheetClicks = 0
  action hitCovered:
    covered = covered + 1
  action hitSheet:
    sheetClicks = sheetClicks + 1
  action openSheet:
    nav = push(nav, "/sheet")
  action back:
    nav = back(nav)
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=\`\${top(nav).id}\` navigate=follow position="relative" min-height=360:
      if top(nav).name == "notfound":
        text "Missing"
      for visit in stack(nav) key=visit.id:
        if visit.name == "home":
          column navigationKey=\`\${visit.id}\` position="absolute" inset=0 testId="home-pane":
            head title="Home"
            button press=hitCovered position="absolute" left=16 top=16 width=140 height=48 testId="covered-route-target":
              text "Covered Route"
            button press=openSheet position="absolute" left=16 top=84 width=140 height=48 testId="open-sheet":
              text "Open Sheet"
            text \`\${covered}\` testId="route-covered-count"
        if visit.name == "sheet":
          column navigationKey=\`\${visit.id}\` navigationPresentation="modal" position="absolute" left=0 right=0 top=160 bottom=0 testId="sheet-pane":
            head title="Sheet"
            text \`\${covered}\` testId="sheet-covered-count"
            text \`\${sheetClicks}\` testId="sheet-count"
            button press=hitSheet position="absolute" left=16 top=20 width=140 height=44 testId="sheet-action":
              text "Inside Sheet"
            button press=back position="absolute" left=16 top=76 width=140 height=44 testId="close-sheet":
              text "Close Sheet"
`;

function siblingSource(withCover) {
  const cover = withCover
    ? `      column position="absolute" left=16 top=16 width=160 height=64 padding=4 background-color="#dc2626" testId="opaque-cover":
        text "Cover" color="#ffffff"\n`
    : '';
  return `component App:
  state covered = 0
  action hitCovered:
    covered = covered + 1
  view:
    column position="relative" width=320 height=200 background-color="#ffffff":
      button press=hitCovered position="absolute" left=24 top=24 width=140 height=48 padding=4 background-color="#007aff" color="#ffffff" testId="covered-target":
        text "Go"
${cover}      text \`\${covered}\` testId="covered-count"
`;
}

describe('web pointer occlusion bypass refusal', () => {
  let temp, publisher, browser;
  const built = new Map();

  beforeAll(() => {
    temp = mkdtempSync(resolve(tmpdir(), 'exact-pointer-occlusion-'));
    publisher = webPublisher();
  });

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

  async function publish(name, mode, source) {
    const key = `${name}:${mode}`;
    if (built.has(key)) return built.get(key);
    const dir = mkdtempSync(join(temp, `${name}-${mode}-`));
    const out = join(dir, 'site');
    copyFileSync('apps/hello/app.json', join(dir, 'app.json'));
    writeFileSync(join(dir, 'app.contract'), source);
    const args = ['--static-web', 'build', dir, '--out', out, '--json'];
    if (mode === 'development') args.push('--dev');
    const cmd = Bun.spawn([publisher, ...args], {stdout: 'pipe', stderr: 'pipe'});
    const [stdout, stderr, status] = await Promise.all([
      new Response(cmd.stdout).text(),
      new Response(cmd.stderr).text(),
      cmd.exited,
    ]);
    expect(status, `static-web build failed (${name}/${mode}): ${stderr || stdout}`).toBe(0);
    const result = JSON.parse(stdout);
    const messages = (result.findings ?? []).map(f => f.message).join('\n');
    expect(result.findings ?? [], messages).toEqual([]);
    const product = {out, html: readFileSync(join(out, 'index.html'), 'utf8')};
    built.set(key, product);
    return product;
  }

  async function withPage(product, run, {mutate = html => html, readySignal} = {}) {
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
      const assertCleanPage = async () => {
        expect(await evaluate('errors'), 'unexpected page error').toEqual([]);
        expect(failedResponses, 'unexpected HTTP failure').toEqual([]);
      };
      const clickPoint = async (x, y) => {
        await evaluate('globalThis.lastClick = null');
        await send('Input.dispatchMouseEvent', {type: 'mouseMoved', x, y, button: 'none', buttons: 0});
        await send('Input.dispatchMouseEvent', {type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1});
        await send('Input.dispatchMouseEvent', {type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1});
        await evaluate(frames);
        const click = await evaluate('globalThis.lastClick');
        expect(click?.isTrusted, `expected a trusted click at (${x}, ${y})`).toBe(true);
        return click.testId;
      };
      const boxOf = async testId => {
        const rect = await evaluate(`(() => {
          const el = get(${JSON.stringify(testId)});
          if (!el) return null;
          const r = el.getBoundingClientRect();
          return {x: r.left, y: r.top, width: r.width, height: r.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2};
        })()`);
        if (!rect || rect.width <= 0 || rect.height <= 0) {
          throw Error(`Element ${testId} has empty bounding rect: ${JSON.stringify(rect)}`);
        }
        return rect;
      };
      const clickControl = async id => {
        const box = await boxOf(id);
        expect(await clickPoint(box.cx, box.cy)).toBe(id);
        return box;
      };
      await send('Page.enable');
      await send('Runtime.enable');
      await send('Emulation.setDeviceMetricsOverride', {
        width: 640,
        height: 480,
        deviceScaleFactor: 1,
        mobile: false,
      });
      await send('Page.addScriptToEvaluateOnNewDocument', {
        source: `globalThis.errors = [];
          addEventListener('error', e => errors.push(e.message === 'Uncaught ' ? String(e.error) : e.message));
          addEventListener('unhandledrejection', e => errors.push(String(e.reason)));
          document.addEventListener('click', event => {
            globalThis.lastClick = {
              isTrusted: event.isTrusted,
              testId: event.target.closest('[data-testid]')?.dataset.testid ?? null,
            };
          }, true);
          globalThis.get = id => document.querySelector('[data-testid="' + id + '"]');`,
      });
      await send('Page.navigate', {url: server.url.href});
      await fixtureReady({evaluate}, 'pointer-occlusion', `document.readyState === 'complete' && (${readySignal})`);
      await evaluate(frames);
      const result = await run({evaluate, send, clickPoint, clickControl, boxOf, assertCleanPage});
      await assertCleanPage();
      return result;
    } finally {
      try {
        if (targetId) await browser.cdp.send('Target.closeTarget', {targetId}).catch(() => {});
      } finally {
        await server.stop(true);
      }
    }
  }

  async function verifyModalDialogOcclusion(mode, {mutate} = {}) {
    const product = await publish('dialog', mode, dialogSource);
    await withPage(
      product,
      async ({evaluate, clickPoint, clickControl, boxOf, assertCleanPage}) => {
        const covered = await clickControl('covered-target');
        await fixtureReady({evaluate}, 'baseline covered click', "get('covered-count')?.textContent === '1'");

        await clickControl('open-modal');
        await fixtureReady({evaluate}, 'modal open', "!!get('cover-dialog')?.open");
        await evaluate(frames);

        const dialog = await boxOf('cover-dialog');
        expect(pointInBox(covered.cx, covered.cy, dialog), 'covered target must sit outside dialog box').toBe(false);
        expect(await evaluate("get('covered-count').textContent")).toBe('1');

        const hit = await clickPoint(covered.cx, covered.cy);
        await assertCleanPage();
        const afterCoveredClick = await evaluate("get('covered-count').textContent");
        if (afterCoveredClick === '2' && hit === 'covered-target') {
          throw Error(`pointer input bypassed modal cover and activated covered-target (${mode})`);
        }
        expect(hit).toBe('cover-dialog');
        expect(afterCoveredClick, `unexpected covered-count after blocked modal click (${mode})`).toBe('1');
        if (!(await evaluate("get('cover-dialog').matches(':modal')"))) {
          throw Error(`cover-dialog opened without top-layer modal inertness (${mode})`);
        }

        await clickControl('modal-action');
        await fixtureReady({evaluate}, 'modal action', "get('modal-count')?.textContent === '1'");

        await clickControl('close-modal');
        await fixtureReady({evaluate}, 'modal close', "!get('cover-dialog')?.open");
        await evaluate(frames);

        expect(await clickPoint(covered.cx, covered.cy)).toBe('covered-target');
        await fixtureReady({evaluate}, 'post-close click', "get('covered-count')?.textContent === '2'");
      },
      {mutate, readySignal: "!!get('covered-target')?.onclick && !!get('open-modal')?.onclick"},
    );
  }

  async function verifyRouteModalOcclusion(mode, {mutate} = {}) {
    const product = await publish('route-modal', mode, routeModalSource);
    await withPage(
      product,
      async ({evaluate, clickPoint, clickControl, boxOf, assertCleanPage}) => {
        const covered = await clickControl('covered-route-target');
        await fixtureReady({evaluate}, 'route baseline click', "get('route-covered-count')?.textContent === '1'");

        await clickControl('open-sheet');
        await fixtureReady({evaluate}, 'sheet open', "location.pathname === '/sheet' && !!get('sheet-action')?.onclick");
        await evaluate(frames);

        const sheet = await boxOf('sheet-pane');
        expect(pointInBox(covered.cx, covered.cy, sheet), 'inert route target must sit outside modal sheet box').toBe(
          false,
        );
        expect(await evaluate("get('sheet-covered-count').textContent")).toBe('1');

        const hit = await clickPoint(covered.cx, covered.cy);
        await assertCleanPage();
        const afterCoveredClick = await evaluate("get('sheet-covered-count').textContent");
        if (afterCoveredClick === '2' && hit === 'covered-route-target') {
          throw Error(`pointer input bypassed modal route cover and activated covered-route-target (${mode})`);
        }
        expect(hit).not.toBe('covered-route-target');
        expect(afterCoveredClick, `unexpected sheet-covered-count after blocked route click (${mode})`).toBe('1');
        if (!(await evaluate("!!get('home-pane')?.inert"))) {
          throw Error(`covered home route pane lost inert protection (${mode})`);
        }

        await clickControl('sheet-action');
        await fixtureReady({evaluate}, 'sheet action', "get('sheet-count')?.textContent === '1'");

        await clickControl('close-sheet');
        await fixtureReady({evaluate}, 'sheet close', "location.pathname === '/' && !get('home-pane')?.inert");
        await evaluate(frames);

        expect(await evaluate("get('route-covered-count').textContent")).toBe('1');
        expect(await clickPoint(covered.cx, covered.cy)).toBe('covered-route-target');
        await fixtureReady({evaluate}, 'post-sheet click', "get('route-covered-count')?.textContent === '2'");
      },
      {mutate, readySignal: "!!get('covered-route-target')?.onclick && !!get('open-sheet')?.onclick"},
    );
  }

  async function captureUncoveredSiblingBaseline(mode) {
    const uncoveredProduct = await publish('sibling-uncovered', mode, siblingSource(false));
    return withPage(
      uncoveredProduct,
      async ({evaluate, send, clickPoint, boxOf}) => {
        const covered = await boxOf('covered-target');
        const clip = {
          x: Math.floor(covered.x),
          y: Math.floor(covered.y),
          width: Math.floor(covered.width),
          height: Math.floor(covered.height),
          scale: 1,
        };
        const clickX = covered.x + covered.width * 0.75;
        const clickY = covered.y + covered.height * 0.5;
        const png = decodePng(Buffer.from((await send('Page.captureScreenshot', {format: 'png', clip})).data, 'base64'));
        assertSolidPatch(png, clickX - clip.x, clickY - clip.y, 6, [0, 122, 255], `uncovered baseline (${mode})`);
        expect(await evaluate("get('covered-count').textContent")).toBe('0');

        const hit = await clickPoint(clickX, clickY);
        await fixtureReady({evaluate}, 'uncovered positive click', "get('covered-count')?.textContent === '1'");
        expect(hit).toBe('covered-target');
        return {clip, clickX, clickY};
      },
      {readySignal: "!!get('covered-target')?.onclick"},
    );
  }

  async function verifyOpaqueSiblingCoverOcclusion(mode, baseline, {mutate} = {}) {
    const coveredProduct = await publish('sibling-covered', mode, siblingSource(true));
    await withPage(
      coveredProduct,
      async ({evaluate, send, clickPoint, boxOf, assertCleanPage}) => {
        const covered = await boxOf('covered-target');
        const clip = {
          x: Math.floor(covered.x),
          y: Math.floor(covered.y),
          width: Math.floor(covered.width),
          height: Math.floor(covered.height),
          scale: 1,
        };
        expect(clip).toEqual(baseline.clip);
        expect(await evaluate("get('covered-count').textContent")).toBe('0');

        const png = decodePng(Buffer.from((await send('Page.captureScreenshot', {format: 'png', clip})).data, 'base64'));
        assertSolidPatch(
          png,
          baseline.clickX - clip.x,
          baseline.clickY - clip.y,
          6,
          [220, 38, 38],
          `opaque cover (${mode})`,
        );

        const hit = await clickPoint(baseline.clickX, baseline.clickY);
        await assertCleanPage();
        const clicks = await evaluate("get('covered-count').textContent");
        if (clicks === '1' && hit === 'covered-target') {
          throw Error(`pointer input bypassed opaque cover and activated covered-target (${mode})`);
        }
        expect(hit).toBe('opaque-cover');
        expect(clicks, `unexpected covered-count after blocked cover click (${mode})`).toBe('0');
        const hitTop = await evaluate(`(() => {
          const top = document.elementsFromPoint(${baseline.clickX}, ${baseline.clickY})[0];
          return top?.closest('[data-testid]')?.getAttribute('data-testid') ?? null;
        })()`);
        if (hitTop !== 'opaque-cover') {
          throw Error(`elementsFromPoint bypassed opaque-cover and hit ${hitTop} (${mode})`);
        }
      },
      {mutate, readySignal: "!!get('covered-target')?.onclick && !!get('opaque-cover')"},
    );
  }

  test('modal dialog blocks trusted pointer hits to covered controls and refuses non-modal seed', async () => {
    const mutate = html => once(html, 'e.showModal();', 'e.show();');
    let releaseRefusal = null;
    for (const mode of modes) {
      await verifyModalDialogOcclusion(mode);
      const message = await rejectionMessage(verifyModalDialogOcclusion(mode, {mutate}));
      expect(message).toBe(`pointer input bypassed modal cover and activated covered-target (${mode})`);
      if (mode === 'release') releaseRefusal = message;
    }
    console.info(`seed refused: dialog-show-non-modal :: ${releaseRefusal}`);
  }, 60000);

  test('inactive route behind modal route pane blocks trusted pointer hits and refuses dropped-inert seed', async () => {
    const mutate = html => once(html, 'node.inert=inert;', '');
    for (const mode of modes) {
      await verifyRouteModalOcclusion(mode);
      const message = await rejectionMessage(verifyRouteModalOcclusion(mode, {mutate}));
      expect(message).toBe(`pointer input bypassed modal route cover and activated covered-route-target (${mode})`);
    }
  }, 60000);

  test('opaque foreground cover blocks trusted pointer hits and refuses pointer-events:none bypass seed', async () => {
    const mutate = html =>
      once(
        html,
        '</head>',
        '<style>[data-testid="opaque-cover"]{pointer-events:none!important}</style></head>',
      );
    for (const mode of modes) {
      const baseline = await captureUncoveredSiblingBaseline(mode);
      await verifyOpaqueSiblingCoverOcclusion(mode, baseline);
      const message = await rejectionMessage(verifyOpaqueSiblingCoverOcclusion(mode, baseline, {mutate}));
      expect(message).toBe(`pointer input bypassed opaque cover and activated covered-target (${mode})`);
    }
  }, 60000);
});
