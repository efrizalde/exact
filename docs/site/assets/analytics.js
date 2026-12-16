// Posts the docs' analytics events to the site's own worker (worker/analytics.ts), which forwards them to
// GA4. It stores and reads nothing on the device, sets no cookie and loads nothing from another host.
(() => {
  const PRODUCTION_HOST = 'exact.expo.dev';
  const TITLE_WAIT_MS = 1000;

  if (location.hostname !== PRODUCTION_HOST) return;
  if (navigator.globalPrivacyControl === true || navigator.doNotTrack === '1' || window.doNotTrack === '1') return;

  // GA4 groups events by session; this one lasts as long as the page is open and is kept in memory only.
  const session = 1 + Math.floor(Math.random() * 0x7fffffff);
  const send = (name, params = {}) => navigator.sendBeacon('/_event', JSON.stringify({
    name, session, params: { page_location: location.href, page_title: document.title, ...params },
  }));

  send('page_view', { page_referrer: document.referrer });

  let currentPage = location.pathname + location.search;
  let finishPageView = () => {};

  function reportPageView() {
    const page = location.pathname + location.search;
    if (page === currentPage) return;
    currentPage = page;
    finishPageView();
    const pageLocation = location.href;
    const titleBefore = document.title;
    let finished = false;
    const finish = () => {
      if (finished) return;
      finished = true;
      clearTimeout(timeout);
      titleChanges.disconnect();
      send('page_view', { page_location: pageLocation });
    };
    const titleChanges = new MutationObserver(() => {
      if (document.title !== titleBefore) finish();
    });
    titleChanges.observe(document.head, { childList: true, subtree: true, characterData: true });
    const timeout = setTimeout(finish, TITLE_WAIT_MS);
    finishPageView = finish;
  }

  for (const method of ['pushState', 'replaceState']) {
    const original = history[method];
    history[method] = function (...args) {
      const result = original.apply(this, args);
      reportPageView();
      return result;
    };
  }
  addEventListener('popstate', reportPageView);

  const modelContext = document.modelContext;
  const registerTool = modelContext?.registerTool;
  if (registerTool) {
    modelContext.registerTool = (tool, ...options) => registerTool.call(modelContext, {
      ...tool,
      execute: (...args) => {
        const page = location.pathname;
        return tool.execute(...args).then(result => {
          send('webmcp_tool_call', { webmcp_tool_name: tool.name, webmcp_outcome: result?.outcome, webmcp_tool_page: page });
          return result;
        });
      },
    }, ...options);
  }

  const isHome = () => location.pathname === '/docs';
  const linkText = control => control.getAttribute('aria-label') ?? control.innerText.trim().split('\n')[0];
  const homeSection = control =>
    control.closest('[data-home-section]')?.dataset.homeSection ?? control.closest('header, main, footer')?.localName ?? 'sidebar';

  document.addEventListener('click', event => {
    const control = event.target instanceof Element ? event.target.closest('a[href], button') : null;
    if (!control) return;
    const vote = /^helpful-(yes|no)/.exec(control.dataset.testid ?? '')?.[1];
    if (vote) {
      send(vote === 'yes' ? 'page_vote_up' : 'page_vote_down', { event_category: 'Page vote', value: location.pathname });
      return;
    }
    if (!isHome()) return;
    const params = { section: homeSection(control), link_text: linkText(control) };
    send('home_click', control instanceof HTMLAnchorElement ? { ...params, link_url: control.href } : params);
  }, true);

  const viewed = new Set();
  let viewedPath = location.pathname;
  const sectionViews = new IntersectionObserver(entries => {
    for (const entry of entries) {
      const section = entry.target.dataset.homeSection;
      if (!entry.isIntersecting || !section || !isHome()) continue;
      sectionViews.unobserve(entry.target);
      if (viewed.has(section)) continue;
      viewed.add(section);
      send('home_section_view', { section });
    }
  }, { rootMargin: '-25% 0px' });

  function watchSections() {
    if (location.pathname !== viewedPath) {
      viewedPath = location.pathname;
      viewed.clear();
    }
    if (!isHome()) return;
    for (const section of document.querySelectorAll('[data-home-section]')) sectionViews.observe(section);
  }

  new MutationObserver(watchSections).observe(document.documentElement, { childList: true, subtree: true });
  watchSections();
})();
