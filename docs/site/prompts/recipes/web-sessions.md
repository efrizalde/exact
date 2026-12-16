```prompt Keep my web sign-in in an HttpOnly cookie
Make the Exact app in this folder keep its web session in a server-set HttpOnly cookie, and its native session in a kept secret. Use https://github.com/expo/exact/blob/main/docs/recipes/web-sessions.md as the source for each step. The Exact checkout has the same page at docs/recipes/web-sessions.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. Ask me for my API's origin, and whether the site and the API are the same origin, the same site or cross-site: the answer decides SameSite and `credentials`. If the server's code is not in this folder, write no server code: list for me what steps 5 to 7 need from the server. If the app builds the wasm target, tell me: it ignores `credentials`, so cookie sessions require same-origin endpoints.

3. In app.ts, grant `net.fetch` for my API's origin and `secret.keep session`. Write `sessionTransport` as the recipe shows: where `exactHost()` returns `'web'`, it sends `credentials: 'include'` and keeps no token; where it returns `'native'`, it sends the kept token as a Bearer header.

4. Create the adapter in each source. Share sign-in, refresh and logout: fetch `API + session.path + operation` with `session.options(init)`. Validate a reply before `session.remember(reply)`. Return no token to Contract or in a web reply.

5. On the server, name the cookie with `__Host-` and set `HttpOnly; Secure; Path=/`, with no `Domain`. For a cross-origin API, answer with an explicit `Access-Control-Allow-Origin`, never `*`, with `Access-Control-Allow-Credentials: true`, and with `Vary: Origin` when origins vary. A native endpoint never exchanges a cookie for a token.

6. For sign-in, refresh, logout and each write, check Origin and require a session-bound CSRF header: return it in the body, keep it in memory, and pass it in `init.headers`. Coordinate refresh across tabs so concurrent auth rejections share one refresh. On the server, rotate the token atomically, revoke its predecessor and detect reuse. Retry each rejected request once after refresh.

7. Make logout revoke the session, expire the cookie, call `session.forget()` and clear the account's data. A failed logout is not revocation.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me what you changed, what the tests and checks reported, and what I must still do on the server.
```
