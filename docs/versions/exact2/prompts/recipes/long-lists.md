```prompt Load more rows as a list scrolls
Make a long list or grid in the Exact app in this folder draw only the rows in view, and load the next page when the person nears its end. Use https://github.com/expo/exact/blob/main/docs/recipes/long-lists.md as the source for each step. The Exact checkout has the same page at docs/recipes/long-lists.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. If I did not say which list, how many cards a row holds (one for a list, more for a grid), and which API gives a page and its next cursor, ask me before you write code. Do not invent a URL.

3. In app.ts, keep the loaded items and the next cursor. The resource's source returns the rows and `hasNext`. A second source (`nextPage` in the recipe) appends a page and returns `{ ok: true }`: append the page before `refreshes` reads the resource again. For a grid, return each row with its cards. Name the API's origin in `grants`.

4. In app.contract, draw a `list` with `virtualized=true`, a `height`, an `estimated-item-height`, and `reachend` that names the action that loads more. Give the list one direct keyed `for`, and give its template one root in normal flow.

5. In that action, send the `mutation` only while `hasNext` is true and neither the resource nor the mutation is `pending`. Keep the loading `role="status"` text mounted outside the virtualized list (`text (loading ? "Loading…" : "") role="status"`), never as a row inside the list.

6. Leave `reach-margin` at its default (`"100%"`) unless I ask for an earlier prefetch. To load older rows at the top instead, read the `chat` pattern (docs/patterns/chat/app.contract in the Exact checkout). Do not run `bun exact.mjs pattern chat` in this app without asking me: it writes files.

7. Add a test in app.test.contract that runs `clock data` and expects a card of the first page (`expect tree has`). A first page shorter than two ports loads the next page on first paint: expect the first card of that page too. Answer pages from the network with `answer fetch`, as docs/recipes/tests.md lists it.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me which list changed, the page size and where the pages come from, what the tests and checks reported, and the launch command for each target platform.
```
