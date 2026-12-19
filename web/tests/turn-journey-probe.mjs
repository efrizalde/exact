// Browser-only probes. The served publication is identical in both legs.
function observe(seed, sites) {
  const native = {turn, derived, kept, region, each, patch, scopeUse, scopeKeep, scopeCapture,
    scopeCovered, scopePrune, scopeRetire, shapeSameInputs};
  let active, cataloguePatch;
  const visit = name => { if (active) active.sites[name]++; };
  const count = name => (...args) => {
    visit(name);
    return native[name](...args);
  };
  scopeUse = count('scopeUse');
  scopeKeep = count('scopeKeep');
  scopeCapture = count('scopeCapture');
  scopeCovered = count('scopeCovered');
  scopePrune = count('scopePrune');
  scopeRetire = count('scopeRetire');
  const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
  if (!descriptor?.get) throw Error('The journey probe needs Element.children');
  Object.defineProperty(Element.prototype, 'children', {...descriptor, get() {
    const children = descriptor.get.call(this);
    if (active && cataloguePatch?.parent === this) {
      active.rows += children.length + cataloguePatch.rows.length;
    }
    return children;
  }});

  function countWrites(type, properties, methods) {
    for (const name of properties) {
      let owner = type.prototype;
      while (owner && !Object.hasOwn(owner, name)) owner = Object.getPrototypeOf(owner);
      const original = Object.getOwnPropertyDescriptor(owner ?? {}, name);
      if (!original?.set) throw Error('The journey probe needs a DOM setter for ' + name);
      Object.defineProperty(owner, name, {...original, set(value) {
        if (active) active.writes++;
        return original.set.call(this, value);
      }});
    }
    for (const name of methods) {
      const original = type.prototype[name];
      if (typeof original !== 'function') throw Error('The journey probe needs a DOM method for ' + name);
      type.prototype[name] = function (...args) {
        if (active) active.writes++;
        return original.apply(this, args);
      };
    }
  }
  countWrites(Node, ['textContent'], ['insertBefore']);
  countWrites(CharacterData, ['data'], []);
  countWrites(Element, [], ['setAttribute', 'remove']);
  countWrites(HTMLElement, ['inert', 'tabIndex', 'onclick', 'oninput', 'onbeforeinput'], []);
  countWrites(HTMLInputElement, ['value'], ['setSelectionRange']);

  const {concat, slice} = Array.prototype;
  const catalogue = () => read()[0][1];
  if (!Array.isArray(catalogue())) throw Error('Expected the fixture catalogue row array');
  Array.prototype.concat = function (...values) {
    if (active && this === catalogue()) {
      active.copies += this.length;
      active.generated += values[0].length;
    }
    return concat.apply(this, values);
  };
  Array.prototype.slice = function (...limits) {
    const result = slice.apply(this, limits);
    if (active && this === catalogue()) active.rows += result.length;
    return result;
  };
  shapeSameInputs = (a, b) => {
    if (!active) return native.shapeSameInputs(a, b);
    visit('shapeSameInputs');
    const rows = a === catalogue() || b === catalogue();
    return native.shapeSameInputs(new Proxy(a, {get(target, property) {
      if (typeof property === 'string' && /^\d+$/.test(property)) {
        visit('shapeSameInputs.elements');
        if (rows) active.rows++;
      }
      return Reflect.get(target, property);
    }}), b);
  };

  function visitRow(rows, index) {
    if (active) active.rows++;
    return rows[index];
  }
  each = (rows, key, emit, site) => {
    visit('each');
    if (active) active.iterations += rows.length;
    const item = rows[0];
    if (item?.length !== 2 || typeof item[0] !== 'number' || typeof item[1] !== 'string') {
      return native.each(rows, key, emit, site);
    }
    let index = 0;
    return native.each(rows, (_, ...args) => key(visitRow(rows, index++), ...args), emit, site);
  };
  patch = (parent, rows) => {
    visit('patch');
    const before = cataloguePatch;
    cataloguePatch = parent.getAttribute?.('data-testid') === 'catalogue' ? {parent, rows} : null;
    try { return native.patch(parent, rows); }
    finally { cataloguePatch = before; }
  };

  function recordBinding(id, key, inputs, compute, cache) {
    if (!active || !String(id).startsWith('binding:')) return compute;
    const previous = cache.get(id + '|' + key)?.inputs;
    const equal = (a, b) => Object.is(a, b) || (Array.isArray(a) && Array.isArray(b)
      && a.length === b.length && a.every((value, i) => equal(value, b[i])));
    return (...args) => {
      active.bindings++;
      if (previous && equal(inputs, previous)) active.unchangedBindings++;
      return compute(...args);
    };
  }
  kept = (id, key, inputs, compute, site) => {
    visit('kept');
    const cache = typeof $c === 'undefined' ? bindingCache : $c.bindingCache;
    if (active && seed === 'delivery-scope' &&
        cache.get(id + '|' + key)?.value?.children?.some(row => row.attrs?.['data-testid'] === 'catalogue')) {
      active.seededScopes++;
      inputs = [null, ...inputs];
    }
    return native.kept(id, key, inputs, recordBinding(id, key, inputs, compute, cache), site);
  };
  region = (id, key, visible, version, compute, members, site) => {
    visit('region');
    let inputs;
    const trackVersion = (...args) => inputs = version(...args);
    const trackCompute = (...args) => recordBinding(id, key, inputs, compute, typeof $c === 'undefined' ? regionCache : $c.regionCache)(...args);
    return native.region(id, key, visible, trackVersion, trackCompute, members, site);
  };

  derived = (id, key, inputs, compute) => {
    visit('derived');
    return native.derived(id, key, inputs, () => {
      const run = () => {
        if (active) {
          const identity = id + '|' + key;
          active.deriveSites[identity] = (active.deriveSites[identity] || 0) + 1;
        }
        return compute();
      };
      const result = run();
      if (active && seed === 'derive' && id === 0) run();
      return result;
    });
  };
  turn = (body, ...args) => {
    if (active && seed === 'row') visitRow(catalogue(), 0);
    const run = (...args) => {
      if (!active) return native.turn(...args);
      active.turns++;
      const start = performance.now();
      try { return native.turn(...args); }
      finally { active.turnMs += performance.now() - start; }
    };
    const result = run(body, ...args);
    if (active && seed === 'turn') run(() => {});
    return result;
  };

  globalThis.journeyProbe = {
    begin() {
      active = {rows: 0, iterations: 0, copies: 0, generated: 0, writes: 0, bindings: 0, turns: 0, turnMs: 0, unchangedBindings: 0,
        seededScopes: 0, deriveSites: {}, sites: Object.fromEntries(sites.map(name => [name, 0]))};
    },
    end() {
      const result = active;
      active = null;
      return result;
    },
  };
}

function location(scriptId, line, column, source, offset) {
  const lines = source.slice(0, offset).split('\n');
  return {scriptId, lineNumber: line + lines.length - 1,
    columnNumber: lines.at(-1).length + (lines.length === 1 ? column : 0)};
}

// Use V8's named function range and breakable locations. Authored strings
// cannot select where a probe attaches, and no script text is rewritten.
export async function functionEntries(page, names) {
  const scripts = new Map();
  const listener = message => {
    if (message.sessionId === page.sessionId && message.method === 'Debugger.scriptParsed') {
      scripts.set(message.params.scriptId, message.params);
    }
  };
  page.browser.cdp.listeners.push(listener);
  try {
    await page.call('Debugger.enable');
    await page.call('Profiler.enable');
    await page.call('Profiler.startPreciseCoverage', {callCount: true, detailed: true});
    await page.load();
    const {result} = await page.call('Profiler.takePreciseCoverage');
    return Object.fromEntries(await Promise.all(names.map(async name => {
      const candidates = result.flatMap(script => script.url === (page.scriptURL ?? page.url) ? script.functions
        .filter(fn => fn.functionName === name).map(fn => [script.scriptId, fn.ranges[0]]) : []);
      if (candidates.length !== 1) throw Error('Expected one named ' + name + ' in the published document');
      const [[scriptId, range]] = candidates;
      const {startLine, startColumn} = scripts.get(scriptId);
      const {scriptSource} = await page.call('Debugger.getScriptSource', {scriptId});
      const at = offset => location(scriptId, startLine, startColumn, scriptSource, offset);
      const {locations} = await page.call('Debugger.getPossibleBreakpoints', {
        start: at(range.startOffset), end: at(range.endOffset), restrictToFunction: true,
      });
      if (!locations.length) throw Error('The published ' + name + ' needs a breakable entry');
      return [name, {scriptId, scriptSource, location: locations[0]}];
    })));
  } finally {
    page.browser.cdp.listeners.splice(page.browser.cdp.listeners.indexOf(listener), 1);
  }
}

export async function installProbes(page, seed) {
  const {turn: {scriptId, scriptSource, location}} = await functionEntries(page, ['turn']);
  const args = [seed ?? null, [...scheduleSites, ...invalidationSites]].map(arg => JSON.stringify(arg)).join(',');
  const expression = `(()=>{try{(${observe.toString()})(${args});}catch(error){globalThis.journeyProbeError=String(error);}return false;})()`;
  const {breakpointId} = await page.call('Debugger.setBreakpoint', {location, condition: expression});
  try {
    // The warm-up leaves the empty catalogue and draft unchanged.
    await page.evaluate("document.querySelector('[data-testid=previous]').click()");
    if (!(await page.evaluate('!!globalThis.journeyProbe'))) {
      throw Error('The turn probe did not attach: ' + await page.evaluate('globalThis.journeyProbeError'));
    }
  } finally {
    await page.call('Debugger.removeBreakpoint', {breakpointId});
  }
  return {scriptId, scriptSource};
}

const scheduleSites = ['kept', 'region', 'derived', 'each', 'patch'];
const invalidationSites = ['scopeUse', 'scopeKeep', 'scopeCapture', 'scopeCovered', 'scopePrune', 'scopeRetire',
  'shapeSameInputs', 'shapeSameInputs.elements'];

function coverageFunction(functions, name) {
  const matches = functions.filter(fn => fn.functionName === name);
  if (matches.length > 1) throw Error('Ambiguous journey coverage for ' + name);
  return matches[0];
}

function blockCount(fn, source, statement) {
  const ranges = fn.ranges.filter(range => source.startsWith(statement, range.startOffset));
  if (ranges.length !== 1) throw Error('Expected one coverage block for ' + fn.functionName + ': ' + statement);
  return ranges[0].count;
}

export async function readCounts(page, {scriptId, scriptSource}, scopeBlocks = true) {
  const {result} = await page.call('Profiler.takePreciseCoverage');
  const script = result.find(s => s.scriptId === scriptId);
  if (!script) throw Error('No app script ran for the journey input');
  const {functions} = script;
  const work = await page.evaluate('journeyProbe.end()');
  const {sites} = work;
  if (sites.scopeUse < sites.kept + sites.derived + sites.region) {
    throw Error('A scheduled cache visit was absent from the scope probe');
  }
  // Count scope-entry and child comparisons inside walk as well as its calls.
  // This reads V8 block ranges and does not attach any hooks to block text.
  const walk = coverageFunction(functions, 'walk');
  if (sites.scopeRetire && (!walk || walk.ranges[0].count < sites.scopeRetire)) {
    throw Error('The retirement probe lost a root walk');
  }
  if (walk && scopeBlocks) {
    sites.walk = walk.ranges[0].count;
    for (const [name, statement] of [
      ['oldEntries', 'if(!b?.[field].has(key))'],
      ['newEntries', 'if(!a?.[field].has(key))'],
      ['oldChildren', 'walk(scope,b?.children.get(id))'],
      ['newChildren', 'if(!a?.children.has(id))'],
    ]) {
      sites['walk.' + name] = blockCount(walk, scriptSource, statement);
    }
  }
  const patch = coverageFunction(functions, 'patch');
  // Native DOMStringMap named setters have no prototype method to observe.
  const keys = patch ? blockCount(patch, scriptSource, '{node=document.createElement(row.tag);node.dataset.k=row.key;') : 0;
  const evaluations = Object.values(work.deriveSites);
  const sum = values => values.reduce((a, b) => a + b, 0);
  return {
    scheduling: sum(scheduleSites.map(name => sites[name])),
    invalidation: sum(Object.entries(sites).filter(([name]) => !scheduleSites.includes(name)).map(([, n]) => n)),
    derives: sum(evaluations),
    bindings: work.bindings,
    writes: work.writes + keys,
    rows: work.rows,
    iterations: work.iterations,
    copies: work.copies,
    generated: work.generated,
    turns: work.turns,
    turnMs: work.turnMs,
    seededScopes: work.seededScopes,
    repeatedDerives: sum(evaluations.map(n => n - 1)),
    unchangedBindings: work.unchangedBindings,
    sites,
    deriveSites: work.deriveSites,
  };
}
