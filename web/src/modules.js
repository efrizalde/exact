// Session-scoped native-module host for `exact-static-web` (LLP 1241 D3, P9, P12).
// Supports both package modules (`implementation(ctx)`, `roster[tag].view`) and app-owned
// `modules/web/index.js` ABI-1 modules (`abi === 1`, `roster`, `create`, `setProps`, `destroy`, `later`).
// Loaded only by publications whose plan reaches a native package or app-owned native view; 0 B otherwise.
const NATIVE_EVENT_NAMES = ["press", "change", "hover", "focus", "blur", "key", "submit", "load", "message"];

/*local{*/
// Populate the browser module map with an integrity-checked response before
// importing the exact same URL. No blob, eval, or mutable "latest" path.
export function pinned(url, integrity) {
  return new Promise((resolve, reject) => {
    const link = document.createElement("link");
    link.rel = "modulepreload";
    if (!link.relList.supports("modulepreload")) return reject(new Error("modulepreload unavailable"));
    link.integrity = integrity;
    const asset = new URL(url, document.baseURI);
    if (asset.origin !== location.origin || !/\/exact-pkg\/local\/[a-z0-9-]+\/[a-f0-9]{64}\.mjs$/.test(asset.pathname))
      return reject(new Error("invalid provider URL"));
    link.setAttribute("href", $href(asset.href));
    link.onload = () => { link.remove(); resolve(import(link.href)); };
    link.onerror = () => { link.remove(); reject(new Error("Provider missing or changed: " + url)); };
    document.head.append(link);
  });
}

function mapFields(api, fields, value, encode) {
  return Object.fromEntries(Object.entries(fields).map(([name, type]) =>
    [name, convert(api, type, value?.[name], encode)]));
}

function convert(api, type, v, encode) {
  switch (type?.kind) {
    case "option": return v == null ? null : convert(api, type.inner, v, encode);
    case "named": return mapFields(api, api.types[type.name], v, encode);
    case "list":
      if (!Array.isArray(v) || (type.max_len != null && v.length > type.max_len)) throw Error("invalid list");
      return v.map(item => convert(api, type.item, item, encode));
    case "bool": if (typeof v !== "boolean") throw Error("expected boolean"); break;
    case "string": if (typeof v !== "string") throw Error("expected string"); break;
    case "float": if (!Number.isFinite(v)) throw Error("expected number"); break;
    case "int": if (!Number.isSafeInteger(v)) throw Error("expected integer"); break;
    case "bytes":
      if (!encode) return Uint8Array.from(atob(v), c => c.charCodeAt(0));
      if (!(v instanceof Uint8Array)) throw Error("expected Uint8Array");
      let text = "";
      for (let i = 0; i < v.length; i += 16384) text += String.fromCharCode(...v.subarray(i, i + 16384));
      return btoa(text);
  }
  return v;
}

// An idle push source may release its listener only in return(). Give
// retirement its own way to finish next(), even before the first sample.
async function* liveValues(stream, signal) {
  const source = stream[Symbol.asyncIterator]();
  let finish, completed = false;
  const cancel = () => finish?.({done:true});
  signal.addEventListener("abort", cancel, {once:true});
  try {
    while (!signal.aborted) {
      const stop = new Promise(resolve => { finish = resolve; });
      const next = await Promise.race([source.next(), stop]);
      if (signal.aborted) return;
      if (next.done) { completed = true; return; }
      yield next.value;
    }
  } finally {
    signal.removeEventListener("abort", cancel);
    if (!completed) await source.return?.();
  }
}

// Hold one sample until the next frame. Keep at most one read outstanding
// across the frame and yield to the browser even for an always-ready iterator.
async function* latestValues(stream, clock, signal) {
  const reader = stream[Symbol.asyncIterator]();
  let frame, wake, pending, done = false;
  const cancel = () => {
    if (frame != null) clock.cancelAnimationFrame(frame);
    frame = null;
    wake?.(null);
  };
  signal.addEventListener("abort", cancel, {once:true});
  try {
    while (!signal.aborted) {
      const step = await (pending ?? reader.next());
      if (step.done || signal.aborted) { done = step.done; return; }
      let latest = step.value;
      const tick = new Promise(resolve => {
        wake = resolve;
        frame = clock.requestAnimationFrame(() => { frame = null; resolve(null); });
      });
      for (let reads = 0; reads < 64 && !signal.aborted; reads++) {
        pending = reader.next();
        const next = await Promise.race([pending, tick]);
        if (!next) break;
        pending = null;
        if (next.done) { done = true; break; }
        latest = next.value;
      }
      if (!done) await tick;
      if (!signal.aborted) yield latest;
      if (done) return;
    }
  } finally {
    cancel();
    signal.removeEventListener("abort", cancel);
    if (!done) await reader.return?.();
  }
}

/*}else{*//*}local*/
function viewProps(mod, name, raw) {
  /*local{*/
  const api = mod?.__exact, schema = api?.props[name];
  if (!schema) return raw;
  const props = {};
  for (const [key, field] of Object.entries(schema)) {
    if (!Object.hasOwn(raw, key)) continue;
    const ty = field.kind === "option" ? field.inner : field;
    const value = ["string", "bytes"].includes(ty.kind) ? raw[key] : JSON.parse(raw[key]);
    props[key] = convert(api, field, value, false);
  }
  return props;
  /*}else{*/return raw;/*}local*/
}

export function modules(rows = {}, bound = {}, views = {}, events = {}, options = {}) {
  let mountRoot = null, destroyed = false, callQueue = Promise.resolve(), nonce = 0;
  const instances = new Map(), loading = new Map(), mountedViews = new Map();
  /*local{*/
  const calls = new Set();
  let presenting = false;
  /*}else{*//*}local*/
  const configs = options.configs ?? {}, grants = options.grants ?? "";
  const onEvent = typeof options.onEvent === "function" ? options.onEvent : () => {};

  function defineTag(tag) {
    if (typeof customElements === "object" && typeof HTMLElement === "function" && tag.includes("-") && !customElements.get(tag)) {
      try { customElements.define(tag, class extends HTMLElement {}); } catch {}
    }
  }

  /*files{*/
  const files = new Map();
  function temporaryFile(blob) {
    const path = `app:/tmp/${crypto.randomUUID()}`;
    files.set(path, blob);
    return path;
  }
  function fileContext(extension, api) {
    if (extension === "media") return {temporaryFile};
    /*local{*/
    if (extension.startsWith("local/")) {
      // Preflight checked app:/tmp for each operation this provider declared.
      const access = new Set(api.grants.map(g => g.name));
      function lookup(path, capability) {
        if (!access.has(capability)) throw Object.assign(Error("File access denied"), {code: "EACCES"});
        const file = files.get(path);
        if (!file) throw Object.assign(Error("File not found"), {code: "ENOENT"});
        return file;
      }
      const fs = {
        async readFile(path) {
          return lookup(path, "fs.read").arrayBuffer();
        },
        async rm(path) {
          lookup(path, "fs.write");
          files.delete(path);
        },
      };
      return {storage: {fs}};
    }
    /*}else{*//*}local*/
    return {};
  }

  /*}else{*//*}files*/function contextFor(extension, api) {
    return {
      /*files{*/...fileContext(extension, api),
      /*}else{*//*}files*/config: configs[extension] ?? {},
      grants: api ? grants.split("\n").filter(g => api.grants.some(s => s.name === g.split(/\s+/)[0])).join("\n") : grants,
      foreground: () => typeof document !== "object" || document.visibilityState !== "hidden",
      now: () => (typeof performance === "object" && typeof performance.now === "function" ? performance.now() : Date.now()),
      nowMs: () => Date.now(),
      get root() { return mountRoot; },
      emit: (name, args) => {
        if (destroyed) return;
        const key = `${extension}.${name}`;
        const list = Array.isArray(args) ? args : args === undefined ? [] : [args];
        onEvent(key, list);
        if (typeof events[key] === "function") events[key](...list);
      },
    };
  }

  async function ensure(extension) {
    if (destroyed) return null;
    if (instances.has(extension)) return instances.get(extension);
    if (loading.has(extension)) return loading.get(extension);
    const loader = bound[extension];
    if (typeof loader !== "function") throw new Error(`module-unimplemented: ${extension} has no web implementation`);
    const pending = (async () => {
      let mod;
      for (let attempt = 0; attempt < 3; attempt++) {
        try { mod = await loader(); break; }
        catch (err) {
          if (destroyed || attempt === 2) throw err;
          await new Promise((r) => setTimeout(r, 10 * (attempt + 1)));
        }
      }
      if (destroyed) return null;
      if (mod?.roster && typeof mod.roster === "object") {
        for (const tag of Object.keys(mod.roster)) defineTag(tag);
      }
      const impl = typeof mod?.implementation === "function" ? mod.implementation(contextFor(extension, mod.__exact)) : mod;
      const entry = { mod, impl };
      instances.set(extension, entry);
      return entry;
    })();
    loading.set(extension, pending);
    try { return await pending; } finally { loading.delete(extension); }
  }

  function prime() {
    for (const extension of Object.keys(bound)) {
      if (!extension.startsWith("local/") && !instances.has(extension) && !loading.has(extension)) void ensure(extension).catch(() => {});
    }
  }
  function mounted(root) { mountRoot = root ?? null; prime(); }
  mounted.dataSources = async () => (await ensure("app")).impl;
  mounted.call = (extension, op, args = [], signal, command, sample) => {
    /*local{*/
    if (extension.startsWith("local/")) {
      if (destroyed || signal?.aborted) return Promise.reject(Error("module-cancelled"));
      const lease = new AbortController(), cancel = () => lease.abort();
      calls.add(lease);
      signal?.addEventListener("abort", cancel, {once:true});
      const cancelled = new Promise((_, reject) => {
        lease.signal.addEventListener("abort", () => reject(Error("module-cancelled")), {once:true});
      });
      const result = localCall(extension, op, args[0], lease.signal, command, sample);
      return Promise.race([result, cancelled]).finally(() => {
        signal?.removeEventListener("abort", cancel);
        calls.delete(lease);
      });
    }
    /*}else{*//*}local*/
    const run = callQueue.then(async () => {
      const entry = await ensure(extension);
      if (!entry || destroyed) throw new Error("module-destroyed");
      const fn = entry.impl?.[op];
      if (typeof fn !== "function") throw new Error(`module-operation-missing: ${extension}.${op}`);
      return args.length <= 1 ? fn(args[0]) : fn(...args);
    });
    callQueue = run.catch(() => {});
    return run;
  };
  /*local{*/
  async function localCall(extension, op, options = {}, signal, command, sample) {
    const doc = mountRoot?.ownerDocument;
    const activated = doc && !doc.hidden && doc.defaultView?.navigator?.userActivation?.isActive;
    let target;
    if (command) {
      const matches = [...mountedViews].filter(([node, s]) => node.isConnected &&
        s.tag === command.tag && JSON.parse(s.propsJson)["@exact:id"] === options.target);
      if (matches.length !== 1) throw Error("missing or ambiguous view command target");
      target = [...matches[0], matches[0][1].revision];
    }
    const entry = await ensure(extension);
    if (!entry || destroyed || signal?.aborted) throw Error("module-cancelled");
    if (target) {
      const [node, s, revision] = target;
      if (revision !== s.revision || !s.ready || s.destroyed || mountedViews.get(node) !== s || !node.isConnected ||
          node.closest("[inert],[hidden],[aria-hidden=true]") || !node.getClientRects().length)
        throw Error("view command target retired or hidden");
      const {target: _, ...args} = options;
      const schema = s.mod.__exact.commands?.[s.viewName]?.[command.command];
      if (!schema) throw Error("unknown view command");
      return s.instance.command(command.command, mapFields(s.mod.__exact, schema, args, false));
    }
    const {impl, mod} = entry, api = mod.__exact;
    const fn = impl?.[op], decl = api.ops[op];
    if (Object.hasOwn(api.streams, op)) {
      if (!sample) throw Error("stream needs a resource");
      const [type, delivery] = api.streams[op];
      const stream = liveValues(fn.call(impl, Object.freeze({signal})), signal);
      const values = delivery.kind === "latest-value" ? latestValues(stream, doc.defaultView, signal) : stream;
      let seen = false, last;
      // Ordered sources are backpressured by the synchronous commit.
      for await (const value of values) {
        if (destroyed || signal?.aborted) throw Error("module-cancelled");
        last = convert(api, type, value, true);
        sample(last);
        if (destroyed || signal?.aborted) throw Error("module-cancelled");
        seen = true;
      }
      if (!seen) throw Error("empty stream");
      return last;
    }
    if (Object.hasOwn(api.values, op)) {
      const value = typeof fn === "function" ? await fn.call(impl) : fn;
      return convert(api, api.values[op], value, true);
    }
    if (!decl || typeof fn !== "function") throw Error("missing operation " + op);
    const present = decl[2];
    if (present) {
      if (!activated || doc.hidden || !doc.defaultView?.navigator?.userActivation?.isActive)
        throw Error("user activation required");
      if (presenting) throw Error("presenter busy");
      presenting = true;
    }
    try {
      const context = Object.freeze(present ? {signal, document: doc} : {signal});
      const answer = await fn.call(impl, mapFields(api, decl[0], options, false), context);
      if (destroyed || signal.aborted) throw Error("module-cancelled");
      return convert(api, decl[1], answer, true);
    } finally {
      // The underlying platform call can outlive its recipient. Reserve
      // its slot until the original completion, even after cancellation.
      if (present) presenting = false;
    }
  }
  /*}else{*//*}local*/
  mounted.command = (extension, op, args = []) => {
    void mounted.call(extension, op, args).catch((error) => {
      if (typeof options.onError === "function") options.onError(error);
    });
  };
  mounted.later = (request) => mounted.call("app", "later", [request]);

  function normalizeProps(props) {
    if (typeof props === "string") {
      try { return { json: props, obj: JSON.parse(props) }; }
      catch { return { json: "{}", obj: {} }; }
    }
    const obj = props && typeof props === "object" ? props : {};
    return { json: JSON.stringify(obj), obj };
  }

  const fallbacks = new Map();
  function clearFallback(node) {
    const retry = fallbacks.get(node);
    if (!retry) return;
    retry.onclick = null;
    retry.remove();
    fallbacks.delete(node);
  }
  function failedMount(node, state, error) {
    if (!state || mountedViews.get(node) !== state || state.destroyed || destroyed) return null;
    mounted.unmountView(node);
    options.onError?.(error);
    if (!node.isConnected || !node.ownerDocument) return null;
    const retry = node.ownerDocument.createElement("button");
    retry.textContent = "View unavailable. Retry";
    retry.onclick = () => {
      if (!destroyed && retry.parentNode === node && !mountedViews.has(node)) {
        retry.remove();
        void mounted.mountView(node, state.tag, state.propsJson, state.emit);
      }
    };
    fallbacks.set(node, retry);
    node.replaceChildren(retry);
    return null;
  }

  mounted.mountView = (node, tag, rawProps = {}, emitViewEvent = () => {}) => {
    clearFallback(node);
    const pending = mount(node, tag, rawProps, emitViewEvent);
    const state = mountedViews.get(node);
    return pending.catch(error => failedMount(node, state, error));
  };
  async function mount(node, tag, rawProps, emitViewEvent) {
    if (destroyed) return null;
    const spec = views[tag];
    if (!spec) return null;
    const extension = Array.isArray(spec) ? spec[0] : spec.extension;
    const viewName = Array.isArray(spec) ? (spec[1] ?? tag) : (spec.view ?? tag);
    const { json: propsJson, obj: propsObj } = normalizeProps(rawProps);
    const existing = mountedViews.get(node);
    if (existing && existing.tag === tag) {
      existing.emit = emitViewEvent;
      if (existing.propsJson === propsJson) return existing.instance;
      existing.propsJson = propsJson;
      existing.revision++;
      if (existing.ready) {
        if (existing.abi === 1) existing.mod.setProps(existing.instance, propsJson);
        else existing.instance.setProps?.(viewProps(existing.mod, viewName, propsObj));
      }
      return existing.instance;
    }
    if (existing) mounted.unmountView(node);
    const mine = ++nonce;
    const state = {
      tag,
      viewName,
      revision: 0,
      nonce: mine,
      propsJson,
      emit: emitViewEvent,
      ready: false,
      abi: 0,
      mod: null,
      instance: null,
      destroyed: false,
    };
    mountedViews.set(node, state);
    defineTag(tag);
    const entry = await ensure(extension);
    if (!entry || destroyed || state.destroyed || mountedViews.get(node) !== state) return null;
    const mod = entry.mod;
    const live = () => !destroyed && !state.destroyed && state.nonce === mine && mountedViews.get(node) === state && node.isConnected;
    const dispatchKind = (kind, payload) => {
      if (!live()) return;
      const name = typeof kind === "number" ? NATIVE_EVENT_NAMES[kind] : String(kind);
      if (!name) return;
      const value = payload === undefined ? null : payload;
      const revision = state.revision;
      queueMicrotask(() => {
        if (!live() || revision !== state.revision || node.closest?.("[inert],[hidden],[aria-hidden=true]")) return;
        state.emit(name, value);
      });
    };
    const isAbi1 = mod?.abi === 1 && typeof mod.create === "function" && typeof mod.setProps === "function" && typeof mod.destroy === "function";
    if (isAbi1) {
      if (mod.roster && !Object.hasOwn(mod.roster, tag) && !Object.hasOwn(mod.roster, viewName)) {
        mountedViews.delete(node);
        return null;
      }
      const handle = mod.create(tag, node, state.propsJson, dispatchKind, () => {});
      if (!live()) {
        try { mod.destroy(handle); } catch {}
        return null;
      }
      state.abi = 1;
      state.mod = mod;
      state.instance = handle;
      state.ready = true;
      return handle;
    }
    const ViewCtor = mod?.roster?.[viewName]?.view ?? mod?.roster?.[tag]?.view;
    if (typeof ViewCtor !== "function") {
      if (mod?.__exact) throw Error("missing view provider " + viewName);
      mountedViews.delete(node);
      return null;
    }
    const namedEvents = Object.fromEntries(NATIVE_EVENT_NAMES.map((n, i) => [n, (p) => dispatchKind(i, p)]));
    namedEvents.emit = (name, ...args) => {
      /*local{*/
      if (extension.startsWith("local/")) {
        const type = mod.__exact.events[viewName]?.[name];
        if (!type || args.length !== (type.kind === "unit" ? 0 : 1)) return;
        try {
          dispatchKind("exact:event:" + name, args.map(v => convert(mod.__exact, type, v, true)));
        } catch { /* Invalid provider data never enters a turn. */ }
      }
      else /*}else{*//*}local*/if (NATIVE_EVENT_NAMES.includes(name)) dispatchKind(name, args.length <= 1 ? args[0] : args);
      else dispatchKind(8, JSON.stringify({ "exact:event": String(name), args }));
    };
    const instance = new ViewCtor({
      implementation: entry.impl,
      element: node,
      props: viewProps(mod,viewName,normalizeProps(state.propsJson).obj),
      events: namedEvents,
    });
    if (!live()) {
      try { instance.destroy?.(); } catch {}
      return null;
    }
    state.mod = mod;
    state.instance = instance;
    state.ready = true;
    return instance;
  }

  mounted.unmountView = (node) => {
    clearFallback(node);
    const prev = mountedViews.get(node);
    if (prev) {
      prev.destroyed = true;
      prev.nonce = 0;
      mountedViews.delete(node);
      if (prev.ready) {
        try {
          if (prev.abi === 1) prev.mod.destroy(prev.instance);
          else prev.instance?.destroy?.();
        } catch {}
      }
    }
    if (node?.children) {
      for (const child of node.children) mounted.unmountView(child);
    }
  };
  mounted.destroy = () => {
    if (destroyed) return;
    destroyed = true;
    /*files{*/files.clear();
    /*}else{*//*}files*//*local{*/
    for (const lease of calls) lease.abort();
    calls.clear();
    /*}else{*//*}local*/
    for (const node of [...mountedViews.keys()]) mounted.unmountView(node);
    mountedViews.clear();
    for (const node of fallbacks.keys()) clearFallback(node);
    for (const { impl } of instances.values()) {
      try { impl?.destroy?.(); } catch {}
      try { impl?.dispose?.(); } catch {}
    }
    instances.clear();
    loading.clear();
    mountRoot = null;
  };
  function decode(value, shape) {
    if (shape === null && value == null) return null;
    if (typeof shape === "string" && typeof value === shape && (shape !== "number" || Number.isFinite(value))) return value;
    switch (shape?.[0]) {
      case "enum": if (shape[1].includes(value)) return value; break;
      case "option": return value == null ? null : decode(value, shape[1]);
      case "list":
        if (Array.isArray(value) && (shape[2] == null || value.length <= shape[2])) return value.map(x => decode(x, shape[1]));
        break;
      case "record":
        if (value && typeof value === "object" && !Array.isArray(value)) return shape[1].map(([name,type]) => decode(Object.hasOwn(value,name) ? value[name] : undefined,type));
    }
    throw new Error("invalid module value");
  }
  mounted.decode = (args, shapes) => {
    if (!Array.isArray(args) || args.length !== shapes.length) return null;
    try { return shapes.map((shape,i) => decode(args[i], shape)); }
    catch { return null; }
  };
  mounted.rows = rows;
  mounted.views = views;
  mounted.ready = () => Promise.all([...loading.values()]);
  return mounted;
}
