```prompt Build my Android app with Expo Build
Set up Expo Build for the Exact app in this folder, so that an Expo Build worker makes its signed Android App Bundle. Use https://github.com/expo/exact/blob/main/docs/recipes/expo-build-android.md as the source for each step. The Exact checkout has the same page at docs/recipes/expo-build-android.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is.

2. The Expo account, the upload keystore, the Play record and the submission are mine. Ask me for the Expo project id and the version. Ask me to create, in the Expo production environment, the secret file variable `EXACT_KEYSTORE` (my upload keystore) and the secret strings `EXACT_KEYSTORE_PASSWORD`, `EXACT_KEY_ALIAS` and `EXACT_KEY_PASSWORD`. Never write one of them into a file in this folder.

3. Follow the native CI preparation (`bun exact.mjs docs native ci preparation`): add `app.config.js` with only Expo's configuration, `eas.json` with the `exact` profile, and `.ci/prepare-native.sh`. Set `android.package` to `host.android.id` (default: `app.id` with hyphens replaced by underscores), and `EXACT_REF` to the full Exact commit the app uses. Run `bun add --dev expo-modules-autolinking` and `bun add --dev --exact eas-cli`.

4. Declare `host.android` in app.json. Create `.eas/build/expo-android.yml` as the recipe writes it. Its `sdkmanager --licenses` line accepts the Android SDK licenses: show me the line and ask me before you keep it.

5. The bundle bakes production update trust. If `deploy.store.android` is `"A"`, put the public verification keys in `deploy.signing.keys` and supply `EXACT_UPDATE_RECEIPT` for an existing stream or `EXACT_UPDATE_GENESIS=1` for a new stream. Ask me which and follow docs/recipes/over-the-air-updates.md. Keep the private publishing key off Expo. The upload keystore in step 2 signs the app bundle. If the store setting is absent or `"0"`, skip the update inputs.

6. Ask me before you start a build: it runs on my Expo account. When I say that the account, the credentials and the build counter are ready, run `bunx eas build --platform android --profile exact --non-interactive` until the build succeeds. The setup check names missing packages and compiler paths. Report any build failure that predates your changes or persists after three rounds of fixes, and record it as in step 7.

7. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

8. Tell me each file you added, what the build reported, and where `app-release.aab` is. The Play record, the upload key and the submission are still mine: an upload, a Play submission and a start on a device have not been run with these steps.
```
