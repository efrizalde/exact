# Recipe: OAuth sign-in and sign-out

`@exact/oauth` handles PKCE, tokens, refresh and sign-out. Install:
`EXACT_APP_DIR=$PWD bun <exact2>/scripts/exact.mjs add oauth`. Setup and local
issuer tests: `bun exact.mjs docs sign-in providers`.

Web tokens are origin-readable. [Cookie sessions](web-sessions.md) need a server.

```ts
import { oauth } from '@exact/oauth';
// Origins only, no paths.
export const grants = ['net.fetch https://login.example.com', 'net.fetch https://api.example.com',
  'auth.session https://login.example.com', 'auth.callback com.example.app:/oauth',
  'secret.keep example.session'].join('\n');
// Keep issuer path and trailing slash.
const provider = oauth({ issuer: 'https://login.example.com/oauth2/default', clientId: 'abc123',
  scopes: ['openid', 'profile', 'offline_access'], key: 'example.session',
  apis: ['https://api.example.com'] }); // Token goes only here.
const sources: Sources = {
  session: (_a, store) => provider.session(store),
  signIn: (_a, store) => provider.signIn(store),
  signOut: (_a, store) => provider.signOut(store),
  me: async ([signedIn], store) => signedIn
    ? { name: String(((await provider.json(store, 'https://api.example.com/me')) as { name?: string }).name ?? '') }
    : { name: '' },
};
```

```text
use OAuthSession, OAuthResult from "@exact/oauth"

shape Me
  name: string

component Account
  resource session = session() as shape OAuthSession
  resource me = me(session.signedIn) as shape Me else empty(name="")
  mutation signedIn as shape OAuthResult refreshes session, me
  mutation signedOut as shape OAuthResult refreshes session, me
  derive problem = match signedIn { case some(r) => (r.error != "" ? r.error : session.error), case none => session.error }
  action signIn
    send signedIn = signIn()
  action signOut
    send signedOut = signOut()
  action reload
    refresh me
```

- Under COOP, popup closure is unknowable; cancel with `signedIn = none` to
  release sign-in for retry.
- Show data only when `session.signedIn`, and `problem` when non-empty.
  `auth_session` (502) keeps the host's reason (not retryable).
- Let `fetch`/`json` throw `OAuthError` (keeps its value; `failure(x).code`),
  not a sign-in problem.
- `refresh me` rereads; a mutation instead asks the API twice.
- Keep `session` a resource read on the sign-in screen (readies the next press).
- Provider logout: `{ endSession: true }` from a press; register its callback
  (`bun exact.mjs docs oauth endSession`).
- Provider-ended sessions sign out and set `session.error`; network errors,
  429 and 5xx keep the session.

With `openid`, `signIn(store, { nonce })` sends and checks an app nonce.
[Grant and host `/.exact/auth/callback`](../contract-for-agents.md#web-sign-in-callback) before deploy.

For HTTPS, grant `auth.callback https://app.example/auth/return`. Apple needs
`webcredentials` (signed application identifier for devices/macOS;
`SIMULATORX.<bundle id>` for iOS simulators); Android uses Auth Tab or a
verified App Link. See [HTTPS callbacks](../contract-for-agents.md#https-callbacks).
