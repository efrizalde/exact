```prompt Send updates to my app over the air
Make the Exact app in this folder take signed over-the-air updates, and show a banner when one is ready. Use https://github.com/expo/exact/blob/main/docs/recipes/over-the-air-updates.md as the source for each step. The Exact checkout has the same page at docs/recipes/over-the-air-updates.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is.

2. If I did not say, ask me which platforms take updates (iOS, macOS, Android, Linux), where the channel is served (my HTTPS URL, or `"appdrop"`), and when an update applies (`next-launch`, `app-decides` or `immediate`). A new grant or native code needs a new binary, not an update.

3. If app.json names no signing key, make one: `bun <exact2>/scripts/deploy.mjs keygen <name>` (add `--algorithm ed25519` for `"appdrop"`). It writes the private key to `$HOME/.config/exact/keys/<name>.pem` and prints the public half. Never copy the private key into this folder or print it.

4. In app.json, write `deploy` as the recipe shows: `store` with `"A"` for each platform that takes updates, `channels`, `signing` with the key and its public half, and `activate`.

5. In app.contract, read `resource delivery = exactDelivery() as shape Delivery`. While `delivery.staged` is true, show a row with a button whose action calls `deliveryActivate()`. The web has no update store: `staged` stays false there.

6. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

7. Build the release binary. A new stream needs `EXACT_UPDATE_GENESIS=1` (simulator: `EXACT_UPDATE_GENESIS=1 bun exact.mjs ios --release`; phone: docs/recipes/mobile-build.md; Android adds `EXACT_UPDATE_TRUST=production`). A stream that has releases needs `EXACT_UPDATE_RECEIPT`. Ask me before you publish. Then start the stream: `bun exact.mjs push --origin <dir>` (the directory the channel serves). Omit `--origin` for `"appdrop"`.

8. For a later edit, commit it, then run `bun exact.mjs deploy --origin <dir>` and show me what it prints. For `"appdrop"`, omit `--origin`. Use `--dirty` only to publish uncommitted work. Add `--yes` only when I agree.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me the key's name, the `deploy` block, what the tests and checks reported, and what you published. If I chose my own HTTPS URL, I must serve the directory there. Keep the private key out of the repository.
```
