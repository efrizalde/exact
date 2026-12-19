import { expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { suiteBrowser } from '../../../../tools/browser/launch.mjs';

test('an offline file draws the native simulation and reopens with one input owner', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-canvas2d-'));
  let browser;
  try {
    const html = join(dir, 'game.html');
    const build = Bun.spawnSync([process.execPath, join(import.meta.dir, 'build.mjs'), html]);
    expect(build.exitCode, build.stderr.toString()).toBe(0);
    const native = Bun.spawnSync(['cargo', 'run', '--quiet', '--manifest-path',
      join(import.meta.dir, '../../Cargo.toml'), '--example', 'canvas2d_schema', '--', '--replay']);
    expect(native.exitCode, native.stderr.toString()).toBe(0);
    const witness = JSON.parse(native.stdout.toString());
    browser = await suiteBrowser('chromium', { args: ['--disable-gpu'] });
    const context = await browser.newContext({ offline: true });
    const page = await context.newPage();
    const requests = [], errors = [];
    page.on('request', request => requests.push(request.url()));
    page.on('pageerror', error => errors.push(error.message));
    await page.addInitScript(() => {
      Object.defineProperty(navigator, 'gpu', {value: undefined});
      let next = 0;
      const callbacks = new Map();
      window.requestAnimationFrame = fn => { callbacks.set(++next, fn); return next; };
      window.cancelAnimationFrame = id => callbacks.delete(id);
      window.frameAt = time => {
        const batch = [...callbacks.values()];
        callbacks.clear();
        for (const fn of batch) fn(time);
        return batch.length;
      };
    });
    await page.goto(pathToFileURL(html).href);
    const play = page.getByRole('button', { name: 'Play' });
    await play.waitFor({ state: 'attached' });
    await page.waitForFunction(() => !document.querySelector('button').disabled, undefined, {polling: 10});
    const pixels = () => page.locator('canvas').evaluate(c => c.toDataURL());
    const press = button => button.evaluate(element => element.click());
    const tick = t => page.evaluate(time => window.frameAt(time), t);
    for (let run = 0; run < 2; run++) {
      await press(play);
      expect(await tick(0)).toBe(1);
      expect(await page.locator('#score').textContent()).toBe('0');
      const initial = await pixels();
      await page.keyboard.press('ArrowRight');
      expect(await tick(17)).toBe(1);
      expect(await pixels()).not.toBe(initial);
      expect(await page.locator('#score').textContent()).toBe('1');
      expect(await tick(34)).toBe(1);
      await press(page.getByRole('button', {name: 'Close'}));
      const result = await page.locator('#replay').textContent();
      expect(JSON.parse(result)).toEqual(witness);
      expect(await tick(51)).toBe(0);
      await page.keyboard.press('ArrowRight');
    }
    expect(await page.evaluate(() => navigator.gpu)).toBeUndefined();
    expect(requests).toEqual([pathToFileURL(html).href]);
    expect(errors).toEqual([]);
  } finally {
    await browser?.close();
    rmSync(dir, {recursive: true, force: true});
  }
}, 240000);
