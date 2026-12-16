# Recipe: unit tests for app.ts

Capability packages like `@exact/clipboard` export `./exact.json`; Exact generates their bindings at build time, so a bare `bun test` import fails (`@exact/oauth` and `@exact/convex` export `.ts` directly).

Call `mock.module` before `await import('./app.ts')` so unfaked exports throw, and fake `fetch` to assert what `answer` sends:

```contract
shape Text
  text: string
component App
  resource g = greet("Ada") as shape Text
  mutation p as shape Text
  action doPaste
    send p = paste()
  view
    column
      text g.text
      button press=doPaste
        text "Paste"
      text (match p { case some(v) => v.text, case none => "" })
```

```ts app.ts
import type { Answer, Result, Sources } from './app.contract.d.ts';
import { readText } from '@exact/clipboard';

export const grants = 'net.fetch https://api.test\nclipboard.read';
const sources: Sources = {
  greet: async ([name]): Promise<Result<'greet'>> => {
    const res = await fetch('https://api.test/greet', { method: 'POST', body: JSON.stringify({ name }) });
    return { text: await res.text() };
  },
  paste: async (): Promise<Result<'paste'>> => ({ text: await readText() }),
};
export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
```

```ts app.test.ts
import { afterEach, expect, mock, test } from 'bun:test';
import type { Storage, Store } from './app.contract.d.ts';

let clip: Record<string, (...a: unknown[]) => unknown> = {};
mock.module('@exact/clipboard', () => Object.fromEntries(['readText'].map((n) => [n, (...a: unknown[]) => {
  if (!clip[n]) throw new Error(`@exact/clipboard.${n} has no fake; set clip.${n} to fake it`);
  return clip[n](...a);
}])));
const { answer } = await import('./app.ts');

const realFetch = globalThis.fetch, store = {} as Store, storage = {} as Storage;
afterEach(() => { globalThis.fetch = realFetch; clip = {}; });

test('greet sends the view argument', async () => {
  const sent: unknown[] = [];
  globalThis.fetch = (async (url: unknown, init?: RequestInit) => {
    sent.push([String(url), init?.method, String(init?.body ?? '')]);
    return new Response('Hi Ada');
  }) as typeof fetch;
  expect(await answer('greet', ['Ada'], store, storage)).toEqual({ text: 'Hi Ada' });
  expect(sent).toEqual([['https://api.test/greet', 'POST', '{"name":"Ada"}']]);
});

test('paste uses fake or throws', async () => {
  await expect(answer('paste', [], store, storage)).rejects.toThrow('@exact/clipboard.readText has no fake');
  clip.readText = async () => 'hello';
  expect(await answer('paste', [], store, storage)).toEqual({ text: 'hello' });
});
```

- Static `import` hoists past `mock.module`: use `await import('./app.ts')` or `bun test --preload ./setup.ts`.
- Export own keys on a plain object for each imported name; a bare `Proxy` fails.
- `mock.module` is process-wide: pass `--isolate` across files, `./app.ts?case=${n}` for stateful modules, and `--preload ./.exact/checkout/scripts/test-clock-preload.mjs` for `Date`/`Math.random`.
