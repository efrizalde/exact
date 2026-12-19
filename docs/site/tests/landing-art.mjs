import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';

export function registerLandingArtTests({ visit, withPage }) {
  test('the landing-only bloom traces its grid, cycles distinct sphere styles and supports deliberate input with reduced motion', () => withPage({ reducedMotion: 'no-preference', colorScheme: 'light' }, async page => {
    const errors = [], artRequests = [];
    const cdp = await page.context().newCDPSession(page);
    const setMedia = (gamut, motion) => cdp.send('Emulation.setEmulatedMedia', { features: [
      { name: 'color-gamut', value: gamut },
      { name: 'prefers-reduced-motion', value: motion },
      { name: 'prefers-color-scheme', value: 'light' },
    ] });
    await setMedia('srgb', 'no-preference');
    page.on('pageerror', error => errors.push(error.message));
    page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
    page.on('request', request => {
      const path = new URL(request.url()).pathname;
      if (/^\/assets\/landing-art\.[^.]+\.js$/.test(path)) artRequests.push(path);
    });
    await visit(page, '/docs');
    expect(artRequests).toEqual([]);
    await page.clock.install({ time: 0 });
    await page.clock.pauseAt(1000);
    await visit(page, '/');
    const stage = page.locator('#landing-icon-stage');
    const ready = async () => {
      const canvas = page.locator('#landing-art canvas');
      await canvas.waitFor({ state: 'visible' });
      await page.locator('#landing-grid-trace').waitFor({ state: 'visible' });
      await stage.scrollIntoViewIfNeeded();
      await stage.locator('img').evaluateAll(images => Promise.all(images.map(image => image.decode())));
    };
    await ready();
    expect(artRequests.length).toBeGreaterThan(0);
    const artOnly = '#landing-grid, #landing-grid-trace { visibility: hidden !important; }';
    const gridOnly = '#landing-art canvas { visibility: hidden !important; }';
    const backgroundOnly = '#landing-art canvas, #landing-grid, #landing-grid-trace { visibility: hidden !important; }';
    const isolatedScreenshot = async style => {
      const sheet = await page.addStyleTag({ content: style });
      const clip = await stage.evaluate(element => {
        const box = element.getBoundingClientRect();
        return { x: Math.round(box.x + scrollX), y: Math.round(box.y + scrollY), width: Math.ceil(box.width), height: Math.ceil(box.height) };
      });
      try { return await page.screenshot({ clip, animations: 'disabled' }); }
      finally { await sheet.evaluate(element => element.remove()); }
    };
    let background = await isolatedScreenshot(backgroundOnly);
    const pixels = async (style = artOnly) => {
      const png = await isolatedScreenshot(style);
      const coverage = await page.evaluate(async ({ imageBytes, backgroundBytes }) => {
        const image = new Image(), grid = new Image();
        image.src = `data:image/png;base64,${imageBytes}`;
        grid.src = `data:image/png;base64,${backgroundBytes}`;
        await Promise.all([image.decode(), grid.decode()]);
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
        context.clearRect(0, 0, canvas.width, canvas.height);
        context.drawImage(grid, 0, 0);
        const base = context.getImageData(0, 0, canvas.width, canvas.height).data;
        let painted = 0, chromatic = 0, pink = 0, yellow = 0, red = 0, interior = 0, detailed = 0, faceInk = 0, interiorLuminance = 0;
        const innerRadius = Math.min(canvas.width, canvas.height) * 0.2;
        const luminance = offset => data[offset] * 0.2126 + data[offset + 1] * 0.7152 + data[offset + 2] * 0.0722;
        let minX = canvas.width, minY = canvas.height, maxX = 0, maxY = 0;
        for (let i = 0; i < data.length; i += 4) {
          const x = i / 4 % canvas.width;
          const y = Math.floor(i / 4 / canvas.width);
          if ((x - canvas.width / 2) ** 2 + (y - canvas.height / 2) ** 2 < innerRadius ** 2) {
            interior++;
            interiorLuminance += luminance(i);
            if (Math.max(data[i], data[i + 1], data[i + 2]) < 60) faceInk++;
            if (Math.max(Math.abs(luminance(i) - luminance(i + 4)), Math.abs(luminance(i) - luminance(i + canvas.width * 4))) > 20) detailed++;
          }
          if (Math.max(Math.abs(data[i] - base[i]), Math.abs(data[i + 1] - base[i + 1]), Math.abs(data[i + 2] - base[i + 2])) <= 12) continue;
          minX = Math.min(minX, x); minY = Math.min(minY, y);
          maxX = Math.max(maxX, x); maxY = Math.max(maxY, y);
          painted++;
          if (Math.max(data[i], data[i + 1], data[i + 2]) - Math.min(data[i], data[i + 1], data[i + 2]) > 8) chromatic++;
          if (data[i] > data[i + 1] + 8 && data[i + 2] > data[i + 1] + 4) pink++;
          if (data[i] > data[i + 2] + 12 && data[i + 1] > data[i + 2] + 12) yellow++;
          if (data[i] > data[i + 1] + 20 && data[i] > data[i + 2] + 20) red++;
        }
        const gridMarks = [[261, 0], [60, 60], [164, 80], [430, 13], [381, 57], [330, 144]].map(([px, py]) => {
          const cx = Math.round(px / 522 * canvas.width), cy = Math.round(py / 524.411 * canvas.height);
          let contrast = 0;
          for (let y = Math.max(0, cy - 2); y <= Math.min(canvas.height - 1, cy + 2); y++) {
            for (let x = Math.max(0, cx - 2); x <= Math.min(canvas.width - 1, cx + 2); x++) {
              const offset = (y * canvas.width + x) * 4;
              contrast += Math.abs(data[offset] - base[offset]);
            }
          }
          return contrast > 10;
        });
        const quadrantMeans = [[-1, -1], [1, -1], [-1, 1], [1, 1]].map(([dx, dy]) => {
          const cx = Math.round(canvas.width * (0.5 + dx * 0.09)), cy = Math.round(canvas.height * (0.5 + dy * 0.09));
          let sum = 0;
          for (let y = cy - 10; y <= cy + 10; y++) {
            for (let x = cx - 10; x <= cx + 10; x++) sum += luminance((y * canvas.width + x) * 4);
          }
          return sum / 441;
        });
        const radialSpread = Math.max(...quadrantMeans) - Math.min(...quadrantMeans);
        return { meanLuminance: interiorLuminance / interior, painted, chromatic, pink, yellow, red, interior, detailed, faceInk, radialSpread, gridMarks, width: maxX - minX + 1, height: maxY - minY + 1 };
      }, { imageBytes: png.toString('base64'), backgroundBytes: background.toString('base64') });
      return { hash: createHash('sha256').update(png).digest('hex'), ...coverage };
    };
    const control = page.locator('#landing-art');
    const styleLabel = async () => (await control.getAttribute('aria-label')).split(' sphere.')[0];
    expect(await page.locator('#landing-style-cycle, #landing-style-name').count()).toBe(0);
    const initialGrid = await pixels(gridOnly);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(500);
    expect((await pixels(gridOnly)).gridMarks).toEqual([true, false, false, false, false, false]);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(740);
    const earlyGrid = await pixels(gridOnly);
    expect(earlyGrid.painted).toBeGreaterThan(initialGrid.painted + 20);
    expect(earlyGrid.gridMarks).toEqual([true, true, false, false, false, false]);
    expect((await pixels()).painted).toBe(0);
    for (const [advance, visible] of [[1000, 3], [820, 4], [700, 5]]) {
      await page.clock.runFor(advance);
      expect((await pixels(gridOnly)).gridMarks).toEqual(Array.from({ length: 6 }, (_, index) => index < visible));
      expect((await pixels()).painted).toBe(0);
    }
    await page.clock.runFor(600);
    const initialSphere = await pixels();
    expect(initialSphere.painted).toBeGreaterThan(100);
    const completeGrid = await pixels(gridOnly);
    expect(completeGrid.gridMarks).toEqual([true, true, true, true, true, true]);
    expect(completeGrid.painted).toBeGreaterThan(earlyGrid.painted * 1.1);
    await page.clock.runFor(320);
    const fullSize = await pixels();
    expect(fullSize.width).toBeGreaterThan(initialSphere.width * 1.06);
    await page.clock.runFor(400);
    const complete = await pixels();
    expect(complete.hash).not.toBe(fullSize.hash);
    expect(complete.painted).toBeGreaterThan(100);
    expect(complete.chromatic).toBeLessThanOrEqual(complete.painted * 0.01);
    await page.clock.runFor(2560);
    expect((await pixels()).hash).not.toBe(complete.hash);
    expect(await styleLabel()).toBe('Chrome');
    const blendHashes = new Set(), blendWidths = [];
    for (const advance of [730, 100, 130, 160]) {
      await page.clock.runFor(advance);
      expect(await page.locator('#landing-art canvas').evaluate(canvas => getComputedStyle(canvas).opacity)).toBe('1');
      const blend = await pixels();
      expect(blend.painted).toBeGreaterThan(complete.painted * 0.5);
      blendHashes.add(blend.hash);
      blendWidths.push(blend.width);
    }
    expect(blendHashes.size).toBe(4);
    expect(blendWidths[1]).toBeLessThan(complete.width * 0.97);
    expect(blendWidths[1]).toBeGreaterThan(complete.width * 0.93);
    expect(blendWidths[3]).toBeGreaterThan(blendWidths[1] * 1.04);
    expect(await styleLabel()).toBe('Holographic');
    expect((await pixels()).painted).toBeGreaterThan(100);

    for (let mode = 1; mode < 9; mode++) {
      await control.press('Space');
      await page.clock.runFor(450);
    }
    expect(await styleLabel()).toBe('Cell');
    const fluidBox = await control.boundingBox();
    await page.mouse.move(fluidBox.x + fluidBox.width / 2, fluidBox.y + fluidBox.height / 2);
    await page.mouse.down();
    const suspended = await pixels();
    await page.clock.runFor(1600);
    const drifting = await pixels();
    expect(drifting.hash).not.toBe(suspended.hash);
    expect(Math.abs(drifting.width - suspended.width)).toBeLessThanOrEqual(1);
    await page.mouse.up();

    await setMedia('srgb', 'reduce');
    await visit(page, '/');
    await ready();
    const still = await pixels();
    const stillGrid = await pixels(gridOnly);
    expect(stillGrid).toEqual(completeGrid);
    expect(still.width).toBeGreaterThan(initialSphere.width * 1.06);
    await page.clock.runFor(8000);
    expect(await styleLabel()).toBe('Chrome');
    expect(await pixels()).toEqual(still);
    expect(await pixels(gridOnly)).toEqual(stillGrid);
    expect((await pixels(backgroundOnly)).hash).not.toBe(still.hash);

    const styles = ['Chrome', 'Holographic', 'Yellow balloon', '8-bit', 'ASCII', 'Voxel', 'Oil paint', 'Line skeleton', 'Clay', 'Cell', 'Poké Ball', 'Pixel hologram'];
    const modeHashes = new Set(), lightLuminance = [];
    const stageBox = await stage.boundingBox();
    for (const [index, name] of styles.entries()) {
      expect(await styleLabel()).toBe(name);
      const mode = await pixels();
      lightLuminance.push(mode.meanLuminance);
      expect(mode.painted).toBeGreaterThan(100);
      expect(Math.max(mode.width, mode.height), name).toBeLessThan(stageBox.width * 0.65);
      if (name === 'Holographic' || name === 'Pixel hologram') expect(mode.chromatic).toBeGreaterThan(mode.painted * 0.02);
      else if (name === 'Cell') {
        expect(mode.pink).toBeGreaterThan(mode.painted * 0.1);
        await page.clock.runFor(600);
        expect(await pixels()).toEqual(mode);
      }
      else if (name === 'Yellow balloon') expect(mode.yellow).toBeGreaterThan(mode.painted * 0.1);
      else if (name === 'Poké Ball') expect(mode.red).toBeGreaterThan(mode.painted * 0.1);
      else if (name !== 'Clay') expect(mode.chromatic).toBeLessThanOrEqual(mode.painted * 0.01);
      if (name === 'Pixel hologram') {
        expect(mode.meanLuminance).toBeLessThan(230);
        expect(mode.detailed).toBeGreaterThan(mode.interior * 0.03);
        expect(mode.radialSpread).toBeLessThan(5);
      }
      modeHashes.add(mode.hash);
      await control.press(index % 2 ? 'Enter' : 'Space');
    }
    expect(modeHashes.size).toBe(styles.length);
    expect(await styleLabel()).toBe('Chrome');
    expect(await pixels()).toEqual(still);

    await page.getByRole('switch', { name: 'Dark mode' }).click();
    await page.clock.runFor(32);
    background = await isolatedScreenshot(backgroundOnly);
    const dark = await pixels();
    expect(dark.hash).not.toBe(still.hash);
    expect((await pixels(backgroundOnly)).hash).not.toBe(dark.hash);
    await page.clock.runFor(600);
    expect(await pixels()).toEqual(dark);

    for (const [index, name] of styles.entries()) {
      if (!['ASCII', 'Line skeleton', 'Cell'].includes(name)) {
        const material = await pixels();
        expect(lightLuminance[index] - material.meanLuminance, name).toBeGreaterThan(6);
      }
      await control.press('Space');
    }

    for (let index = 0; index < styles.indexOf('Voxel'); index++) await control.press('Space');
    expect(await styleLabel()).toBe('Voxel');
    const beforeDrag = await pixels();
    const box = await control.boundingBox();
    const nextPointer = () => control.evaluateHandle(element => ({
      event: new Promise(resolve => element.addEventListener('pointerdown', event => resolve(event.pointerId), { once: true })),
    }));
    const pointer = await nextPointer();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    const pointerId = await pointer.evaluate(value => value.event);
    await pointer.dispose();
    expect(await control.evaluate((element, id) => element.hasPointerCapture(id), pointerId)).toBe(true);
    await page.mouse.move(box.x + box.width * 0.7, box.y + box.height * 0.6, { steps: 4 });
    await page.mouse.up();
    expect(await control.evaluate((element, id) => element.hasPointerCapture(id), pointerId)).toBe(false);
    const dragged = await pixels();
    expect(dragged.hash).not.toBe(beforeDrag.hash);
    await page.mouse.move(box.x + box.width * 0.3, box.y + box.height * 0.3);
    await page.clock.runFor(600);
    expect(await pixels()).toEqual(dragged);
    await control.press('ArrowRight');
    expect((await pixels()).hash).not.toBe(dragged.hash);

    await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 1 });
    try {
      const beforeTouch = await pixels();
      const touchPointer = await nextPointer();
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: box.x + box.width / 2, y: box.y + box.height / 2, id: 0 }] });
      const touchId = await touchPointer.evaluate(value => value.event);
      await touchPointer.dispose();
      expect(await control.evaluate((element, id) => element.hasPointerCapture(id), touchId)).toBe(true);
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: box.x + box.width * 0.35, y: box.y + box.height * 0.4, id: 0 }] });
      const touched = await pixels();
      expect(touched.hash).not.toBe(beforeTouch.hash);
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
      expect(await control.evaluate((element, id) => element.hasPointerCapture(id), touchId)).toBe(false);
      await page.clock.runFor(600);
      expect(await pixels()).toEqual(touched);
    } finally {
      await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    }

    await visit(page, '/');
    await ready();
    for (let turn = 0; turn < 21; turn++) await control.press('ArrowRight');
    for (let mode = 0; mode < styles.indexOf('Yellow balloon'); mode++) await control.press('Space');
    expect(await styleLabel()).toBe('Yellow balloon');
    const smile = await pixels();
    expect(smile.faceInk).toBeGreaterThan(smile.interior * 0.02);
    expect(Math.abs(smile.width - smile.height)).toBeLessThanOrEqual(2);

    try {
      await setMedia('p3', 'reduce');
      await visit(page, '/');
      expect(await page.evaluate(() => matchMedia('(color-gamut: p3)').matches)).toBe(true);
      await ready();
      const wide = await pixels();
      expect(wide.painted).toBeGreaterThan(100);
      expect(wide.chromatic).toBeLessThanOrEqual(wide.painted * 0.01);
      await page.clock.runFor(600);
      expect(await pixels()).toEqual(wide);
    } finally {
      await cdp.send('Emulation.setEmulatedMedia', { features: [] });
      await cdp.detach();
    }
    expect(errors).toEqual([]);
  }));
}
