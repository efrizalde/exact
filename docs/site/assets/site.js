(() => {
  const STATE_PREFIX = 'dev.exact.docs:';
  const SEARCH_HOST = 'https://SNB9MIQMWS-dsn.algolia.net';
  const SEARCH_APP_ID = 'SNB9MIQMWS';
  const SEARCH_KEY = '52773430b6f61a807e7704bda6f3829b';
  const SEARCH_INDEX = 'exact_docs';
  const MARK_START = '\u0001';
  const MARK_END = '\u0002';
  const SECTION_LEVELS = ['lvl2', 'lvl3', 'lvl4', 'lvl5', 'lvl6'];
  const ENTITIES = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" };

  let siteDataPromise = null;
  const loadSiteData = () => (siteDataPromise ??= fetch('/assets/content/site-data.json').then(r => (r.ok ? r.json() : null)).catch(() => null));

  const decoded = text =>
    String(text ?? '').replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (entity, name) =>
      name.startsWith('#x') || name.startsWith('#X')
        ? String.fromCodePoint(parseInt(name.slice(2), 16))
        : name.startsWith('#')
          ? String.fromCodePoint(Number(name.slice(1)))
          : (ENTITIES[name.toLowerCase()] ?? entity),
    );

  const appendMarked = (parent, marked) => {
    String(marked ?? '').split(MARK_START).forEach((chunk, i) => {
      const [inside, after] = i === 0 ? ['', chunk] : chunk.split(MARK_END);
      if (inside) {
        const mark = document.createElement('mark');
        mark.className = 'exact-search-mark';
        mark.textContent = decoded(inside);
        parent.appendChild(mark);
      }
      if (after) parent.appendChild(document.createTextNode(decoded(after)));
    });
  };

  const setSidebar = visible => {
    if (visible) delete document.documentElement.dataset.sidebar;
    else document.documentElement.dataset.sidebar = 'hidden';
    try { localStorage.setItem(`${STATE_PREFIX}sidebar`, JSON.stringify(visible)); } catch {}
  };

  const applyTheme = value => {
    const choice = value === 'light' || value === 'dark' ? value : 'system';
    if (choice === 'system') delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = choice;
    try { localStorage.setItem(`${STATE_PREFIX}theme`, choice); } catch {}
    for (const btn of document.querySelectorAll('[data-testid^="theme-"]')) {
      const id = btn.dataset.testid?.slice('theme-'.length);
      if (!['light', 'dark', 'system'].includes(id)) continue;
      const active = id === choice;
      btn.setAttribute('aria-checked', String(active));
      btn.style.backgroundColor = active ? 'var(--color-background-element)' : 'transparent';
      btn.style.color = active ? 'var(--color-text-default)' : 'var(--color-icon-tertiary)';
    }
  };

  try {
    applyTheme(localStorage.getItem(`${STATE_PREFIX}theme`) ?? 'system');
  } catch {}

  const copyText = async text => {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return;
    }
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    document.execCommand('copy');
    ta.remove();
  };

  const flashButton = (btn, labelText) => {
    const prevAria = btn.getAttribute('aria-label');
    const prevTitle = btn.getAttribute('title');
    btn.setAttribute('aria-label', 'Copied');
    btn.setAttribute('title', 'Copied');
    btn.dataset.copied = 'true';
    const textEl = labelText ? Array.from(btn.querySelectorAll('div, span')).find(el => el.children.length === 0 && el.textContent.trim()) : null;
    const prevText = textEl?.textContent;
    if (textEl && labelText) textEl.textContent = labelText;
    const isPill = btn.dataset.testid === 'agent-pill' || btn.dataset.testid === 'agent-prompt-copy' || btn.dataset.testid === 'copy-link';
    if (isPill) {
      btn.style.backgroundColor = 'var(--color-background-success)';
      btn.style.borderColor = 'var(--color-border-success)';
      btn.style.color = 'var(--color-text-success)';
    }
    clearTimeout(btn._copyTimer);
    btn._copyTimer = setTimeout(() => {
      if (prevAria !== null) btn.setAttribute('aria-label', prevAria);
      else btn.removeAttribute('aria-label');
      if (prevTitle !== null) btn.setAttribute('title', prevTitle);
      else btn.removeAttribute('title');
      delete btn.dataset.copied;
      if (textEl && prevText !== undefined) textEl.textContent = prevText;
      if (isPill) {
        btn.style.backgroundColor = '';
        btn.style.borderColor = '';
        btn.style.color = '';
      }
    }, 1800);
  };

  const dialog = document.getElementById('search');
  const searchInput = document.getElementById('search-input');
  const searchHits = document.getElementById('search-hits');
  let searchSeq = 0;
  let searchChosen = 0;
  let searchTimer = null;

  const updateSelectedHit = () => {
    if (!searchHits) return;
    const items = Array.from(searchHits.querySelectorAll('a.exact-search-hit'));
    if (!items.length) {
      searchInput?.setAttribute('aria-expanded', 'false');
      searchInput?.removeAttribute('aria-activedescendant');
      return;
    }
    searchChosen = Math.max(0, Math.min(searchChosen, items.length - 1));
    items.forEach((el, idx) => el.setAttribute('aria-selected', String(idx === searchChosen)));
    const active = items[searchChosen];
    searchInput?.setAttribute('aria-expanded', 'true');
    if (active?.id) searchInput?.setAttribute('aria-activedescendant', active.id);
    active?.scrollIntoView({ block: 'nearest' });
  };

  const renderSearchSections = sections => {
    if (!searchHits) return;
    searchHits.replaceChildren();
    let idx = 0;
    for (const section of sections) {
      const heading = document.createElement('div');
      heading.textContent = section.title;
      heading.style.cssText = 'font-family:var(--font-mono);font-size:var(--text-xs);font-weight:500;text-transform:uppercase;color:var(--color-text-secondary);padding:8px 10px 4px;';
      searchHits.appendChild(heading);
      for (const hit of section.hits) {
        const a = document.createElement('a');
        a.className = 'exact-search-hit';
        a.id = `search-hit-${idx}`;
        a.href = hit.href;
        a.role = 'option';
        a.dataset.testid = `search-hit-${hit.id ?? idx}`;
        if (hit.nested) a.dataset.nested = 'true';
        const titleEl = document.createElement('div');
        titleEl.style.cssText = 'font-size:var(--text-sm);font-weight:500;line-height:1.4;color:var(--color-text-default);';
        appendMarked(titleEl, hit.title);
        a.appendChild(titleEl);
        if (hit.description) {
          const descEl = document.createElement('div');
          descEl.style.cssText = 'font-size:var(--text-xs);line-height:1.4;color:var(--color-text-secondary);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;';
          appendMarked(descEl, hit.description);
          a.appendChild(descEl);
        }
        const myIndex = idx;
        a.addEventListener('pointerenter', () => { searchChosen = myIndex; updateSelectedHit(); });
        searchHits.appendChild(a);
        idx++;
      }
    }
    searchChosen = 0;
    updateSelectedHit();
  };

  const renderSuggested = async () => {
    const data = await loadSiteData();
    if (!data?.suggestions) return;
    renderSearchSections(data.suggestions.map(group => ({
      title: group.title,
      hits: group.items.map(item => ({ id: `suggested-${item.route}`, href: item.href, title: item.title, description: item.description, nested: false })),
    })));
  };

  const runSearch = async query => {
    const trimmed = query.trim();
    if (trimmed === '') return renderSuggested();
    if (trimmed.length < 2) {
      searchHits?.replaceChildren();
      updateSelectedHit();
      return;
    }
    const seq = ++searchSeq;
    try {
      const response = await fetch(`${SEARCH_HOST}/1/indexes/${SEARCH_INDEX}/query`, {
        method: 'POST',
        headers: { 'X-Algolia-Application-Id': SEARCH_APP_ID, 'X-Algolia-API-Key': SEARCH_KEY },
        body: JSON.stringify({
          query: trimmed,
          hitsPerPage: 20,
          attributesToRetrieve: ['hierarchy', 'url', 'description'],
          attributesToHighlight: ['hierarchy', 'description'],
          attributesToSnippet: ['content:24'],
          highlightPreTag: MARK_START,
          highlightPostTag: MARK_END,
        }),
      });
      if (!response.ok || seq !== searchSeq) return;
      const { hits } = await response.json();
      if (seq !== searchSeq) return;
      if (!hits.length) {
        if (searchHits) {
          const empty = document.createElement('div');
          empty.dataset.testid = 'search-empty';
          empty.style.cssText = 'padding:24px;text-align:center;font-size:var(--text-sm);color:var(--color-text-secondary);';
          empty.textContent = `No results for "${trimmed}".`;
          searchHits.replaceChildren(empty);
          updateSelectedHit();
        }
        return;
      }
      const byPath = new Map();
      for (const hit of hits) {
        const pathname = new URL(hit.url).pathname;
        if (!byPath.has(pathname)) byPath.set(pathname, []);
        byPath.get(pathname).push(hit);
      }
      const bySection = new Map();
      for (const [pathname, pageHits] of byPath) {
        const section = pageHits[0].hierarchy?.lvl0 || 'Documentation';
        if (!bySection.has(section)) bySection.set(section, []);
        bySection.get(section).push([pathname, pageHits]);
      }
      const sections = [...bySection.entries()].map(([title, entries]) => ({
        title,
        hits: entries.flatMap(([pathname, pageHits]) => {
          const first = pageHits[0];
          const hl = (h, lvl) => h._highlightResult?.hierarchy?.[lvl]?.value ?? h.hierarchy?.[lvl] ?? '';
          const desc = pageHits.map(h => h._highlightResult?.description?.value ?? h.description ?? h._snippetResult?.content?.value ?? '').find(Boolean) ?? '';
          const rows = [{ id: `${first.objectID}-page`, href: pathname, title: hl(first, 'lvl1') || hl(first, 'lvl0'), description: desc, nested: false }];
          const seenHashes = new Set();
          for (const h of pageHits) {
            const hash = new URL(h.url).hash;
            if (!hash || seenHashes.has(hash) || seenHashes.size >= 5) continue;
            seenHashes.add(hash);
            const lvl = SECTION_LEVELS.findLast(l => h.hierarchy?.[l]) ?? 'lvl1';
            rows.push({ id: h.objectID, href: `${pathname}${hash}`, title: hl(h, lvl), description: '', nested: true });
          }
          return rows;
        }),
      }));
      renderSearchSections(sections);
    } catch {}
  };

  const openSearch = () => {
    if (!dialog) return;
    if (!dialog.open) dialog.showModal();
    if (searchInput) {
      searchInput.value = '';
      searchInput.focus();
    }
    renderSuggested();
  };

  searchInput?.addEventListener('input', () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => runSearch(searchInput.value), 120);
  });

  searchInput?.addEventListener('keydown', e => {
    const items = Array.from(searchHits?.querySelectorAll('a.exact-search-hit') ?? []);
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (items.length) { searchChosen = Math.min(searchChosen + 1, items.length - 1); updateSelectedHit(); }
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (items.length) { searchChosen = Math.max(searchChosen - 1, 0); updateSelectedHit(); }
    } else if (e.key === 'Enter' && !e.isComposing) {
      const target = items[searchChosen];
      if (target) { e.preventDefault(); dialog?.close(); location.assign(target.href); }
    } else if (e.key === 'Escape') {
      if (searchInput.value) { e.preventDefault(); searchInput.value = ''; renderSuggested(); }
      else dialog?.close();
    }
  });

  dialog?.addEventListener('click', e => {
    if (e.target === dialog) dialog.close();
  });

  document.addEventListener('keydown', e => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      if (dialog?.open) dialog.close();
      else openSearch();
    }
  });

  const selectSetupTab = (setupEl, tabName) => {
    const tabs = setupEl.querySelectorAll('[data-setup-tab]');
    for (const btn of tabs) {
      const active = btn.dataset.setupTab === tabName;
      btn.setAttribute('aria-selected', String(active));
      btn.style.borderBottomColor = active ? 'var(--color-text-default)' : 'transparent';
      btn.style.color = active ? 'var(--color-text-default)' : 'var(--color-text-secondary)';
    }
    const sel = setupEl.querySelector('[data-testid="setup-select"]');
    if (sel) sel.value = tabName;
    const panels = {
      prompt: setupEl.querySelector('[id^="setup-panel-prompt"]'),
      cli: setupEl.querySelector('[data-testid="setup-cli-panel"]'),
      platforms: setupEl.querySelector('[data-testid="setup-platforms-panel"]'),
    };
    for (const [name, panel] of Object.entries(panels)) {
      if (!panel) continue;
      const active = name === tabName;
      panel.style.display = active ? (name === 'prompt' ? 'block' : 'flex') : 'none';
      panel.setAttribute('aria-hidden', String(!active));
    }
    const mdLink = setupEl.querySelector('[data-testid="setup-markdown"]');
    if (mdLink) mdLink.style.display = tabName === 'prompt' ? '' : 'none';
    const moreBtn = setupEl.querySelector('[data-testid="setup-more"]');
    if (moreBtn) moreBtn.style.display = tabName === 'prompt' ? '' : 'none';
    setupEl.dataset.activeSetupTab = tabName;
  };

  document.addEventListener('change', e => {
    const sel = e.target instanceof HTMLSelectElement ? e.target.closest('[data-testid="setup-select"]') : null;
    if (!sel) return;
    const setup = sel.closest('[data-testid="setup"]');
    if (setup) selectSetupTab(setup, sel.value);
  });

  document.addEventListener('click', async e => {
    const target = e.target instanceof Element ? e.target : null;
    if (!target) return;

    const actionEl = target.closest('[data-site-action]');
    if (actionEl) {
      const act = actionEl.dataset.siteAction;
      if (act === 'search-open') { openSearch(); return; }
      if (act === 'sidebar-toggle') {
        const hidden = document.documentElement.dataset.sidebar === 'hidden';
        setSidebar(hidden);
        return;
      }
      if (act === 'menu-toggle') {
        const open = document.documentElement.dataset.menu !== 'open';
        if (open) document.documentElement.dataset.menu = 'open';
        else delete document.documentElement.dataset.menu;
        actionEl.setAttribute('aria-expanded', String(open));
        const label = Array.from(actionEl.querySelectorAll('div, span')).find(el => el.children.length === 0 && el.textContent.trim());
        if (label) label.textContent = open ? 'Close' : 'Menu';
        return;
      }
      if (act === 'copy-link') {
        await copyText(location.href).catch(() => {});
        flashButton(actionEl, 'Copied');
        return;
      }
      if (act === 'copy-markdown') {
        const mdHref = document.querySelector('[data-testid="view-markdown"]')?.getAttribute('href')
          || document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href');
        if (mdHref) {
          const url = mdHref.startsWith('http') ? new URL(mdHref).pathname : mdHref;
          const text = await fetch(url).then(r => (r.ok ? r.text() : '')).catch(() => '');
          if (text) {
            await copyText(text).catch(() => {});
            flashButton(actionEl, 'Copied');
          }
        }
        return;
      }
      if (act === 'open-codex' || act === 'open-claude-code') {
        const menu = actionEl.closest('[popover]');
        try { menu?.hidePopover(); } catch {}
        const mdUrl = document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') || location.href;
        const prompt = encodeURIComponent(`Read ${mdUrl} and help me with Exact.`);
        location.assign(act === 'open-codex' ? `codex://new?prompt=${prompt}` : `claude://new?prompt=${prompt}`);
        return;
      }
      if (act === 'prompt-toggle') {
        const box = actionEl.closest('[data-testid="agent-prompt"]');
        const body = box?.querySelector('[data-testid="agent-prompt-text"]');
        if (body) {
          const next = actionEl.getAttribute('aria-expanded') !== 'true';
          actionEl.setAttribute('aria-expanded', String(next));
          body.style.display = next ? 'block' : 'none';
          const textNode = Array.from(actionEl.querySelectorAll('div, span')).find(el => el.children.length === 0 && el.textContent.trim());
          if (textNode) textNode.textContent = next ? 'Hide prompt' : 'Show prompt';
          const chev = actionEl.querySelector('svg, img');
          if (chev) chev.style.rotate = next ? '90deg' : '270deg';
        }
        return;
      }
      if (act === 'setup-more') {
        const setup = actionEl.closest('[data-testid="setup"]');
        const preview = setup?.querySelector('[data-testid="setup-prompt"]');
        const full = setup?.querySelector('[data-testid="setup-prompt-full"]');
        if (preview && full) {
          const next = actionEl.getAttribute('aria-expanded') !== 'true';
          actionEl.setAttribute('aria-expanded', String(next));
          preview.style.display = next ? 'none' : 'block';
          full.style.display = next ? 'block' : 'none';
          const textNode = Array.from(actionEl.querySelectorAll('div, span')).find(el => el.children.length === 0 && el.textContent.trim());
          if (textNode) textNode.textContent = next ? 'Show less' : 'Show more';
        }
        return;
      }
    }

    const setupTab = target.closest('[data-setup-tab]');
    if (setupTab) {
      const setup = setupTab.closest('[data-testid="setup"]');
      if (setup) selectSetupTab(setup, setupTab.dataset.setupTab);
      return;
    }

    const agentPill = target.closest('[data-testid="agent-pill"]');
    if (agentPill) {
      const data = await loadSiteData().catch(() => null);
      if (data?.startPrompt) {
        await copyText(data.startPrompt).catch(() => {});
        flashButton(agentPill);
      }
      return;
    }

    const promptCopyBtn = target.closest('[data-testid="agent-prompt-copy"]');
    if (promptCopyBtn) {
      const box = promptCopyBtn.closest('[data-testid="agent-prompt"]');
      const src = box?.querySelector('[data-testid="agent-prompt-text"]')?.textContent ?? '';
      await copyText(src).catch(() => {});
      flashButton(promptCopyBtn, 'Copied');
      return;
    }

    const copyBtn = target.closest('[data-testid="copy"]');
    if (copyBtn) {
      const setup = copyBtn.closest('[data-testid="setup"]');
      let src = '';
      if (setup) {
        const tab = setup.dataset.activeSetupTab || 'prompt';
        if (tab === 'prompt') {
          src = setup.querySelector('[data-testid="setup-prompt-full"]')?.textContent ?? '';
        } else {
          const panel = setup.querySelector(tab === 'cli' ? '[data-testid="setup-cli-panel"]' : '[data-testid="setup-platforms-panel"]');
          src = Array.from(panel?.querySelectorAll('a') ?? []).map(a => {
            const spans = Array.from(a.querySelectorAll('div, span')).filter(el => el.children.length === 0 && el.textContent.trim());
            return spans[0]?.textContent?.trim() ?? '';
          }).filter(Boolean).join('\n');
        }
      } else {
        const frame = copyBtn.closest('[data-testid="code-block"], [data-testid="terminal"]');
        const body = frame?.querySelector('[data-testid="code-body"]');
        const lines = body?.firstElementChild ? Array.from(body.firstElementChild.children) : [];
        src = lines.length ? lines.map(el => el.textContent ?? '').join('\n') : (body?.textContent ?? '');
      }
      await copyText(src).catch(() => {});
      flashButton(copyBtn);
      return;
    }

    const zoomOpen = target.closest('[data-testid="image-zoom"]');
    if (zoomOpen) {
      const dialog = zoomOpen.closest('[data-testid="image"]')?.querySelector('dialog');
      if (dialog instanceof HTMLDialogElement && !dialog.open) dialog.showModal();
      return;
    }

    const zoomClose = target.closest('[data-testid="image-close"]');
    if (zoomClose) {
      const dialog = zoomClose.closest('dialog');
      if (dialog instanceof HTMLDialogElement && dialog.open) dialog.close();
      return;
    }

    if (target instanceof HTMLDialogElement && target.id.startsWith('zoom-')) {
      const box = target.getBoundingClientRect();
      if (e.clientX < box.left || e.clientX > box.right || e.clientY < box.top || e.clientY > box.bottom) {
        target.close();
        return;
      }
    }

    const themeBtn = target.closest('[data-testid^="theme-"]');
    if (themeBtn) {
      const id = themeBtn.dataset.testid?.slice('theme-'.length);
      if (['light', 'dark', 'system'].includes(id)) {
        applyTheme(id);
        return;
      }
    }

    const navToggle = target.closest('[data-testid^="nav-toggle-"], [data-testid^="menu-nav-toggle-"]');
    if (navToggle) {
      const panel = navToggle.nextElementSibling;
      if (panel) {
        const next = navToggle.getAttribute('aria-expanded') !== 'true';
        navToggle.setAttribute('aria-expanded', String(next));
        panel.style.display = next ? 'flex' : 'none';
        const chev = navToggle.querySelector('svg, img');
        if (chev) chev.style.rotate = next ? '90deg' : '270deg';
      }
      return;
    }

    const collapsible = target.closest('[data-testid^="collapsible-"]');
    if (collapsible) {
      const id = collapsible.dataset.testid.slice('collapsible-'.length);
      const next = collapsible.getAttribute('aria-expanded') !== 'true';
      collapsible.setAttribute('aria-expanded', String(next));
      const chev = collapsible.querySelector('svg, img');
      if (chev) chev.style.rotate = next ? '270deg' : '180deg';
      for (const block of document.querySelectorAll(`[data-testid^="grp-${CSS.escape(id)}-"]`)) {
        block.style.display = next ? 'block' : 'none';
      }
      return;
    }

    const tabBtn = target.closest('[data-testid^="tab-"]');
    if (tabBtn && tabBtn.getAttribute('role') === 'tab') {
      const raw = tabBtn.dataset.testid.slice('tab-'.length);
      const lastDash = raw.lastIndexOf('-');
      const group = raw.slice(0, lastDash);
      const index = raw.slice(lastDash + 1);
      const list = tabBtn.closest('[role="tablist"]');
      for (const b of list?.querySelectorAll('[role="tab"]') ?? []) {
        const active = b === tabBtn;
        b.setAttribute('aria-selected', String(active));
        b.style.borderBottomColor = active ? 'var(--color-text-default)' : 'transparent';
        b.style.color = active ? 'var(--color-text-default)' : 'var(--color-text-secondary)';
      }
      for (const block of document.querySelectorAll(`[data-testid^="open-${CSS.escape(group)}|"], [data-testid^="grp-${CSS.escape(group)}|"]`)) {
        const tid = block.dataset.testid ?? '';
        const match = tid === `open-${group}|${index}` || tid.startsWith(`grp-${group}|${index}-`);
        block.style.display = match ? 'block' : 'none';
      }
      return;
    }

    const voteBtn = target.closest('[data-vote]');
    if (voteBtn) {
      const answer = voteBtn.dataset.vote;
      for (const wrap of document.querySelectorAll('[data-testid="helpful"], [data-testid="helpful-end"]')) {
        const feedbackLink = wrap.querySelector('[data-testid^="helpful-feedback"]');
        const href = feedbackLink?.getAttribute('href') ?? '';
        const row = wrap.querySelector('[data-vote]')?.parentElement;
        if (!row) continue;
        const box = document.createElement('div');
        box.style.cssText = 'display:flex;flex-direction:column;gap:4px;padding:4px 0;';
        const thanks = document.createElement('div');
        thanks.style.cssText = 'font-size:var(--text-sm);color:var(--color-text-secondary);';
        thanks.dataset.testid = wrap.dataset.testid === 'helpful-end' ? 'helpful-thanks-end' : 'helpful-thanks';
        thanks.textContent = answer === 'yes' ? 'Thanks for the feedback.' : 'Sorry about that.';
        box.appendChild(thanks);
        if (answer === 'no' && href) {
          const link = document.createElement('a');
          link.href = href;
          link.target = '_blank';
          link.dataset.testid = wrap.dataset.testid === 'helpful-end' ? 'helpful-issue-end' : 'helpful-issue';
          link.style.cssText = 'font-size:var(--text-sm);color:var(--color-text-default);text-decoration:underline;';
          link.textContent = 'Tell us what to improve';
          box.appendChild(link);
        }
        row.replaceWith(box);
      }
    }
  });

  const redirectedBanner = document.querySelector('[data-testid="redirected"]');
  if (redirectedBanner) {
    const from = new URLSearchParams(location.search).get('from') ?? '';
    if (from) {
      loadSiteData().then(data => {
        if (data.redirects[from] === location.pathname) {
          const textEl = redirectedBanner.querySelector('[data-testid="redirected-text"]');
          if (textEl) textEl.textContent = `You were redirected from ${from}.`;
          redirectedBanner.style.display = 'flex';
        }
      }).catch(() => {});
    }
  }

  const notFound = document.querySelector('[data-testid="not-found"]');
  if (notFound) {
    loadSiteData().then(data => {
      if (!data) return;
      const raw = location.pathname;
      const clean = raw.replace(/^\/+/, '/').replace(/\/index\.html$/, '/').replace(/\.(html|md)$/, '').replace(/\/+$/, '') || '/';
      if (data.redirects[clean]) {
        location.replace(`${data.redirects[clean]}?from=${encodeURIComponent(clean)}`);
        return;
      }
      if (clean !== raw && data.pages.some(p => p.path === clean)) {
        location.replace(clean + location.search + location.hash);
        return;
      }
      const msg = notFound.querySelector('[data-testid="not-found-message"]');
      if (msg) msg.textContent = `Nothing lives at ${raw}. The link may be out of date, or the address may have a typo.`;
      const words = s => s.toLowerCase().split(/[^a-z0-9]+/).filter(w => w.length > 2);
      const asked = new Set(words(clean));
      const suggestions = data.pages
        .map(p => ({ p, score: words(`${p.path} ${p.title}`).filter(w => asked.has(w)).length }))
        .filter(x => x.score > 0)
        .sort((a, b) => b.score - a.score)
        .slice(0, 3);
      const container = notFound.querySelector('[data-testid="suggestions"]');
      if (container && suggestions.length) {
        container.style.display = 'flex';
        for (const { p } of suggestions) {
          const a = document.createElement('a');
          a.href = p.path;
          a.textContent = p.title;
          a.style.cssText = 'font-size:var(--text-base);color:var(--color-text-default);text-decoration:underline;';
          container.appendChild(a);
        }
      }
    });
  }

  const tocList = document.getElementById('toc-list');
  const tocBar = document.querySelector('[data-testid="toc-bar"]');
  if (tocList) {
    const links = Array.from(tocList.querySelectorAll('a[href^="#"]'));
    const headings = links.map(a => document.getElementById(a.getAttribute('href').slice(1))).filter(Boolean);
    const setActive = id => {
      for (const a of links) {
        const active = a.getAttribute('href') === `#${id}`;
        a.style.color = active ? 'var(--color-text-default)' : 'var(--color-text-secondary)';
        const label = a.querySelector('div, span');
        if (label) label.style.fontWeight = active ? '500' : '400';
        if (active && tocBar) {
          tocBar.style.top = `${a.offsetTop}px`;
          tocBar.style.height = `${a.offsetHeight}px`;
          tocBar.style.opacity = '1';
        }
      }
    };
    if (headings.length) {
      setActive(headings[0].id);
      const visible = new Set();
      const io = new IntersectionObserver(entries => {
        for (const entry of entries) {
          if (entry.isIntersecting) visible.add(entry.target.id);
          else visible.delete(entry.target.id);
        }
        const first = headings.find(h => visible.has(h.id));
        if (first) setActive(first.id);
      }, { rootMargin: '-10% 0px -70% 0px' });
      for (const h of headings) io.observe(h);
    }
  }

  document.documentElement.dataset.bootMs = String(Math.round(performance.now()));
})();
