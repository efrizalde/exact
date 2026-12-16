```prompt Send push notifications to my Android app through Expo
Make the Exact app in this folder receive Android push notifications that my backend sends through Expo. Use https://github.com/expo/exact/blob/main/docs/recipes/push.md as the source for each step. The Exact checkout has the same page at docs/recipes/push.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. Ask me for each of these that I did not give, before you write code: the Firebase client's `google-services.json`, whose package name matches the Android app id; the id of the Expo project that has the same Firebase project's FCM v1 credentials (https://docs.expo.dev/push-notifications/fcm-credentials/); my backend's origin; and the channel's name, importance and sound.

3. Install the packages: `bun exact.mjs add push` and `bun exact.mjs add notifications`. Put `google-services.json` beside app.json.

4. In app.json, add `extra.eas.projectId` and the channel under `host.android.notificationChannels`. The channel's `name` is a key in the app's string tables: add it to each locale. The sound is a `.wav`, `.ogg` or `.mp3` asset. A changed importance needs a new channel id.

5. Merge the complete app example into the app (`bun exact.mjs docs android expo push example`): subscribe from a press, exchange each live FCM token with Expo, save the Expo token on my backend, and handle a data message by posting on the channel. Grant `net.fetch https://exp.host` and the backend's origin. Await the handler's work so the wake owns it.

6. Put no server key in the app: the FCM credentials stay on Expo. If my backend is in this folder, make it send as the recipe's Bun example does; if not, give me that example. Keep the title and body inside `data`: a top-level `title` or `body` does not raise `push`. A ticket does not prove delivery: check `push/getReceipts` too.

7. Add a test in app.test.contract for what the app shows before a person subscribes.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me what changed, what the tests and checks reported, and what I must still do on a phone. The checks prove no delivery: the phone checklist does (`packages/push/test/checklist.md` in the Exact checkout, "Android through Expo"). Never force-stop the app there.
```
