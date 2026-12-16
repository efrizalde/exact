```prompt Build my iOS app with Expo Build
Set up Expo Build for the Exact app in this folder, so that an Expo Build worker makes its signed `.ipa`. Use https://github.com/expo/exact/blob/main/docs/recipes/expo-build-ios.md as the source for each step. The Exact checkout has the same page at docs/recipes/expo-build-ios.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is.

2. Ask me for the Expo project id, the version, my export compliance answer (`true` or `false`), and whether Expo manages my iOS credentials. If it does, use the reference's Expo-managed variant (`bun exact.mjs docs expo-managed ios credentials`) and skip the rest of this step. Otherwise ask me to create, in the Expo production environment, the secret file variables `CI_IOS_P12` (a distribution certificate with its private key) and `EXACT_PROFILE` (its App Store provisioning profile), and the secret string `CI_IOS_P12_PASSWORD`. Never write one of them into a file in this folder.

3. Follow the native CI preparation (`bun exact.mjs docs native ci preparation`): add `app.config.js` with only Expo's configuration, `eas.json` with the `exact` profile, and `.ci/prepare-native.sh`. Set `ios.bundleIdentifier` to `app.id`, `EXACT_REF` to the full Exact commit the app uses, `EXACT_VERSION` in the Expo Build profile, and `EXACT_NON_EXEMPT_ENCRYPTION` to my answer. Run `bun add --dev expo-modules-autolinking` and `bun add --dev --exact eas-cli`.

4. Add `.ci/sign-ios.sh` as the reference writes it for my credentials (`bun exact.mjs docs import an ios signing identity on a ci worker`), and `.eas/build/expo-ios.yml` as the recipe writes it, with the reference's Archive step if Expo manages the credentials. If the app's `.gitignore` keeps directories with `!` lines, add an `.easignore` as the native CI preparation shows. Do not turn on shell tracing around credentials.

5. The app needs `host.ios`, a registered bundle id, and a square icon of at least 1024 px in `icons` or `host.ios.icon`: if one is missing, ask me. With an update store, the build needs `EXACT_UPDATE_RECEIPT`, or `EXACT_UPDATE_GENESIS=1` for a new stream: ask me which.

6. On a Mac, check the packaging first: `bun exact.mjs ios --device --archive .exact/app.ipa --unsigned --json`. Ask me before you start a build on my Expo account. When I say that the credentials and the build counter are ready, run `bunx eas build --platform ios --profile exact --non-interactive` until the build succeeds. Report any build failure that predates your changes or persists after three rounds of fixes, and record it as in step 7.

7. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

8. Tell me each file you added, and what the build and `artifact.json` reported. Store records, capabilities, credentials and submission are still mine.
```
