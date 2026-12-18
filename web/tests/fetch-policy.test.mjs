// Non-transactional (`resource.js`) and transactional (`request-transport.js`)
// fetch policy and streaming 64 MiB body ceiling checks (LLP 1241 / I020 / I026 / I027).
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import vm from 'node:vm';

const root = resolve(import.meta.dir, '../..');
const resourceTemplate = readFileSync(resolve(root, 'web/src/resource.js'), 'utf8');
// Select the same alternative as routes::select_template before evaluating the script.
const reask = /\/\*reask\{\*\/(.*?)\/\*\}else\{\*\/(.*?)\/\*\}reask\*\//gs;
const resourceJs = resourceTemplate.replace(reask, '$1');
const fixedJs = resourceTemplate.replace(reask, '$2');
const requestTransportJs = readFileSync(resolve(root, 'web/src/request-transport.js'), 'utf8');
const routeRequestsRs = readFileSync(resolve(root, 'web/src/route_requests.rs'), 'utf8');

function runResourceCarry({ source = resourceJs, fetchImpl, limitOverride } = {}) {
  const code = limitOverride ? source.replaceAll('67108864', String(limitOverride)) : source;
  const rootNode = { isConnected: true };
  const resources = [{
    gate: () => true,
    decode: v => v,
    request: () => ({ method: 'GET', url: 'https://api.example/items', headers: [], body: '' }),
  }];
  const { promise: settled, resolve: finish } = Promise.withResolvers();
  const context = vm.createContext({
    r: rootNode,
    resources,
    render() { if (!resources[0].pending) finish(); },
    crypto,
    AbortController,
    TextDecoder,
    fetch: fetchImpl,
  });
  vm.runInContext(code, context);
  return { rootNode, resources, settled, refresh: () => context.ask(0, true) };
}

function transport(response, limitOverride) {
  const options = "const options={method:request.method,headers:request.headers,body:request.body||undefined,signal:controller.signal,redirect:'error',credentials:'omit'};if(request.method==='GET')options.cache=forced?'reload':'default';";
  let body = options + 'return fetch(request.url,options)' + requestTransportJs.trim()
    .replaceAll(/\/\*reply\{\*\/[\s\S]*?\/\*\}else\{\*\/([\s\S]*?)\/\*\}reply\*\//g, '$1');
  if (limitOverride != null) body = body.replaceAll('67108864', String(limitOverride));
  const send = new Function('fetch', 'request', 'controller', 'forced', body);
  return send(async () => response, { method: 'GET', url: 'https://api.example/rows', headers: [] }, new AbortController(), false);
}

function streamingResponse(chunks, status = 200) {
  let index = 0, cancelled = false;
  const body = {
    getReader() {
      return {
        async read() {
          if (index >= chunks.length) return { done: true, value: undefined };
          return { done: false, value: chunks[index++] };
        },
        async cancel() { cancelled = true; },
        releaseLock() {},
      };
    },
  };
  return {
    response: {
      status,
      ok: status >= 200 && status < 300,
      body,
      async text() {
        throw new Error('unbounded response.text() must not be called when streaming body exists');
      },
    },
    wasCancelled: () => cancelled,
    chunksRead: () => index,
  };
}

test('resource traces stay bounded without reviving old capabilities', () => {
  const { rootNode: { exact }, refresh } = runResourceCarry({ fetchImpl: () => new Promise(() => {}) });
  const [first] = exact.capabilities;
  const reply = { status: 200, body: '[]' };
  refresh();
  const second = exact.capabilities.at(-1);
  expect(exact.deliver(second, reply)).toBe('Accepted');
  for (let i = 0; i < 200; i++) {
    refresh();
    refresh();
    expect(exact.deliver(exact.capabilities.at(-1), reply)).toBe('Accepted');
  }
  for (const rows of [exact.capabilities, exact.work, exact.deliveries, exact.cancelled]) {
    expect(rows).toHaveLength(64);
  }
  expect(exact.deliver(first, reply)).toBe('Cancelled');
  expect(exact.deliver(second, reply)).toBe('Consumed');
  expect(exact.deliver({ ...second }, reply)).toBe('UnknownCapability');
});

test.each(['gated', 'fixed'])('%s resource.js carry sets redirect:error and credentials:omit and enforces streaming body limit', async mode => {
  expect(fixedJs).not.toBe(resourceJs);
  const calls = [];
  const { response, wasCancelled, chunksRead } = streamingResponse([
    new Uint8Array([91, 49, 44, 50, 44, 51, 93]), // 7 bytes
    new Uint8Array([91, 49, 44, 50, 44, 51, 93]), // 14 bytes -> exceeds 10-byte test limit
    new Uint8Array([91, 49, 44, 50, 44, 51, 93]), // should never be read
  ]);
  const { rootNode, resources, settled } = runResourceCarry({
    source: mode === 'fixed' ? fixedJs : resourceJs,
    limitOverride: 10,
    fetchImpl: async (url, init) => {
      calls.push({ url, init });
      return response;
    },
  });
  await settled;
  expect(calls).toHaveLength(1);
  expect(calls[0].init.redirect).toBe('error');
  expect(calls[0].init.credentials).toBe('omit');
  expect(wasCancelled()).toBe(true);
  expect(chunksRead()).toBe(2);
  expect(resources[0].failed).toBe(true);
  expect(resources[0].failure[0]).toBe('refused');
  expect(rootNode.exact.deliveries[0].kind).toBe('Refused');
});

test('both web readers preserve split UTF-8 and the text-only fallback', async () => {
  const body = '[{"name":"café"}]';
  const bytes = new TextEncoder().encode(body);
  const split = bytes.indexOf(0xc3) + 1;
  const stream = () => streamingResponse([bytes.subarray(0, split), bytes.subarray(split)]).response;
  for (const reply of [stream, () => ({ status: 200, text: async () => body })]) {
    const { resources, settled } = runResourceCarry({ fetchImpl: async () => reply() });
    await settled;
    expect(resources[0].failed).toBe(false);
    expect(resources[0].value).toEqual([{ name: 'café' }]);
    expect(await transport(reply())).toEqual({ status: 200, body, cc: '', vary: '' });
  }
});

// Match the malformed UTF-8 and byte-order mark cases in engine/core-fetch/tests/hostile.rs.
test('resource.js rejects malformed UTF-8 JSON on successful HTTP replies', async () => {
  for (const bytes of [[0x22, 0xff, 0x22], [0x22, 0xc3], [0xef, 0xbb, 0xbf, 91, 93]]) {
    const stream = streamingResponse(bytes.map(b => Uint8Array.of(b)));
    const { resources, settled } = runResourceCarry({ fetchImpl: async () => stream.response });
    await settled;
    expect(resources[0].failure?.[0]).toBe('error');
    expect(resources[0].value).toBeUndefined();
    if (bytes[0] !== 0xef) expect(stream.wasCancelled()).toBe(true);
  }
  const denied = streamingResponse([Uint8Array.of(0xff)], 403);
  const { rootNode, settled } = runResourceCarry({ fetchImpl: async () => denied.response });
  await settled;
  expect(rootNode.exact.deliveries[0].kind).toBe('Response');
});

test('request-transport.js enforces the streaming body ceiling and cancels oversized streams', async () => {
  const stream = streamingResponse([new Uint8Array(6), new Uint8Array(6), new Uint8Array(6)]);
  expect((await transport(stream.response, 10)).kind).toBe('Refused');
  expect(stream.wasCancelled()).toBe(true);
  expect(stream.chunksRead()).toBe(2);
});

test('seeded: removing redirect:error or credentials:omit from resource.js is refused', () => {
  expect(resourceJs).toContain(",redirect:'error',credentials:'omit'");
  const seeded = resourceJs.replace(",redirect:'error',credentials:'omit'", '');
  expect(seeded).not.toBe(resourceJs);
  const calls = [];
  runResourceCarry({
    source: seeded,
    fetchImpl: async (url, init) => {
      calls.push(init);
      return { status: 200, text: async () => '[]' };
    },
  });
  expect(calls[0].redirect).toBeUndefined();
  expect(calls[0].credentials).toBeUndefined();
  expect(routeRequestsRs).toContain("redirect:'error',credentials:'omit'");
});
