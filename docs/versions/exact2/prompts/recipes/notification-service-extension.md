```prompt Change a push notification before it appears
Add an Apple notification service extension to the Exact app in this folder, so that Swift code can change a remote notification before it appears. Use https://github.com/expo/exact/blob/main/docs/recipes/notification-service-extension.md as the source for each step. The Exact checkout has the same page at docs/recipes/notification-service-extension.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. If I did not say what the extension changes in the notification, and what my server sends, ask me before you write code. The extension is for iOS and iPadOS only: macOS, tvOS and watchOS builds refuse the folder, so tell me if the app ships one. It has no Exact runtime, so it cannot run Contract or TypeScript: all its work is Swift.

3. Put the Swift in `modules/apple/notification-service/NotificationService.swift`: one `UNNotificationServiceExtension` subclass named `NotificationService`. Other `.swift` files in the folder are helpers. The build refuses a link or any other visible file there, except a top-level `PrivacyInfo.xcprivacy`.

4. Call the handler exactly once. In `serviceExtensionTimeWillExpire()`, cancel the work and return the best content. On expiry, iOS shows the original notification.

5. In app.ts, grant both notification capabilities in `grants`, as the recipe shows: `device.notifications purpose.notifications` and `device.push`. Keep the app's other grants.

6. If the extension uses a required-reason API, declare an approved reason for it in `modules/apple/notification-service/PrivacyInfo.xcprivacy`. Exact supplies none. If you do not know which reason applies, ask me.

7. Run `bun exact.mjs ios` to build the app with the extension, then `bun exact.mjs verify ios` until it passes. Do not pass `--extensions none`, which excludes the folder. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 8) and report it; do not keep trying.

8. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

9. Tell me what the extension changes, what the build and verify reported, and what I must still do by hand. A device build needs a profile for the App ID `<app id>.notifications` with the app's App Group and shared Keychain group. My server must send a visible alert whose `aps` dictionary has `"mutable-content": 1` and an alert title and body. A tap opens only the top-level `navigate`. The checks send no push, so the extension stays untested until I send one to an iPhone.
```
