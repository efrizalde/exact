# Recipe: a Convex backend (live queries, mutations)

`@exact/convex` updates live queries in one commit on one socket. Install
`EXACT_APP_DIR=$PWD bun <exact2>/scripts/exact.mjs add convex`, `bun add convex`,
`npx convex dev`. More: `bun exact.mjs docs convex live queries`.

```ts
import { convex, ConvexFailure } from '@exact/convex';
import { getFunctionName } from 'convex/server';
import { convexToJson, jsonToConvex } from 'convex/values';
import { api } from './convex/_generated/api';

// Same socket origin.
const CONVEX = 'wss://happy-otter-123.convex.cloud';
export const grants = `net.websocket ${CONVEX}`;

const cx = convex(CONVEX, { getFunctionName, convexToJson, jsonToConvex });
const sources: Sources = {
  live: () => cx.live(),
  messages: ([channel, rev]) => cx.query(rev, api.messages.list, { channel }),
  send: ([channel, body]) => cx.mutation(api.messages.send, { channel, body }).then(
    () => ({ ok: true, error: '' }),
    (e) => ({ ok: false, error: e instanceof ConvexFailure ? e.message : 'Try again.' })),
};
```

```text
use ConvexLive from "@exact/convex"

component Chat
  resource live = live() as shape ConvexLive else empty(status="connecting")
  resource messages = messages(channel, live.rev) as shape Message[] else empty()
  mutation sent as shape Reply then afterSend
  state waited = 0
  state wait = 1
  task reconnect when live.status == "closed"
    every(1000, retry)
  task recovered when live.status == "ready" and wait > 1
    after(1000, calm)
  action retry
    if waited + 1 >= wait
      waited = 0
      wait = min(wait * 2, 16)
      refresh live
    else
      waited = waited + 1
  action calm
    wait = 1
    waited = 0
```

- **One root `live` resource:** the socket. A stream's answer is not kept
  without `keep`, so a relaunch starts at `connecting`. Show `live.status`:
  `connecting`, `open`, `ready`, `closed` (`retry` refreshes) or `failed`.
- **Pass `live.rev` first** in `cx.query`; changes bump `rev` so queries
  re-answer at once.
- **No `refreshes` after writes:** replies arrive once queries show what was
  written.
- **Shape in `cx.query`'s 4th arg:** `(b) => ({ tiles: b.cells.map(…) })`; an
  `async` wrapper adds pending frames.
- **`cx.setAuth(jwt)`** in a mutation's source, after any `fetch` it awaits:
  a source that does both before its first `await` is refused.
- **Real-deployment drives** need a fresh `--seed` per launch, or Convex answers
  writes without running them.

Tests: see `apps/mosaic/server.ts` (`test`/`verify` start it only for loopback
origins).

## Convex Auth v2

Call `startSignInWithGoogle` with `cx.mutation`, open its `redirect` with
`openAuthSession`, and send the callback code to the completion mutation
(`bun exact.mjs docs convex auth`: `redirectTo` state, `convexAuthCode`,
resume, renew, sign-out). Native
[HTTPS callbacks](../contract-for-agents.md#https-callbacks): list the signed
application identifier for devices/macOS and `SIMULATORX.<bundle id>` for iOS
simulators in `apple-app-site-association`.
