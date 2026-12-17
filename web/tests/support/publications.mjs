import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

export function registerPublications(build, visit, read, cli) {
  test('a client shell needs a router before startup can adopt form controls', () => {
    const source = `component App:
  state name = ""
  action edit(value: string):
    name = value
  view:
    input aria-label="Name" value=name input=edit
`;
    const config = {app:{id:'dev.exact.form',name:'Form'},web_routes:{client_shell:true}};
    const {result} = build('shell-no-router', source, false, {'app.json':JSON.stringify(config)});
    expect(result.exitCode).toBe(1);
    expect(result.stdout.toString()).toContain('web_routes.client_shell');
  });
  test('a reserved literal cannot be generated for another named route', () => {
    const manifest = {app:{id:'dev.exact.path',name:'Path'},web_routes:{reserved_literals:true,client_shell:true}};
    for (const [name, pattern, arg, valid] of [
      ['literal','/items/:id','"new"',false],
      ['dynamic','/items/:id','code',false],
      ['other','/items/:id','"newer"',true],
      ['disjoint','/items/by-id/:id','code',true],
    ]) {
      const source = `routes nav:
  home "/"
    create "/items/new"
    item "${pattern}"
component App:
  state code = "new"
  action follow(url: string):
    nav = go(nav, url)
  action choose:
    nav = push(nav, path("item", ${arg}))
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      button "Choose" press=choose
      text top(nav).name
`;
      const {result, out} = build('reserved-' + name, source, false, {'app.json':JSON.stringify(manifest)});
      const checked = Bun.spawnSync([cli, 'check', 'web', join(out, '..', 'app.contract'), '--json']);
      if (!valid) expect(checked.stdout.toString()).toContain('[route-unknown]');
      for (const run of [result, checked]) {
        expect(run.exitCode,run.stdout.toString()).toBe(valid ? 0 : 1);
        if (!valid) expect(run.stdout.toString()).toContain('/items/new is reserved for create');
      }
    }
  });
  for (const dev of [false,true]) {
    test(`changing zoom in a stale tab preserves another tab's draft (dev=${dev})`, async () => {
      const source = `component App:
  state draft = "" persist
  state large = false persist
  action edit(value: string):
    draft = value
  action zoom:
    large = !large
  view:
    column:
      input value=draft input=edit aria-label="Draft" font-size=(large ? 20 : 16)
      button (large ? "Shrink" : "Enlarge") press=zoom
`;
      for (const web_settings of [undefined, { version: 1, slots: { large: {} } }]) {
        const manifest = { app: { id: 'dev.exact.notes', name: 'Notes' }, web_settings };
        const { result, out } = build(`draft-${dev}-${web_settings ? 'mixed' : 'plain'}`, source, dev, {
          'app.json': JSON.stringify(manifest),
        });
        expect(result.exitCode, result.stdout.toString()).toBe(0);
        await visit(readFileSync(join(out, 'index.html'), 'utf8'), async (page, url) => {
          await page.goto(url.href);
          const draft = page.getByLabel('Draft');
          await draft.fill('First draft');
          const stale = await page.context().newPage();
          await stale.goto(url.href);
          expect(await stale.getByLabel('Draft').inputValue()).toBe('First draft');
          await draft.fill('New revision');
          await page.reload();
          expect(await draft.inputValue()).toBe('New revision');
          await stale.getByRole('button', { name: 'Enlarge' }).click();
          await page.reload();
          expect(await draft.inputValue()).toBe('New revision');
          expect(await page.getByRole('button', { name: 'Shrink' }).count()).toBe(1);
        });
      }
    });
    test(`declared settings survive publication and import each typed value once (${dev ? 'development' : 'release'})`, async () => {
      const source = `component App:
  state maximum = 2 persist
  state factor = 1 persist
  state selected = "empty" persist
  action choose:
    selected = "one"
    factor = 0.5
  action increase:
    maximum = 3
  view:
    column:
      text maximum.toString() testId="maximum"
      text factor.toString() testId="factor"
      text selected testId="selected"
      button "Choose" press=choose
      button "Increase" press=increase
`;
      const old = 'vfx-editor:renderScale';
      const settings = {
        namespace:'dev.exact.editor', version:1,
        slots:{selected:{scope:'window',from:[{key:'old:selected'}]},maximum:{from:[{key:old,path:['max']}]},factor:{from:[{key:'editor:bad'}, {key:old,path:['factor']}]}}
      };
      const buildPage = (tag, id, config, cosmetic = '') => {
        const manifest = {name:'Editor',app:{id,name:'Editor'},web_settings:config};
        const {result,out} = build(`settings-${dev}-${tag}`, source + cosmetic, dev, {'app.json':JSON.stringify(manifest)});
        expect(result.exitCode,result.stdout.toString()).toBe(0);
        return readFileSync(join(out,'index.html'),'utf8');
      };
      const first=buildPage('first','dev.exact.studio',settings);
      const rebuilt=buildPage('rebuild','dev.exact.studio',settings,'      text "Help"\n');
      const peer=buildPage('peer','dev.exact.game',{...settings,slots:{maximum:{},factor:{}}});
      expect(peer).not.toContain('Object.hasOwn(item');
      const unrelated=buildPage('other','dev.exact.other',{version:1,slots:{factor:{}}});
      const pages=new Map([['/other',unrelated],['/game',peer],['/rebuild',rebuilt]]);
      await visit(first, async (page, url) => {
        await page.goto(new URL('/seed',url).href);
        await page.evaluate(old=>{
          localStorage.setItem(old,JSON.stringify({max:1,factor:0.75}));
          localStorage.setItem('editor:bad','{');
          localStorage.setItem('old:selected',JSON.stringify('shared'));
          sessionStorage.setItem('old:selected',JSON.stringify('tab'));
          localStorage.setItem('untouched','sentinel');
        },old);
        await page.goto(url.href);
        expect(await read(page,'maximum')).toBe('1');
        expect(await read(page,'selected')).toBe('tab');
        expect(await read(page,'factor')).toBe('0.75');
        await page.evaluate(old=>localStorage.setItem(old,JSON.stringify({max:9,factor:0.9})),old);
        await page.reload();
        expect(await read(page,'factor')).toBe('0.75');
        const stale=await page.context().newPage();
        await stale.goto(new URL('/game',url).href);
        expect(await read(stale,'factor')).toBe('0.75');
        await page.getByRole('button',{name:'Choose'}).click();
        await stale.getByRole('button',{name:'Increase'}).click();
        await page.reload();
        expect(await read(page,'selected')).toBe('one');
        await stale.goto(url.href);
        expect(await read(stale,'selected')).toBe('empty');
        expect(await stale.evaluate(()=>localStorage.getItem('exact:settings:dev.exact.editor:1:selected'))).toBeNull();
        await stale.addInitScript(()=>Object.defineProperty(window,'sessionStorage',{get(){throw new DOMException('storage unavailable','SecurityError')}}));
        await stale.reload();
        expect(await read(stale,'selected')).toBe('empty');
        await stale.close();
        for (const route of ['/rebuild','/game']) {
          await page.goto(new URL(route,url).href);
          expect(await read(page,'factor')).toBe('0.5');
          expect(await read(page,'maximum')).toBe('3');
        }
        await page.goto(new URL('/other',url).href);
        expect(await read(page,'factor')).toBe('1');
        expect(await page.evaluate(()=>localStorage.getItem('untouched'))).toBe('sentinel');
        await page.evaluate(old=>{
          localStorage.clear();
          localStorage.setItem(old,JSON.stringify({max:'wrong',factor:0.25}));
        },old);
        await page.goto(url.href);
        expect(await read(page,'maximum')).toBe('2');
        expect(await read(page,'factor')).toBe('0.25');
        await page.addInitScript(()=>Object.defineProperty(window,'localStorage',{get(){throw new DOMException('storage unavailable','SecurityError')}}));
        await page.reload();
        expect(await read(page,'factor')).toBe('1');
        await page.getByRole('button',{name:'Choose'}).click();
        expect(await read(page,'factor')).toBe('0.5');
      }, path => path==='/seed' ? new Response('<html></html>',{headers:{'content-type':'text/html'}}) : pages.has(path) ? new Response(pages.get(path),{headers:{'content-type':'text/html'}}) : undefined);
    });
    test(`a client shell keeps the visit through hash and query edits (dev=${dev})`, async () => {
      const source = `routes nav:
  home "/"
    item "/items/:id"
component App:
  action follow(url: string):
    nav = go(nav, url)
  action change:
    nav = open(nav, "/items/1?sort=a#second")
  action clear:
    nav = push(nav, "/items/1?sort=a")
  action sort:
    nav = replace(nav, "/items/1?sort=b")
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      text top(nav).id.toString() testId="visit"
      text fragment(top(nav)) testId="hash"
      text searchParam(top(nav), "sort") testId="sort"
      button "Change" press=change
      button "Clear" press=clear
      button "Sort" press=sort
      for entry in stack(nav) key=entry.id:
        column navigationKey=entry.id.toString():
          text entry.name
      box height=3000 flex-shrink=0
`;
      const config = {app:{id:'dev.exact.visit',name:'Visit'},web_routes:{client_shell:true}};
      const {result,out} = build(`shell-edit-${dev}`, source, dev, {'app.json':JSON.stringify(config)});
      expect(result.exitCode,result.stdout.toString()).toBe(0);
      await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
        await page.goto(new URL('/items/1?sort=a#first',url).href);
        const id = await read(page,'visit');
        const state = async () => [await read(page,'visit'),await read(page,'hash'),new URL(page.url()).hash];
        expect(await state()).toEqual([id,'first','#first']);
        await page.getByRole('button',{name:'Change'}).click();
        const changed = await state();
        await page.getByRole('button',{name:'Clear'}).click();
        const cleared = await state();
        const offset = await page.getByRole('button',{name:'Sort'}).evaluate(button => {
          scrollTo(0,400);
          const before = scrollY;
          button.click();
          return [before,scrollY];
        });
        expect(await read(page,'sort')).toBe('b');
        expect([changed,cleared,offset]).toEqual([[id,'second','#second'],[id,'',''],[400,400]]);
      }, path => path.startsWith('/assets/session.') ? new Response(Bun.file(join(out,path))) : undefined);
    });
    test(`an unfocused client shell sends keys to its route host (dev=${dev})`, async () => {
      const source = `routes nav:
  home "/"
    item "/items/:id"
component App:
  state last = ""
  action follow(url: string):
    nav = go(nav, url)
  action capture(k: string, event: KeyboardEvent):
    if k == "Escape":
      stopPropagation()
  action write(k: string, event: KeyboardEvent):
    last = last + k
  action choose:
    last = "selected"
  view:
    main navigationKey=top(nav).id.toString() navigate=follow keycapture=capture keydown=write:
      text last testId="keys"
      button "Focus"
      link href="/items/1" press=choose:
        text "Select"
`;
      const manifest = {name:'Keys',app:{id:'dev.exact.keys',name:'Keys'},web_routes:{client_shell:true}};
      const {result,out} = build(`shell-keys-${dev}`, source, dev, {'app.json':JSON.stringify(manifest)});
      expect(result.exitCode,result.stdout.toString()).toBe(0);
      await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
        await page.goto(url.href);
        await page.keyboard.press('w');
        await page.keyboard.press('Escape');
        await page.getByRole('button').focus();
        await page.keyboard.press('z');
        expect(await read(page,'keys')).toBe('wz');
        await page.getByRole('link', {name:'Select'}).click();
        expect(await read(page,'keys')).toBe('selected');
        expect(page.url()).toBe(url.href);
      }, path => path.startsWith('/assets/session.') ? new Response(Bun.file(join(out,path))) : undefined);
    });
    test(`a keyed list can reorder without a virtual rail (dev=${dev})`, async () => {
      const source = `component App:
  state result = ""
  action drop(item: string, before: string?):
    result = item + "/" + (match before { case some(other) => other, case none => "end" })
  view:
    column:
      list id="pins" virtualized=true reorderdrop=drop max-height="min(16rem, 42vh)" estimated-item-height=40:
        for id in ["a", "b", "c"] key=id:
          row height=40:
            column reorderFor="pins" touch-action="none" testId=id width=32:
              text id
      text result
`;
      const {result,out} = build(`plain-order-${dev}`,source,dev);
      expect(result.exitCode,result.stdout.toString()).toBe(0);
      await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
        await page.goto(url.href);
        await page.getByTestId('c').hover();
        const first = await page.getByTestId('a').boundingBox();
        expect(await page.locator('[aria-posinset]').count()).toBe(0);
        await page.mouse.down();
        await page.mouse.move(first.x+4, first.y+2, {steps:12});
        await page.mouse.up();
        await page.getByText('c/a',{exact:true}).waitFor();
      }, path => ['/motion.wasm','/exact-motion.mjs'].includes(path) ? new Response(Bun.file(join(out,path))) : undefined);
    });
    test(`a bound split follows the viewport and resized width (dev=${dev})`, async () => {
      const source = `routes nav:
  home "/"
    item "/items/:id"
type Viewport = { width: number }
component App:
  resource viewport = exactViewport() as shape Viewport
  state size = 330
  action follow(url: string):
    nav = go(nav, url)
  action show:
    nav = push(nav, "/items/123")
  action resize:
    size = 360
    nav = replace(nav, "/items/123?mode=wide")
  view:
    main navigationKey=top(nav).id.toString() navigationBack="back" navigate=follow:
      for entry in stack(nav) key=entry.id:
        if entry.name == "home":
          column testId="list" navigationKey=entry.id.toString() navigationSplit=(viewport.width >= 769 ? size.toString() : "none"):
            button "Show" press=show
            button "Resize" visibility="visible" testId="resize" press=resize
            column navigationSplit="placeholder" testId="empty":
              text "Select an item"
        if entry.name == "item":
          column navigationKey=entry.id.toString() testId="detail":
            text entry.url
            text searchParam(entry, "mode")
            scroll testId="notes" height=70:
              text "Note" height=480 flex-shrink=0
            link href="/":
              text "Overview"
`;
      const config = {name:'Catalog',app:{id:'dev.exact.catalog',name:'Catalog'},web_routes:{client_shell:true}};
      const {result,out} = build(`bound-split-${dev}`, source, dev, {'app.json':JSON.stringify(config)});
      expect(result.exitCode,result.stdout.toString()).toBe(0);
      await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
        await page.setViewportSize({width:800,height:600});
        await page.goto(url.href);
        const home = await page.evaluate(() => navigation.currentEntry.key);
        const list = page.getByTestId('list');
        const empty = page.getByTestId('empty');
        const detail = page.getByTestId('detail');
        expect(await empty.isVisible()).toBe(true);
        await page.getByRole('button',{name:'Show'}).click();
        expect(await empty.isVisible()).toBe(false);
        expect((await list.boundingBox()).width).toBe(330);
        expect((await detail.boundingBox()).x).toBe(330);
        await page.evaluate(() => new Promise(requestAnimationFrame));
        expect(await list.locator(':focus').allTextContents()).toEqual(['Show']);
        const notes = page.getByTestId('notes');
        expect(await notes.evaluate(el => { el.scrollTop = 80; return el.scrollTop; })).toBe(80);
        await page.getByRole('button',{name:'Resize'}).click();
        await page.evaluate(() => new Promise(requestAnimationFrame));
        expect(await notes.evaluate(el => el.scrollTop)).toBe(80);
        expect((await detail.boundingBox()).x).toBe(360);
        await page.setViewportSize({width:480,height:640});
        await list.waitFor({state:'hidden'});
        expect(await page.getByTestId('resize').isVisible()).toBe(false);
        expect(new URL(page.url()).pathname).toBe('/items/123');
        expect(await detail.isVisible()).toBe(true);
        await page.setViewportSize({width:1200,height:640});
        await list.waitFor({state:'visible'});
        expect((await detail.boundingBox()).x).toBe(360);
        await page.getByRole('link',{name:'Overview'}).press('Enter');
        await page.waitForURL(url.href);
        expect(await page.evaluate(() => navigation.currentEntry.key)).toBe(home);
        expect(await list.locator(':focus').allTextContents()).toEqual(['Show']);
      }, path => path.startsWith('/assets/session.') ? new Response(Bun.file(join(out,path))) : undefined);
    });
    test(`the bottom safe area changes at a fixed viewport size (dev=${dev})`, async () => {
      const source = `type Viewport = { safeAreaBottom: number }
component App:
  resource viewport = exactViewport() as shape Viewport
  view:
    column viewport-fit="cover":
      text viewport.safeAreaBottom.toString() testId="reading"
      box height="env(safe-area-inset-bottom)" testId="band"
`;
      const {result,out} = build(`safe-bottom-${dev}`,source,dev);
      expect(result.exitCode,result.stdout.toString()).toBe(0);
      await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
        const cdp = await page.context().newCDPSession(page);
        const change = bottom => cdp.send('Emulation.setSafeAreaInsetsOverride', {
          insets:{top:0,right:0,bottom,left:0}
        });
        await change(34);
        await page.goto(url.href);
        await page.waitForFunction(() => document.querySelector('[data-testid=reading]')?.textContent === '34');
        await page.evaluate(() => {
          window.resizes = 0;
          addEventListener('resize', () => window.resizes++);
        });
        for (const bottom of [55,81,34,0,21]) {
          await change(bottom);
          await page.evaluate(async () => {
            for (let i=0; i<4; i++) await new Promise(requestAnimationFrame);
          });
          expect(await page.evaluate(() => window.resizes)).toBe(0);
          expect((await page.getByTestId('band').boundingBox()).height).toBe(bottom);
          expect(await page.getByTestId('reading').textContent()).toBe(String(bottom));
        }
        const probes = page.locator('html > div');
        expect(await probes.count()).toBe(1);
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide', {persisted:true})));
        expect(await probes.count()).toBe(1);
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pageshow', {persisted:true})));
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide')));
        expect(await probes.count()).toBe(0);
      }, path => path.startsWith('/assets/session.') ? new Response(Bun.file(join(out,path))) : undefined);
    });
    test(`safe area edges can trade places at a fixed size (dev=${dev})`, async () => {
      const source = `type Viewport = { safeAreaTop: number, safeAreaRight: number, safeAreaBottom: number, safeAreaLeft: number }
component App:
  resource v = exactViewport() as shape Viewport
  view:
    column viewport-fit="cover":
      text \`\${v.safeAreaTop},\${v.safeAreaRight},\${v.safeAreaBottom},\${v.safeAreaLeft}\` testId="reading"
`;
      const {result,out} = build(`safe-edges-${dev}`,source,dev);
      expect(result.exitCode,result.stdout.toString()).toBe(0);
      await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
        const cdp = await page.context().newCDPSession(page);
        const change = (top,right,bottom,left) => cdp.send('Emulation.setSafeAreaInsetsOverride', {
          insets:{top,right,bottom,left}
        });
        await change(11,31,23,17);
        await page.goto(url.href);
        await page.waitForFunction(() => document.querySelector('[data-testid=reading]')?.textContent === '11,31,23,17');
        const probes = page.locator('html > div');
        expect(await probes.count()).toBe(2);
        for (const edges of [[11,17,23,31],[23,17,11,31],[0,84,34,0],[20,0,0,0],[0,0,0,0]]) {
          await change(...edges);
          await page.evaluate(async () => {
            for (let i=0; i<4; i++) await new Promise(requestAnimationFrame);
          });
          expect(await page.getByTestId('reading').textContent()).toBe(edges.join(','));
        }
        // The browser override accepts only integers. Supply a fractional CSS
        // value at the same boundary as a device with three pixels per point.
        await probes.evaluateAll(async boxes => {
          for (const box of boxes) {
            box.style.cssText = box.style.cssText.replace(/env\(safe-area-inset-top[^)]*\)/g, '2.666667px');
          }
          for (let i=0; i<4; i++) await new Promise(requestAnimationFrame);
        });
        const [top] = (await page.getByTestId('reading').textContent()).split(',');
        expect(Number(top)).toBeCloseTo(8 / 3, 5);
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide')));
        expect(await probes.count()).toBe(0);
      }, path => path.startsWith('/assets/session.') ? new Response(Bun.file(join(out,path))) : undefined);
    });
    test(`a bound split yields to modal sheets (dev=${dev})`, async () => {
      const source = `routes nav:
  home "/"
    add "/add"
type Viewport = { width: number }
component App:
  resource viewport = exactViewport() as shape Viewport
  action follow(url: string):
    nav = go(nav, url)
  action show:
    nav = push(nav, "/add")
  action enter(k: string, event: KeyboardEvent):
    if k == "Enter" && top(nav).name == "home":
      show()
  action save(k: string, event: KeyboardEvent):
    if k == "Enter":
      preventDefault()
      nav = open(nav, "/?saved=yes")
  view:
    main navigationKey=top(nav).id.toString() navigationBack="back" navigate=follow keydown=enter:
      for entry in stack(nav) key=entry.id:
        if entry.name == "home":
          column testId="list" navigationKey=entry.id.toString() navigationSplit=(viewport.width >= 800 ? "330" : "none"):
            text searchParam(entry, "saved")
            button "Show" press=show
        if entry.name == "add":
          column navigationKey=entry.id.toString() navigationPresentation=(entry.name == "add" ? "modal" : "") navigationDetent=(viewport.width >= 1000 ? "fit-content large" : viewport.width == 700 ? "medium large" : "large"):
            box testId="edges" padding-top="var(--exact-safe-area-inset-top)" padding-right="var(--exact-layout-margins-inset-right)" padding-bottom="var(--exact-safe-area-inset-bottom)" padding-left="var(--exact-safe-area-inset-left)"
            box testId="override" --exact-safe-area-inset-top="7px" padding-top="var(--exact-safe-area-inset-top)"
            input aria-label="Name" autofocus=true keydown=save testId="entry"
`;
      const config = {name:'Catalog',app:{id:'dev.exact.catalog',name:'Catalog'},web_routes:{client_shell:true}};
      const {result,out} = build(`split-sheet-${dev}`, source, dev, {'app.json':JSON.stringify(config)});
      expect(result.exitCode,result.stdout.toString()).toBe(0);
      await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
        await page.setViewportSize({width:1200,height:800});
        await page.goto(url.href);
        await page.getByRole('button',{name:'Show'}).click();
        const dialog = page.getByRole('dialog');
        expect(await dialog.getAttribute('aria-modal')).toBe('true');
        expect((await dialog.boundingBox()).height).toBeLessThan(100);
        expect(await page.getByTestId('list').getAttribute('inert')).toBe('');
        await page.setViewportSize({width:480,height:640});
        await page.waitForSelector('[navigationdetent=large]');
        expect((await dialog.boundingBox()).height).toBe(628);
        const cdp = await page.context().newCDPSession(page);
        const insets = {top:47, right:13, bottom:34, left:19};
        await cdp.send('Emulation.setSafeAreaInsetsOverride', {insets});
        const edges = () => page.getByTestId('edges').evaluate(node => {
          const s = getComputedStyle(node);
          return [s.paddingTop,s.paddingRight,s.paddingBottom,s.paddingLeft].map(parseFloat);
        });
        expect((await dialog.boundingBox()).y).toBe(59);
        expect(await edges()).toEqual([0,13,34,19]);
        const listTop = () => page.getByTestId('list').evaluate(node =>
          getComputedStyle(node).getPropertyValue('--exact-safe-area-inset-top').trim());
        expect(await listTop()).toBe('47px');
        const override = page.getByTestId('override');
        expect(await override.evaluate(node => getComputedStyle(node).paddingTop)).toBe('7px');
        await cdp.send('Emulation.setSafeAreaInsetsOverride', {insets:{top:0,right:56,bottom:0,left:0}});
        expect(await edges()).toEqual([0,56,0,0]);
        expect((await dialog.boundingBox()).y).toBe(12);
        await cdp.send('Emulation.setSafeAreaInsetsOverride', {insets});
        await page.setViewportSize({width:700,height:640});
        await page.waitForSelector('[navigationdetent^=medium]');
        expect((await dialog.boundingBox()).height).toBe(320);
        expect(await edges()).toEqual([0,13,34,19]);
        await page.setViewportSize({width:900,height:640});
        await page.waitForSelector('[navigationdetent=large]');
        expect(await edges()).toEqual([0,0,0,0]);
        expect((await dialog.boundingBox()).y).toBe(47);
        expect(await listTop()).toBe('47px');
        await page.setViewportSize({width:1200,height:800});
        await page.waitForSelector('[navigationdetent^=fit-content]');
        expect(await edges()).toEqual([0,0,0,0]);
        expect((await dialog.boundingBox()).height).toBeLessThan(100);
        await page.setViewportSize({width:480,height:640});
        await page.waitForSelector('[navigationdetent=large]');
        expect(await edges()).toEqual([0,13,34,19]);
        await page.keyboard.press('Escape');
        await dialog.waitFor({state:'hidden'});
        expect(new URL(page.url()).pathname).toBe('/');
        expect(await page.getByTestId('list').getAttribute('inert')).toBeNull();
        await page.getByRole('button',{name:'Show'}).click();
        await page.locator('[data-testid=entry]:focus').waitFor();
        await page.keyboard.press('Enter');
        await page.waitForURL(u=>u.pathname==='/'&&u.search==='?saved=yes');
      }, path => path.startsWith('/assets/session.') ? new Response(Bun.file(join(out,path))) : undefined);
    });
    test(`reserved paths and numbered filters retain keyed visit fragments (dev=${dev})`, async () => {
      const source = `routes nav:
  home "/"
    create "/items/new"
    item "/items/:id"
  notfound
type Viewport = { width: number }
component App:
  resource viewport = exactViewport() as shape Viewport
  state arrived = ""
  action follow(url: string):
    arrived = url
    nav = go(nav, url)
  action menu:
    showPopover("picker", source="trigger")
  state previous = ""
  action detached(event: FocusEvent):
    if viewport.width < 900 && event.relatedTarget == none:
      focus("other")
  action nextPage:
    nav = push(nav, "/items/new")
  action refine:
    nav = replace(back(nav), "/items/linked?tag=changed#note")
  action show:
    let prior = top(nav).name
    hidePopover("picker")
    nav = open(nav, "/items/new?tag-12=%26two#details")
    previous = prior
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      text top(nav).name testId="route"
      text top(nav).url testId="address"
      text arrived testId="arrived"
      text previous testId="previous"
      button "Next page" id="visit" press=nextPage
      button "Refine" press=refine
      if viewport.width >= 900:
        row focusout=detached:
          button "Sort" id="sort" pointerdown=menu
      text fragment(top(nav)) testId="hash"
      if top(nav).name == "create" && viewport.width > 0:
        scroll height=80 testId="detail-scroll":
          box height=450 flex-shrink=0
          text "Details" id="details"
        if previous != "":
          scroll height=48 testId="aux-scroll":
            box height=160 flex-shrink=0
      text searchParam(top(nav), "tag")
      button "Choose" id="trigger" press=menu
      button "Other" id="other" press=menu
      for entry in stack(nav) key=entry.id:
        column navigationKey=entry.id.toString() testId=entry.name:
          text entry.name
          if entry.name == "item" && viewport.width >= 900:
            button "Actions" id="row-actions" testId="actions" press=menu
      column popover="auto" id="picker":
        button "Filters" popovertarget="filters" id="open-filters"
        column popover="auto" id="filters":
          button "All" autofocus=true popovertarget="filters" popovertargetaction="hide"
        button "Show" press=show
        text viewport.width.toString()
`;
      const manifest = {name:'Catalog',app:{id:'dev.exact.catalog',name:'Catalog'},web_routes:{client_shell:true,reserved_literals:true,preserve_query_order:true,numbered_queries:['tag']}};
      const {result,out} = build(`reserved-paths-${dev}`, source, dev, {'app.json':JSON.stringify(manifest)});
      expect(result.exitCode,result.stdout.toString()).toBe(0);
      const rows = JSON.parse(readFileSync(join(out,'routes.json'),'utf8'));
      expect(rows.every(row => row.document === 'index.html')).toBe(true);
      const html = readFileSync(join(out,'index.html'),'utf8');
      if (!dev) expect(html).toMatch(/src="\/assets\/session\.[0-9a-f]{12}\.js"/);
      await visit(html, async (page,url) => {
        await page.goto(new URL('/items/newer?tag-99=old&tag=first#first',url).href);
        expect(await read(page,'route')).toBe('item');
        expect(await page.getByTestId('item').isVisible()).toBe(true);
        expect(await page.locator('#picker').count()).toBe(1);
        expect(await read(page,'address')).toBe('/items/newer?tag-99=old&tag=first');
        expect(await read(page,'hash')).toBe('first');
        const resize=width=>page.setViewportSize({width,height:720});
        await resize(1200);
        await page.locator('#sort').focus();
        await resize(800);
        await page.locator('#other:focus').waitFor({timeout:1200});
        const actions=page.getByTestId('actions');
        await resize(1200);
        await actions.focus();
        await resize(800);
        await actions.waitFor({state:'detached'});
        await resize(1200);
        await actions.and(page.locator(':focus')).waitFor({timeout:2000});
        await resize(800);
        await actions.waitFor({state:'detached'});
        await page.locator('#other').focus();
        await resize(1200);
        await actions.waitFor();
        expect(await page.evaluate(()=>document.activeElement.id)).toBe('other');
        await page.getByRole('button',{name:'Choose'}).click();
        for(const key of ['Escape','Enter']){
          await page.locator('#open-filters').press('Enter');
          await page.locator('#filters button:focus').press(key);
          await page.locator('#open-filters:focus').waitFor();
        }
        await page.getByRole('button',{name:'Show'}).click();
        expect(await read(page,'previous')).toBe('item');
        expect(await read(page,'route')).toBe('create');
        expect(await read(page,'hash')).toBe('details');
        await page.locator('#details:focus').waitFor();
        expect(new URL(page.url()).hash).toBe('#details');
        const detailScroll=page.getByTestId('detail-scroll');
        await page.getByTestId('aux-scroll').evaluate(n=>n.scrollTop=60);
        await detailScroll.evaluate(n=>n.scrollTop=1);
        await Promise.all([page.waitForEvent('load'),page.evaluate(()=>location.reload())]);
        expect(await read(page,'route')).toBe('create');
        expect(await read(page,'hash')).toBe('details');
        await page.locator('#details:focus').waitFor();
        // A missing saved scroller must not reset the linked one on later mounts.
        await detailScroll.evaluate(n=>new Promise(resolve=>{
          n.append(document.createElement('span'));
          requestAnimationFrame(()=>requestAnimationFrame(resolve));
        }));
        expect(await detailScroll.evaluate(n=>n.scrollTop)).toBeGreaterThan(300);
        await page.goBack();
        expect(await read(page,'route')).toBe('item');
        expect(await read(page,'address')).toBe('/items/newer?tag-99=old&tag=first');
        expect(await page.evaluate(() => document.activeElement.id)).toBe('trigger');
        expect(await read(page,'hash')).toBe('first');
        expect(await read(page,'arrived')).toBe('/items/newer?tag-99=old&tag=first#first');
        expect(await page.locator('[data-route-traverse]').count()).toBe(0);
        await page.locator('#other').focus();
        await page.goForward();
        await page.goBack();
        expect(await page.evaluate(() => document.activeElement.id)).toBe('trigger');
        await page.evaluate(() => { location.hash = 'second'; });
        expect(await read(page,'hash')).toBe('second');
        await page.goBack();
        expect(await read(page,'hash')).toBe('first');
        await page.evaluate(() => {
          const link = document.createElement('a');
          link.href = '/items/linked#note';
          document.querySelector('main').append(link);
          link.click();
        });
        expect(await read(page,'hash')).toBe('note');
        expect(new URL(page.url()).hash).toBe('#note');
        const prior=await page.evaluate(()=>navigation.currentEntry.key);
        await page.locator('#visit').press('Enter');
        await page.getByRole('button',{name:'Refine'}).click();
        await page.waitForURL(/tag=changed/);
        expect(await page.evaluate(()=>navigation.currentEntry.key)).toBe(prior);
        expect(await page.evaluate(()=>document.activeElement.id)).toBe('visit');
      }, path => path.startsWith('/assets/session.') ? new Response(Bun.file(join(out,path))) : undefined);
    });
  }
}
