import {afterAll, afterEach, beforeAll, beforeEach, describe, expect, test} from 'bun:test';
import {copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {within} from '../../tools/browser/paths.mjs';
import {fixtureReady, webPublisher} from './support/browser.mjs';
import {once, rejectionMessage} from './support/differential.mjs';

const modes = ['release', 'development'];
const frames = 'new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))';

const DIALOG_APP = `component App:
  state agreed = false
  state muted = true
  state expanded = false
  state statusMsg = "Idle"
  state updates = 0
  action toggleAgree:
    agreed = !agreed
    statusMsg = "Terms accepted"
    updates = updates + 1
  action toggleMute:
    muted = !muted
    updates = updates + 1
  action toggleDetails:
    expanded = !expanded
    updates = updates + 1
  action openConfirm:
    showModal("confirm")
  action closeConfirm:
    close("confirm")
  view:
    column width=360:
      text "Assistive Tree Probe" role="heading" aria-level=1 testId="hdr"
      button role="checkbox" aria-checked=agreed aria-label="Accept terms" press=toggleAgree testId="chk-agree":
        text "Agree"
      button role="switch" aria-checked=muted aria-label="Mute alerts" press=toggleMute testId="sw-mute":
        text "Mute"
      button aria-expanded=expanded aria-label="More details" press=toggleDetails testId="btn-details":
        text "Details"
      text "Hidden secret" aria-hidden=true testId="hidden-secret"
      text statusMsg role="status" aria-live="polite" testId="live-status"
      text \`\${updates}\` testId="update-count"
      button press=openConfirm aria-label="Open confirmation" testId="open-confirm":
        text "Open"
      dialog id="confirm" aria-label="Confirm action" testId="confirm-dialog":
        text "Confirm changes" role="heading" aria-level=2
        button press=closeConfirm aria-label="Dismiss confirmation" testId="close-confirm":
          text "Close"
`;

const ROUTE_APP = `routes nav:
  tab home "/" render=build:
    detail "/detail" render=build
  notfound render=build
component App:
  action goDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=\`\${top(nav).id}\` navigate=follow width=360 height=360:
      if top(nav).name == "notfound":
        text "Missing"
      for visit in stack(nav) key=visit.id:
        if visit.name == "home":
          column navigationKey=\`\${visit.id}\` testId="home-pane":
            head title="Home"
            text "Home Heading" role="heading" aria-level=1 testId="home-hdr"
            button press=goDetail aria-label="Open detail" testId="go-detail":
              text "Open detail"
        if visit.name == "detail":
          column navigationKey=\`\${visit.id}\` testId="detail-pane":
            head title="Detail"
            text "Detail Heading" role="heading" aria-level=1 testId="detail-hdr"
            button press=goBack aria-label="Back home" testId="go-back":
              text "Back home"
`;

function axProp(node, name) {
  return node?.properties?.find(prop => prop.name === name)?.value?.value;
}

function summarizeAxTree(nodes) {
  const exposed = nodes.filter(node => !node.ignored);
  const byId = new Map(nodes.map(node => [node.nodeId, node]));
  const textOf = node => {
    if (node.name?.value) return node.name.value;
    const parts = [];
    for (const childId of node.childIds ?? []) {
      const child = byId.get(childId);
      if (child && !child.ignored) {
        const piece = textOf(child);
        if (piece) parts.push(piece);
      }
    }
    return parts.join('');
  };
  return {
    find(role, name) {
      return exposed.find(node => node.role?.value === role && node.name?.value === name) ?? null;
    },
    hasText(needle) {
      return exposed.some(node => textOf(node) === needle);
    },
    statusNodes() {
      return exposed
        .filter(node => node.role?.value === 'status')
        .map(node => ({
          text: textOf(node),
          live: axProp(node, 'live'),
        }));
    },
  };
}

describe('Chrome accessibility tree', () => {
  const products = new Map();
  let temp, publisher, browser;

  async function publish(name, source, mode) {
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
    expect(existsSync(join(out, 'provenance.json')), `${name}/${mode} provenance.json`).toBe(mode === 'development');
    return {out, html: readFileSync(join(out, 'index.html'), 'utf8')};
  }

  beforeAll(async () => {
    publisher = webPublisher();
    temp = mkdtempSync(resolve(tmpdir(), 'exact-ax-tree-'));
    for (const mode of modes) {
      products.set(`dialog/${mode}`, await publish('dialog', DIALOG_APP, mode));
      products.set(`route/${mode}`, await publish('route', ROUTE_APP, mode));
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

  async function withPage(product, readyCondition, run, {mutate = html => html} = {}) {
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
      const axTree = async () => {
        await evaluate(frames);
        await assertCleanPage();
        const {nodes} = await send('Accessibility.getFullAXTree');
        return summarizeAxTree(nodes);
      };
      const backendNodeIdFor = async testId => {
        const remote = await send('Runtime.evaluate', {
          expression: `get(${JSON.stringify(testId)})`,
          returnByValue: false,
        });
        if (remote.exceptionDetails) throw Error(JSON.stringify(remote.exceptionDetails));
        if (!remote.result.objectId) return null;
        try {
          const {node} = await send('DOM.describeNode', {objectId: remote.result.objectId});
          return node.backendNodeId;
        } finally {
          await send('Runtime.releaseObject', {objectId: remote.result.objectId}).catch(() => {});
        }
      };
      const clickAxNode = async (axNode, label) => {
        if (!axNode?.backendDOMNodeId) {
          throw Error(`AX node missing backendDOMNodeId for ${label}`);
        }
        const {model} = await send('DOM.getBoxModel', {backendNodeId: axNode.backendDOMNodeId});
        const quad = model.content;
        const x = (quad[0] + quad[2] + quad[4] + quad[6]) / 4;
        const y = (quad[1] + quad[3] + quad[5] + quad[7]) / 4;
        if (!Number.isFinite(x) || !Number.isFinite(y) || model.width <= 0 || model.height <= 0) {
          throw Error(`AX node ${label} has empty box model: ${JSON.stringify(model)}`);
        }
        await send('Input.dispatchMouseEvent', {type: 'mouseMoved', x, y, button: 'none', buttons: 0});
        await send('Input.dispatchMouseEvent', {
          type: 'mousePressed',
          x,
          y,
          button: 'left',
          buttons: 1,
          clickCount: 1,
        });
        await send('Input.dispatchMouseEvent', {
          type: 'mouseReleased',
          x,
          y,
          button: 'left',
          buttons: 0,
          clickCount: 1,
        });
      };
      await send('Page.enable');
      await send('Runtime.enable');
      await send('DOM.enable');
      await send('Accessibility.enable');
      await send('Emulation.setDeviceMetricsOverride', {
        width: 480,
        height: 480,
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
        'outside-process-assistive-tree',
        `location.origin === ${targetOrigin} && typeof get === 'function' && document.readyState === 'complete' && (${readyCondition})`,
      );
      await run({evaluate, clickAxNode, backendNodeIdFor, axTree});
      await assertCleanPage();
    } finally {
      try {
        if (targetId) await browser.cdp.send('Target.closeTarget', {targetId}).catch(() => {});
      } finally {
        await server.stop(true);
      }
    }
  }

  async function verifyDialogAssistiveTree(product, {mode, mutate}) {
    await withPage(
      product,
      "!!get('chk-agree') && !!get('open-confirm') && !!get('confirm-dialog') && !!get('update-count')",
      async ({evaluate, clickAxNode, backendNodeIdFor, axTree}) => {
        const snapshot = async stage => {
          const tree = await axTree();
          if ((await evaluate("get('hidden-secret')?.textContent")) !== 'Hidden secret') {
            throw Error(`hidden text missing from DOM ${stage} (${mode})`);
          }
          if (tree.hasText('Hidden secret')) {
            throw Error(`aria-hidden text exposed in AXTree ${stage} (${mode})`);
          }
          return tree;
        };
        const openerDomId = await backendNodeIdFor('open-confirm');
        const controls = async (stage, {agreed, muted, expanded}) => {
          const tree = await snapshot(stage);
          expect(tree.find('dialog', 'Confirm action')).toBeNull();
          expect(tree.find('button', 'Dismiss confirmation')).toBeNull();
          expect(axProp(tree.find('heading', 'Assistive Tree Probe'), 'level')).toBe(1);

          const opener = tree.find('button', 'Open confirmation');
          if (!opener) {
            throw Error(`dialog opener missing from outside-process AXTree: Open confirmation (${mode})`);
          }
          if (opener.backendDOMNodeId !== openerDomId) {
            throw Error(`dialog opener AX node mismatched DOM target: Open confirmation (${mode})`);
          }

          const agree = tree.find('checkbox', 'Accept terms');
          const checked = axProp(agree, 'checked');
          if (checked !== String(agreed)) {
            throw Error(`checkbox state stale in outside-process AXTree: Accept terms checked=${checked} (${mode})`);
          }
          const mute = tree.find('switch', 'Mute alerts');
          if (!mute) {
            throw Error(`switch missing from outside-process AXTree ${stage}: Mute alerts (${mode})`);
          }
          expect(axProp(mute, 'checked'), stage).toBe(String(muted));
          const details = tree.find('button', 'More details');
          expect(axProp(details, 'expanded'), stage).toBe(expanded);

          const status = tree.statusNodes();
          if (!status.length) {
            throw Error(`live status region missing from outside-process AXTree (${mode})`);
          }
          expect(status, stage).toEqual([{text: agreed ? 'Terms accepted' : 'Idle', live: 'polite'}]);
          return {agree, mute, details, opener};
        };

        const initial = await controls('initially', {agreed: false, muted: true, expanded: false});
        await clickAxNode(initial.agree, 'Accept terms');
        await fixtureReady(
          {evaluate},
          'checkbox update committed',
          "get('update-count')?.textContent === '1' && get('live-status')?.textContent === 'Terms accepted'",
        );

        const afterAgree = await controls('after agreement', {agreed: true, muted: true, expanded: false});
        await clickAxNode(afterAgree.mute, 'Mute alerts');
        await fixtureReady({evaluate}, 'switch update committed', "get('update-count')?.textContent === '2'");

        const afterMute = await controls('after mute', {agreed: true, muted: false, expanded: false});
        await clickAxNode(afterMute.details, 'More details');
        await fixtureReady({evaluate}, 'disclosure update committed', "get('update-count')?.textContent === '3'");

        const finalState = {agreed: true, muted: false, expanded: true};
        const updated = await controls('after disclosure', finalState);
        await clickAxNode(updated.opener, 'Open confirmation');
        await fixtureReady({evaluate}, 'modal dialog open', "get('confirm-dialog')?.open === true");

        const modalTree = await snapshot('while dialog is open');
        const modalDialog = modalTree.find('dialog', 'Confirm action');
        expect(modalDialog, 'open modal dialog in AXTree').toBeTruthy();
        const dialogHeading = modalTree.find('heading', 'Confirm changes');
        expect(dialogHeading, 'modal dialog heading in AXTree').toBeTruthy();
        expect(axProp(dialogHeading, 'level')).toBe(2);
        const closeButton = modalTree.find('button', 'Dismiss confirmation');
        expect(closeButton, 'modal close button in AXTree').toBeTruthy();

        const leakedCovered = modalTree.find('checkbox', 'Accept terms');
        if (leakedCovered) {
          throw Error(`covered control remained exposed in outside-process AXTree: Accept terms (${mode})`);
        }
        expect(axProp(modalDialog, 'modal')).toBe(true);
        expect(modalTree.find('switch', 'Mute alerts')).toBeNull();
        expect(modalTree.find('button', 'More details')).toBeNull();
        expect(modalTree.find('button', 'Open confirmation')).toBeNull();

        await clickAxNode(closeButton, 'Dismiss confirmation');
        await fixtureReady({evaluate}, 'modal dialog closed', "get('confirm-dialog')?.open === false");

        await controls('after dismissal', finalState);
      },
      {mutate},
    );
  }

  async function verifyInactiveRouteAssistiveTree(product, {mode, mutate}) {
    await withPage(
      product,
      "!!get('home-hdr') && !!get('go-detail')",
      async ({evaluate, clickAxNode, axTree}) => {
        const homeTree = await axTree();
        expect(homeTree.find('heading', 'Home Heading')).toBeTruthy();
        const openDetail = homeTree.find('button', 'Open detail');
        expect(openDetail).toBeTruthy();
        expect(homeTree.find('heading', 'Detail Heading')).toBeNull();
        expect(homeTree.find('button', 'Back home')).toBeNull();

        await clickAxNode(openDetail, 'Open detail');
        await fixtureReady(
          {evaluate},
          'detail route active',
          "location.pathname === '/detail' && !!get('detail-hdr') && !!get('go-back')",
        );

        const detailTree = await axTree();
        expect(
          await evaluate("!!get('home-pane')?.isConnected && !!get('go-detail')?.isConnected"),
          'inactive route stays mounted',
        ).toBe(true);
        expect(detailTree.find('heading', 'Detail Heading')).toBeTruthy();
        const backHome = detailTree.find('button', 'Back home');
        expect(backHome).toBeTruthy();
        if (detailTree.find('button', 'Open detail')) {
          throw Error(`inactive route control remained exposed in outside-process AXTree: Open detail (${mode})`);
        }
        expect(detailTree.find('heading', 'Home Heading')).toBeNull();

        await clickAxNode(backHome, 'Back home');
        await fixtureReady(
          {evaluate},
          'home route restored',
          "location.pathname === '/' && !!get('go-detail') && !get('detail-hdr')",
        );

        const restoredTree = await axTree();
        expect(restoredTree.find('heading', 'Home Heading')).toBeTruthy();
        expect(restoredTree.find('button', 'Open detail')).toBeTruthy();
        expect(restoredTree.find('heading', 'Detail Heading')).toBeNull();
        expect(restoredTree.find('button', 'Back home')).toBeNull();
      },
      {mutate},
    );
  }

  test('control states and live status update, and the modal hides background controls', async () => {
    const nonModalSeed = html => once(html, 'node.showModal();', 'node.show();');
    const ariaHiddenSeed = html => once(once(html, 'aria-hidden="true"', ''), "'aria-hidden':true,", '');
    const droppedHiddenSeed = html =>
      once(html, 'node.showModal();', "{node.showModal();r.querySelector('[data-testid=hidden-secret]').remove();}");
    const postUpdateAriaHiddenSeed = html =>
      once(
        html,
        '\'aria-hidden\':true,\'data-testid\':"hidden-secret"',
        '\'aria-hidden\':!s0,\'data-testid\':"hidden-secret"',
      );
    const postMuteAriaHiddenSeed = html =>
      once(
        html,
        '\'aria-hidden\':true,\'data-testid\':"hidden-secret"',
        '\'aria-hidden\':(s1||s2),\'data-testid\':"hidden-secret"',
      );
    const hiddenOpenerSeed = html =>
      once(
        once(html, 'data-testid="open-confirm"', 'data-testid="open-confirm" aria-hidden="true"'),
        '\'data-testid\':"open-confirm"',
        '\'aria-hidden\':true,\'data-testid\':"open-confirm"',
      );
    const swappedOpenerSeed = html => {
      const next = once(html, '\'aria-label\':"More details"', '\'aria-label\':(s2?"Open confirmation":"More details")');
      return once(next, '\'aria-label\':"Open confirmation"', '\'aria-label\':(s2?"More details":"Open confirmation")');
    };
    const hiddenSwitchAfterAgreeSeed = html =>
      once(html, '\'data-testid\':"sw-mute"', '\'aria-hidden\':s0,\'data-testid\':"sw-mute"');
    const statusRoleSeed = html =>
      once(once(html, 'role="status" aria-live="polite"', ''), 'role:"status",\'aria-live\':"polite",', '');
    const staleCheckedSeed = html =>
      once(
        html,
        'if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);',
        "if(name!=='aria-checked'&&node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
      );

    let releaseWitness = null;
    for (const mode of modes) {
      const product = products.get(`dialog/${mode}`);
      await verifyDialogAssistiveTree(product, {mode});
      const refuse = async (mutate, diagnostic) => {
        const message = await rejectionMessage(verifyDialogAssistiveTree(product, {mode, mutate}));
        expect(message, `${mutate.name} (${mode})`).toBe(`${diagnostic} (${mode})`);
        return message;
      };
      const message = await refuse(nonModalSeed, 'covered control remained exposed in outside-process AXTree: Accept terms');
      if (mode === 'release') releaseWitness = message;
      await refuse(droppedHiddenSeed, 'hidden text missing from DOM while dialog is open');
      await refuse(ariaHiddenSeed, 'aria-hidden text exposed in AXTree initially');
      await refuse(postUpdateAriaHiddenSeed, 'aria-hidden text exposed in AXTree after agreement');
      await refuse(postMuteAriaHiddenSeed, 'aria-hidden text exposed in AXTree after mute');
      await refuse(hiddenOpenerSeed, 'dialog opener missing from outside-process AXTree: Open confirmation');
      await refuse(swappedOpenerSeed, 'dialog opener AX node mismatched DOM target: Open confirmation');
      await refuse(hiddenSwitchAfterAgreeSeed, 'switch missing from outside-process AXTree after agreement: Mute alerts');
      await refuse(statusRoleSeed, 'live status region missing from outside-process AXTree');
      await refuse(staleCheckedSeed, 'checkbox state stale in outside-process AXTree: Accept terms checked=false');
    }
    console.info(`seed refused: dialog-show-exposes-covered-ax-controls :: ${releaseWitness}`);
  }, 60000);

  test('a covered route stays mounted and leaves the tree until Back', async () => {
    const exposeInactiveRouteSeed = html => once(html, 'node.inert=inert;', 'node.inert=false;');
    for (const mode of modes) {
      const product = products.get(`route/${mode}`);
      await verifyInactiveRouteAssistiveTree(product, {mode});
      const message = await rejectionMessage(
        verifyInactiveRouteAssistiveTree(product, {mode, mutate: exposeInactiveRouteSeed}),
      );
      expect(message).toBe(`inactive route control remained exposed in outside-process AXTree: Open detail (${mode})`);
    }
  }, 60000);
});
