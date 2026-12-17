```prompt Set orientation, appearance and HTTP access for my phone app
Set the phone manifest of the Exact app in this folder: its orientation, its appearance, HTTP access and public settings, in app.json. Use https://github.com/expo/exact/blob/main/docs/recipes/phone-manifest.md as the source for each step. The Exact checkout has the same page at docs/recipes/phone-manifest.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. If I did not say which of these to set, ask me: the orientation, the appearance (light, dark or platform default), HTTP access, and each public setting with its default value. Ask me before you allow HTTP: an app that reaches only HTTPS hosts omits the key.

3. In app.json, use the `orientation` I chose to lock iPhone and Android. iPad keeps all orientations. Set `userInterfaceStyle` to the appearance I chose for iOS, macOS and the web. Leave either setting unset when I want the platform default. If I want the fixed appearance on Android too, set the same `color-scheme` (`light` or `dark`) on a node in app.contract. It applies to that subtree on every graphical host.

4. To allow HTTP in `fetch`, set `host.ios.appTransportSecurity.allowsArbitraryLoads` to `true`. `allowsArbitraryLoadsInWebContent` allows HTTP only in web views, not in `fetch`. On Android, the cleartext policy of the manifest does not govern `fetch` and images, and web views refuse HTTP.

5. For a public setting, declare its name in `env`. Read it in a top-level `const` in app.ts, or in an app-local module that app.ts imports transitively, with a literal `??` default (`const BUILT = import.meta.env.API_BASE_URL ?? ''`), then derive from it. Declare every name read, and read every name declared, or the bake refuses. Its value comes from the environment, `.env.local`, then `.env` beside app.json. A setting is public on every host: never put a secret there.

6. Write `host.ios` and `host.android` only for the native platforms the app ships. Do not add `UILaunchScreen` or `CADisableMinimumFrameDurationOnPhone`: Exact writes both on iOS.

7. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 8) and report it; do not keep trying.

8. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

9. Tell me each key you set and why, each setting and where its value comes from, what the checks reported, and the launch command for each target platform.
```
