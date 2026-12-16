import { expect, test } from 'bun:test';

export function registerFragmentLinkTests({ visit, withPage, headingInView }) {
  test('a table-of-contents link smooth-scrolls the article to its heading and respects reduced motion', async () => {
    const sampleScroll = async (page, trigger) => {
      await page.evaluate(() => {
        const start = Math.round(scrollY);
        window.__scrollSamples = [start];
        window.__scrollDone = new Promise(resolve => {
          const onScroll = () => window.__scrollSamples.push(Math.round(scrollY));
          const onEnd = () => {
            // `syncTarget`'s instant restore fires an initial `scrollend` at `start` before the scroll moves.
            if (Math.round(scrollY) === start) return;
            removeEventListener('scroll', onScroll);
            removeEventListener('scrollend', onEnd);
            window.__scrollSamples.push(Math.round(scrollY));
            resolve();
          };
          addEventListener('scroll', onScroll, { passive: true });
          addEventListener('scrollend', onEnd, { passive: true });
        });
      });
      await trigger();
      await page.evaluate(() => window.__scrollDone);
      return page.evaluate(() => {
        const samples = window.__scrollSamples.filter((y, i, all) => i === 0 || y !== all[i - 1]);
        const hash = location.hash;
        return {
          samples,
          hash,
          targetId: document.querySelector(':target')?.id ?? null,
          activeId: document.activeElement?.id ?? null,
          activeOutline: document.activeElement ? getComputedStyle(document.activeElement).outlineStyle : null,
        };
      });
    };

    await withPage({}, async page => {
      await visit(page, '/docs/recipes/website');
      const before = await page.getByTestId('h-a-deep-link').boundingBox();
      expect(before.y).toBeGreaterThan(900);
      const link = page.locator('[data-testid="toc"] a[href="/docs/recipes/website#a-deep-link"]');

      const first = await sampleScroll(page, () => link.click());
      expect(first.samples[0]).toBe(0);
      expect(first.samples.at(-1)).toBeGreaterThan(500);
      expect(first.samples.filter(y => y > first.samples[0] && y < first.samples.at(-1)).length).toBeGreaterThan(2);
      expect(first.samples).toEqual([...first.samples].sort((a, b) => a - b));
      expect([first.hash, first.targetId, first.activeId, first.activeOutline]).toEqual(['#a-deep-link', 'a-deep-link', 'a-deep-link', 'none']);
      await headingInView(page);

      // Scrolling away and clicking the same TOC item still smooth-scrolls back to its heading.
      await page.evaluate(() => window.scrollTo({ top: 0, behavior: 'instant' }));
      await page.waitForFunction(() => scrollY === 0);
      const repeat = await sampleScroll(page, () => link.click());
      expect(repeat.samples[0]).toBe(0);
      expect(repeat.samples.at(-1)).toBe(first.samples.at(-1));
      expect(repeat.samples.filter(y => y > 0 && y < repeat.samples.at(-1)).length).toBeGreaterThan(2);

      await page.goBack();
      await page.waitForFunction(() => location.hash === '' && scrollY === 0);
    });

    await withPage({ reducedMotion: 'reduce' }, async page => {
      await visit(page, '/docs/recipes/website');
      const link = page.locator('[data-testid="toc"] a[href="/docs/recipes/website#a-deep-link"]');
      const instant = await sampleScroll(page, () => link.click());
      expect(instant.samples.length).toBe(2);
      expect(instant.samples[0]).toBe(0);
      expect(instant.samples[1]).toBeGreaterThan(500);
      expect([instant.hash, instant.targetId, instant.activeId, instant.activeOutline]).toEqual(['#a-deep-link', 'a-deep-link', 'a-deep-link', 'none']);
      await headingInView(page);
    });
  });

  test('the On this page indicator glides and resizes between chapters while link colours crossfade', async () => {
    const sampleIndicator = async (page, fromId, toId, trigger) => {
      await page.evaluate(([from, to]) => {
        const list = document.getElementById('toc-list');
        const bar = document.querySelector('[data-testid="toc-indicator"]');
        const fromEl = document.getElementById(from);
        const toEl = document.getElementById(to);
        window.__tocFromEl = fromEl;
        window.__tocToEl = toEl;
        window.__tocFrames = [];
        window.__tocSampling = true;
        const tick = () => {
          const lr = list.getBoundingClientRect();
          const br = bar.getBoundingClientRect();
          window.__tocFrames.push({
            barTop: Math.round((br.top - lr.top) * 10) / 10,
            barH: Math.round(br.height * 10) / 10,
            fromColor: getComputedStyle(fromEl).color,
            toColor: getComputedStyle(toEl).color,
          });
          if (window.__tocSampling) requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      }, [fromId, toId]);
      await trigger();
      await page.waitForFunction(([to]) => {
        const bar = document.querySelector('[data-testid="toc-indicator"]');
        const target = document.getElementById(to);
        if (!bar || !target || target.dataset.testid !== 'toc-active') return false;
        const br = bar.getBoundingClientRect();
        const tr = target.getBoundingClientRect();
        return Math.abs(br.top - tr.top) < 0.8 && Math.abs(br.height - tr.height) < 0.8 && bar.getAnimations().length === 0 && target.getAnimations().length === 0;
      }, [toId]);
      await page.evaluate(() => new Promise(done => requestAnimationFrame(() => { window.__tocSampling = false; done(); })));
      return page.evaluate(([from, to]) => {
        const dedupe = values => values.filter((v, i, all) => i === 0 || v !== all[i - 1]);
        const frames = window.__tocFrames;
        return {
          sameNodes: document.getElementById(from) === window.__tocFromEl && document.getElementById(to) === window.__tocToEl,
          barTops: dedupe(frames.map(f => f.barTop)),
          barHeights: dedupe(frames.map(f => f.barH)),
          fromColors: dedupe(frames.map(f => f.fromColor)),
          toColors: dedupe(frames.map(f => f.toColor)),
        };
      }, [fromId, toId]);
    };

    await withPage({ colorScheme: 'dark' }, async page => {
      await visit(page, '/docs/start');
      await page.waitForFunction(() => {
        const bar = document.querySelector('[data-testid="toc-indicator"]');
        return bar && Number(getComputedStyle(bar).opacity) > 0.9 && bar.getBoundingClientRect().height > 0;
      });
      await page.mouse.move(700, 450);

      // Jump to a wrapped 2-line chapter via scroll to verify glide, height morph, and dual colour fade.
      const twoLineY = await page.evaluate(() => {
        const h = document.getElementById('one-screen-the-view-its-data-its-test');
        return Math.round(scrollY + h.getBoundingClientRect().top - 20);
      });
      const moved = await sampleIndicator(
        page,
        'toc-link-the-idea',
        'toc-link-one-screen-the-view-its-data-its-test',
        () => page.evaluate(y => window.scrollTo({ top: y, behavior: 'instant' }), twoLineY),
      );
      expect(moved.sameNodes).toBe(true);
      expect(moved.barTops.length).toBeGreaterThan(3);
      expect(moved.barTops).toEqual([...moved.barTops].sort((a, b) => a - b));
      expect(moved.barHeights.length).toBeGreaterThan(3);
      expect(moved.barHeights.at(-1)).toBeGreaterThan(moved.barHeights[0] + 10);
      expect(moved.fromColors.length).toBeGreaterThan(3);
      expect(moved.toColors.length).toBeGreaterThan(3);

      // Clicking the last chapter pins and activates it even if an earlier heading stays visible above.
      await page.locator('#toc-link-pitfalls-that-cost-the-most').click();
      await page.waitForFunction(() => document.getElementById('toc-link-pitfalls-that-cost-the-most')?.dataset.testid === 'toc-active');
      await page.waitForFunction(() => {
        const bar = document.querySelector('[data-testid="toc-indicator"]');
        const target = document.getElementById('toc-link-pitfalls-that-cost-the-most');
        return bar && target && Math.abs(bar.getBoundingClientRect().top - target.getBoundingClientRect().top) < 0.8;
      });
    });

    await withPage({ colorScheme: 'dark', reducedMotion: 'reduce' }, async page => {
      await visit(page, '/docs/start');
      await page.waitForFunction(() => document.querySelector('[data-testid="toc-indicator"]')?.getBoundingClientRect().height > 0);
      await page.mouse.move(700, 450);
      const twoLineY = await page.evaluate(() => {
        const h = document.getElementById('one-screen-the-view-its-data-its-test');
        return Math.round(scrollY + h.getBoundingClientRect().top - 20);
      });
      const instant = await sampleIndicator(
        page,
        'toc-link-the-idea',
        'toc-link-one-screen-the-view-its-data-its-test',
        () => page.evaluate(y => window.scrollTo({ top: y, behavior: 'instant' }), twoLineY),
      );
      expect(instant.sameNodes).toBe(true);
      expect(instant.barTops.length).toBe(2);
      expect(instant.barHeights.length).toBe(2);
    });
  });

  test('a deep page resolves and follows its table-of-contents and permalink links with a query', () => withPage({}, async page => {
    const start = '/docs/reference/developer/sign-in-through-the-system-browser-openauthsession?utm=x';
    await visit(page, start);
    const toc = page.getByTestId('toc').getByRole('link', { name: 'Notifications', exact: true });
    const permalink = page.getByTestId('h-push').locator('..').getByRole('link', { name: 'Link to this section' });
    expect(await toc.evaluate(a => [a.getAttribute('href'), a.dataset.exactHref])).toEqual([`${start}#notifications`, '#notifications']);
    expect(await permalink.evaluate(a => [a.getAttribute('href'), a.dataset.exactHref])).toEqual([`${start}#push`, '#push']);
    await page.evaluate(() => { globalThis.sameDoc = true; });
    const inView = id => page.waitForFunction(testId => {
      const box = document.querySelector(`[data-testid="${testId}"]`).getBoundingClientRect();
      return box.top >= 0 && box.bottom <= innerHeight;
    }, id);
    await toc.click();
    await inView('h-notifications');
    expect(await page.evaluate(() => [globalThis.sameDoc, location.pathname + location.search + location.hash])).toEqual([true, `${start}#notifications`]);
    await permalink.click();
    await inView('h-push');
    expect(await page.evaluate(() => [globalThis.sameDoc, location.pathname + location.search + location.hash])).toEqual([true, `${start}#push`]);
    await page.goBack();
    await page.waitForFunction(() => location.hash === '#notifications');
    await page.goBack();
    await page.waitForFunction(() => location.hash === '');
    expect(await page.evaluate(() => [globalThis.sameDoc, location.pathname + location.search + location.hash])).toEqual([true, start]);
  }));
}
