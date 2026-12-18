import {afterAll, beforeAll, expect, test} from 'bun:test';
import {chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {chromium, chromiumSandboxArgs} from '../../tools/browser/launch.mjs';
import {tool} from '../../tools/browser/paths.mjs';
import {
  assertExecutableFile,
  assertExpectedTranscript,
  assertNoRuntimeErrors,
  assertPublicationModeSurface,
  captureAsyncError,
  captureError,
  compareBrowserTranscripts,
  createHtmlScriptExtractor,
  LAYOUT_TOLERANCE_PX,
  replaceOnce,
} from './multi-browser-divergence-helpers.mjs';

const ROOT = resolve(import.meta.dir, '../..');
const MODES = ['release', 'development'];
const SEED_NAME = 'chrome-platform-divergence';
const PEER_ENGINE = process.env.EXACT_DIVERGENCE_PEER || (process.platform === 'darwin' ? 'webkit' : 'firefox');
if (!['firefox', 'webkit'].includes(PEER_ENGINE)) {
  throw new Error(`EXACT_DIVERGENCE_PEER must be "firefox" or "webkit", got ${JSON.stringify(PEER_ENGINE)}`);
}
const VIEWPORT = {width: 1024, height: 768};

const DIVERGENCE_APP = `routes nav:
  tab home "/":
    detail "/detail"
  tab other "/other"

component App:
  state draft = ""
  state accepted = false
  state dialogCount = 0
  action writeDraft(v: string):
    draft = v
  action toggleAccepted:
    accepted = !accepted
  action openConfirm:
    dialogCount = dialogCount + 1
    showModal("confirm-dialog")
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  action pick(name: string):
    nav = select(nav, name)
  view:
    main display="flex" flex-direction="column" width=360 padding=16 gap=12 navigationKey=\`\${top(nav).id}\` navigationBack="back":
      row role="tablist" gap=8:
        button "Home" role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home") width=120 height=40 testId="tab-home"
        button "Other" role="tab" aria-controls="panel-other" aria-selected=(nav.tab == "other") press=pick("other") width=120 height=40 testId="tab-other"
      for t in nav.tabs key=t.name:
        column role="tabpanel" id=\`panel-\${t.name}\`:
          for e in t.stack key=e.id:
            column navigationKey=\`\${e.id}\` gap=12 width=328:
              if e.name == "home":
                h1 "Home Workspace" height=36 testId="home-heading"
                input id="draft-field" aria-label="Draft" value=draft input=writeDraft width=320 height=40 border-width=1 border-style="solid" border-color="#94a3b8" padding=0 testId="draft-input"
                text \`Draft: \${draft}\` height=24 testId="draft-mirror"
                button (accepted ? "Accepted" : "Pending") role="checkbox" aria-checked=accepted press=toggleAccepted width=320 height=44 testId="accept-toggle"
                button "Open Dialog" press=openConfirm width=320 height=44 testId="open-dialog"
                text \`Dialog opens: \${dialogCount}\` height=24 testId="dialog-count"
                button "Open Detail" press=openDetail width=320 height=44 testId="open-detail"
                column width=320 height=48 background-color="#1d4ed8" testId="card-a":
                  text "Card A" color="#ffffff"
                column width=320 height=48 background-color="#0d9488" testId="card-b":
                  text "Card B" color="#ffffff"
                dialog id="confirm-dialog" role="alertdialog" aria-label="Confirm Draft" testId="confirm-dialog":
                  text "Confirm Draft" testId="dialog-heading"
                  button "Close Dialog" command="close" commandfor="confirm-dialog" width=180 height=40 testId="close-dialog"
              elif e.name == "detail":
                h1 "Detail View" height=36 testId="detail-heading"
                text \`Detail draft: \${draft}\` height=24 testId="detail-draft"
                button "Go Back" id="back" press=goBack width=320 height=44 testId="go-back"
                column width=320 height=64 background-color="#1d4ed8" testId="detail-card":
                  text "Detail Card" color="#ffffff"
              else:
                h1 "Other Tab" height=36 testId="other-heading"
                text \`Other status: \${accepted ? "Accepted" : "Pending"}\` height=24 testId="other-status"
                column width=320 height=56 background-color="#0d9488" testId="other-card":
                  text "Other Card" color="#ffffff"
`;

function mutatePublicationHtml(html, seed, mode) {
  if (!seed) return html;
  const isChromeExpr = '/\\b(?:Headless)?Chrome\\//.test(navigator.userAgent)';
  if (seed === SEED_NAME) {
    return replaceOnce(
      html,
      'function routeCapture(){',
      `function routeCapture(){if(${isChromeExpr})return;`,
      `${seed} (${mode})`,
    );
  }
  if (seed === 'peer-platform-divergence') {
    return replaceOnce(
      html,
      'function routeCapture(){',
      `function routeCapture(){if(!${isChromeExpr})return;`,
      `${seed} (${mode})`,
    );
  }
  if (seed === 'chrome-geometry-divergence') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='[data-testid="card-b"]{height:72px!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-offset-divergence') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='[data-testid="card-b"]{margin-left:40px!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-pane-shift-divergence') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='[role="tabpanel"]>[data-route-pane]:not([inert]){transform:translateY(40px)!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-opacity-divergence') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='[data-testid="card-b"]{opacity:0!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-returned-home-open-detail-hidden') {
    const patch = `<script>if(${isChromeExpr}){addEventListener('click',e=>{if(e.target?.closest?.('[data-testid="tab-home"]')){const b=document.querySelector('[data-testid="open-detail"]');if(b)b.style.opacity='0';}},true);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-clip-returned-home-open-detail') {
    const patch = `<script>if(${isChromeExpr}){addEventListener('click',e=>{if(e.target?.closest?.('[data-testid="tab-home"]')){const b=document.querySelector('[data-testid="open-detail"]');if(b)b.style.clipPath='inset(100%)';}},true);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-offscreen-divergence') {
    const patch = `<script>if(${isChromeExpr}){addEventListener('click',e=>{if(e.target?.closest?.('[data-testid="tab-home"]')){const b=document.querySelector('[data-testid="open-detail"]');if(b)b.style.transform='translateX(-3000px)';}},true);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-main-shift-divergence') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='main{margin-left:40px!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-tab-order-divergence') {
    const patch = `<script>if(${isChromeExpr}){addEventListener('keydown',e=>{
      if(e.key==='Tab')document.querySelector('[data-testid="accept-toggle"]').tabIndex=-1;
    },true);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-tab-wrong-origin') {
    const patch = `<script>if(${isChromeExpr}){addEventListener('input',e=>{const el=e.target;if(el?.dataset?.testid==='draft-input'&&el.value==='exact-parity'){const m=document.querySelector('[data-testid="draft-mirror"]');if(m){m.tabIndex=0;m.focus();}}},true);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-toggle-offscreen-until-space') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='[data-testid="accept-toggle"][aria-checked="false"]{transform:translateX(-3000px)!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-toggle-clipped-until-space') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='[data-testid="accept-toggle"][aria-checked="false"]{clip-path:inset(100%)!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-toggle-premature-on-focus') {
    const patch = `<script>if(${isChromeExpr}){addEventListener('focusin',e=>{const t=e.target;if(t?.dataset?.testid==='accept-toggle'&&t.getAttribute('aria-checked')==='false')t.click();},true);addEventListener('keydown',e=>{if(e.code==='Space'&&e.target?.dataset?.testid==='accept-toggle')e.preventDefault();},true);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-focus-moves-offscreen') {
    const patch = `<script>if(${isChromeExpr}){addEventListener('focusin',e=>{const b=e.target;if(b?.dataset?.testid==='open-detail')b.style.transform='translateX(-3000px)';},true);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-blur-after-space') {
    const patch = `<script>if(${isChromeExpr}){addEventListener('keyup',e=>{if(e.code==='Space'&&e.target?.dataset?.testid==='accept-toggle')requestAnimationFrame(()=>e.target.blur());});}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-clip-dialog-close') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='[data-testid="close-dialog"]{clip-path:inset(100%)!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'chrome-clip-checked-toggle') {
    const patch = `<script>if(${isChromeExpr}){const s=document.createElement('style');s.textContent='[data-testid="accept-toggle"][aria-checked="true"]{clip-path:inset(100%)!important}';document.head.append(s);}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'dev-route-check-broken') {
    return replaceOnce(
      html,
      'r.routeCheck.open=raw=>{',
      "r.routeCheck.open=raw=>{throw new Error('seeded-broken-open');",
      `${seed} (${mode})`,
    );
  }
  if (seed === 'dev-route-check-async-rejection') {
    return replaceOnce(
      html,
      'r.routeCheck.open=raw=>{',
      "r.routeCheck.open=raw=>{Promise.reject(new Error('seeded-async-open'));",
      `${seed} (${mode})`,
    );
  }
  if (seed === 'chrome-runtime-error') {
    const patch = `<script>if(${isChromeExpr}){console.error('seeded-console-error');Promise.reject(new Error('seeded-rejection'));}</script></head>`;
    return replaceOnce(html, '</head>', patch, `${seed} (${mode})`);
  }
  if (seed === 'popstate-broken') {
    return replaceOnce(
      html,
      "addEventListener('popstate',()=>f({navigationType:'traverse'}))",
      "addEventListener('popstate',()=>{})",
      `${seed} (${mode})`,
    );
  }
  throw new Error(`unknown multi-browser divergence seed: ${seed}`);
}

function servePublication(outDir, mode) {
  let activeSeed = null;
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const pathname = new URL(request.url).pathname;
      const rel = pathname === '/'
        ? 'index.html'
        : pathname.endsWith('/')
          ? pathname.slice(1) + 'index.html'
          : pathname.includes('.')
            ? pathname.slice(1)
            : pathname.slice(1) + '/index.html';
      const filePath = join(outDir, rel);
      if (!existsSync(filePath)) return new Response('not found', {status: 404});
      if (filePath.endsWith('.html')) {
        const html = mutatePublicationHtml(readFileSync(filePath, 'utf8'), activeSeed, mode);
        return new Response(html, {headers: {'content-type': 'text/html; charset=utf-8'}});
      }
      const contentType = filePath.endsWith('.js')
        ? 'text/javascript; charset=utf-8'
        : filePath.endsWith('.json')
          ? 'application/json; charset=utf-8'
          : 'application/octet-stream';
      return new Response(Bun.file(filePath), {headers: {'content-type': contentType}});
    },
  });
  return {
    origin: `http://127.0.0.1:${server.port}`,
    setSeed(seed) { activeSeed = seed; },
    stop() { return server.stop(true); },
  };
}

// Route arrival moves focus in the next animation frame. Read after that frame paints.
async function afterPaint(page) {
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
}

function formatCollectedErrors(errors) {
  const parts = [];
  if (errors.pageErrors.length) parts.push(`pageErrors=${JSON.stringify(errors.pageErrors)}`);
  if (errors.unhandledRejections.length) parts.push(`unhandledRejections=${JSON.stringify(errors.unhandledRejections)}`);
  if (errors.consoleErrors.length) parts.push(`consoleErrors=${JSON.stringify(errors.consoleErrors)}`);
  return parts.length ? ` (${parts.join(', ')})` : '';
}

async function openPublication(page, origin, engine, timeoutMs, disableNavigationApi = false) {
  const errors = {pageErrors: [], unhandledRejections: [], consoleErrors: []};
  page.on('pageerror', error => errors.pageErrors.push(String(error?.message ?? error)));
  page.on('console', msg => {
    if (msg.type() === 'error') errors.consoleErrors.push(msg.text());
  });
  await page.exposeFunction('__exactRecordUnhandledRejection', message => {
    errors.unhandledRejections.push(String(message));
  });
  await page.addInitScript(disableNav => {
    if (disableNav) {
      Object.defineProperty(globalThis, 'navigation', {configurable: true, value: undefined});
    }
    addEventListener('unhandledrejection', event => {
      globalThis.__exactRecordUnhandledRejection(String(event.reason?.message ?? event.reason));
    });
  }, disableNavigationApi);
  await page.goto(origin + '/', {waitUntil: 'load'});
  const wait = async (label, condition, timeout = timeoutMs) => {
    try {
      await page.waitForFunction(condition, null, {timeout});
    } catch (error) {
      if (error.name !== 'TimeoutError') throw error;
      throw new Error(`${engine} timed out waiting for ${label}${formatCollectedErrors(errors)}`);
    }
  };
  await wait('hydration', () => Boolean(document.querySelector('[data-testid="open-detail"]')?.onclick));
  await afterPaint(page);
  return {errors, wait};
}

async function assertKeyboardControl(page, testId, label, {focus = false, requireFocused = false} = {}) {
  const issue = await page.evaluate(({id, shouldFocus, mustBeFocused}) => {
    const check = (expectFocused) => {
      const el = document.querySelector(`[data-testid="${id}"]`);
      if (!el || !el.isConnected) return 'element not connected';
      if (el.closest('[inert],[hidden],[aria-hidden="true"]')) return 'element is inert or hidden';
      if (el.disabled || el.matches?.(':disabled')) return 'element is disabled';
      if (el.tabIndex < 0) return `element is excluded from sequential keyboard navigation (tabIndex=${el.tabIndex})`;
      if (typeof el.checkVisibility === 'function'
          && !el.checkVisibility({checkOpacity: true, checkVisibilityCSS: true, opacityProperty: true, visibilityProperty: true})) {
        return 'element failed checkVisibility';
      }
      for (let cur = el; cur && cur.nodeType === 1; cur = cur.parentElement) {
        const curStyle = getComputedStyle(cur);
        if (curStyle.display === 'none' || parseFloat(curStyle.opacity) <= 0) {
          return `ancestor or element not visible (${curStyle.display}/opacity=${curStyle.opacity})`;
        }
      }
      const style = getComputedStyle(el);
      if (style.visibility !== 'visible') {
        return `element not visible (visibility=${style.visibility})`;
      }
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return 'element has zero layout box';
      if (rect.right <= 0 || rect.bottom <= 0 || rect.left >= innerWidth || rect.top >= innerHeight) {
        return `element is outside viewport (${JSON.stringify({x: rect.x, y: rect.y, width: rect.width, height: rect.height})})`;
      }
      const cx = (Math.max(0, rect.left) + Math.min(innerWidth, rect.right)) / 2;
      const cy = (Math.max(0, rect.top) + Math.min(innerHeight, rect.bottom)) / 2;
      const hit = document.elementFromPoint(cx, cy);
      if (!hit || !el.contains(hit)) {
        return `element is clipped or occluded at center (${hit?.dataset?.testid ?? hit?.tagName ?? 'none'})`;
      }
      if (expectFocused && document.activeElement !== el) {
        return `focus is on ${document.activeElement?.dataset?.testid ?? document.activeElement?.tagName ?? 'none'}, expected ${id}`;
      }
      return null;
    };
    const pre = check(mustBeFocused);
    if (pre) return pre;
    if (shouldFocus) {
      const el = document.querySelector(`[data-testid="${id}"]`);
      el.focus();
      const post = check(true);
      if (post) return `after focus: ${post}`;
    }
    return null;
  }, {id: testId, shouldFocus: focus, mustBeFocused: requireFocused});
  if (issue) throw new Error(`${label} (${testId}): ${issue}`);
}

async function focusKeyboardReachable(page, testId, label) {
  await assertKeyboardControl(page, testId, label, {focus: true});
}

async function snapshotStep(page, stepName, initialHistoryLength) {
  return page.evaluate(({name, baseHistory}) => {
    const byId = id => document.querySelector(`[data-testid="${id}"]`);
    const isVisible = el => {
      if (!el || !el.isConnected) return false;
      if (el.closest('[inert],[hidden],[aria-hidden="true"]')) return false;
      if (typeof el.checkVisibility === 'function'
          && !el.checkVisibility({checkOpacity: true, checkVisibilityCSS: true, opacityProperty: true, visibilityProperty: true})) {
        return false;
      }
      for (let cur = el; cur && cur.nodeType === 1; cur = cur.parentElement) {
        const curStyle = getComputedStyle(cur);
        if (curStyle.display === 'none' || parseFloat(curStyle.opacity) <= 0) return false;
      }
      const style = getComputedStyle(el);
      if (style.visibility !== 'visible') return false;
      const rect = el.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0
        && rect.right > 0 && rect.bottom > 0
        && rect.left < innerWidth && rect.top < innerHeight;
    };
    const mainEl = document.querySelector('main');
    const mainRect = mainEl?.getBoundingClientRect() ?? {x: 0, y: 0, width: 0, height: 0};
    const mainBox = mainEl && isVisible(mainEl) ? {
      x: mainRect.x,
      y: mainRect.y,
      width: mainRect.width,
      height: mainRect.height,
    } : null;
    const box = id => {
      const el = byId(id);
      if (!el || !isVisible(el)) return null;
      const r = el.getBoundingClientRect();
      const paneRect = el.closest('[data-route-pane]')?.getBoundingClientRect() ?? mainRect;
      return {
        x: r.x - mainRect.x,
        y: r.y - paneRect.y,
        width: r.width,
        height: r.height,
      };
    };
    // The navigation root also carries data-route-pane. Compare the tabs and their visits below it.
    const panes = Array.from(mainEl.querySelectorAll('[data-route-pane]'));
    const isTabPanel = pane => pane.matches('[role="tabpanel"]');
    const activeLeafPane = panes.find(pane => !isTabPanel(pane) && isVisible(pane));
    const activePaneBox = activeLeafPane ? (() => {
      const r = activeLeafPane.getBoundingClientRect();
      return {
        x: r.x - mainRect.x,
        y: r.y - mainRect.y,
        width: r.width,
        height: r.height,
      };
    })() : null;
    const isExposedAtCenter = el => {
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return false;
      if (rect.right <= 0 || rect.bottom <= 0 || rect.left >= innerWidth || rect.top >= innerHeight) return false;
      const cx = (Math.max(0, rect.left) + Math.min(innerWidth, rect.right)) / 2;
      const cy = (Math.max(0, rect.top) + Math.min(innerHeight, rect.bottom)) / 2;
      const hit = document.elementFromPoint(cx, cy);
      return Boolean(hit && el.contains(hit));
    };
    const active = document.activeElement;
    const activeTestId = active?.dataset?.testid ?? (active?.tagName?.toLowerCase() || null);
    const activeKeyboardReachable = Boolean(
      active
      && active.dataset?.testid
      && !(active.disabled || active.matches?.(':disabled'))
      && active.tabIndex >= 0
      && isVisible(active)
      && isExposedAtCenter(active),
    );
    const input = byId('draft-input');
    const toggle = byId('accept-toggle');
    const dialog = byId('confirm-dialog');
    const panelHome = document.getElementById('panel-home');
    const panelOther = document.getElementById('panel-other');
    const routePanes = panes.map(pane => ({
      isShell: isTabPanel(pane),
      inert: pane.inert,
      visibility: getComputedStyle(pane).visibility,
      visibleHeading: Array.from(pane.querySelectorAll('h1')).find(isVisible)?.dataset?.testid ?? null,
    }));
    const cardA = box('card-a');
    const cardB = box('card-b');
    return {
      step: name,
      pathname: location.pathname,
      historyDelta: history.length - baseHistory,
      activeTestId,
      activeKeyboardReachable,
      tabHomeSelected: byId('tab-home')?.getAttribute('aria-selected') ?? null,
      tabOtherSelected: byId('tab-other')?.getAttribute('aria-selected') ?? null,
      panelHomeInert: panelHome ? panelHome.inert : null,
      panelOtherInert: panelOther ? panelOther.inert : null,
      panelHomeVisibility: panelHome ? getComputedStyle(panelHome).visibility : null,
      panelOtherVisibility: panelOther ? getComputedStyle(panelOther).visibility : null,
      visibleHeadings: ['home-heading', 'detail-heading', 'other-heading', 'dialog-heading']
        .filter(id => isVisible(byId(id))),
      openDetailVisible: (() => {
        const el = byId('open-detail');
        return Boolean(el && isVisible(el) && isExposedAtCenter(el));
      })(),
      draftValue: input ? input.value : null,
      selectionStart: input ? input.selectionStart : null,
      selectionEnd: input ? input.selectionEnd : null,
      draftMirror: byId('draft-mirror')?.textContent ?? null,
      detailDraft: byId('detail-draft')?.textContent ?? null,
      acceptChecked: toggle?.getAttribute('aria-checked') ?? null,
      acceptText: toggle?.textContent ?? null,
      otherStatus: byId('other-status')?.textContent ?? null,
      dialogCount: byId('dialog-count')?.textContent ?? null,
      dialogOpen: dialog ? dialog.open : null,
      dialogModal: dialog ? dialog.matches(':modal') : null,
      routePanes,
      boxes: {
        main: mainBox,
        activePane: activePaneBox,
        cardA,
        cardB,
        cardGap: cardA && cardB ? cardB.y - (cardA.y + cardA.height) : null,
        detailCard: box('detail-card'),
        otherCard: box('other-card'),
      },
    };
  }, {name: stepName, baseHistory: initialHistoryLength});
}

async function verifyDevelopmentRouteCheck(context, origin, engineLabel, timeoutMs) {
  const devPage = await context.newPage();
  try {
    const {errors: devErrors} = await openPublication(devPage, origin, engineLabel, timeoutMs);
    const probe = await devPage.evaluate(async () => {
      const rc = document.body?.routeCheck;
      if (!rc || typeof rc.open !== 'function' || typeof rc.move !== 'function' || typeof rc.frame !== 'function') {
        return {error: 'development routeCheck runtime missing or malformed'};
      }
      const initial = rc.frame();
      await rc.move('push', '/detail');
      const afterPush = rc.frame();
      await rc.open('/other');
      const afterOpen = rc.frame();
      return {
        initialUrl: initial?.url ?? null,
        visitUrls: Array.isArray(initial?.visits) ? initial.visits.map(v => v[1]) : null,
        afterPushUrl: afterPush?.url ?? null,
        afterOpenUrl: afterOpen?.url ?? null,
      };
    });
    await afterPaint(devPage);
    if (probe.error
        || probe.initialUrl !== '/'
        || !probe.visitUrls?.includes('/')
        || !probe.visitUrls?.includes('/other')
        || probe.afterPushUrl !== '/detail'
        || probe.afterOpenUrl !== '/other'
        || devErrors.pageErrors.length > 0
        || devErrors.unhandledRejections.length > 0
        || devErrors.consoleErrors.length > 0) {
      throw new Error(
        `${engineLabel} (development): development routeCheck runtime missing or malformed: ${JSON.stringify(probe)}${formatCollectedErrors(devErrors)}`,
      );
    }
  } catch (error) {
    if (String(error?.message ?? error).includes('development routeCheck runtime missing or malformed')) {
      throw error;
    }
    throw new Error(`${engineLabel} (development): development routeCheck runtime missing or malformed: ${error?.message ?? error}`);
  } finally {
    await devPage.close();
  }
}

async function driveJourney(browser, origin, engineLabel, mode, {disableNavigationApi = false, timeoutMs = 5000, backTimeoutMs = timeoutMs, verifyDevHost = false} = {}) {
  const context = await browser.newContext({viewport: VIEWPORT});
  try {
    const page = await context.newPage();
    const {errors, wait} = await openPublication(page, origin, engineLabel, timeoutMs, disableNavigationApi);
    const identity = await page.evaluate(() => {
      const rc = document.body?.routeCheck;
      const hasCallableDevHost = Boolean(
        rc
        && typeof rc.open === 'function'
        && typeof rc.move === 'function'
        && typeof rc.frame === 'function',
      );
      let devFrame = null;
      if (hasCallableDevHost) {
        const snap = rc.frame();
        devFrame = {
          url: snap?.url ?? null,
          visitUrls: Array.isArray(snap?.visits) ? snap.visits.map(v => v[1]) : null,
        };
      }
      return {
        userAgent: navigator.userAgent,
        historyLength: history.length,
        hasNavigationApi: typeof globalThis.navigation !== 'undefined',
        hasRouteCheck: typeof rc !== 'undefined',
        hasCallableDevHost,
        devFrame,
      };
    });
    if (disableNavigationApi && identity.hasNavigationApi) {
      throw new Error(`${engineLabel} (${mode}): failed to disable globalThis.navigation for popstate fallback check`);
    }
    if (mode === 'development') {
      if (!identity.hasCallableDevHost
          || identity.devFrame?.url !== '/'
          || !identity.devFrame?.visitUrls?.includes('/')
          || !identity.devFrame?.visitUrls?.includes('/other')) {
        throw new Error(`${engineLabel} (${mode}): development routeCheck runtime missing or malformed: ${JSON.stringify(identity)}`);
      }
      if (verifyDevHost) {
        await verifyDevelopmentRouteCheck(context, origin, engineLabel, timeoutMs);
      }
    } else if (identity.hasRouteCheck) {
      throw new Error(`${engineLabel} (${mode}): release publication unexpectedly exposed document.body.routeCheck`);
    }
    const baseHistory = identity.historyLength;
    const steps = [await snapshotStep(page, 'initial', baseHistory)];
    const record = async name => {
      await afterPaint(page);
      steps.push(await snapshotStep(page, name, baseHistory));
    };

    await focusKeyboardReachable(page, 'draft-input', `${engineLabel} draft-input`);
    await page.click('[data-testid="draft-input"]');
    await page.keyboard.type('exact-parity');
    await wait('draft mirror', () => document.querySelector('[data-testid="draft-mirror"]')?.textContent === 'Draft: exact-parity');
    await assertKeyboardControl(page, 'draft-input', `${engineLabel} before Tab`, {requireFocused: true});
    const sequentialTabKey = engineLabel === 'webkit' && process.platform === 'darwin' ? 'Alt+Tab' : 'Tab';
    await page.keyboard.press(sequentialTabKey);
    await wait('sequential Tab to accept-toggle', () => document.activeElement?.dataset?.testid === 'accept-toggle');
    await assertKeyboardControl(page, 'accept-toggle', `${engineLabel} after Tab`, {requireFocused: true});
    const preSpaceToggle = await page.evaluate(() => {
      const t = document.querySelector('[data-testid="accept-toggle"]');
      return {checked: t?.getAttribute('aria-checked') ?? null, text: t?.textContent?.trim() ?? null};
    });
    if (preSpaceToggle.checked !== 'false' || preSpaceToggle.text !== 'Pending') {
      throw new Error(`${engineLabel} before Space: accept-toggle already changed (${JSON.stringify(preSpaceToggle)})`);
    }
    await page.keyboard.press('Space');
    await wait('accept toggle', () => document.querySelector('[data-testid="accept-toggle"]')?.getAttribute('aria-checked') === 'true');
    await record('typed-and-toggled');

    await focusKeyboardReachable(page, 'open-dialog', `${engineLabel} open-dialog`);
    await page.keyboard.press('Enter');
    await wait('dialog open', () => document.querySelector('[data-testid="confirm-dialog"]')?.open === true);
    await record('dialog-open');

    await page.keyboard.press('Escape');
    await wait('dialog close', () => document.querySelector('[data-testid="confirm-dialog"]')?.open === false);
    await record('dialog-dismissed');

    await focusKeyboardReachable(page, 'open-detail', `${engineLabel} open-detail`);
    await page.keyboard.press('Enter');
    await wait('push /detail', () => location.pathname === '/detail' && Boolean(document.querySelector('[data-testid="detail-heading"]')));
    await record('pushed-detail');

    await page.goBack();
    await wait('goBack /', () => {
      const heading = document.querySelector('[data-testid="home-heading"]');
      return location.pathname === '/'
        && !document.querySelector('[data-testid="detail-heading"]')
        && document.getElementById('panel-home')?.inert === false
        && Boolean(heading)
        && getComputedStyle(heading).visibility === 'visible';
    }, backTimeoutMs);
    await record('back-home');

    await focusKeyboardReachable(page, 'tab-other', `${engineLabel} tab-other`);
    await page.keyboard.press('Enter');
    await wait('select /other', () => location.pathname === '/other'
      && document.querySelector('[data-testid="tab-other"]')?.getAttribute('aria-selected') === 'true'
      && document.getElementById('panel-other')?.inert === false);
    await record('switched-other');

    await focusKeyboardReachable(page, 'tab-home', `${engineLabel} tab-home`);
    await page.keyboard.press('Enter');
    await wait('select /', () => {
      const heading = document.querySelector('[data-testid="home-heading"]');
      return location.pathname === '/'
        && document.querySelector('[data-testid="tab-home"]')?.getAttribute('aria-selected') === 'true'
        && document.getElementById('panel-home')?.inert === false
        && Boolean(heading)
        && getComputedStyle(heading).visibility === 'visible';
    });
    await record('returned-home');

    await page.goBack();
    await wait('back to /other', () => {
      const heading = document.querySelector('[data-testid="other-heading"]');
      return location.pathname === '/other'
        && document.querySelector('[data-testid="tab-other"]')?.getAttribute('aria-selected') === 'true'
        && document.getElementById('panel-other')?.inert === false
        && Boolean(heading)
        && getComputedStyle(heading).visibility === 'visible';
    });
    await record('returned-other');

    return {
      engine: engineLabel,
      userAgent: identity.userAgent,
      ...errors,
      steps,
    };
  } finally {
    await context.close();
  }
}

async function launchOwnedBrowser(engine) {
  const playwright = await import('playwright-core');
  if (engine === 'chromium') {
    const {executable, unavailable} = chromium({needs: []});
    if (unavailable) throw new Error(unavailable);
    assertExecutableFile(executable, 'chromium');
    return playwright.chromium.launch({
      headless: true,
      executablePath: executable,
      chromiumSandbox: !chromiumSandboxArgs().length,
    });
  }
  const options = {headless: true};
  if (engine === 'firefox' && process.env.FIREFOX_BIN) {
    assertExecutableFile(process.env.FIREFOX_BIN, 'FIREFOX_BIN');
    options.executablePath = process.env.FIREFOX_BIN;
  }
  const resolvedExecutable = options.executablePath ?? playwright[engine].executablePath();
  assertExecutableFile(resolvedExecutable, `${engine} executable`);
  return playwright[engine].launch(options);
}

let tempDir, chromiumBrowser, peerBrowser, scriptExtractor;
const servers = new Map();

beforeAll(async () => {
  tempDir = mkdtempSync(join(tmpdir(), 'exact-multi-browser-divergence-'));
  const appDir = join(tempDir, 'app');
  const publisher = tool(ROOT, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
  mkdirSync(appDir, {recursive: true});
  writeFileSync(join(appDir, 'app.contract'), DIVERGENCE_APP);
  copyFileSync(join(ROOT, 'apps/hello/app.json'), join(appDir, 'app.json'));

  chromiumBrowser = await launchOwnedBrowser('chromium');
  scriptExtractor = await createHtmlScriptExtractor(chromiumBrowser);
  peerBrowser = await launchOwnedBrowser(PEER_ENGINE);

  const indexHtmls = {};
  for (const mode of MODES) {
    const outDir = join(tempDir, mode);
    const args = ['--static-web', 'build', appDir, '--out', outDir, ...(mode === 'development' ? ['--dev'] : [])];
    const built = Bun.spawnSync([publisher, ...args], {cwd: ROOT});
    expect(built.exitCode, built.stdout.toString() + built.stderr.toString()).toBe(0);
    const html = readFileSync(join(outDir, 'index.html'), 'utf8');
    await assertPublicationModeSurface(scriptExtractor, html, mode);
    indexHtmls[mode] = html;
    servers.set(mode, servePublication(outDir, mode));
  }
  expect(indexHtmls.release).not.toBe(indexHtmls.development);
}, 120000);

afterAll(async () => {
  const failures = [];
  for (const server of servers.values()) {
    try {
      await server.stop();
    } catch (error) {
      failures.push(error);
    }
  }
  if (tempDir) {
    try {
      rmSync(tempDir, {recursive: true, force: true});
    } catch (error) {
      failures.push(error);
    }
  }
  const closeChromiumChain = async () => {
    const chainFailures = [];
    if (scriptExtractor) {
      try {
        await scriptExtractor.close();
      } catch (error) {
        chainFailures.push(error);
      }
    }
    if (chromiumBrowser) {
      try {
        await chromiumBrowser.close();
      } catch (error) {
        chainFailures.push(error);
      }
    }
    return chainFailures;
  };
  const closePeer = async () => {
    if (!peerBrowser) return [];
    try {
      await peerBrowser.close();
      return [];
    } catch (error) {
      return [error];
    }
  };
  const [chromeFailures, peerFailures] = await Promise.all([closeChromiumChain(), closePeer()]);
  failures.push(...chromeFailures, ...peerFailures);
  if (failures.length === 1) throw failures[0];
  if (failures.length > 1) throw new AggregateError(failures, `multiple browser cleanup failures (${failures.length})`);
}, 60000);

test('comparator refuses same-engine UA, runtime errors, position/size/gap/NaN drift, keyboard reachability drift, and broken transcripts', async () => {
  const peerUa = PEER_ENGINE === 'firefox'
    ? 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0'
    : 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15';
  const broken = {
    engine: 'chromium',
    userAgent: 'HeadlessChrome/159.0',
    pageErrors: [],
    unhandledRejections: [],
    consoleErrors: [],
    steps: [{
      step: 'initial',
      pathname: '/broken',
      activeKeyboardReachable: true,
      boxes: {
        main: {x: 0, y: 0, width: 392, height: 546},
        activePane: {x: 16, y: 68, width: 328, height: 500},
        cardA: {x: 16, y: 100, width: 320, height: 48},
        cardB: {x: 16, y: 160, width: 320, height: 48},
        cardGap: 12,
        detailCard: null,
        otherCard: null,
      },
    }],
  };
  expect(() => assertExpectedTranscript(broken, 'release')).toThrow('initial pathname was /broken');

  const sameChromePeer = {...broken, engine: PEER_ENGINE, userAgent: 'HeadlessChrome/159.0'};
  expect(() => compareBrowserTranscripts(broken, sameChromePeer, 'release')).toThrow('did not match expected non-Chromium engine');
  const emptyUaPeer = {...broken, engine: PEER_ENGINE, userAgent: ''};
  expect(() => compareBrowserTranscripts(broken, emptyUaPeer, 'release')).toThrow('did not match expected non-Chromium engine');
  const unknownEnginePeer = {...broken, engine: 'safari', userAgent: 'Mozilla/5.0 AppleWebKit/605.1.15'};
  expect(() => compareBrowserTranscripts(broken, unknownEnginePeer, 'release')).toThrow('did not match expected non-Chromium engine');

  const peerSame = {...broken, engine: PEER_ENGINE, userAgent: peerUa};
  expect(() => compareBrowserTranscripts(broken, peerSame, 'release')).not.toThrow();
  expect(() => assertExpectedTranscript(peerSame, 'release')).toThrow('initial pathname was /broken');

  const bothErrored = {...broken, pageErrors: ['ReferenceError: boom']};
  const peerErrored = {...peerSame, pageErrors: ['ReferenceError: boom']};
  expect(() => compareBrowserTranscripts(bothErrored, peerErrored, 'release')).toThrow('pageErrors');
  expect(() => assertNoRuntimeErrors({...broken, consoleErrors: ['boom']}, 'release')).toThrow('console errors');

  const peerHeightDrift = {
    ...peerSame,
    steps: [{...broken.steps[0], boxes: {...broken.steps[0].boxes, cardB: {x: 16, y: 160, width: 320, height: 49.375}}}],
  };
  expect(() => compareBrowserTranscripts(broken, peerHeightDrift, 'release')).toThrow('initial.boxes.cardB.height: chromium=48 peer=49.375');

  const peerWidthDrift = {
    ...peerSame,
    steps: [{...broken.steps[0], boxes: {...broken.steps[0].boxes, cardB: {x: 16, y: 160, width: 300, height: 48}}}],
  };
  expect(() => compareBrowserTranscripts(broken, peerWidthDrift, 'release')).toThrow('initial.boxes.cardB.width: chromium=320 peer=300');

  const peerYDrift = {
    ...peerSame,
    steps: [{...broken.steps[0], boxes: {...broken.steps[0].boxes, cardB: {x: 16, y: 180, width: 320, height: 48}}}],
  };
  expect(() => compareBrowserTranscripts(broken, peerYDrift, 'release')).toThrow('initial.boxes.cardB.y: chromium=160 peer=180');

  const peerGapDrift = {
    ...peerSame,
    steps: [{...broken.steps[0], boxes: {...broken.steps[0].boxes, cardGap: 16}}],
  };
  expect(() => compareBrowserTranscripts(broken, peerGapDrift, 'release')).toThrow('initial.boxes.cardGap: chromium=12 peer=16');

  const peerPaneYDrift = {
    ...peerSame,
    steps: [{...broken.steps[0], boxes: {...broken.steps[0].boxes, activePane: {x: 16, y: 108, width: 328, height: 500}}}],
  };
  expect(() => compareBrowserTranscripts(broken, peerPaneYDrift, 'release')).toThrow('initial.boxes.activePane.y: chromium=68 peer=108');

  const peerOffsetDrift = {
    ...peerSame,
    steps: [{...broken.steps[0], boxes: {...broken.steps[0].boxes, cardB: {x: 56, y: 160, width: 320, height: 48}}}],
  };
  expect(() => compareBrowserTranscripts(broken, peerOffsetDrift, 'release')).toThrow('initial.boxes.cardB.x: chromium=16 peer=56');

  const peerNanDrift = {
    ...peerSame,
    steps: [{...broken.steps[0], boxes: {...broken.steps[0].boxes, cardB: {x: 16, y: 160, width: 320, height: Number.NaN}}}],
  };
  expect(() => compareBrowserTranscripts(broken, peerNanDrift, 'release')).toThrow('initial.boxes.cardB.height: chromium=48 peer=NaN');

  const peerUnreachable = {
    ...peerSame,
    steps: [{...broken.steps[0], activeKeyboardReachable: false}],
  };
  expect(() => compareBrowserTranscripts(broken, peerUnreachable, 'release')).toThrow('initial.activeKeyboardReachable: chromium=true peer=false');

  const peerSubpixel = {
    ...peerSame,
    steps: [{...broken.steps[0], boxes: {...broken.steps[0].boxes, cardB: {x: 16.5, y: 160.5, width: 320, height: 48.75}}}],
  };
  expect(() => compareBrowserTranscripts(broken, peerSubpixel, 'release')).not.toThrow();

  // Comment-only, string-only, non-callable, computed, removed, partial-release, HTML/SVG/ShadowDOM parser, and WHATWG script-type edge cases.
  for (const invalidDev of [
    `<html><head><meta http-equiv="Content-Security-Policy" content="script-src 'none'"><script>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></head></html>`,
    '<html><script>(()=>{/* hostSlots r.routeCheck.open=()=>{} */})();</script></html>',
    '<html><script>(()=>{const s="const hostSlots=[];r.routeCheck.open=()=>{}";})();</script></html>',
    '<html><script>(()=>{const hostSlots=[];r.routeCheck.open=1;})();</script></html>',
    '<html><script>(()=>{const hostSlots=[];r.routeCheck.open=class{};})();</script></html>',
    '<html><script>(()=>{const hostSlots=[];r.routeCheck[open]=()=>{};})();</script></html>',
    '<html><script>(()=>{const hostSlots=[];r[routeCheck].open=()=>{};})();</script></html>',
    '<html><script>(()=>{const hostSlots=[];})();</script></html>',
    '<html><script>(()=>{r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script type="text/javascript; charset=utf-8">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script type=" ">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script type="text&SOL;javascript">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script type="text/x&hyphen;javascript">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script type="text/x&dash;javascript">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script type="&tab;text/javascript">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script type="text/javascript1&PERIOD;5">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script src="app.js">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script language="vbscript">(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script nomodule>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    '<html><template><script>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></template></html>',
    '<html><body><div><template/><script>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></template></div></body></html>',
    '<html><head><template shadowrootmode="open"><script>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></template></head></html>',
    '<html><body><div><template shadowrootmode="bogus"><script>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></template></div></body></html>',
    '<html><body><div><template shadowrootmode="open"></template><template shadowrootmode="open"><script>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></template></div></body></html>',
  ]) {
    expect(await captureAsyncError(() => assertPublicationModeSurface(scriptExtractor, invalidDev, 'development')))
      .toContain('missing executable development host statements');
  }
  for (const invalidRelease of [
    '<html><script>const hostSlots=[];\n//# sourceURL=activation.js\n</script></html>',
    '<html><script>(()=>{const hostSlots=[];})();</script></html>',
    '<html><script>(()=>{r.routeCheck.open=()=>{};})();</script></html>',
    '<html><script data-type="application/json">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script data-note="x type=application/json">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="text/ecmascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="text&#47;javascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="text&#X2F;javascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="&#X6d;odule">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script language="&#X6a;avascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="text&sol;javascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="  TEXT/JAVASCRIPT  ">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="module">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type>(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script>(()=>{const hostSlots=[];})();</script ></html>',
    '<html><body><div><script/>(()=>{const hostSlots=[];})();</script></div></body></html>',
    '<html><body><svg><script/></svg><script>(()=>{const hostSlots=[];})();</script></body></html>',
    '<html><body><svg><template/></svg><script>(()=>{const hostSlots=[];})();</script></body></html>',
    '<html><body><svg><template><script>(()=>{const hostSlots=[];})();</script></template></svg></body></html>',
    '<html><body><svg><script nomodule>(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><script type="text/javascript" nomodule>(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><script language="vbscript">(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><script type="module">(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><script>// comment&#10;(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><script>// comment&NewLine;(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><script><desc>/\x2a</desc>(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><foreignObject><script href="ignored.js">(()=>{const hostSlots=[];})();</script></foreignObject></svg></body></html>',
    '<html><body><div><template shadowrootmode="open"><script>(()=>{const hostSlots=[];})();</script></template></div></body></html>',
    '<html><body><div><template shadowrootmode="closed"><script>(()=>{const hostSlots=[];})();</script></template></div></body></html>',
    '<html><body><div><template shadowrootmode="&#x6f;pen"><script>(()=>{const hostSlots=[];})();</script></template></div></body></html>',
    '<html><script for="window" event="onload">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script for=" WINDOW " event=" OnLoad() ">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="module" for="window" event="onclick">(()=>{const hostSlots=[];})();</script></html>',
    '<html><body><svg><script src="ignored.js">(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><script type="application/json">{"x":1}</script><script>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
  ]) {
    expect(await captureAsyncError(() => assertPublicationModeSurface(scriptExtractor, invalidRelease, 'release')))
      .toContain('unexpectedly contains executable development host statements');
  }
  for (const nonExecutingRelease of [
    '<html><script type="text/javascript; charset=utf-8">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type=" ">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="text&SOL;javascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="text/x&hyphen;javascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="text/x&dash;javascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="&tab;text/javascript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script type="text/javascript1&PERIOD;5">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script src="app.js">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script language="vbscript">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script>// comment&#10;(()=>{const hostSlots=[];})();</script></html>',
    '<html><body><div><template/><script>(()=>{const hostSlots=[];})();</script></template></div></body></html>',
    '<html><head><template shadowrootmode="open"><script>(()=>{const hostSlots=[];})();</script></template></head></html>',
    '<html><body><div><template shadowrootmode="bogus"><script>(()=>{const hostSlots=[];})();</script></template></div></body></html>',
    '<html><body><div><template shadowrootmode=""><script>(()=>{const hostSlots=[];})();</script></template></div></body></html>',
    '<html><body><div><template shadowrootmode="open"></template><template shadowrootmode="open"><script>(()=>{const hostSlots=[];})();</script></template></div></body></html>',
    '<html><body><svg><foreignObject><script src="app.js">(()=>{const hostSlots=[];})();</script></foreignObject></svg></body></html>',
    '<html><body><svg><script href="app.js">(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><script xlink:href="app.js">(()=>{const hostSlots=[];})();</script></svg></body></html>',
    '<html><body><svg><script><![CDATA[// comment&#10;(()=>{const hostSlots=[];})();]]></script></svg></body></html>',
    '<html><body><noscript><script>(()=>{const hostSlots=[];})();</script></noscript></body></html>',
    '<html><body><math><script>(()=>{const hostSlots=[];})();</script></math></body></html>',
    '<html><script for="window" event="onclick">(()=>{const hostSlots=[];})();</script></html>',
    '<html><script for="document" event="onload">(()=>{const hostSlots=[];})();</script></html>',
  ]) {
    await assertPublicationModeSurface(scriptExtractor, nonExecutingRelease, 'release');
  }
  expect(await captureAsyncError(() => assertPublicationModeSurface(scriptExtractor, '<html><script>function ( {</script></html>', 'release')))
    .not.toBe('');
  await assertPublicationModeSurface(
    scriptExtractor,
    '<html><script type="application/json">{"x":1}</script><script>(()=>{const hostSlots=[];r.routeCheck.open=()=>{};})();</script></html>',
    'development',
  );
  expect(() => replaceOnce('abc', 'missing', 'x', 'test')).toThrow('expected exactly 1 match');
  expect(() => replaceOnce('a a', 'a', 'b', 'test')).toThrow('expected exactly 1 match');

  const binCheckDir = mkdtempSync(join(tmpdir(), 'exact-div-bincheck-'));
  try {
    expect(() => assertExecutableFile(join(binCheckDir, 'missing'), 'peer')).toThrow('does not exist');
    expect(() => assertExecutableFile(binCheckDir, 'peer')).toThrow('not a regular file');
    const nonExec = join(binCheckDir, 'non-exec');
    writeFileSync(nonExec, '#!/bin/sh\n');
    chmodSync(nonExec, 0o644);
    expect(() => assertExecutableFile(nonExec, 'peer')).toThrow('not executable');
    chmodSync(nonExec, 0o755);
    expect(() => assertExecutableFile(nonExec, 'peer')).not.toThrow();
  } finally {
    rmSync(binCheckDir, {recursive: true, force: true});
  }
});

test(`unseeded release and development publications match across chromium and ${PEER_ENGINE}, and refuse platform-specific divergence`, async () => {
  // Direct branch coverage for assertKeyboardControl refusal predicates.
  const controlCheckCtx = await chromiumBrowser.newContext({viewport: VIEWPORT});
  try {
    const p = await controlCheckCtx.newPage();
    await p.setContent(`<!doctype html><html><body>
      <button data-testid="neg-tab" tabindex="-1">Neg</button>
      <button data-testid="dis-btn" disabled>Dis</button>
      <fieldset disabled><button data-testid="fs-btn">FS</button></fieldset>
      <div inert><button data-testid="inert-btn">Inert</button></div>
      <div aria-hidden="true"><button data-testid="ah-btn">AH</button></div>
      <button data-testid="hid-btn" hidden>Hid</button>
      <button data-testid="clip-btn" style="clip-path:inset(100%)">Clip</button>
    </body></html>`);
    expect(await captureAsyncError(() => assertKeyboardControl(p, 'missing-btn', 'check'))).toContain('not connected');
    expect(await captureAsyncError(() => assertKeyboardControl(p, 'neg-tab', 'check'))).toContain('tabIndex=-1');
    expect(await captureAsyncError(() => assertKeyboardControl(p, 'dis-btn', 'check'))).toContain('disabled');
    expect(await captureAsyncError(() => assertKeyboardControl(p, 'fs-btn', 'check'))).toContain('disabled');
    expect(await captureAsyncError(() => assertKeyboardControl(p, 'inert-btn', 'check'))).toContain('inert or hidden');
    expect(await captureAsyncError(() => assertKeyboardControl(p, 'ah-btn', 'check'))).toContain('inert or hidden');
    expect(await captureAsyncError(() => assertKeyboardControl(p, 'hid-btn', 'check'))).toContain('inert or hidden');
    expect(await captureAsyncError(() => assertKeyboardControl(p, 'clip-btn', 'check'))).toContain('clipped or occluded');
  } finally {
    await controlCheckCtx.close();
  }
  let releaseDiagnostic = '';
  for (const mode of MODES) {
    const server = servers.get(mode);
    try {
      server.setSeed(null);
      const [chromeClean, peerClean] = await Promise.all([
        driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {verifyDevHost: mode === 'development'}),
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode, {verifyDevHost: mode === 'development'}),
      ]);
      assertExpectedTranscript(chromeClean, mode);
      assertExpectedTranscript(peerClean, mode);
      compareBrowserTranscripts(chromeClean, peerClean, mode);

      const peerPopstate = await driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode, {disableNavigationApi: true});
      assertExpectedTranscript(peerPopstate, mode);
      compareBrowserTranscripts(chromeClean, peerPopstate, mode);

      server.setSeed(SEED_NAME);
      const [chromeSeeded, peerSeeded] = await Promise.all([
        driveJourney(chromiumBrowser, server.origin, 'chromium', mode),
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode),
      ]);
      assertNoRuntimeErrors(chromeSeeded, mode);
      assertExpectedTranscript(peerSeeded, mode);
      const chromeSeededSteps = Object.fromEntries(chromeSeeded.steps.map(s => [s.step, s]));
      expect(chromeSeededSteps['back-home'].activeTestId).toBe('home-heading');
      expect(chromeSeededSteps['returned-other'].activeTestId).toBe('other-heading');
      const primaryDiagnostic = captureError(() => compareBrowserTranscripts(chromeSeeded, peerSeeded, mode));
      expect(primaryDiagnostic).toContain('cross-browser divergence: chromium diverged from peer');
      expect(primaryDiagnostic).toContain(`back-home.activeTestId: chromium="home-heading" peer="open-detail" (${mode})`);
      expect(primaryDiagnostic).toContain(`returned-other.activeTestId: chromium="other-heading" peer="tab-home" (${mode})`);
      expect(primaryDiagnostic).not.toContain('pageErrors');
      expect(primaryDiagnostic).not.toContain('unhandledRejections');
      expect(primaryDiagnostic).not.toContain('consoleErrors');
      if (mode === 'release') releaseDiagnostic = primaryDiagnostic;

      server.setSeed('chrome-geometry-divergence');
      const [chromeGeo, peerGeo] = await Promise.all([
        driveJourney(chromiumBrowser, server.origin, 'chromium', mode),
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode),
      ]);
      assertNoRuntimeErrors(chromeGeo, mode);
      assertExpectedTranscript(peerGeo, mode);
      const geoDiagnostic = captureError(() => compareBrowserTranscripts(chromeGeo, peerGeo, mode));
      expect(geoDiagnostic).toContain('initial.boxes.cardB.height:');
      expect(Math.abs((chromeGeo.steps[0].boxes.cardB.height - peerGeo.steps[0].boxes.cardB.height) - 24)).toBeLessThanOrEqual(LAYOUT_TOLERANCE_PX);

      server.setSeed('chrome-offset-divergence');
      const [chromeOffset, peerOffset] = await Promise.all([
        driveJourney(chromiumBrowser, server.origin, 'chromium', mode),
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode),
      ]);
      assertNoRuntimeErrors(chromeOffset, mode);
      assertExpectedTranscript(peerOffset, mode);
      const offsetDiagnostic = captureError(() => compareBrowserTranscripts(chromeOffset, peerOffset, mode));
      expect(offsetDiagnostic).toContain('initial.boxes.cardB.x:');
      expect(Math.abs((chromeOffset.steps[0].boxes.cardB.x - peerOffset.steps[0].boxes.cardB.x) - 40)).toBeLessThanOrEqual(LAYOUT_TOLERANCE_PX);

      server.setSeed('chrome-pane-shift-divergence');
      const [chromePaneShift, peerPaneShift] = await Promise.all([
        driveJourney(chromiumBrowser, server.origin, 'chromium', mode),
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode),
      ]);
      assertNoRuntimeErrors(chromePaneShift, mode);
      assertExpectedTranscript(peerPaneShift, mode);
      const paneShiftDiagnostic = captureError(() => compareBrowserTranscripts(chromePaneShift, peerPaneShift, mode));
      expect(paneShiftDiagnostic).toContain('initial.boxes.activePane.y:');
      expect(Math.abs((chromePaneShift.steps[0].boxes.activePane.y - peerPaneShift.steps[0].boxes.activePane.y) - 40)).toBeLessThanOrEqual(LAYOUT_TOLERANCE_PX);

      server.setSeed('chrome-opacity-divergence');
      const [chromeOpacity, peerOpacity] = await Promise.all([
        driveJourney(chromiumBrowser, server.origin, 'chromium', mode),
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode),
      ]);
      assertNoRuntimeErrors(chromeOpacity, mode);
      assertExpectedTranscript(peerOpacity, mode);
      const opacityDiagnostic = captureError(() => compareBrowserTranscripts(chromeOpacity, peerOpacity, mode));
      expect(opacityDiagnostic).toContain('initial.boxes.cardB: chromium=null');

      server.setSeed('chrome-returned-home-open-detail-hidden');
      const [chromeHiddenOpen, peerHiddenOpen] = await Promise.all([
        driveJourney(chromiumBrowser, server.origin, 'chromium', mode),
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode),
      ]);
      assertNoRuntimeErrors(chromeHiddenOpen, mode);
      assertExpectedTranscript(peerHiddenOpen, mode);
      expect(() => assertExpectedTranscript(chromeHiddenOpen, mode)).toThrow('returned-home open-detail button must be visible');
      const hiddenOpenDiagnostic = captureError(() => compareBrowserTranscripts(chromeHiddenOpen, peerHiddenOpen, mode));
      expect(hiddenOpenDiagnostic).toContain(`returned-home.openDetailVisible: chromium=false peer=true (${mode})`);

      if (mode === 'development') {
        server.setSeed('dev-route-check-broken');
        const brokenDevRefusal = await captureAsyncError(() =>
          driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {verifyDevHost: true}));
        expect(brokenDevRefusal).toContain('development routeCheck runtime missing or malformed');
        expect(brokenDevRefusal).toContain('seeded-broken-open');

        server.setSeed('dev-route-check-async-rejection');
        const asyncDevRefusal = await captureAsyncError(() =>
          driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {verifyDevHost: true}));
        expect(asyncDevRefusal).toContain('development routeCheck runtime missing or malformed');
        expect(asyncDevRefusal).toContain('unhandledRejections=["seeded-async-open"]');
      }

      if (mode === 'release') {
        server.setSeed('chrome-offscreen-divergence');
        const chromeOffscreen = await driveJourney(chromiumBrowser, server.origin, 'chromium', mode);
        assertNoRuntimeErrors(chromeOffscreen, mode);
        expect(() => assertExpectedTranscript(chromeOffscreen, mode)).toThrow('returned-home open-detail button must be visible');
        const offscreenDiagnostic = captureError(() => compareBrowserTranscripts(chromeOffscreen, peerClean, mode));
        expect(offscreenDiagnostic).toContain(`returned-home.openDetailVisible: chromium=false peer=true (${mode})`);

        server.setSeed('chrome-main-shift-divergence');
        const chromeMainShift = await driveJourney(chromiumBrowser, server.origin, 'chromium', mode);
        assertNoRuntimeErrors(chromeMainShift, mode);
        expect(() => assertExpectedTranscript(chromeMainShift, mode)).toThrow('initial main box {"x":40');
        const mainShiftDiagnostic = captureError(() => compareBrowserTranscripts(chromeMainShift, peerClean, mode));
        expect(mainShiftDiagnostic).toContain('initial.boxes.main.x: chromium=40 peer=0');

        server.setSeed('chrome-tab-order-divergence');
        const tabOrderRefusal = await captureAsyncError(() =>
          driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {timeoutMs: 1000}));
        expect(tabOrderRefusal).toContain('sequential Tab to accept-toggle');

        server.setSeed('chrome-tab-wrong-origin');
        const wrongOriginRefusal = await captureAsyncError(() =>
          driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {timeoutMs: 1500}));
        expect(wrongOriginRefusal).toContain('before Tab (draft-input): focus is on draft-mirror');

        server.setSeed('chrome-toggle-offscreen-until-space');
        const offscreenToggleRefusal = await captureAsyncError(() =>
          driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {timeoutMs: 1500}));
        expect(offscreenToggleRefusal).toContain('after Tab (accept-toggle): element is outside viewport');

        server.setSeed('chrome-toggle-clipped-until-space');
        const clippedToggleRefusal = await captureAsyncError(() =>
          driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {timeoutMs: 1500}));
        expect(clippedToggleRefusal).toContain('after Tab (accept-toggle): element is clipped or occluded at center');

        server.setSeed('chrome-toggle-premature-on-focus');
        const prematureToggleRefusal = await captureAsyncError(() =>
          driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {timeoutMs: 1500}));
        expect(prematureToggleRefusal).toContain('before Space: accept-toggle already changed');

        server.setSeed('chrome-focus-moves-offscreen');
        const focusMoveRefusal = await captureAsyncError(() =>
          driveJourney(chromiumBrowser, server.origin, 'chromium', mode, {timeoutMs: 1500}));
        expect(focusMoveRefusal).toContain('open-detail (open-detail): after focus: element is outside viewport');

        server.setSeed('chrome-blur-after-space');
        const chromeBlur = await driveJourney(chromiumBrowser, server.origin, 'chromium', mode);
        assertNoRuntimeErrors(chromeBlur, mode);
        expect(() => assertExpectedTranscript(chromeBlur, mode)).toThrow('typed-and-toggled focus was body, expected accept-toggle');

        server.setSeed('chrome-clip-dialog-close');
        const chromeClipDialog = await driveJourney(chromiumBrowser, server.origin, 'chromium', mode);
        assertNoRuntimeErrors(chromeClipDialog, mode);
        expect(() => assertExpectedTranscript(chromeClipDialog, mode)).toThrow('dialog-open active control close-dialog must be sequentially keyboard reachable');
        const clipDialogDiag = captureError(() => compareBrowserTranscripts(chromeClipDialog, peerClean, mode));
        expect(clipDialogDiag).toContain(`dialog-open.activeKeyboardReachable: chromium=false peer=true (${mode})`);

        server.setSeed('chrome-clip-checked-toggle');
        const chromeClipToggle = await driveJourney(chromiumBrowser, server.origin, 'chromium', mode);
        assertNoRuntimeErrors(chromeClipToggle, mode);
        expect(() => assertExpectedTranscript(chromeClipToggle, mode)).toThrow('typed-and-toggled active control accept-toggle must be sequentially keyboard reachable');
        const clipToggleDiag = captureError(() => compareBrowserTranscripts(chromeClipToggle, peerClean, mode));
        expect(clipToggleDiag).toContain(`typed-and-toggled.activeKeyboardReachable: chromium=false peer=true (${mode})`);

        server.setSeed('chrome-clip-returned-home-open-detail');
        const chromeClipOpen = await driveJourney(chromiumBrowser, server.origin, 'chromium', mode);
        assertNoRuntimeErrors(chromeClipOpen, mode);
        expect(() => assertExpectedTranscript(chromeClipOpen, mode)).toThrow('returned-home open-detail button must be visible');
        const clipOpenDiag = captureError(() => compareBrowserTranscripts(chromeClipOpen, peerClean, mode));
        expect(clipOpenDiag).toContain(`returned-home.openDetailVisible: chromium=false peer=true (${mode})`);

        server.setSeed('chrome-runtime-error');
        const chromeErr = await driveJourney(chromiumBrowser, server.origin, 'chromium', mode);
        expect(chromeErr.consoleErrors.some(msg => msg.includes('seeded-console-error'))).toBe(true);
        expect(chromeErr.unhandledRejections.some(msg => msg.includes('seeded-rejection'))).toBe(true);
        expect(() => assertNoRuntimeErrors(chromeErr, mode)).toThrow(/page errors|unhandled rejections|console errors/);
        expect(() => assertNoRuntimeErrors({...chromeErr, pageErrors: []}, mode)).toThrow('unhandled rejections');
        expect(() => assertNoRuntimeErrors({...chromeErr, pageErrors: [], unhandledRejections: []}, mode)).toThrow('console errors');
      }

      server.setSeed('popstate-broken');
      const popstateRefusal = await captureAsyncError(() =>
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode, {disableNavigationApi: true, backTimeoutMs: 800}));
      expect(popstateRefusal).toContain('timed out waiting for');
      expect(popstateRefusal).toContain('goBack /');

      server.setSeed('peer-platform-divergence');
      const [chromeControl, peerDiverged] = await Promise.all([
        driveJourney(chromiumBrowser, server.origin, 'chromium', mode),
        driveJourney(peerBrowser, server.origin, PEER_ENGINE, mode),
      ]);
      assertExpectedTranscript(chromeControl, mode);
      assertNoRuntimeErrors(peerDiverged, mode);
      const peerDivergedSteps = Object.fromEntries(peerDiverged.steps.map(s => [s.step, s]));
      expect(peerDivergedSteps['back-home'].activeTestId).toBe('home-heading');
      expect(peerDivergedSteps['returned-other'].activeTestId).toBe('other-heading');
      const peerDiagnostic = captureError(() => compareBrowserTranscripts(chromeControl, peerDiverged, mode));
      expect(peerDiagnostic).toContain('cross-browser divergence: chromium diverged from peer');
      expect(peerDiagnostic).toContain(`back-home.activeTestId: chromium="open-detail" peer="home-heading" (${mode})`);
      expect(peerDiagnostic).toContain(`returned-other.activeTestId: chromium="tab-home" peer="other-heading" (${mode})`);
    } finally {
      server.setSeed(null);
    }
  }
  console.error('');
  console.error(`seed refused: chrome-platform-divergence :: ${releaseDiagnostic}`);
}, 120000);
