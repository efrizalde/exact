function watchWindowFact(name, changed) {
  const listeners = new AbortController();
  const watch = (source, event) =>
    source?.addEventListener(event, changed, { signal: listeners.signal });
  let read;
  if (name === "displayMode") {
    const modes = ["picture-in-picture", "fullscreen", "window-controls-overlay",
      "tabbed", "minimal-ui", "standalone"];
    const queries = modes.map(mode => matchMedia("(display-mode: "+mode+")"));
    for (const query of queries) watch(query, "change");
    read = () => modes[queries.findIndex(q => q.matches)] ??
      (navigator.standalone ? "standalone" : "browser");
  } else {
    const view = globalThis.visualViewport, keyboard = navigator.virtualKeyboard;
    watch(keyboard, "geometrychange");
    watch(view, "resize");
    watch(view, "scroll");
    watch(globalThis, "resize");
    read = () => Math.round(Math.max(0, keyboard?.boundingRect.height ?? 0,
      view?.scale === 1 ? innerHeight - view.height - view.offsetTop : 0));
  }
  return { read, refresh() {}, close() { listeners.abort(); } };
}
