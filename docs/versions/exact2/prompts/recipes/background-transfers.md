```prompt Add a transfer the system finishes
Make the Exact app in this folder hand an upload or a download to the system, which finishes it after the app is suspended or terminated. Use https://github.com/expo/exact/blob/main/docs/recipes/background-transfers.md as the source for each step. The Exact checkout has the same page at docs/recipes/background-transfers.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is.

2. If I did not say which transfer to hand over, propose it and ask me. Background transfers run on iOS, macOS and Android; on the web `available` is false and the app uses `fetch`. If the app runs on none of those native targets, tell me and stop.

3. Install the package: `bun <exact2>/scripts/exact.mjs add background-transfer .`.

4. In app.ts, start the transfer with `backgroundFetch` from data code only, and grant each `url`, `bodyFrom` and `saveTo` (`net.fetch`, `fs.read`, `fs.write`). Put no credential in app.contract. On Android, a start within five seconds of a person's press, key or notification tap while the app is visible uses a user-initiated job on Android 14 and later, foreground work on Android 12 and 13. Neither requires notification permission or an import of `@exact/notifications`. On Android 13 and later, with permission denied, the app appears in Task Manager, outside the notification drawer. Other starts use ordinary WorkManager work.

5. On the root, handle `backgroundfetchsuccess`, `backgroundfetchfail` and `backgroundfetchabort`. Keep what the transfer carried, then call `retireBackgroundFetch`; until then the event comes again at later launches.

6. Add tests in app.test.contract for a transfer that succeeds and one that fails, and on the web for the `fetch` path. `packages/background-transfer/test` in the Exact checkout is a whole example.

7. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 8) and report it; do not keep trying.

8. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

9. Tell me which transfer the system now finishes, the grants you added, and what the tests and verify reported.
```
