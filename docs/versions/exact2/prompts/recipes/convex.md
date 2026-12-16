```prompt Use Convex as my app's backend
Add a Convex backend with live queries and mutations to the Exact app in this folder. Use https://github.com/expo/exact/blob/main/docs/recipes/convex.md as the source for each step. The Exact checkout has the same page at docs/recipes/convex.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is.

2. If I did not say which data the app keeps in Convex, propose the queries and mutations and ask me before you write code. Ask me for my deployment's socket origin. `npx convex dev` is Convex's own: if it asks you to sign in or to make a project, stop and tell me. Live queries run on the web, macOS, iOS, Android, Linux and Windows: tell me if the app targets another.

3. Install the package: `EXACT_APP_DIR=$PWD bun <exact2>/scripts/exact.mjs add convex`, then `bun add convex`, then `npx convex dev`.

4. Declare `CONVEX_SOCKET_URL` in app.json's `env` and use its `ws://` or `wss://` value for both the `net.websocket` grant and the `convex` client. Set it to the active development deployment's socket origin for interactive runs and to my deployment's socket origin for release builds. A test or check build reads it as any build does: the environment, then `.env.local`, then `.env`, then the default in app.ts. The Convex CLI owns the HTTP setting `CONVEX_URL` in `.env.local`. Follow the recipe for `cx.live()`, `cx.query` with `rev` first, and `cx.mutation` with a reply for a `ConvexFailure`. Shape results in `cx.query`'s fourth argument.

5. In app.contract, write `use ConvexLive from "@exact/convex"` at the top, one `live` resource at the root, and `live.rev` in every query. Show `live.status`. Copy the recipe's `reconnect` and `recovered` tasks and their actions. Write no `refreshes` after a mutation.

6. If the app needs sign-in, read `bun exact.mjs docs convex auth` and tell me what I must set up before you write it. Call `cx.setAuth(jwt)` in a mutation's source, after any `fetch` it awaits.

7. Check for an existing test server or declared fixture before choosing the stand-in setup. Keep that server's port and routes. Adapt the setup in docs/recipes/convex.md and apps/mosaic/README.md to the app's servers. See apps/mosaic/server.ts, the socket origin in Mosaic's app.ts, and the server declaration in its app.json. Add a test in app.test.contract that sends a mutation and expects a query to show what it wrote.

8. Use only the local Convex stand-in throughout automated tests and checks, including their builds and drives. Run each with the stand-in's socket origin in the environment, such as `CONVEX_SOCKET_URL=ws://127.0.0.1:3210 bun exact.mjs test web`: with a cloud origin in `.env.local`, the tests run against that deployment and no stand-in starts. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json. Read the reports, including counted findings. Fix findings in the app. Record (step 9) and report pre-existing findings and any that remain after three rounds of fixes.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me the queries and mutations, what the tests and checks reported, and what I must still do in Convex.
```
