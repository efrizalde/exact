```prompt Use the battery, the network and Low Power Mode
Make the Exact app in this folder read the battery, the network and Low Power Mode, and use less when the person or the device asks. Use https://github.com/expo/exact/blob/main/docs/recipes/device.md as the source for each step. The Exact checkout has the same page at docs/recipes/device.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is.

2. If I did not say what the app changes for each fact, propose it (for example, stop an animation in Low Power Mode, or defer an upload under Save Data) and ask me.

3. Install the package: `bun <exact2>/scripts/exact.mjs add device .`. None of the three facts asks permission.

4. In app.contract, read `getBattery()`, `connection()` and `powerState()` as resources, each with a placeholder no answer can be (`level=-1`, `type="unknown"`), so a failed read draws what the app draws without the fact. `powerState()` fails on the web.

5. What the person presses wins over the device: keep the person's choice in a state, and let the device decide only while there is none. In data code, read the same sources as Promises.

6. Add a Linux test to app.test.contract using `prefer extension device.powerState={"lowPowerMode":true}`, then `prefer extension device.powerState=clear`. Settle and check the app's reaction after each step. Add a case where the person already chose and check that their choice still wins.

7. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 8) and report it; do not keep trying.

8. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

9. Tell me which facts the app reads, what it changes for each, and what the tests and verify reported.
```
