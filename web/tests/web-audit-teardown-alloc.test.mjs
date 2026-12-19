import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const root = resolve(import.meta.dir, '../..');
const authJs = readFileSync(resolve(root, 'web/src/auth.js'), 'utf8');
const authRs = readFileSync(resolve(root, 'web/src/auth.rs'), 'utf8');
const motionRuntimeJs = readFileSync(resolve(root, 'web/src/motion-runtime.js'), 'utf8');
const drawingWasmJs = readFileSync(resolve(root, 'web/src/drawing-wasm.js'), 'utf8');
const worldJs = readFileSync(resolve(root, 'web/src/world.js'), 'utf8');

function instantiateAuth({
  withPagehide = true,
  withReader = false,
  signOutFails = false,
} = {}) {
  const listeners = new Map();
  let channelClosed = false;
  const posted = [];
  class MockBroadcastChannel {
    constructor(name) {
      this.name = name;
      this.onmessage = null;
    }
    postMessage(msg) {
      posted.push(msg);
    }
    close() {
      channelClosed = true;
    }
  }
  const resources = withReader
    ? [{ value: { state: 'signed-out', subject: '', error: '' }, gate: () => true, decode: v => v }]
    : [];
  const mutations = [{ value: null, active: [], waiting: [], due: Infinity, next: Infinity, stalled: null }];
  const forced = new Set();
  const r = {};
  let fetchCalled = 0;

  const src = authJs
    .replace("/*account.app*/''", "'dev.exact.test'")
    .replace("/*account.issuer*/''", "'https://issuer.test'")
    .replace("/*account.session*/''", "'/auth/session'")
    .replace('/*account.rows*/[]', withReader ? '[0]' : '[]')
    .replace('/*account.scoped*/[]', '[]')
    .replace('/*account.sign-in*/-1', '0')
    .replace('/*account.sign-out*/-1', '1');

  const env = new Function(
    'r',
    'resources',
    'mutations',
    'forced',
    'turn',
    'land',
    'fetch',
    'BroadcastChannel',
    'addEventListener',
    'crypto',
    `const read=()=>[],restore=()=>{},release=()=>{},navigator={locks:{request:()=>new Promise(()=>{})}};
     ${src}
     return {
       getHold: () => accountHold,
       getChannel: () => accountChannel,
       getPendingLeaves: () => accountPendingLeaves,
       accountHeard,
       accountSeen,
       accountCommit,
       accountFence,
     };`
  )(
    r,
    resources,
    mutations,
    forced,
    fn => {
      fn();
      return 'Accepted';
    },
    () => {},
    async () => {
      fetchCalled++;
      if (signOutFails) throw new Error('offline');
      return { ok: true, json: async () => ({ state: 'signed-out', subject: '', error: '' }) };
    },
    MockBroadcastChannel,
    (type, fn) => {
      if (!listeners.has(type)) listeners.set(type, []);
      listeners.get(type).push(fn);
    },
    { randomUUID: () => 'tab-local-1', subtle: { digest: async () => new ArrayBuffer(32) } }
  );

  return {
    env,
    listeners,
    posted,
    isChannelClosed: () => channelClosed,
    getFetchCalled: () => fetchCalled,
    firePagehide(persisted = false) {
      for (const fn of listeners.get('pagehide') ?? []) fn({ persisted });
    },
  };
}

test('auth.js closes BroadcastChannel and clears pending leave holds on non-persisted pagehide', () => {
  const { env, isChannelClosed, firePagehide } = instantiateAuth({ withReader: true });
  // Simulate another tab broadcasting a sign-out start so accountPendingLeaves is populated.
  env.accountHeard({ tab: 'tab-peer-1', subject: '', sure: false });
  expect(env.getPendingLeaves().size).toBe(1);
  expect(env.getHold()).toBe(true);

  // Persisted pagehide (bfcache) must NOT close the channel permanently.
  firePagehide(true);
  expect(isChannelClosed()).toBe(false);

  // Non-persisted pagehide (teardown) must close accountChannel and clear pending leaves.
  firePagehide(false);
  expect(isChannelClosed()).toBe(true);
  expect(env.getPendingLeaves().size).toBe(0);
});

test('motion-runtime.js refuses zero pointer from m_in(len) before writing WASM linear memory', async () => {
  // Confirm motion-runtime.js checks !p when b.length > 0 instead of writing at offset 0.
  const putBlock = motionRuntimeJs.match(/const put = \(text\) => \{[\s\S]*?\};/);
  expect(putBlock).not.toBeNull();
  const memory = new WebAssembly.Memory({ initial: 1 });
  const sentinel = new Uint8Array(memory.buffer, 0, 8);
  sentinel.set([0xde, 0xad, 0xbe, 0xef, 1, 2, 3, 4]);
  const w = {
    memory,
    m_in: () => 0, // simulated OOM / allocation failure returning NULL
  };
  const fn = new Function('enc', 'w', `${putBlock[0]}\nreturn put;`)(new TextEncoder(), w);
  expect(() => fn('abcd')).toThrow();
  expect(Array.from(new Uint8Array(memory.buffer, 0, 8))).toEqual([0xde, 0xad, 0xbe, 0xef, 1, 2, 3, 4]);
});

test('drawing-wasm.js and world.js guards stay intact', () => {
  // drawing-wasm.js rejects base < 8 (prevents offset 0 write) and unaligned base.
  expect(drawingWasmJs).toContain('base < 8');
  expect(drawingWasmJs).toContain('input.byteLength > memory.byteLength-start');
  // world.js cleans up all mounted views on worldDestroyAll().
  expect(worldJs).toContain('function worldDestroyAll()');
  // auth.rs uses same-origin cookie session (no IndexedDB DPoP CryptoKey store).
  expect(authRs).not.toContain('indexedDB');
});
