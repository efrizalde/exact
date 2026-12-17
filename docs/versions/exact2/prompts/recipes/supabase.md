```prompt Use Supabase as my app's backend
Add a Supabase backend (Auth, tables, Storage, Functions) to the Exact app in this folder. Use https://github.com/expo/exact/blob/main/docs/recipes/supabase.md as the source for each step. The Exact checkout has the same page at docs/recipes/supabase.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. If I did not say which tables, buckets and functions the app uses, ask me before you write code. Ask me for my project's URL and publishable key: they are settings, and neither is a secret. Put no secret key in the app. The project setup is mine: read `bun exact.mjs docs supabase accounts` and tell me what the project needs.

3. Install the clients: `bun add @supabase/postgrest-js @supabase/storage-js @supabase/functions-js`. Do not add `supabase-js` or `auth-js`, and do not use Realtime: they do not run here (`bun exact.mjs docs supabase limits`).

4. Write `supabase.ts` beside app.ts: copy it whole from `bun exact.mjs docs supabase session` and the section after it. As that section says, declare `"env": ["SUPABASE_URL", "SUPABASE_KEY"]` in app.json, and put their values in `.env.local`.

5. In app.ts, write the grants, `net.fetch ${PROJECT}` and `secret.keep ${SESSION}`, and the sources as the recipe shows. In a read, throw a client's `error`, so the resource keeps what it showed. In a write, return the error in the reply.

6. In app.contract, pass time as an argument (`time.epochAtZero + performanceNow()`). Sign in from a mutation, never from a resource. Each read takes `session.expiresAt` after `with`, and each write takes `session.userId`. Keep the recipe's `renew` task: its minute tick refreshes the session while the app is open.

7. For sign-out, Sign in with Apple, the web's tokens or a file over 4 MiB, follow `bun exact.mjs docs supabase accounts` and the section after it. Tell me before you add Sign in with Apple: it needs settings in my project.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. The recipe was tested against a loopback stand-in, not a live project: ask me before a test or a check writes to my project. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me the tables and sources, what the tests and checks reported, what you did not try against my live project, and what I must still do in my project.
```
