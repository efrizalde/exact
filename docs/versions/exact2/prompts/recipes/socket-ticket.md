```prompt Authenticate my WebSocket with a single-use ticket
Make the Exact app in this folder open its WebSocket with a single-use ticket from an authorized HTTPS request. Use https://github.com/expo/exact/blob/main/docs/recipes/socket-ticket.md as the source for each step. The Exact checkout has the same page at docs/recipes/socket-ticket.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is. The fixture is its docs/recipes/socket-ticket folder.

2. Ask me for my HTTPS ticket endpoint, my WSS socket, and how the app authorizes the ticket request: `provider.fetch`, or another authorized HTTPS fetch. The server is mine. It must require authorization, expire each ticket, and consume it before upgrading: if it does not, tell me.

3. In app.ts, copy the fixture's two sources, `ticket` and `events`, with a grant for the API and a separate `net.websocket` grant. Read the two addresses as the settings `SOCKET_API` and `SOCKET_URL` (`"env"` in app.json, as the fixture's), and set both to my real endpoints.

4. Replace the fixture's `authorizedFetch` with `(store, url, options) => provider.fetch(store, url, options)`, or with the fetch I named. Keep the two sources apart: `ticket` awaits the HTTPS response, keeps the ticket in data code and returns only an attempt number; `events` opens its stream before its first `await`. One source that does both is refused on the web.

5. In app.contract, reconnect through an action that changes the attempt, so each connection requests a new ticket. Never refresh only the socket source.

6. Keep each ticket out of Contract answers and out of logs. Put no access token in a protocol name.

7. Add a test in app.test.contract like the fixture's reconnect test: connect, end the stream, connect again, and expect a new connection. The fixture's `server.mjs` takes only its own `Bearer fixture-only`, so it cannot serve my app: ask me which server a test may open.

8. Set `SOCKET_API` and `SOCKET_URL` for the test run. Use one loopback origin for both, as the recipe's fixture does. If the test endpoints use different loopback origins, read `SOCKET_URL` in an imported module so Exact discovers `SOCKET_API` from app.ts. Leave a loopback server that Exact discovers from its entry and these settings stopped for `test` and `verify`, which start it. If the server is managed outside Exact, start it with the command I gave you or confirm it is running. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me what you wrote, what the tests and checks reported, and what my server must still do: bind each ticket to its user and socket, redeem it atomically, and redact its query from logs.
```
