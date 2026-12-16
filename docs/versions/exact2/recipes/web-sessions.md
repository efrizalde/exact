# Recipe: web sign-in tokens and sessions

Use a **server-set HttpOnly, Secure cookie** (`__Host-`, `HttpOnly; Secure; Path=/`, no `Domain`)
for web sessions. Web secrets are origin-readable; presence locks refuse. HttpOnly prevents browser
JS from reading the token for replay elsewhere; XSS can still send requests and read responses.
SameSite: `Strict`/`Lax` same-site, `None; Secure` cross-site; prefer same-origin (third-party
cookies may be blocked).

Grant `net.fetch https://api.example.com`. The JS target preserves `credentials` (default
`same-origin`; cross-origin auth/API/logout need `'include'`). Browser JS cannot set `Cookie` or
read `Set-Cookie`; native reads `headers.getSetCookie()`. **The wasm target, including workers,
ignores `credentials`: cookie sessions require same-origin endpoints.** `--render js` defers visitor
reads until adoption.

CORS: explicit `Access-Control-Allow-Origin` (not `*`), `Access-Control-Allow-Credentials: true`,
`Vary: Origin`, unauthenticated OPTIONS, methods, CSRF headers
([Fetch](https://fetch.spec.whatwg.org/#cors-protocol-and-credentials)).

Answers: `exactHost()` is `'web'` (workers too) or `'native'` (no jar). Grant `secret.keep session`:

```ts
import type { Store } from './app.contract.d.ts';
function sessionTransport(store: Store) {
  const web = exactHost() === 'web';
  return {
    path: web ? '/session/web' : '/session/native',
    options(init: RequestInit = {}): RequestInit {
      const headers = new Headers(init.headers);
      const token = !web && store.get('session');
      if (token) headers.set('authorization', `Bearer ${token}`);
      return { ...init, headers, credentials: web ? 'include' : 'omit' };
    },
    remember(reply: { token?: string }) {
      if (web) return;
      if (!reply.token) throw new Error('Missing session token');
      store.set('session', reply.token);
    },
    forget() { if (!web) store.forget('session'); },
  };
}
```

One adapter per source; fetch `API + session.path + op` with `session.options(init)`. Validate
before `remember(reply)`; never return tokens to Contract or web, or exchange cookies for tokens
natively.

Serialize refresh across tabs, rotate atomically, revoke predecessors, detect reuse, retry auth
failure once. Logout revokes, expires the cookie at scope, calls `forget()`, clears account data
(failed logout does not revoke).

On sign-in, refresh, logout and writes, check Origin and a session-bound CSRF header (pre-session
at sign-in; in body, in memory, in `init.headers`). SameSite/CORS do not suffice
([CSRF](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html)).

Cookie-only test API (no Origin/CSRF check):

```contract-test
test "persona signs in and writes"
  request POST "/dev/sign-in" {"email": "bob@example.test"} as bob
  request POST "/messages" {"text": "hello"} as bob
```

Servers requiring the CSRF header cannot use these steps; refusing unknown `Authorization` before
cookies breaks them (`as <persona>` still sends `Bearer <persona>`).
