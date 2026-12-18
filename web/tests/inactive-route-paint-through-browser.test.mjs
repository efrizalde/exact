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
const PANE_RGB = [253, 224, 71];
const BEACON_RGB = [219, 39, 119];
const DETAIL_MARKER_RGB = [37, 99, 235];
const CLEAN_BG_RGB = [255, 255, 255];

function findPatchMismatch(png, localX, localY, radius, [er, eg, eb]) {
  const x0 = Math.max(0, Math.floor(localX) - radius);
  const y0 = Math.max(0, Math.floor(localY) - radius);
  const x1 = Math.min(png.width - 1, Math.floor(localX) + radius);
  const y1 = Math.min(png.height - 1, Math.floor(localY) + radius);
  if (x1 - x0 < radius * 2 || y1 - y0 < radius * 2) {
    return `patch bounds (${x0}..${x1}, ${y0}..${y1}) narrower than diameter ${radius * 2}`;
  }
  for (let y = y0; y <= y1; y++) {
    for (let x = x0; x <= x1; x++) {
      const idx = (y * png.width + x) * 4;
      const r = png.data[idx];
      const g = png.data[idx + 1];
      const b = png.data[idx + 2];
      const a = png.data[idx + 3];
      if (Math.abs(r - er) > 4 || Math.abs(g - eg) > 4 || Math.abs(b - eb) > 4 || a !== 255) {
        return `pixel (${x},${y}) was rgba(${r},${g},${b},${a}), expected solid rgb(${er},${eg},${eb})`;
      }
    }
  }
  return null;
}

function patchMatchesColor(png, localX, localY, radius, expectedRgb) {
  return findPatchMismatch(png, localX, localY, radius, expectedRgb) === null;
}

function assertSolidPatch(png, localX, localY, radius, expectedRgb, label) {
  const mismatch = findPatchMismatch(png, localX, localY, radius, expectedRgb);
  if (mismatch) throw Error(`${label}: ${mismatch}`);
}

function countDifferingPixels(a, b) {
  expect(a.width, 'reference width mismatch').toBe(b.width);
  expect(a.height, 'reference height mismatch').toBe(b.height);
  let differing = 0;
  for (let i = 0; i < a.data.length; i += 4) {
    if (
      a.data[i] !== b.data[i] ||
      a.data[i + 1] !== b.data[i + 1] ||
      a.data[i + 2] !== b.data[i + 2] ||
      a.data[i + 3] !== b.data[i + 3]
    ) {
      differing++;
    }
  }
  return differing;
}

function routeSource({split, width, height}) {
  const splitAttr = split ? ' navigationSplit=280' : '';
  return `routes nav:
  tab home "/" render=build:
    detail "/detail" render=build
  notfound render=build
component App:
  action openDetail:
    nav = push(nav, "/detail")
  action back:
    nav = back(nav)
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=\`\${top(nav).id}\` navigate=follow position="relative" width=${width} height=${height}:
      if top(nav).name == "notfound":
        text "Missing"
      for visit in stack(nav) key=visit.id:
        if visit.name == "home":
          column navigationKey=\`\${visit.id}\`${splitAttr} position="absolute" inset=0 background-color="#fde047" testId="home-pane":
            head title="Home"
            button press=openDetail position="absolute" left=20 top=20 width=140 height=44 testId="open-detail":
              text "Open Detail"
            column position="absolute" left=40 top=100 width=240 height=120 background-color="#db2777" visibility="visible" testId="inactive-beacon":
              text ""
        if visit.name == "detail":
          column navigationKey=\`\${visit.id}\` position="absolute" inset=0 testId="detail-pane":
            head title="Detail"
            button press=back position="absolute" left=20 top=20 width=140 height=44 testId="go-back":
              text "Back"
            column position="absolute" left=40 top=250 width=200 height=60 background-color="#2563eb" testId="detail-marker":
              text ""
`;
}

function detailOnlyReferenceSource({width, height}) {
  return `component App:
  state clicks = 0
  action noop:
    clicks = clicks + 1
  view:
    main position="relative" width=${width} height=${height}:
      column position="absolute" inset=0 testId="detail-pane":
        button press=noop position="absolute" left=20 top=20 width=140 height=44 testId="go-back":
          text "Back"
        column position="absolute" left=40 top=250 width=200 height=60 background-color="#2563eb" testId="detail-marker":
          text ""
`;
}

describe('web inactive-route paint-through refusal', () => {
  let temp, publisher, browser;

  beforeAll(() => {
    publisher = webPublisher();
    temp = mkdtempSync(resolve(tmpdir(), 'exact-inactive-paint-through-'));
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

  async function publish(name, mode, source) {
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
    return {out, html: readFileSync(join(out, 'index.html'), 'utf8')};
  }

  async function withPage(
    product,
    run,
    {mutate = html => html, viewport, readySignal},
  ) {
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
      const parkPointer = async () => {
        await send('Input.dispatchMouseEvent', {
          type: 'mouseMoved',
          x: viewport.width - 1,
          y: viewport.height - 1,
          button: 'none',
          buttons: 0,
        });
      };
      const clickPoint = async (x, y) => {
        await send('Input.dispatchMouseEvent', {type: 'mouseMoved', x, y, button: 'none', buttons: 0});
        await send('Input.dispatchMouseEvent', {type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1});
        await send('Input.dispatchMouseEvent', {type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1});
        await parkPointer();
      };
      const boxOf = async testId => {
        const rect = await evaluate(`(() => {
          const el = document.querySelector('[data-testid=${JSON.stringify(testId)}]');
          if (!el) return null;
          const r = el.getBoundingClientRect();
          return {x: r.left, y: r.top, width: r.width, height: r.height, cx: r.left + r.width / 2, cy: r.top + r.height / 2};
        })()`);
        if (!rect || rect.width <= 0 || rect.height <= 0) {
          throw Error(`Element ${testId} has empty bounding rect: ${JSON.stringify(rect)}`);
        }
        return rect;
      };
      const captureClip = async clip => {
        await parkPointer();
        await evaluate(frames);
        const shot = await send('Page.captureScreenshot', {format: 'png', clip});
        await assertCleanPage();
        return decodePng(Buffer.from(shot.data, 'base64'));
      };
      await send('Page.enable');
      await send('Runtime.enable');
      await send('Emulation.setDeviceMetricsOverride', {
        width: viewport.width,
        height: viewport.height,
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
        'inactive-route-paint-through',
        `location.origin === ${targetOrigin} && typeof get === 'function' && document.readyState === 'complete' && (${readySignal})`,
      );
      await evaluate(frames);
      const result = await run({evaluate, clickPoint, boxOf, captureClip});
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

  async function captureDetailReference(name, mode, viewport, clip, samplePoints) {
    const product = await publish(`${name}-ref`, mode, detailOnlyReferenceSource(viewport));
    return withPage(
      product,
      async ({evaluate, captureClip}) => {
        expect(await evaluate("!!get('home-pane')")).toBe(false);
        expect(await evaluate("!!get('inactive-beacon')")).toBe(false);
        const png = await captureClip(clip);
        assertSolidPatch(png, samplePoints.beaconX, samplePoints.beaconY, 6, CLEAN_BG_RGB, `${name} clean ref beacon (${mode})`);
        assertSolidPatch(png, samplePoints.paneX, samplePoints.paneY, 6, CLEAN_BG_RGB, `${name} clean ref pane (${mode})`);
        assertSolidPatch(png, samplePoints.detailX, samplePoints.detailY, 6, DETAIL_MARKER_RGB, `${name} clean ref detail (${mode})`);
        return png;
      },
      {viewport, readySignal: "!!get('detail-pane') && !!get('go-back') && !!get('detail-marker')"},
    );
  }

  async function verifyRoutePaintThrough(
    product,
    {mode, viewport, split, mutate, reference, diagnostic},
  ) {
    return withPage(
      product,
      async ({evaluate, clickPoint, boxOf, captureClip}) => {
        const home = await boxOf('home-pane');
        const openDetail = await boxOf('open-detail');
        const beacon = await boxOf('inactive-beacon');
        const clip = {
          x: Math.floor(home.x),
          y: Math.floor(home.y),
          width: Math.floor(home.width),
          height: Math.floor(home.height),
          scale: 1,
        };
        const samplePoints = {
          beaconX: beacon.cx - clip.x,
          beaconY: beacon.cy - clip.y,
          paneX: Math.min(clip.width - 20, Math.floor(beacon.x + beacon.width + 32 - clip.x)),
          paneY: beacon.cy - clip.y,
          detailX: 0,
          detailY: 0,
        };
        if (reference) expect(clip).toEqual(reference.clip);

        const homePng = await captureClip(clip);
        assertSolidPatch(homePng, samplePoints.beaconX, samplePoints.beaconY, 6, BEACON_RGB, `active home beacon (${mode})`);
        assertSolidPatch(homePng, samplePoints.paneX, samplePoints.paneY, 6, PANE_RGB, `active home pane (${mode})`);

        await clickPoint(openDetail.cx, openDetail.cy);
        await fixtureReady(
          {evaluate},
          'detail active',
          "location.pathname === '/detail' && !!get('go-back') && !!get('detail-marker')",
        );

        const detailMarker = await boxOf('detail-marker');
        samplePoints.detailX = detailMarker.cx - clip.x;
        samplePoints.detailY = detailMarker.cy - clip.y;

        expect(await evaluate("!!get('home-pane') && !!get('inactive-beacon')")).toBe(true);
        if (split) {
          expect(await evaluate("get('home-pane')?.getAttribute('data-route-list')")).toBe('280');
          expect(await evaluate("get('home-pane')?.getAttribute('data-route-top')")).toBe('false');
        } else {
          expect(await evaluate("!!get('home-pane')?.inert")).toBe(true);
        }
        const detailPng = await captureClip(clip);
        assertSolidPatch(detailPng, samplePoints.detailX, samplePoints.detailY, 6, DETAIL_MARKER_RGB, `active /detail marker (${mode})`);

        const beaconLeaked = patchMatchesColor(detailPng, samplePoints.beaconX, samplePoints.beaconY, 6, BEACON_RGB);
        const paneLeaked = patchMatchesColor(detailPng, samplePoints.paneX, samplePoints.paneY, 6, PANE_RGB);
        const leaked = beaconLeaked && paneLeaked;
        if (reference) {
          const diffPixels = countDifferingPixels(detailPng, reference.png);
          if (leaked && diffPixels > 0) {
            throw Error(diagnostic);
          }
          expect(diffPixels, `active /detail presented image diverged from clean reference (${mode})`).toBe(0);
        } else if (leaked) {
          throw Error(diagnostic);
        }

        assertSolidPatch(detailPng, samplePoints.beaconX, samplePoints.beaconY, 6, CLEAN_BG_RGB, `active /detail beacon (${mode})`);
        assertSolidPatch(detailPng, samplePoints.paneX, samplePoints.paneY, 6, CLEAN_BG_RGB, `active /detail pane (${mode})`);
        const goBack = await boxOf('go-back');
        await clickPoint(goBack.cx, goBack.cy);
        await fixtureReady({evaluate}, 'back to home', "location.pathname === '/' && !!get('open-detail')");
        if (split) {
          expect(await evaluate("get('home-pane')?.getAttribute('data-route-top')")).toBe('true');
        } else {
          expect(await evaluate("!!get('home-pane')?.inert")).toBe(false);
        }

        const restoredPng = await captureClip(clip);
        assertSolidPatch(restoredPng, samplePoints.beaconX, samplePoints.beaconY, 6, BEACON_RGB, `restored home beacon (${mode})`);
        assertSolidPatch(restoredPng, samplePoints.paneX, samplePoints.paneY, 6, PANE_RGB, `restored home pane (${mode})`);
        return {clip, samplePoints, detailPng};
      },
      {mutate, viewport, readySignal: "!!get('open-detail') && !!get('inactive-beacon')"},
    );
  }

  async function runPaintThroughScenario({name, viewport, split, diagnosticPrefix}) {
    const selector = split
      ? '@media (width<900px){[data-route-list][data-route-top=false]'
      : '[data-route-pane=""][inert]';
    // Expose the covered pane without changing its input or navigation state.
    const mutate = html => once(html,
      `${selector}{clip-path:polygon(0 0)!important`,
      `${selector}{visibility:visible!important`,
    );
    let releaseRefusal = null;
    for (const mode of modes) {
      const product = await publish(name, mode, routeSource({split, ...viewport}));
      const diagnostic = `${diagnosticPrefix} (${mode})`;
      const honest = await verifyRoutePaintThrough(product, {mode, viewport, split, diagnostic});
      const referencePng = await captureDetailReference(name, mode, viewport, honest.clip, honest.samplePoints);
      expect(
        countDifferingPixels(honest.detailPng, referencePng),
        `honest active /detail presented image diverged from clean reference (${name}/${mode})`,
      ).toBe(0);
      const reference = {clip: honest.clip, png: referencePng};
      const message = await rejectionMessage(
        verifyRoutePaintThrough(product, {mode, viewport, split, mutate, reference, diagnostic}),
      );
      expect(message, `${name} paint-through seed (${mode})`).toBe(diagnostic);
      if (mode === 'release') releaseRefusal = message;
    }
    return releaseRefusal;
  }

  test('pushed route hides inactive stack pane in presented Chrome screenshot and refuses paint-through seed', async () => {
    const releaseRefusal = await runPaintThroughScenario({
      name: 'stack-route',
      viewport: {width: 480, height: 360},
      split: false,
      diagnosticPrefix: 'inactive route painted through active /detail route',
    });
    console.info(`seed refused: inactive-route-visibility-visible :: ${releaseRefusal}`);
  }, 60000);

  test('narrow split route hides inactive list pane and visible descendant in presented Chrome screenshot and refuses paint-through seed', async () => {
    await runPaintThroughScenario({
      name: 'split-route',
      viewport: {width: 390, height: 520},
      split: true,
      diagnosticPrefix: 'inactive split route painted through active /detail route',
    });
  }, 60000);
});
