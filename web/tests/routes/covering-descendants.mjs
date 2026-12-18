import assert from 'node:assert/strict';
import { decodePng } from '../../../tools/browser/png.mjs';
import { fixtureReady } from '../support/browser.mjs';
import { coveringDescendantEdgeFixtures, coveringDescendantEdgeTests } from './covering-descendants-edge.mjs';

export function countMagentaPixels(pngBase64) {
  const { data } = decodePng(Buffer.from(pngBase64, 'base64'));
  let hits = 0;
  for (let o = 0; o < data.length; o += 4) {
    if (data[o] > 200 && data[o + 3] > 220 && data[o] - data[o + 1] > 40 && data[o + 2] - data[o + 1] > 15) hits++;
  }
  return hits;
}

export const visibleDescendantSource = `routes nav:
  home "/" render=build:
    detail "/detail" render=build
  notfound render=build
component App:
  action follow(url: string):
    nav = go(nav, url)
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  view:
    main navigationKey=\`\${top(nav).id}\` navigate=follow position="relative" width=320 background-color="#ffffff":
      row:
        button press=openDetail testId="push-detail":
          text "Open detail"
        button press=goBack testId="go-back":
          text "Back"
      for entry in stack(nav) key=entry.id:
        column navigationKey=\`\${entry.id}\` transition="opacity 30s linear" testId=\`visit-\${entry.name}\`:
          if entry.name == "home":
            column visibility="visible" width=240 height=80 background-color="#ff00aa" testId="visible-child":
              text "Covered beacon"
            table testId="covered-table":
              tbody:
                tr:
                  td height=24:
                    text "Kept"
                tr visibility="collapse" testId="collapsed-row":
                  td visibility="visible" height=120 background-color="#ff00aa":
                    text "Collapsed"
          if entry.name == "detail":
            text "Active detail"
            column inert=true visibility="hidden" testId="authored-inert-host":
              column visibility="visible" width=40 height=20 testId="authored-visible-child":
                text "Preview"
`;

const discreteTransitionSource = `routes nav:
  home "/" render=build:
    detail "/detail" render=build
  notfound render=build
component App:
  state hits = 0
  action follow(url: string):
    nav = go(nav, url)
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  action bump:
    hits = hits + 1
  view:
    main navigationKey=\`\${top(nav).id}\` navigate=follow position="relative" width=320 background-color="#ffffff":
      row:
        button press=openDetail testId="push-detail":
          text "Open detail"
        button press=goBack testId="go-back":
          text "Back"
      for entry in stack(nav) key=entry.id:
        column navigationKey=\`\${entry.id}\` testId=\`visit-\${entry.name}\`:
          if entry.name == "home":
            column testId="nested-wrap":
              button visibility="visible" press=bump width=240 height=80 background-color="#ff00aa" testId="visible-child":
                text \`\${hits}\` testId="home-hits"
          if entry.name == "detail":
            text "Active detail"
`;

const collapsedTbodyPaneSource = `routes nav:
  home "/" render=build:
    detail "/detail" render=build
  notfound render=build
component App:
  action follow(url: string):
    nav = go(nav, url)
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  view:
    table navigationKey=\`\${top(nav).id}\` navigate=follow width=320 background-color="#ffffff" testId="keyed-tbody-table":
      thead:
        tr:
          th:
            button press=openDetail testId="push-detail":
              text "Open detail"
            button press=goBack testId="go-back":
              text "Back"
      for entry in stack(nav) key=entry.id:
        tbody navigationKey=\`\${entry.id}\` visibility=(entry.name == "home" && top(nav).name != "home" ? "collapse" : "visible") testId=\`visit-\${entry.name}\`:
          if entry.name == "home":
            tr:
              td visibility="visible" height=120 background-color="#ff00aa":
                text "Collapsed group"
          if entry.name == "detail":
            tr:
              td height=24:
                text "Active detail"
`;

export const stylesheetCollapsedTbodySource = `routes nav:
  home "/" render=build:
    detail "/detail" render=build
  notfound render=build
component App:
  action follow(url: string):
    nav = go(nav, url)
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  view:
    table navigationKey=\`\${top(nav).id}\` navigate=follow width=320 background-color="#ffffff" testId="keyed-tbody-table":
      thead:
        tr:
          th:
            button press=openDetail testId="push-detail":
              text "Open detail"
            button press=goBack testId="go-back":
              text "Back"
      for entry in stack(nav) key=entry.id:
        tbody navigationKey=\`\${entry.id}\` testId=\`visit-\${entry.name}\`:
          if entry.name == "home":
            tr:
              td visibility="visible" height=120 background-color="#ff00aa":
                text "Collapsed group"
          if entry.name == "detail":
            tr:
              td height=24:
                text "Active detail"
`;

export const visibleDescendantTabpanelSource = `routes nav:
  tab home "/" render=build
  tab other "/other" render=build
component App:
  state hits = 0
  action pick(t: string):
    nav = select(nav, t)
  action bump:
    hits = hits + 1
  view:
    main navigationKey=\`\${top(nav).id}\` position="relative" width=320 height=240 background-color="#ffffff":
      row role="tablist":
        button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home") testId="tab-home":
          text "Home"
        button role="tab" aria-controls="panel-other" aria-selected=(nav.tab == "other") press=pick("other") testId="tab-other":
          text "Other"
      for t in nav.tabs key=t.name:
        column role="tabpanel" id=\`panel-\${t.name}\` position="absolute" top=40 left=0 width=240 height=160 z-index=(t.name == "home" ? 2 : 1) testId=\`panel-\${t.name}\`:
          column display="none" testId=\`hidden-sibling-\${t.name}\`:
            text "hidden"
          for entry in t.stack key=entry.id:
            column navigationKey=\`\${entry.id}\` position="absolute" inset=0 testId=\`visit-\${entry.name}\`:
              if entry.name == "home":
                column visibility="visible" width=240 height=120 background-color="#ff00aa" testId="visible-child":
                  text "Covered tabpanel beacon"
              if entry.name == "other":
                button press=bump width=200 height=80 testId="other-action":
                  text \`\${hits}\` testId="other-hits"
`;

const authoredInertDiscreteSource = `routes nav:
  home "/" render=build:
    detail "/detail" render=build
  notfound render=build
component App:
  state hits = 0
  state tick = 0
  state locked = false
  action follow(url: string):
    nav = go(nav, url)
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  action toggleLock:
    locked = !locked
  action bump:
    hits = hits + 1
  action bumpTick:
    tick = tick + 1
  view:
    main navigationKey=\`\${top(nav).id}\` navigate=follow position="relative" width=320 background-color="#ffffff":
      row:
        button press=openDetail testId="push-detail":
          text "Open detail"
        button press=goBack testId="go-back":
          text "Back"
        button press=toggleLock testId="toggle-lock":
          text "Lock"
        button press=bumpTick testId="bump-tick":
          text \`\${tick}\` testId="tick-count"
      for entry in stack(nav) key=entry.id:
        column navigationKey=\`\${entry.id}\` inert=locked testId=\`visit-\${entry.name}\`:
          if entry.name == "home":
            button visibility="visible" press=bump width=240 height=80 background-color="#ff00aa" testId="visible-child":
              text \`\${hits}\` testId="home-hits"
          if entry.name == "detail":
            text "Active detail"
`;

const mixedStackTabpanelSource = `routes nav:
  tab home "/" render=build:
    detail "/detail" render=build
  tab other "/other" render=build
component App:
  state locked = false
  state hits = 0
  action pick(t: string):
    nav = select(nav, t)
  action openDetail:
    nav = push(nav, "/detail")
  action toggleLock:
    locked = !locked
  action bump:
    hits = hits + 1
  view:
    main navigationKey=\`\${top(nav).id}\` position="relative" width=320 height=280 background-color="#ffffff":
      row role="tablist":
        button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home") testId="tab-home":
          text "Home"
        button role="tab" aria-controls="panel-other" aria-selected=(nav.tab == "other") press=pick("other") testId="tab-other":
          text "Other"
        button press=openDetail testId="push-detail":
          text "Detail"
        button press=toggleLock testId="toggle-lock":
          text "Lock"
      for t in nav.tabs key=t.name:
        column role="tabpanel" id=\`panel-\${t.name}\` position="absolute" top=44 left=0 width=240 height=200 z-index=(t.name == "home" ? 2 : 1) testId=\`panel-\${t.name}\`:
          for entry in t.stack key=entry.id:
            column navigationKey=\`\${entry.id}\` inert=(entry.name == "detail" ? locked : false) position="absolute" inset=0 testId=\`visit-\${entry.name}\`:
              if entry.name == "home":
                column visibility="visible" width=240 height=120 background-color="#ff00aa" testId="visible-child":
                  text "Covered home beacon"
              elif entry.name == "detail":
                button press=bump width=200 height=80 testId="detail-action":
                  text \`\${hits}\` testId="detail-hits"
              else:
                button press=bump width=200 height=80 testId="other-action":
                  text \`\${hits}\` testId="other-hits"
`;

export const coveringDescendantFixtures = [
  { id: 'visible-descendant', entries: ['/', '/detail'], source: visibleDescendantSource },
  { id: 'discrete-transition', entries: ['/', '/detail'], source: discreteTransitionSource },
  { id: 'authored-inert-discrete', entries: ['/', '/detail'], source: authoredInertDiscreteSource },
  { id: 'collapsed-tbody-pane', entries: ['/', '/detail'], source: collapsedTbodyPaneSource },
  { id: 'stylesheet-collapsed-tbody', entries: ['/', '/detail'], source: stylesheetCollapsedTbodySource },
  { id: 'visible-descendant-tabpanel', entries: ['/', '/other'], source: visibleDescendantTabpanelSource },
  { id: 'mixed-stack-tabpanel', entries: ['/', '/detail', '/other'], source: mixedStackTabpanelSource },
  ...coveringDescendantEdgeFixtures,
];

export function coveringDescendantTests({ test, tab, modes, marker, node, settle, observe }) {
  const viewport = page => page.call('Emulation.setDeviceMetricsOverride', {
    width: 480, height: 360, deviceScaleFactor: 1, mobile: false,
  });
  const replaceRule = (html, replacement) => {
    const count = html.split(marker).length - 1;
    assert.ok(count >= 1, `expected at least one covering CSS occurrence, found ${count}`);
    return html.replaceAll(marker, replacement);
  };
  const revertRule = html => replaceRule(html, '[data-route-pane][inert]{visibility:hidden}');
  const expandCollapseSeed = html =>
    replaceRule(html, '[data-route-pane=""][inert],[data-route-pane=""][inert] *{visibility:hidden!important}');
  const importantVisSeed = html =>
    replaceRule(html, '[data-route-pane=""][inert]{visibility:hidden!important;clip-path:polygon(0 0)!important}');
  const nonZeroSpecVisSeed = html =>
    replaceRule(html, '[data-route-pane=""][inert]{visibility:hidden}[data-route-pane]{transition-behavior:normal!important}[data-route-pane=""][inert]{clip-path:polygon(0 0)!important}');
  const unlayeredWhereSeed = html =>
    replaceRule(html, ':where([data-route-pane=""][inert]){visibility:hidden}[data-route-pane]{transition-behavior:normal!important}[data-route-pane=""][inert]{clip-path:polygon(0 0)!important}');
  const unlayeredImportantSeed = html =>
    replaceRule(html, '@layer{:where([data-route-pane=""][inert]){visibility:hidden}}[data-route-pane]{transition-behavior:normal!important}[data-route-pane=""][inert]{clip-path:polygon(0 0)!important}');
  const dropInteractivityCancelSeed = html => {
    const needle = "a.transitionProperty==='interactivity'||a.transitionProperty==='pointer-events'";
    assert.ok(html.includes(needle), 'expected interactivity/pointer-events transition cancellation hook');
    return html.replaceAll(needle, 'false');
  };
  const opacityTransitionSeed = html =>
    replaceRule(html, '@layer{:where([data-route-pane=""][inert]){visibility:hidden}[data-route-pane=""][inert]{opacity:0!important}}');
  const addHeadStyle = (html, css) => {
    assert.ok(html.includes('</head>'), 'expected </head> in published HTML');
    return html.replace('</head>', `<style>${css}</style></head>`);
  };
  const discreteTransitionStyle = html =>
    addHeadStyle(html, '[data-route-pane]{transition:all 30s linear allow-discrete}');
  const layeredImportantOverrideStyle = html =>
    addHeadStyle(html, '@layer app{[data-route-pane]{transition:all 2s linear allow-discrete!important;clip-path:inset(0)!important}}');
  const descendantDiscreteStyle = html =>
    addHeadStyle(html, '[data-testid="nested-wrap"],[data-testid="visible-child"]{transition:all 30s linear allow-discrete}');
  const singlePassCancelSeed = html => {
    const needle = 'c&&k<=n';
    assert.ok(html.includes(needle), 'expected bounded re-scan interactivity cancellation loop');
    return html.replaceAll(needle, 'c&&k<1');
  };
  const authoredDiscreteStyle = html =>
    addHeadStyle(html, '[data-testid="visit-home"]{transition:all 30s linear allow-discrete}');
  const dropTransitionBehaviorSeed = html =>
    replaceRule(
      discreteTransitionStyle(html),
      '@layer{:where([data-route-pane=""][inert]){visibility:hidden}[data-route-pane=""][inert]{clip-path:polygon(0 0)!important}}',
    );
  const dropPersistentAuthoredPaneSeed = html => {
    const styled = authoredDiscreteStyle(html);
    const matches = styled.match(/\?'':'0'/g);
    assert.ok((matches?.length ?? 0) >= 1, 'expected persistent active marker for authored-inert pane');
    return styled.replaceAll("?'':'0'", "?'':null");
  };
  const stylesheetCollapse = html => addHeadStyle(html, 'tbody:has(+ tbody){visibility:collapse}');
  const layeredStylesheetCollapse = html =>
    addHeadStyle(html, '@layer app{tbody:has(+ tbody){visibility:collapse}}');
  const appendCoveringAfterAuthorSeed = html => {
    const styled = layeredStylesheetCollapse(html);
    const needle = "document.head.insertAdjacentHTML('afterbegin','<style>";
    assert.ok(styled.includes(needle), 'expected afterbegin covering style injection');
    return styled.replaceAll(needle, "document.head.insertAdjacentHTML('beforeend','<style>");
  };

  for (const mode of modes) test(`covering hides explicitly visible descendants inside covered panes (${mode})`, async () => {
    const readStackCovered = async page => {
      await page.evaluate(settle);
      const state = await page.evaluate(`({
        homeVis: getComputedStyle(${node('visit-home')}).visibility,
        homeClip: getComputedStyle(${node('visit-home')}).clipPath,
        homeOpacity: getComputedStyle(${node('visit-home')}).opacity,
        homeInert: ${node('visit-home')}.hasAttribute('inert'),
        activeVis: getComputedStyle(${node('visit-detail')}).visibility,
        authoredHostInert: ${node('authored-inert-host')}.hasAttribute('inert'),
        authoredHostVis: getComputedStyle(${node('authored-inert-host')}).visibility,
        authoredHostClip: getComputedStyle(${node('authored-inert-host')}).clipPath,
        authoredVis: getComputedStyle(${node('authored-visible-child')}).visibility,
        collapsedVis: getComputedStyle(${node('collapsed-row')}).visibility,
        collapsedHeight: Math.round(${node('collapsed-row')}.getBoundingClientRect().height),
        tableHeight: Math.round(${node('covered-table')}.getBoundingClientRect().height),
        detailTop: Math.round(${node('visit-detail')}.getBoundingClientRect().top),
      })`);
      const shot = await page.call('Page.captureScreenshot', { format: 'png' });
      return { ...state, magenta: countMagentaPixels(shot.data) };
    };
    const readDiscreteCovered = async page => {
      await page.evaluate(settle);
      const state = await page.evaluate(`({
        homeClip: getComputedStyle(${node('visit-home')}).clipPath,
        homeInert: ${node('visit-home')}.hasAttribute('inert'),
        homeMarker: ${node('visit-home')}.getAttribute('data-route-pane'),
        homeHits: ${node('home-hits')}.textContent,
        activeVis: getComputedStyle(${node('visit-detail')}).visibility,
        anims: ${node('visit-home')}.getAnimations().map(a => a.transitionProperty),
      })`);
      const shot = await page.call('Page.captureScreenshot', { format: 'png' });
      return { ...state, magenta: countMagentaPixels(shot.data) };
    };
    const readCollapsedTbody = async page => {
      await page.evaluate(settle);
      const state = await page.evaluate(`({
        tbodyVis: getComputedStyle(${node('visit-home')}).visibility,
        tbodyClip: getComputedStyle(${node('visit-home')}).clipPath,
        tbodyInert: ${node('visit-home')}.hasAttribute('inert'),
        tbodyHeight: Math.round(${node('visit-home')}.getBoundingClientRect().height),
        detailTop: Math.round(${node('visit-detail')}.getBoundingClientRect().top),
      })`);
      const shot = await page.call('Page.captureScreenshot', { format: 'png' });
      return { ...state, magenta: countMagentaPixels(shot.data) };
    };
    const readTabpanelCovered = async page => {
      await page.evaluate(settle);
      const state = await page.evaluate(`({
        homeVis: getComputedStyle(${node('visit-home')}).visibility,
        homeClip: getComputedStyle(${node('visit-home')}).clipPath,
        homeOpacity: getComputedStyle(${node('visit-home')}).opacity,
        homeInert: ${node('visit-home')}.hasAttribute('inert'),
        activeVis: getComputedStyle(${node('visit-other')}).visibility,
        panelHomePointerEvents: getComputedStyle(${node('panel-home')}).pointerEvents,
      })`);
      const shot = await page.call('Page.captureScreenshot', { format: 'png' });
      return { ...state, magenta: countMagentaPixels(shot.data) };
    };

    const assertStackHidden = (actual, label, expectedTableHeight) => {
      assert.deepEqual(
        {
          homeVis: actual.homeVis, homeClip: actual.homeClip, homeOpacity: actual.homeOpacity,
          homeInert: actual.homeInert, activeVis: actual.activeVis,
          authoredHostInert: actual.authoredHostInert, authoredHostVis: actual.authoredHostVis,
          authoredHostClip: actual.authoredHostClip, authoredVis: actual.authoredVis,
          collapsedVis: actual.collapsedVis, collapsedHeight: actual.collapsedHeight,
          magenta: actual.magenta,
        },
        {
          homeVis: 'hidden', homeClip: 'polygon(0px 0px)', homeOpacity: '1',
          homeInert: true, activeVis: 'visible',
          authoredHostInert: true, authoredHostVis: 'hidden', authoredHostClip: 'none',
          authoredVis: 'visible', collapsedVis: 'collapse', collapsedHeight: 0, magenta: 0,
        },
        `${label} descendant visibility, collapse, opacity, and pixels`,
      );
      if (expectedTableHeight !== undefined) {
        assert.equal(actual.tableHeight, expectedTableHeight, `${label} retains collapsed table height`);
      }
    };
    const assertRevertedLeaks = (actual, label) => {
      assert.equal(actual.homeVis, 'hidden', `${label} reverted pane stays hidden`);
      assert.equal(actual.homeClip, 'none', `${label} reverted pane omits clip-path`);
      assert.ok(actual.magenta > 1000, `${label} reverted descendant paints through (${actual.magenta} px)`);
    };

    let coldDetailTop, coldTableHeight;
    await observe('visible-descendant', mode, '/detail', {
      cold: true, prepare: viewport,
      check: async page => {
        const actual = await readStackCovered(page);
        assertStackHidden(actual, `${mode} cold /detail`);
        coldDetailTop = actual.detailTop;
        coldTableHeight = actual.tableHeight;
      },
    });
    await observe('visible-descendant', mode, '/detail', {
      cold: true, prepare: viewport, mutate: revertRule,
      check: async page => assertRevertedLeaks(await readStackCovered(page), `${mode} cold /detail`),
    });
    await observe('visible-descendant', mode, '/detail', {
      cold: true, prepare: viewport, mutate: expandCollapseSeed,
      check: async page => {
        const expanded = await readStackCovered(page);
        assert.equal(expanded.collapsedVis, 'hidden', `${mode} universal-* seed overwrites collapse`);
        assert.ok(expanded.collapsedHeight >= 100, `${mode} universal-* seed expands collapsed row (${expanded.collapsedHeight}px)`);
        assert.ok(expanded.tableHeight > coldTableHeight + 80, `${mode} universal-* seed grows table`);
        assert.ok(expanded.detailTop > coldDetailTop + 80, `${mode} universal-* seed shifts active detail`);
      },
    });

    let collapsedTbodyDetailTop;
    await observe('collapsed-tbody-pane', mode, '/detail', {
      cold: true, prepare: viewport,
      check: async page => {
        const actual = await readCollapsedTbody(page);
        assert.deepEqual(
          { tbodyVis: actual.tbodyVis, tbodyClip: actual.tbodyClip, tbodyInert: actual.tbodyInert, tbodyHeight: actual.tbodyHeight, magenta: actual.magenta },
          { tbodyVis: 'collapse', tbodyClip: 'polygon(0px 0px)', tbodyInert: true, tbodyHeight: 0, magenta: 0 },
          `${mode} cold keyed tbody keeps collapse geometry and paints zero pixels`,
        );
        collapsedTbodyDetailTop = actual.detailTop;
      },
    });
    await observe('collapsed-tbody-pane', mode, '/', {
      prepare: viewport,
      check: async page => {
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} pushed tbody /detail`, 'location.pathname==="/detail"');
        const actual = await readCollapsedTbody(page);
        assert.deepEqual(
          actual,
          { tbodyVis: 'collapse', tbodyClip: 'polygon(0px 0px)', tbodyInert: true, tbodyHeight: 0, detailTop: collapsedTbodyDetailTop, magenta: 0 },
          `${mode} live keyed tbody keeps collapse geometry and paints zero pixels`,
        );
      },
    });
    await observe('collapsed-tbody-pane', mode, '/detail', {
      cold: true, prepare: viewport, mutate: importantVisSeed,
      check: async page => {
        const expanded = await readCollapsedTbody(page);
        assert.equal(expanded.tbodyVis, 'hidden', `${mode} !important visibility seed overwrites keyed tbody collapse`);
        assert.ok(expanded.tbodyHeight >= 100, `${mode} !important visibility seed expands keyed tbody (${expanded.tbodyHeight}px)`);
        assert.ok(expanded.detailTop > collapsedTbodyDetailTop + 80, `${mode} !important visibility seed shifts active detail`);
      },
    });

    let sheetTbodyDetailTop;
    await observe('stylesheet-collapsed-tbody', mode, '/detail', {
      cold: true, prepare: viewport, mutate: stylesheetCollapse,
      check: async page => {
        const actual = await readCollapsedTbody(page);
        assert.deepEqual(
          { tbodyVis: actual.tbodyVis, tbodyClip: actual.tbodyClip, tbodyInert: actual.tbodyInert, tbodyHeight: actual.tbodyHeight, magenta: actual.magenta },
          { tbodyVis: 'collapse', tbodyClip: 'polygon(0px 0px)', tbodyInert: true, tbodyHeight: 0, magenta: 0 },
          `${mode} stylesheet-authored tbody:has(+ tbody) collapse survives zero-specificity covering rule`,
        );
        sheetTbodyDetailTop = actual.detailTop;
      },
    });
    await observe('stylesheet-collapsed-tbody', mode, '/', {
      prepare: viewport, mutate: stylesheetCollapse,
      check: async page => {
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} pushed stylesheet tbody /detail`, 'location.pathname==="/detail"');
        const actual = await readCollapsedTbody(page);
        assert.deepEqual(
          actual,
          { tbodyVis: 'collapse', tbodyClip: 'polygon(0px 0px)', tbodyInert: true, tbodyHeight: 0, detailTop: sheetTbodyDetailTop, magenta: 0 },
          `${mode} live stylesheet-authored tbody:has(+ tbody) collapse survives covering rule`,
        );
      },
    });
    await observe('stylesheet-collapsed-tbody', mode, '/detail', {
      cold: true, prepare: viewport, mutate: html => nonZeroSpecVisSeed(stylesheetCollapse(html)),
      check: async page => {
        const expanded = await readCollapsedTbody(page);
        assert.equal(expanded.tbodyVis, 'hidden', `${mode} non-zero-specificity visibility seed overrides stylesheet collapse`);
        assert.ok(expanded.tbodyHeight >= 100, `${mode} non-zero-specificity visibility seed expands tbody (${expanded.tbodyHeight}px)`);
        assert.ok(expanded.detailTop > sheetTbodyDetailTop + 80, `${mode} non-zero-specificity visibility seed shifts active detail`);
      },
    });
    await observe('stylesheet-collapsed-tbody', mode, '/detail', {
      cold: true, prepare: viewport, mutate: layeredStylesheetCollapse,
      check: async page => {
        const actual = await readCollapsedTbody(page);
        assert.deepEqual(
          actual,
          { tbodyVis: 'collapse', tbodyClip: 'polygon(0px 0px)', tbodyInert: true, tbodyHeight: 0, detailTop: sheetTbodyDetailTop, magenta: 0 },
          `${mode} cold @layer stylesheet tbody collapse survives anonymous-layer covering rule`,
        );
      },
    });
    await observe('stylesheet-collapsed-tbody', mode, '/', {
      prepare: viewport, mutate: layeredStylesheetCollapse,
      check: async page => {
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} pushed @layer tbody /detail`, 'location.pathname==="/detail"');
        const actual = await readCollapsedTbody(page);
        assert.deepEqual(
          actual,
          { tbodyVis: 'collapse', tbodyClip: 'polygon(0px 0px)', tbodyInert: true, tbodyHeight: 0, detailTop: sheetTbodyDetailTop, magenta: 0 },
          `${mode} live @layer stylesheet tbody collapse survives afterbegin anonymous-layer covering rule`,
        );
      },
    });
    await observe('stylesheet-collapsed-tbody', mode, '/detail', {
      cold: true, prepare: viewport, mutate: html => unlayeredWhereSeed(layeredStylesheetCollapse(html)),
      check: async page => {
        const expanded = await readCollapsedTbody(page);
        assert.equal(expanded.tbodyVis, 'hidden', `${mode} unlayered :where() seed overrides @layer stylesheet collapse`);
        assert.ok(expanded.tbodyHeight >= 100, `${mode} unlayered :where() seed expands @layer tbody (${expanded.tbodyHeight}px)`);
        assert.ok(expanded.detailTop > sheetTbodyDetailTop + 80, `${mode} unlayered :where() seed shifts active detail`);
      },
    });
    await observe('stylesheet-collapsed-tbody', mode, '/', {
      prepare: viewport, mutate: appendCoveringAfterAuthorSeed,
      check: async page => {
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} beforeend seed tbody /detail`, 'location.pathname==="/detail"');
        const expanded = await readCollapsedTbody(page);
        assert.equal(expanded.tbodyVis, 'hidden', `${mode} beforeend injection seed places anonymous layer after @layer app`);
        assert.ok(expanded.tbodyHeight >= 100, `${mode} beforeend injection seed expands @layer tbody (${expanded.tbodyHeight}px)`);
        assert.ok(expanded.detailTop > sheetTbodyDetailTop + 80, `${mode} beforeend injection seed shifts active detail`);
      },
    });

    const pushAndRead = async (page, verifyBack) => {
      await page.evaluate(settle);
      const before = await page.evaluate(`({
        collapsedHeight: Math.round(${node('collapsed-row')}.getBoundingClientRect().height),
        tableHeight: Math.round(${node('covered-table')}.getBoundingClientRect().height),
      })`);
      assert.equal(before.collapsedHeight, 0, `${mode} active / collapsed row starts at 0px`);
      const homeShot = await page.call('Page.captureScreenshot', { format: 'png' });
      assert.ok(countMagentaPixels(homeShot.data) > 1000, `${mode} active / paints beacon pixels`);
      await page.evaluate(`${node('push-detail')}.click()`);
      await fixtureReady(page, `${mode} pushed /detail`, 'location.pathname==="/detail"');
      const covered = await readStackCovered(page);
      if (verifyBack) {
        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const restored = await page.evaluate(`({
          homeVis: getComputedStyle(${node('visit-home')}).visibility,
          homeClip: getComputedStyle(${node('visit-home')}).clipPath,
          homeOpacity: getComputedStyle(${node('visit-home')}).opacity,
          homeInert: ${node('visit-home')}.hasAttribute('inert'),
          collapsedHeight: Math.round(${node('collapsed-row')}.getBoundingClientRect().height),
          tableHeight: Math.round(${node('covered-table')}.getBoundingClientRect().height),
        })`);
        const backShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.deepEqual(
          restored,
          { homeVis: 'visible', homeClip: 'none', homeOpacity: '1', homeInert: false, collapsedHeight: 0, tableHeight: before.tableHeight },
          `${mode} back / lifts cover immediately without opacity fade and preserves collapsed table`,
        );
        assert.ok(countMagentaPixels(backShot.data) > 1000, `${mode} back / repaints beacon`);
      }
      return { covered, beforeTableHeight: before.tableHeight };
    };
    await observe('visible-descendant', mode, '/', {
      prepare: viewport,
      check: async page => {
        const { covered, beforeTableHeight } = await pushAndRead(page, true);
        assertStackHidden(covered, `${mode} pushed /detail`, beforeTableHeight);
        assert.equal(covered.detailTop, coldDetailTop, `${mode} pushed /detail matches cold detail position`);
      },
    });
    await observe('visible-descendant', mode, '/', {
      prepare: viewport, mutate: revertRule,
      check: async page => assertRevertedLeaks((await pushAndRead(page, false)).covered, `${mode} pushed /detail`),
    });
    await observe('visible-descendant', mode, '/', {
      prepare: viewport, mutate: opacityTransitionSeed,
      check: async page => {
        await page.evaluate(settle);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} opacity seed /detail`, 'location.pathname==="/detail"');
        const paused = await page.evaluate(`(() => {
          const anim = ${node('visit-home')}.getAnimations().find(a => a.transitionProperty === 'opacity');
          if (!anim) return false;
          anim.pause();
          anim.currentTime = 15000;
          return true;
        })()`);
        assert.equal(paused, true, `${mode} opacity seed starts an opacity transition`);
        const covered = await readStackCovered(page);
        assert.equal(covered.homeOpacity, '0.5', `${mode} opacity seed pauses at midpoint (${covered.homeOpacity})`);
        assert.ok(covered.magenta > 1000, `${mode} opacity seed paints through during transition (${covered.magenta} px)`);
      },
    });

    await observe('discrete-transition', mode, '/', {
      prepare: viewport, mutate: discreteTransitionStyle,
      check: async page => {
        await page.evaluate(settle);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} allow-discrete /detail`, 'location.pathname==="/detail"');
        const covered = await readDiscreteCovered(page);
        assert.deepEqual(
          { homeClip: covered.homeClip, homeInert: covered.homeInert, activeVis: covered.activeVis, homeHits: covered.homeHits, magenta: covered.magenta },
          { homeClip: 'polygon(0px 0px)', homeInert: true, activeVis: 'visible', homeHits: '0', magenta: 0 },
          `${mode} allow-discrete clips covered pane immediately on push`,
        );
        assert.equal(covered.anims.includes('clip-path'), false, `${mode} allow-discrete does not animate clip-path`);
        const coveredHit = await page.evaluate(`(() => {
          const btn = ${node('visible-child')};
          const r = btn.getBoundingClientRect();
          const x = r.left + r.width / 2, y = r.top + r.height / 2;
          return { x, y, inside: btn.contains(document.elementFromPoint(x, y)) };
        })()`);
        assert.equal(coveredHit.inside, false, `${mode} allow-discrete covered button is not hit-testable`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await page.call('Input.dispatchMouseEvent', { type, x: coveredHit.x, y: coveredHit.y, button: 'left', clickCount: 1 });
        }
        await page.evaluate(settle);
        assert.equal(await page.evaluate(`${node('home-hits')}.textContent`), '0', `${mode} coordinate click over covered pane does not fire home button`);

        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} allow-discrete back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const restored = await page.evaluate(`({
          homeClip: getComputedStyle(${node('visit-home')}).clipPath,
          homeInert: ${node('visit-home')}.hasAttribute('inert'),
          anims: ${node('visit-home')}.getAnimations().map(a => a.transitionProperty),
        })`);
        const backShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.deepEqual(
          { homeClip: restored.homeClip, homeInert: restored.homeInert },
          { homeClip: 'none', homeInert: false },
          `${mode} allow-discrete lifts clip immediately on Back`,
        );
        assert.equal(restored.anims.includes('clip-path'), false, `${mode} allow-discrete does not delay Back clip-path`);
        assert.ok(countMagentaPixels(backShot.data) > 1000, `${mode} allow-discrete repaints beacon immediately on Back`);
        const restoredHit = await page.evaluate(`(() => {
          const btn = ${node('visible-child')};
          const r = btn.getBoundingClientRect();
          const x = r.left + r.width / 2, y = r.top + r.height / 2;
          return { x, y, inside: btn.contains(document.elementFromPoint(x, y)) };
        })()`);
        assert.equal(restoredHit.inside, true, `${mode} allow-discrete Back restores coordinate hit target`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await page.call('Input.dispatchMouseEvent', { type, x: restoredHit.x, y: restoredHit.y, button: 'left', clickCount: 1 });
        }
        await fixtureReady(page, `${mode} allow-discrete Back click`, `${node('home-hits')}.textContent==='1'`);
      },
    });
    await observe('discrete-transition', mode, '/', {
      prepare: viewport, mutate: dropTransitionBehaviorSeed,
      check: async page => {
        await page.evaluate(settle);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} discrete seed /detail`, 'location.pathname==="/detail"');
        const pushed = await readDiscreteCovered(page);
        assert.ok(pushed.anims.includes('clip-path'), `${mode} dropping transition-behavior animates clip-path on push`);
        assert.ok(pushed.magenta > 1000, `${mode} dropping transition-behavior leaks paint on push (${pushed.magenta} px)`);
        await page.evaluate(`for (const anim of ${node('visit-home')}.getAnimations()) anim.finish();`);
        await page.evaluate(settle);
        assert.equal(await page.evaluate(`getComputedStyle(${node('visit-home')}).clipPath`), 'polygon(0px 0px)', `${mode} finished push transition settles at empty polygon`);
        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} discrete seed back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const backState = await page.evaluate(`({
          homeClip: getComputedStyle(${node('visit-home')}).clipPath,
          anims: ${node('visit-home')}.getAnimations().map(a => a.transitionProperty),
        })`);
        const backShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.ok(backState.anims.includes('clip-path'), `${mode} dropping transition-behavior delays Back clip-path`);
        assert.equal(backState.homeClip, 'polygon(0px 0px)', `${mode} dropping transition-behavior keeps Back clipped mid-transition`);
        assert.equal(countMagentaPixels(backShot.data), 0, `${mode} dropping transition-behavior blanks Back mid-transition`);
      },
    });

    await observe('discrete-transition', mode, '/detail', {
      cold: true, prepare: viewport, mutate: layeredImportantOverrideStyle,
      check: async page => {
        const covered = await readDiscreteCovered(page);
        assert.equal(covered.homeClip, 'polygon(0px 0px)', `${mode} first anonymous layer !important clip-path beats author @layer !important`);
        assert.equal(covered.magenta, 0, `${mode} author @layer !important clip-path paints zero pixels`);
      },
    });
    await observe('discrete-transition', mode, '/detail', {
      cold: true, prepare: viewport, mutate: html => unlayeredImportantSeed(layeredImportantOverrideStyle(html)),
      check: async page => {
        const leaked = await readDiscreteCovered(page);
        assert.ok(leaked.magenta > 1000, `${mode} unlayered !important seed loses to author @layer !important (${leaked.magenta} px)`);
      },
    });
    await observe('discrete-transition', mode, '/', {
      prepare: viewport, mutate: layeredImportantOverrideStyle,
      check: async page => {
        await page.evaluate(settle);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} layered !important push /detail`, 'location.pathname==="/detail"');
        const covered = await readDiscreteCovered(page);
        assert.equal(covered.homeClip, 'polygon(0px 0px)', `${mode} layered !important push clips immediately`);
        assert.equal(covered.anims.includes('clip-path'), false, `${mode} layered !important push does not animate clip-path`);
        assert.equal(covered.magenta, 0, `${mode} layered !important push paints zero pixels`);
        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} layered !important back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const backShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.ok(countMagentaPixels(backShot.data) > 1000, `${mode} layered !important Back repaints immediately`);
      },
    });

    await observe('discrete-transition', mode, '/', {
      prepare: viewport, mutate: descendantDiscreteStyle,
      check: async page => {
        await page.evaluate(settle);
        // Active descendants must keep author allow-discrete transitions undisturbed.
        assert.equal(
          await page.evaluate(`getComputedStyle(${node('visible-child')}).transitionBehavior`),
          'allow-discrete',
          `${mode} covering rule preserves descendant transition-behavior: allow-discrete`,
        );
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} descendant allow-discrete /detail`, 'location.pathname==="/detail"');
        assert.equal((await readDiscreteCovered(page)).magenta, 0, `${mode} descendant allow-discrete clips covered pane`);
        assert.equal(
          await page.evaluate(`getComputedStyle(${node('visible-child')}).interactivity`),
          'inert',
          `${mode} push cancels descendant interactivity transition immediately`,
        );
        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} descendant allow-discrete back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const hit = await page.evaluate(`(() => {
          const btn = ${node('visible-child')};
          const r = btn.getBoundingClientRect();
          return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
        })()`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await page.call('Input.dispatchMouseEvent', { type, x: hit.x, y: hit.y, button: 'left', clickCount: 1 });
        }
        await fixtureReady(page, `${mode} descendant allow-discrete Back first click`, `${node('home-hits')}.textContent==='1'`);
      },
    });
    await observe('discrete-transition', mode, '/', {
      prepare: viewport, mutate: html => singlePassCancelSeed(descendantDiscreteStyle(html)),
      check: async page => {
        await page.evaluate(settle);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} single-pass cancel /detail`, 'location.pathname==="/detail"');
        await page.evaluate(settle);
        await page.evaluate(`for (const anim of ${node('visit-home')}.getAnimations({subtree:true})) anim.finish();`);
        await page.evaluate(settle);
        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} single-pass cancel back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const pt = await page.evaluate(`(() => {
          const btn = ${node('visible-child')};
          const r = btn.getBoundingClientRect();
          return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
        })()`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await page.call('Input.dispatchMouseEvent', { type, x: pt.x, y: pt.y, button: 'left', clickCount: 1 });
        }
        await page.evaluate(settle);
        assert.equal(await page.evaluate(`${node('home-hits')}.textContent`), '0', `${mode} single-pass cancel leaves nested descendant interactivity delayed on Back`);
      },
    });
    await observe('discrete-transition', mode, '/', {
      prepare: viewport, mutate: html => dropInteractivityCancelSeed(descendantDiscreteStyle(html)),
      check: async page => {
        await page.evaluate(settle);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} drop interactivity cancel /detail`, 'location.pathname==="/detail"');
        await page.evaluate(settle);
        await page.evaluate(`for (const anim of ${node('visit-home')}.getAnimations({subtree:true})) anim.finish();`);
        await page.evaluate(settle);
        await page.evaluate(`for (const anim of ${node('visit-home')}.getAnimations({subtree:true})) anim.finish();`);
        await page.evaluate(settle);
        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} drop interactivity cancel back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const diag = await page.evaluate(`(() => {
          const btn = ${node('visible-child')};
          const r = btn.getBoundingClientRect();
          const x = r.left + r.width / 2, y = r.top + r.height / 2;
          return {
            x, y,
            inter: getComputedStyle(btn).interactivity,
            anims: btn.getAnimations().map(a => [a.transitionProperty, a.currentTime, a.effect.getComputedTiming().duration]),
          };
        })()`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await page.call('Input.dispatchMouseEvent', { type, x: diag.x, y: diag.y, button: 'left', clickCount: 1 });
        }
        await page.evaluate(settle);
        assert.equal(await page.evaluate(`${node('home-hits')}.textContent`), '0', `${mode} omitting interactivity transition cancel delays interactivity on Back (${JSON.stringify(diag)})`);
      },
    });

    await observe('authored-inert-discrete', mode, '/', {
      prepare: viewport, mutate: authoredDiscreteStyle,
      check: async page => {
        await page.evaluate(settle);
        assert.equal(await page.evaluate(`${node('visit-home')}.getAttribute('data-route-pane')`), '0', `${mode} active authored-inert pane keeps persistent marker`);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} authored-inert push /detail`, 'location.pathname==="/detail"');
        const covered = await readDiscreteCovered(page);
        assert.deepEqual(
          { homeClip: covered.homeClip, homeInert: covered.homeInert, homeMarker: covered.homeMarker, activeVis: covered.activeVis, homeHits: covered.homeHits, magenta: covered.magenta },
          { homeClip: 'polygon(0px 0px)', homeInert: true, homeMarker: '', activeVis: 'visible', homeHits: '0', magenta: 0 },
          `${mode} authored-inert pane clips immediately on push`,
        );
        assert.equal(covered.anims.includes('clip-path'), false, `${mode} authored-inert push does not animate clip-path`);

        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} authored-inert back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const restored = await page.evaluate(`({
          homeClip: getComputedStyle(${node('visit-home')}).clipPath,
          homeInert: ${node('visit-home')}.hasAttribute('inert'),
          homeMarker: ${node('visit-home')}.getAttribute('data-route-pane'),
          anims: ${node('visit-home')}.getAnimations().map(a => a.transitionProperty),
        })`);
        const backShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.deepEqual(
          { homeClip: restored.homeClip, homeInert: restored.homeInert, homeMarker: restored.homeMarker },
          { homeClip: 'none', homeInert: false, homeMarker: '0' },
          `${mode} authored-inert pane lifts clip immediately on Back`,
        );
        assert.equal(restored.anims.includes('clip-path'), false, `${mode} authored-inert Back does not delay clip-path`);
        assert.ok(countMagentaPixels(backShot.data) > 1000, `${mode} authored-inert Back repaints beacon immediately`);
        const restoredHit = await page.evaluate(`(() => {
          const btn = ${node('visible-child')};
          const r = btn.getBoundingClientRect();
          const x = r.left + r.width / 2, y = r.top + r.height / 2;
          return { x, y, inside: btn.contains(document.elementFromPoint(x, y)) };
        })()`);
        assert.equal(restoredHit.inside, true, `${mode} authored-inert Back restores coordinate hit target`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await page.call('Input.dispatchMouseEvent', { type, x: restoredHit.x, y: restoredHit.y, button: 'left', clickCount: 1 });
        }
        await fixtureReady(page, `${mode} authored-inert Back click`, `${node('home-hits')}.textContent==='1'`);

        await page.evaluate(`${node('toggle-lock')}.click()`);
        await fixtureReady(page, `${mode} authored-inert locked`, `${node('visit-home')}.hasAttribute('inert')`);
        await page.evaluate(settle);
        const lockedShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.equal(await page.evaluate(`getComputedStyle(${node('visit-home')}).clipPath`), 'none', `${mode} active authored-inert=true pane is not clipped`);
        assert.ok(countMagentaPixels(lockedShot.data) > 1000, `${mode} active authored-inert=true pane stays visible`);

        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} locked authored-inert push /detail`, 'location.pathname==="/detail"');
        const lockedCovered = await readDiscreteCovered(page);
        assert.deepEqual(
          { homeClip: lockedCovered.homeClip, homeInert: lockedCovered.homeInert, homeMarker: lockedCovered.homeMarker, magenta: lockedCovered.magenta },
          { homeClip: 'polygon(0px 0px)', homeInert: true, homeMarker: '', magenta: 0 },
          `${mode} locked authored-inert pane clips when covered`,
        );
        assert.equal(lockedCovered.anims.includes('clip-path'), false, `${mode} locked authored-inert push does not animate clip-path`);

        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} locked authored-inert back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const lockedBack = await page.evaluate(`({
          homeClip: getComputedStyle(${node('visit-home')}).clipPath,
          homeInert: ${node('visit-home')}.hasAttribute('inert'),
          homeMarker: ${node('visit-home')}.getAttribute('data-route-pane'),
          anims: ${node('visit-home')}.getAnimations().map(a => a.transitionProperty),
        })`);
        const lockedBackShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.deepEqual(
          { homeClip: lockedBack.homeClip, homeInert: lockedBack.homeInert, homeMarker: lockedBack.homeMarker },
          { homeClip: 'none', homeInert: true, homeMarker: '0' },
          `${mode} locked authored-inert Back lifts cover while keeping authored inert`,
        );
        assert.equal(lockedBack.anims.includes('clip-path'), false, `${mode} locked authored-inert Back does not delay clip-path`);
        assert.ok(countMagentaPixels(lockedBackShot.data) > 1000, `${mode} locked authored-inert Back repaints beacon immediately`);
      },
    });
    await observe('authored-inert-discrete', mode, '/', {
      prepare: viewport, mutate: descendantDiscreteStyle,
      check: async page => {
        await page.evaluate(settle);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} authored-inert descendant /detail`, 'location.pathname==="/detail"');
        await page.evaluate(settle);
        await page.evaluate(`(() => {
          const home = ${node('visit-home')};
          self.__animCalls = 0;
          const orig = home.getAnimations.bind(home);
          home.getAnimations = opts => { self.__animCalls++; return orig(opts); };
        })()`);
        for (let i = 1; i <= 3; i++) {
          await page.evaluate(`${node('bump-tick')}.click()`);
          await fixtureReady(page, `${mode} authored-inert covered tick ${i}`, `${node('tick-count')}.textContent==='${i}'`);
        }
        assert.equal(await page.evaluate('self.__animCalls'), 0, `${mode} unrelated covered renders do not thrash inert or getAnimations`);
        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} authored-inert descendant back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const hit = await page.evaluate(`(() => {
          const btn = ${node('visible-child')};
          const r = btn.getBoundingClientRect();
          return { x: r.left + r.width / 2, y: r.top + r.height / 2, inter: getComputedStyle(btn).interactivity };
        })()`);
        assert.equal(hit.inter, 'auto', `${mode} authored-inert Back cancels descendant interactivity immediately`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await page.call('Input.dispatchMouseEvent', { type, x: hit.x, y: hit.y, button: 'left', clickCount: 1 });
        }
        await fixtureReady(page, `${mode} authored-inert descendant Back click`, `${node('home-hits')}.textContent==='1'`);
      },
    });
    await observe('authored-inert-discrete', mode, '/', {
      prepare: viewport, mutate: dropPersistentAuthoredPaneSeed,
      check: async page => {
        await page.evaluate(settle);
        await page.evaluate(`${node('push-detail')}.click()`);
        await fixtureReady(page, `${mode} dropped authored marker /detail`, 'location.pathname==="/detail"');
        await page.evaluate(`for (const anim of ${node('visit-home')}.getAnimations()) anim.finish();`);
        await page.evaluate(settle);
        assert.equal(await page.evaluate(`getComputedStyle(${node('visit-home')}).clipPath`), 'polygon(0px 0px)', `${mode} dropped authored marker settles covered clip`);
        await page.evaluate(`${node('go-back')}.click()`);
        await fixtureReady(page, `${mode} dropped authored marker back /`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const backState = await page.evaluate(`({
          homeClip: getComputedStyle(${node('visit-home')}).clipPath,
          homeMarker: ${node('visit-home')}.getAttribute('data-route-pane'),
          anims: ${node('visit-home')}.getAnimations().map(a => a.transitionProperty),
        })`);
        const backShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.equal(backState.homeMarker, null, `${mode} dropped authored marker removes data-route-pane on Back`);
        assert.ok(backState.anims.includes('clip-path'), `${mode} dropped authored marker delays Back clip-path`);
        assert.equal(backState.homeClip, 'polygon(0px 0px)', `${mode} dropped authored marker keeps Back clipped mid-transition`);
        assert.equal(countMagentaPixels(backShot.data), 0, `${mode} dropped authored marker blanks Back mid-transition`);
      },
    });

    const assertTabpanelHidden = (actual, label) => {
      assert.deepEqual(
        actual,
        {
          homeVis: 'hidden', homeClip: 'polygon(0px 0px)', homeOpacity: '1', homeInert: true,
          activeVis: 'visible', panelHomePointerEvents: 'none', magenta: 0,
        },
        `${label} tabpanel visibility, clip-path, pointer-events, and pixels`,
      );
    };
    const tabpanelPointerRule =
      '[role=tabpanel]:has(>[data-route-pane=""][inert]):not(:has(>[data-route-pane]:not([data-route-pane=""][inert]))){pointer-events:none!important}';
    const revertNonPaneSiblingTabpanelRule = html => {
      const count = html.split(tabpanelPointerRule).length - 1;
      assert.ok(count >= 1, `${mode} expected tabpanel pointer-events rule, found ${count}`);
      return html.replaceAll(
        tabpanelPointerRule,
        '[role=tabpanel]:has(>[data-route-pane=""][inert]):not(:has(>:not([data-route-pane=""][inert]))){pointer-events:none!important}',
      );
    };
    const dropColdActiveMarkerSeed = html => {
      assert.ok(html.includes(' data-route-pane="0"'), `${mode} expected cold active data-route-pane="0" marker`);
      return html.replaceAll(' data-route-pane="0"', '');
    };
    const revertAuthoredInertTabpanelRule = html => {
      const count = html.split(tabpanelPointerRule).length - 1;
      assert.ok(count >= 1, `${mode} expected tabpanel pointer-events rule, found ${count}`);
      return html.replaceAll(
        tabpanelPointerRule,
        '[role=tabpanel]:has(>[data-route-pane=""][inert]):not(:has(>[data-route-pane]:not([inert]))){pointer-events:none!important}',
      );
    };
    const tabpanelMarker = `${marker.slice(0, -1)}${tabpanelPointerRule}}`;
    const revertTabpanelRule = html => {
      const count = html.split(tabpanelMarker).length - 1;
      assert.ok(count >= 1, `${mode} tabpanel covering CSS emitted, found ${count}`);
      return html.replaceAll(tabpanelMarker, `[data-route-pane][inert]{visibility:hidden}${tabpanelPointerRule}`);
    };
    const dropTabpanelPointerEvents = html => {
      const count = html.split(tabpanelPointerRule).length - 1;
      assert.ok(count >= 1, `${mode} expected tabpanel pointer-events rule, found ${count}`);
      return html.replaceAll(tabpanelPointerRule, '');
    };
    const readTabpanelHit = page => page.evaluate(`(() => {
      const btn = ${node('other-action')};
      const r = btn.getBoundingClientRect();
      const x = r.left + r.width / 2, y = r.top + r.height / 2;
      const el = document.elementFromPoint(x, y);
      return { x, y, inside: btn.contains(el), hit: el?.closest('[data-testid]')?.dataset.testid ?? null };
    })()`);
    await observe('visible-descendant-tabpanel', mode, '/other', {
      cold: true, prepare: viewport,
      check: async page => {
        assertTabpanelHidden(await readTabpanelCovered(page), `${mode} cold tabpanel /other`);
        const point = await readTabpanelHit(page);
        assert.equal(point.inside, true, `${mode} cold hit passes through higher-z inactive tabpanel (${point.hit})`);
      },
    });
    await observe('visible-descendant-tabpanel', mode, '/other', {
      cold: true, prepare: viewport, mutate: revertTabpanelRule,
      check: async page => assertRevertedLeaks(await readTabpanelCovered(page), `${mode} cold tabpanel /other`),
    });
    await observe('visible-descendant-tabpanel', mode, '/other', {
      cold: true, prepare: viewport, mutate: dropTabpanelPointerEvents,
      check: async page => {
        const covered = await readTabpanelCovered(page);
        assert.equal(covered.panelHomePointerEvents, 'auto', `${mode} dropped pointer-events leaves panel-home auto`);
        const point = await readTabpanelHit(page);
        assert.equal(point.hit, 'panel-home', `${mode} omitting pointer-events lets higher-z panel-home intercept cold hit`);
      },
    });
    await observe('visible-descendant-tabpanel', mode, '/other', {
      cold: true, prepare: viewport, mutate: revertNonPaneSiblingTabpanelRule,
      check: async page => {
        const covered = await readTabpanelCovered(page);
        assert.equal(covered.panelHomePointerEvents, 'auto', `${mode} non-pane wildcard selector leaves panel-home auto when hidden sibling exists`);
        const point = await readTabpanelHit(page);
        assert.equal(point.hit, 'panel-home', `${mode} non-pane wildcard selector lets panel-home intercept cold hit`);
      },
    });

    const switchTabAndRead = async (page, verifyInteractive) => {
      await page.evaluate(settle);
      const homeShot = await page.call('Page.captureScreenshot', { format: 'png' });
      assert.ok(countMagentaPixels(homeShot.data) > 1000, `${mode} active tab home paints beacon`);
      await page.evaluate(`${node('tab-other')}.click()`);
      await fixtureReady(page, `${mode} tab other`, 'location.pathname==="/other"');
      const covered = await readTabpanelCovered(page);
      if (verifyInteractive) {
        const point = await readTabpanelHit(page);
        assert.equal(point.inside, true, `${mode} coordinate hit reaches active tab button through higher-z inactive tabpanel (${point.hit})`);
        for (const type of ['mousePressed', 'mouseReleased']) {
          await page.call('Input.dispatchMouseEvent', { type, x: point.x, y: point.y, button: 'left', clickCount: 1 });
        }
        await fixtureReady(page, `${mode} active tab coordinate click`, `${node('other-hits')}.textContent==='1'`);
        await page.evaluate(`${node('tab-home')}.click()`);
        await fixtureReady(page, `${mode} tab home`, 'location.pathname==="/"');
        await page.evaluate(settle);
        const restored = await page.evaluate(`({
          homeVis: getComputedStyle(${node('visit-home')}).visibility,
          homeClip: getComputedStyle(${node('visit-home')}).clipPath,
          homeOpacity: getComputedStyle(${node('visit-home')}).opacity,
          homeInert: ${node('visit-home')}.hasAttribute('inert'),
        })`);
        const backShot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.deepEqual(restored, { homeVis: 'visible', homeClip: 'none', homeOpacity: '1', homeInert: false }, `${mode} tab home lifts cover`);
        assert.ok(countMagentaPixels(backShot.data) > 1000, `${mode} tab home repaints beacon`);
      }
      return covered;
    };
    await observe('visible-descendant-tabpanel', mode, '/', {
      prepare: viewport,
      check: async page => assertTabpanelHidden(await switchTabAndRead(page, true), `${mode} tabpanel /other`),
    });
    await observe('visible-descendant-tabpanel', mode, '/', {
      prepare: viewport, mutate: revertTabpanelRule,
      check: async page => assertRevertedLeaks(await switchTabAndRead(page, false), `${mode} tabpanel /other`),
    });

    await observe('mixed-stack-tabpanel', mode, '/detail', {
      cold: true, prepare: viewport,
      check: async page => {
        const state = await page.evaluate(`(() => {
          const btn = ${node('detail-action')};
          const r = btn.getBoundingClientRect();
          const x = r.left + r.width / 2, y = r.top + r.height / 2;
          return {
            panelHomePointerEvents: getComputedStyle(${node('panel-home')}).pointerEvents,
            panelOtherPointerEvents: getComputedStyle(${node('panel-other')}).pointerEvents,
            inside: btn.contains(document.elementFromPoint(x, y)),
          };
        })()`);
        const shot = await page.call('Page.captureScreenshot', { format: 'png' });
        assert.deepEqual(
          { ...state, magenta: countMagentaPixels(shot.data) },
          { panelHomePointerEvents: 'auto', panelOtherPointerEvents: 'none', inside: true, magenta: 0 },
          `${mode} cold mixed-stack tabpanel keeps active panel hit-testable and hides covered panes`,
        );
      },
    });
    await observe('mixed-stack-tabpanel', mode, '/detail', {
      cold: true, prepare: viewport, mutate: dropColdActiveMarkerSeed,
      check: async page => {
        const pe = await page.evaluate(`getComputedStyle(${node('panel-home')}).pointerEvents`);
        assert.equal(pe, 'none', `${mode} omitting cold active pane marker disables cold mixed-stack active tabpanel`);
      },
    });
    await observe('mixed-stack-tabpanel', mode, '/detail', {
      prepare: viewport,
      check: async page => {
        await page.evaluate(`${node('toggle-lock')}.click()`);
        await fixtureReady(page, `${mode} locked active tabpanel pane`, `${node('visit-detail')}.hasAttribute('inert')`);
        await page.evaluate(settle);
        const state = await page.evaluate(`({
          detailMarker: ${node('visit-detail')}.getAttribute('data-route-pane'),
          panelHomePointerEvents: getComputedStyle(${node('panel-home')}).pointerEvents,
          panelOtherPointerEvents: getComputedStyle(${node('panel-other')}).pointerEvents,
        })`);
        assert.deepEqual(
          state,
          { detailMarker: '0', panelHomePointerEvents: 'auto', panelOtherPointerEvents: 'none' },
          `${mode} active authored-inert pane inside tabpanel does not disable active tabpanel pointer-events`,
        );
      },
    });
    await observe('mixed-stack-tabpanel', mode, '/detail', {
      prepare: viewport, mutate: revertAuthoredInertTabpanelRule,
      check: async page => {
        await page.evaluate(`${node('toggle-lock')}.click()`);
        await fixtureReady(page, `${mode} reverted authored-inert tabpanel`, `${node('visit-detail')}.hasAttribute('inert')`);
        await page.evaluate(settle);
        const pe = await page.evaluate(`getComputedStyle(${node('panel-home')}).pointerEvents`);
        assert.equal(pe, 'none', `${mode} old :not([inert]) tabpanel selector disables active tabpanel with authored-inert pane`);
      },
    });
  }, 180_000);

  coveringDescendantEdgeTests({
    test, tab, modes, node, settle, observe, viewport, addHeadStyle, countMagentaPixels,
    visibleDescendantTabpanelSource, stylesheetCollapsedTbodySource,
  });
}
