import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { parseSync, Visitor } from 'rolldown/utils';

function staticRegisterToolCalls(code, filename) {
  const { program, errors } = parseSync(filename, code);
  expect(errors).toEqual([]);
  const contextBindings = new Set();
  const isDocModelContext = node => node?.type === 'MemberExpression' && !node.computed
    && node.object?.type === 'Identifier' && node.object.name === 'document'
    && node.property?.type === 'Identifier' && node.property.name === 'modelContext';
  new Visitor({
    VariableDeclarator(node) {
      if (node.id?.type === 'Identifier' && isDocModelContext(node.init)) contextBindings.add(node.id.name);
    },
  }).visit(program);
  const propName = prop => prop.key?.type === 'Identifier' && !prop.computed ? prop.key.name
    : prop.key?.type === 'Literal' ? String(prop.key.value) : null;
  const staticString = node => node?.type === 'Literal' && typeof node.value === 'string' ? node.value
    : node?.type === 'TemplateLiteral' && node.expressions.length === 0 ? node.quasis[0]?.value?.cooked : null;
  const calls = [];
  new Visitor({
    CallExpression(node) {
      const callee = node.callee;
      if (callee?.type !== 'MemberExpression' || callee.computed || callee.property?.name !== 'registerTool') return;
      const onContext = isDocModelContext(callee.object) || (callee.object?.type === 'Identifier' && contextBindings.has(callee.object.name));
      if (!onContext) return;
      const arg = node.arguments[0];
      if (arg?.type !== 'ObjectExpression') return;
      const fields = Object.fromEntries(arg.properties.filter(p => p.type === 'Property').map(p => [propName(p), p.value]));
      calls.push({
        name: staticString(fields.name),
        title: staticString(fields.title),
        description: staticString(fields.description),
        hasLiteralInputSchema: fields.inputSchema?.type === 'ObjectExpression',
        hasLiteralOutputSchema: fields.outputSchema?.type === 'ObjectExpression',
        hasLiteralAnnotations: fields.annotations?.type === 'ObjectExpression',
        hasExecute: fields.execute?.type === 'ArrowFunctionExpression' || fields.execute?.type === 'FunctionExpression',
      });
    },
  }).visit(program);
  return calls;
}

export function registerWebMcpTests({ dist, withPage, withProduction, visitProduction, visitWithTools, until, named, production }) {
  test('the built site emits static registerTool literals for all six docs tools in a dedicated webmcp chunk', () => {
    const routes = JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8'));
    const webmcpFile = Object.values(routes.files).find(file => /^webmcp-[^/]+\.js$/.test(file));
    const runtimeFile = Object.values(routes.files).find(file => /^runtime-[^/]+\.js$/.test(file));
    expect(webmcpFile).toBeDefined();
    expect(runtimeFile).toBeDefined();
    for (const htmlFile of ['index.html', 'docs/start/index.html']) {
      expect(readFileSync(resolve(dist, htmlFile), 'utf8')).toContain(`./${webmcpFile}`);
    }
    const calls = staticRegisterToolCalls(readFileSync(resolve(dist, webmcpFile), 'utf8'), webmcpFile);
    expect(calls.map(c => c.name)).toEqual([
      'search_docs',
      'get_page_markdown',
      'get_page_info',
      'get_site_overview',
      'list_sections',
      'navigate_page',
    ]);
    for (const call of calls) {
      expect(call.title?.length).toBeGreaterThan(0);
      expect(call.description?.length).toBeGreaterThan(0);
      expect(call.hasLiteralInputSchema).toBe(true);
      expect(call.hasLiteralOutputSchema).toBe(true);
      expect(call.hasLiteralAnnotations).toBe(true);
      expect(call.hasExecute).toBe(true);
    }
    expect(readFileSync(resolve(dist, runtimeFile), 'utf8')).not.toMatch(/registerTool\s*\(/);
  });

  test('analytics posts each WebMCP tool call with its tool, its outcome and the page it started on', () => withPage({}, async page => {
    const seen = await withProduction(page);
    const call = await visitWithTools(page, '/docs/start', visitProduction);
    await call('get_page_markdown', { path: '', section: '' });
    await until(() => named(seen, 'webmcp_tool_call').length === 1);
    await call('navigate_page', { path: '/no-such-page' });
    await until(() => named(seen, 'webmcp_tool_call').length === 2);
    const posted = (tool, outcome) => ({ page_location: `${production}/docs/start`, page_title: expect.any(String), webmcp_tool_name: tool, webmcp_outcome: outcome, webmcp_tool_page: '/docs/start' });
    expect(named(seen, 'webmcp_tool_call')).toEqual([posted('get_page_markdown', 'ok'), posted('navigate_page', 'failed')]);
  }));

  test('a page asks a browser\'s agent from its head to wait until its six tools register, and analytics still reports each call', () => withPage({}, async page => {
    const seen = await withProduction(page);
    await page.addInitScript(() => {
      window.offered = [];
      window.waits = [];
      window.registered = 0;
      Object.defineProperty(Document.prototype, 'modelContext', {
        configurable: true,
        value: {
          registerTool: (tool, { signal }) => {
            window.offered.push(tool);
            signal.addEventListener('abort', () => { window.offered = window.offered.filter(other => other !== tool); });
            return new Promise(done => setTimeout(() => { window.registered++; done(); }, 20));
          },
          waitForToolsUntil: promise => {
            const wait = { readyState: document.readyState, offered: window.offered.length, registered: window.registered, settled: null };
            window.waits.push(wait);
            promise.then(() => { wait.settled = window.registered; });
          },
        },
      });
    });
    await visitProduction(page, '/docs/start');
    const waits = async count => {
      await page.waitForFunction(count => window.waits.length === count && window.waits.every(wait => wait.settled !== null), count);
      return page.evaluate(() => [window.waits, 'webmcpReady' in window.exact]);
    };
    expect(await waits(2)).toEqual([[
      { readyState: 'loading', offered: 0, registered: 0, settled: 6 },
      { readyState: 'complete', offered: 6, registered: 0, settled: 6 },
    ], false]);

    await page.keyboard.press('ControlOrMeta+k');
    await page.getByTestId('search-input').waitFor({ state: 'visible' });
    await page.keyboard.press('Escape');
    expect((await waits(3))[0][2]).toEqual({ readyState: 'complete', offered: 6, registered: 6, settled: 7 });

    const call = (name, input) => page.evaluate(([name, input]) => window.offered.find(tool => tool.name === name).execute(input), [name, input]);
    expect(await call('get_page_markdown', { path: '', section: '' })).toMatchObject({ outcome: 'ok' });
    await until(() => named(seen, 'webmcp_tool_call').length === 1);
    expect(named(seen, 'webmcp_tool_call')).toEqual([{ page_location: `${production}/docs/start`, page_title: expect.any(String),
      webmcp_tool_name: 'get_page_markdown', webmcp_outcome: 'ok', webmcp_tool_page: '/docs/start' }]);
  }));
}
