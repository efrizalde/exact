import {expect} from 'bun:test';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';

const source = `component App:
  state count = 0
  action open:
    showModal("settings")
  action zoom:
    count = count + 1
  view:
    column:
      button "Open" press=open
      button "Read help" aria-controls="instructions"
      text "${'Use the preview controls to zoom in or out. '.repeat(12)}" id="instructions" role="tooltip" popover="manual" max-width=160
      dialog id="settings":
        button "Zoom out" testId="zoom" aria-controls="visual" aria-keyshortcuts="Control+Z Meta+Z" press=zoom
        text "Zoom out" id="visual" role="tooltip" popover="manual"
        button "Help" testId="help" aria-describedby="detail"
        text "Changes the preview scale" id="detail" role="tooltip" popover="manual"
        text count.toString() testId="count"
`;

export async function shortcutHints(build, visit) {
  const app = {name:'Hints', app:{id:'dev.exact.hints',name:'Hints'}, web_shortcuts:{}, web_tooltips:{
    dismiss_on_keydown:true, placement:'below', viewport_inset:12, show_shortcuts:true,
  }};
  const publish = (name, manifest) => build(name, source, false, {'app.json':JSON.stringify(manifest)});
  const {result,out} = publish('shortcut-hints', app);
  expect(result.exitCode, result.stdout.toString()).toBe(0);
  for (const [platform, chord, label] of [['MacIntel','Meta+z','⌘Z'],['Win32','Control+z','Ctrl+Z']]) {
    await visit(readFileSync(join(out,'index.html'),'utf8'), async (page, url) => {
      await page.addInitScript(value => Object.defineProperty(navigator,'platform',{get:()=>value}), platform);
      page.setDefaultTimeout(1200);
      await page.goto(url.href);
      await page.clock.install();
      await page.clock.pauseAt(new Date(Date.now()+1000));
      const button = page.getByTestId('zoom'), open = page.locator('[role=tooltip]:popover-open');
      const cdp = await page.context().newCDPSession(page);
      const accessible = async id => {
        const {root} = await cdp.send('DOM.getDocument');
        const {nodeId} = await cdp.send('DOM.querySelector',{nodeId:root.nodeId,selector:'[data-testid='+id+']'});
        const {nodes} = await cdp.send('Accessibility.getPartialAXTree',{nodeId,fetchRelatives:false});
        return [nodes[0].name?.value,nodes[0].description?.value ?? ''];
      };
      const opener=page.getByRole('button',{name:'Open'});
      await opener.focus();
      await page.keyboard.press('Enter');
      await page.clock.runFor(180);
      expect(await open.count()).toBe(1);
      expect(await accessible('zoom')).toEqual(['Zoom out','']);
      expect(await accessible('help')).toEqual(['Help','Changes the preview scale']);
      expect(await open.evaluate(n=>getComputedStyle(n,'::after').content)).toBe(JSON.stringify(label));
      let target=await button.boundingBox(), box=await open.boundingBox();
      expect(box.y).toBeGreaterThanOrEqual(target.y+target.height);
      expect(box.x).toBeGreaterThanOrEqual(12);
      await page.keyboard.press(chord);
      expect(await page.getByTestId('count').textContent()).toBe('1');
      expect(await open.count()).toBe(0);
      expect(await button.evaluate(n=>n===document.activeElement)).toBe(true);
      for (const delay of [180,0]) {
        await page.getByTestId('help').focus();
        await button.focus();
        await page.clock.runFor(delay);
        expect(await open.count()).toBe(delay ? 1 : 0);
        await page.keyboard.press('Escape');
        expect(await page.locator('dialog:modal').count()).toBe(0);
        expect(await opener.evaluate(n=>n===document.activeElement)).toBe(true);
        if (delay) await page.keyboard.press('Enter');
      }
      await page.addStyleTag({content:'dialog{inset:auto auto 0 0;margin:0} dialog [data-testid=zoom]{position:absolute;left:0;bottom:0}'});
      await opener.press('Enter');
      const edge=await button.boundingBox();
      await page.mouse.move(edge.x+2,edge.y+edge.height/2);
      await page.clock.runFor(380);
      box=await open.boundingBox();
      target=await button.boundingBox();
      expect(box.y+box.height).toBeLessThanOrEqual(target.y);
      expect(box.x).toBe(12);
    });
  }

  await visit(readFileSync(join(out,'index.html'),'utf8'), async (page, url) => {
    await page.setViewportSize({width: 320, height: 150});
    await page.goto(url.href);
    await page.clock.install();
    const anchor = page.getByRole('button', {name:'Read help'});
    const tip = page.locator('[role=tooltip]:popover-open');
    await anchor.hover();
    await page.clock.runFor(380);
    const small = await tip.boundingBox();
    expect(small.y).toBeGreaterThanOrEqual(12);
    expect(small.y + small.height).toBeLessThanOrEqual(138);
    expect(small.width).toBeLessThanOrEqual(160);
    await page.mouse.move(319,149);
    await page.setViewportSize({width:320, height:800});
    await anchor.hover();
    await page.clock.runFor(380);
    expect((await tip.boundingBox()).height).toBeGreaterThan(small.height);
  });
}

async function visitHints(build, visit, name, contract, run, policy = {}) {
  const manifest = {name:'Hints', app:{id:'dev.exact.hints',name:'Hints'}, web_shortcuts:{}, web_tooltips:{
    focus_delay_ms:100, hover_delay_ms:380, follow_on_resize:true, pointer_center_max_width:160,
    placement:'below', viewport_inset:6, dismiss_on_keydown:true, ...policy,
  }};
  const {result,out} = build(name, contract, false, {'app.json':JSON.stringify(manifest)});
  expect(result.exitCode, result.stdout.toString()).toBe(0);
  await visit(readFileSync(join(out,'index.html'),'utf8'), async (page, url) => {
    await page.setViewportSize({width:800,height:600});
    await page.goto(url.href);
    await page.clock.install();
    await page.clock.pauseAt(new Date(Date.now()+1000));
    const tip = page.locator('[role=tooltip]:popover-open');
    const center = async (anchor, offset) => {
      expect(await tip.count()).toBe(1);
      const box = await tip.boundingBox(), target = await anchor.boundingBox();
      expect(Math.abs(box.x + box.width / 2 - (target.x + (offset ?? target.width / 2)))).toBeLessThan(1);
      expect(box.y).toBeGreaterThanOrEqual(target.y + target.height);
      expect(box.x).toBeGreaterThanOrEqual(6);
    };
    const resize = async width => {
      await page.evaluate(() => {
        window.resized = new Promise(resolve => window.addEventListener('resize', () => resolve(true), {once:true}));
      });
      await page.setViewportSize({width,height:600});
      await page.evaluate(() => window.resized);
    };
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await run(page, tip, center, resize);
    expect(errors).toEqual([]);
  });
}

export async function followingHints(build, visit) {
  const contract = source.replace('Use the preview controls to zoom in or out. '.repeat(12), 'Fit graph');
  await visitHints(build, visit, 'following-hints', contract, async (page, tip, center, resize) => {
    await page.addStyleTag({content:'button[aria-controls]{width:160px;margin-left:15vw;padding:0;border:0}'});
    const change = async text => tip.evaluate((node, text) => new Promise(resolve => {
      const observer = new ResizeObserver(() => {
        observer.disconnect();
        resolve();
      });
      observer.observe(node);
      node.textContent = text;
    }), text);
    const update = async (anchor, offset) => {
      await change('Saved the updated graph');
      await center(anchor, offset);
      await change('OK');
      await center(anchor, offset);
    };
    for (const modal of [false,true]) {
      const anchor = modal ? page.getByTestId('zoom') : page.getByRole('button',{name:'Read help'});
      if (modal) await page.getByRole('button',{name:'Open'}).press('Enter');
      else {
        await page.keyboard.press('Tab');
        await page.keyboard.press('Tab');
      }
      await page.clock.runFor(99);
      expect(await tip.count()).toBe(0);
      await page.clock.runFor(1);
      await center(anchor);
      await anchor.evaluate(n=>n.style.transform='translateX(74px)');
      await page.clock.runFor(50);
      await center(anchor);
      expect(await anchor.evaluate(n=>document.activeElement===n)).toBe(true);
      await anchor.evaluate(n=>n.style.transform='');
      await page.clock.runFor(50);
      await center(anchor);
      await resize(modal ? 760 : 720);
      expect(await anchor.evaluate(n=>document.activeElement===n)).toBe(true);
      await center(anchor);
      await update(anchor);
      if (modal) {
        await page.keyboard.press('Escape');
        expect(await page.locator('dialog:modal').count()).toBe(0);
        expect(await tip.count()).toBe(0);
      } else {
        await anchor.evaluate(n=>n.blur());
        for (const width of [160,161]) {
          await anchor.evaluate((n,width)=>n.style.width=width+'px',width);
          const box = await anchor.boundingBox();
          await page.mouse.move(box.x+10,box.y+box.height/2);
          await page.clock.runFor(379);
          expect(await tip.count()).toBe(0);
          await page.clock.runFor(1);
          await center(anchor,width===160 ? undefined : 10);
          await update(anchor, width===160 ? undefined : 10);
          await page.mouse.move(1,599);
        }
        for (const left of [0,680]) {
          await anchor.evaluate((node, x) => {
            Object.assign(node.style, {position:'fixed', left:x+'px', top:'500px', margin:'0', width:'40px'});
          }, left);
          await page.mouse.move(left + 20, 510);
          await page.clock.runFor(380);
          await change('The updated graph is now ready to share. '.repeat(4));
          const box = await tip.boundingBox();
          expect(box.width).toBeLessThanOrEqual(160);
          expect(box.y + box.height).toBeLessThanOrEqual(494);
          expect(Math.abs(left ? 714 - box.x - box.width : box.x - 6)).toBeLessThan(1);
          await change('OK');
          expect((await tip.boundingBox()).y).toBeGreaterThan(500);
          await page.mouse.move(300, 599);
        }
        await anchor.hover();
        await page.clock.runFor(380);
        await anchor.evaluate(n=>n.remove());
        expect(await tip.count()).toBe(0);
      }
    }
  });
}

export async function pointerPolicies(build, visit) {
  const contract = `component App:
  view:
    column:
      button "A" width=200 height=40 aria-controls="first"
      text "First" id="first" role="tooltip" popover="manual"
      button "B" width=200 height=40
      view width=600 height=120 testId="background"
`;
  for (const drag of [false, true]) for (const background of [false, true]) {
    const policy = {ignore_drags:drag, dismiss_on_background_move:background};
    await visitHints(build, visit, `pointer-policy-${drag}-${background}`, contract, async (page, tip) => {
      const a = page.getByRole('button', {name:'A'});
      const box = await a.boundingBox();
      expect(await page.evaluate(() => document.elementFromPoint(20, 500) === document.documentElement)).toBe(true);
      for (const y of [150, 500]) {
        await page.mouse.move(10, 150);
        for (const visible of [false, true]) {
          await page.getByRole('button', {name:'B'}).focus();
          await page.keyboard.press('Shift+Tab');
          await page.clock.runFor(visible ? 100 : 50);
          expect(await tip.count()).toBe(visible ? 1 : 0);
          if (visible) {
            const target = y === 500 ? page.locator('html') : page.getByTestId('background');
            await target.dispatchEvent('pointerover', {pointerType:'mouse', clientX:20, clientY:y});
            expect(await tip.count()).toBe(1);
          }
          await page.mouse.move(visible ? 30 : 20, y);
          await page.clock.runFor(100);
          expect(await tip.count()).toBe(background ? 0 : 1);
          expect(await a.evaluate(n => n === document.activeElement)).toBe(true);
        }
      }

      await page.mouse.down();
      await page.mouse.move(box.x + 30, box.y + 20);
      await page.clock.runFor(380);
      expect(await tip.count()).toBe(drag ? 0 : 1);
      await page.mouse.up();
      await page.mouse.move(10, 500);
      await page.mouse.move(box.x + 30, box.y + 20);
      await page.clock.runFor(380);
      expect(await tip.allTextContents()).toEqual(['First']);
    }, policy);
  }
}

export async function pointerHints(build, visit, engine) {
  const contract = `component App:
  view:
    row:
      button "A" width=200 height=40 aria-controls="first"
      text "First" id="first" role="tooltip" popover="manual"
      button width=200 height=40 aria-controls="second":
        text "B" testId="label"
      text "Second" id="second" role="tooltip" popover="manual"
      view width=200 height=60 padding=10 testId="outer" aria-describedby="outer-hint":
        button "Inner" width=100 height=40 aria-controls="inner-hint"
      text "Outer hint" id="outer-hint" role="tooltip" popover="manual"
      text "Inner hint" id="inner-hint" role="tooltip" popover="manual"
`;
  await visitHints(build, visit, 'pointer-hints-' + engine, contract, async (page, tip, center) => {
    const a = page.getByRole('button', {name:'A'}), b = page.getByRole('button', {name:'B'});
    const box = await b.boundingBox(), x = Math.round(box.x + 30), y = Math.round(box.y + box.height / 2);
    await page.mouse.move(x, y);
    for (const visible of [false, true]) {
      await page.keyboard.press('Tab');
      if (visible) await page.keyboard.press('Shift+Tab');
      expect(await a.evaluate(n => n === document.activeElement)).toBe(true);
      await page.clock.runFor(visible ? 100 : 50);
      if (visible) await center(a);
      else expect(await tip.count()).toBe(0);

      await page.mouse.move(x + 3, y);
      expect(await tip.count()).toBe(0);
      await page.clock.runFor(200);
      await page.mouse.move(x + 10, y);
      await page.clock.runFor(179);
      expect(await tip.count()).toBe(0);
      await page.clock.runFor(1);
      await center(b, x + 3 - box.x);
      expect(await a.evaluate(n => n === document.activeElement)).toBe(true);

      if (visible) await page.mouse.click(x + 10, y);
      else await page.keyboard.press('x');
      expect(await tip.count()).toBe(0);
      await page.mouse.move(x, y);
      await page.getByTestId('label').evaluate(child => {
        child.dispatchEvent(new PointerEvent('pointerover', {bubbles:true, pointerType:'mouse', relatedTarget:child.parentElement}));
      });
      await page.clock.runFor(380);
      expect(await tip.count()).toBe(0);
    }
    await page.mouse.move(1, 599);
    await page.mouse.move(x, y);
    await page.clock.runFor(380);
    await center(b, x - box.x);

    const outer = await page.getByTestId('outer').boundingBox();
    const inner = await page.getByRole('button', {name:'Inner'}).boundingBox();
    const edge = outer.x + 5, middle = inner.x + inner.width / 2;
    await page.mouse.move(1, 599);
    const hints = [];
    for (const left of [edge, middle, edge]) {
      await page.mouse.move(left, inner.y + inner.height / 2);
      await page.clock.runFor(380);
      hints.push(await tip.allTextContents());
    }
    expect(hints).toEqual([['Outer hint'], ['Inner hint'], ['Outer hint']]);

    await page.mouse.move(1, 599);
    await page.mouse.down();
    await page.mouse.move(x, y);
    await page.clock.runFor(380);
    await center(b, x - box.x);
    await page.mouse.up();
  });
}

export async function dialogHints(build, visit) {
  const contract = `component App:
  action open:
    showModal("settings")
  view:
    column:
      button "Open" aria-keyshortcuts="Control+O" press=open
      dialog id="settings":
        button "Close" width=200 height=40 aria-controls="hint"
        text "Close" id="hint" role="tooltip" popover="manual"
`;
  await visitHints(build, visit, 'dialog-hints', contract, async (page, tip, center, resize) => {
    await page.addStyleTag({content:'dialog{position:fixed;inset:180px auto auto 50vw;margin:0;padding:0;border:0}'});
    const close = page.getByRole('button', {name:'Close'});
    await page.keyboard.press('Control+o');
    const box = await close.boundingBox(), x = Math.round(box.x + 30), y = Math.round(box.y + box.height / 2);
    await page.clock.runFor(100);
    await center(close);
    for (const type of ['pointerover', 'pointermove'])
      await close.dispatchEvent(type, {pointerType:'touch', clientX:x + 1, clientY:y});
    await close.dispatchEvent('pointermove', {pointerType:'mouse', buttons:1, clientX:x + 2, clientY:y});
    await center(close);

    await page.mouse.move(x, y);
    await page.clock.runFor(379);
    expect(await tip.count()).toBe(0);
    await page.clock.runFor(1);
    await center(close, x - box.x);
    await page.locator('dialog').evaluate(n => {
      window.dialogClosed = new Promise(resolve => n.addEventListener('close', () => resolve(true), {once:true}));
    });
    await page.keyboard.press('Escape');
    await page.evaluate(() => window.dialogClosed);
    expect(await tip.count()).toBe(0);

    await page.keyboard.press('Control+o');
    await page.clock.runFor(9);
    // Replay the layout boundary at a fixed point in the focus delay, independent of frame timing.
    await close.dispatchEvent('pointerover', {pointerType:'mouse', clientX:x, clientY:y});
    await page.clock.runFor(90);
    expect(await tip.count()).toBe(0);
    await page.clock.runFor(1);
    await center(close);
    await close.dispatchEvent('pointermove', {pointerType:'mouse', clientX:x, clientY:y});
    await resize(1200);
    await page.clock.runFor(50);
    expect((await close.boundingBox()).x).toBeGreaterThan(x);
    expect(await close.evaluate(n => n === document.activeElement && !n.matches(':hover'))).toBe(true);
    await center(close);
  });
}
