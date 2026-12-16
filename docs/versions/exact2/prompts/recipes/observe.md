```prompt Measure this app with Expo Observe
Make the Exact app in this folder send Expo Observe its startup and navigation metrics, and the events I name. Use https://github.com/expo/exact/blob/main/docs/recipes/observe.md as the source for each step. The Exact checkout has the same page at docs/recipes/observe.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. If the app's AGENTS.md or app.json targets Windows, stop and tell me: Observe has no Windows part, so the app stops building with it.

2. If I did not give the app's EAS project ID, ask me for it. If I did not say which events, errors or feedback the app sends, and from which actions, ask me before you write code. Do not invent events.

3. Add `"launch": ["observe"]` and `"moduleConfig": { "observe": { "projectId": "<the ID>" } }` to app.json. Add the optional settings only if I asked for them. Do not run `bun exact.mjs add`: Observe is not a package. If the app builds with EAS, check that each iOS and Android build sets `EXACT_VERSION` and `EXACT_BUILD_NUMBER`, as the EAS build recipes do; without them, every build reports version 0.1.0 (1).

4. If the first screen shows something that is still loading and that time to interactive does not wait for, mark its element with `aria-busy` until it is ready.

5. Call `observe`, `observeAttributes`, `observeError` and `observeFeedback` from the actions I named, with the attributes as a shape constructed in the call. Follow the rules for names, attributes and feedback in the "Expo Observe" section of docs/contract-for-agents.md. If the app collects feedback text, tell me to declare it in the iOS privacy manifest, the App Store privacy label and the Google Play Data safety form.

6. Add a test in app.test.contract for each action that you changed.

7. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 8) and report it; do not keep trying.

8. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

9. Tell me which actions send which events, what the tests and checks reported, and what I must still do: set `dispatchInDebug` to `true` in a development build or use a release build, use the app, send it to the background, then check with `npx eas-cli observe:metrics-summary --days 1` that each Android or iOS target you ran has a row with its version and build number (add `--platform apple` for macOS and tvOS; Linux and the web have no rows there), with `npx eas-cli observe:events --days 1` that each event name has a count, and with `npx eas-cli observe:events <name> --days 1` that its records arrived. Add `--project-id <the ID>` to each command.
```
