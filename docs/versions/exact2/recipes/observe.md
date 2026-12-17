# Recipe: measure an app with Expo Observe

An Exact app sends [Expo Observe](https://docs.expo.dev/eas/observe/introduction/)
its startup metrics, its own events and errors, and user feedback. Observe is
built into Exact, so `bun exact.mjs add` does not install it.

1. **Turn Observe on** in `app.json`. `projectId` is the app's EAS project ID:

   ```json
   {
     "launch": ["observe"],
     "moduleConfig": { "observe": { "projectId": "your-EAS-project-UUID" } }
   }
   ```

   A development build sends nothing unless `moduleConfig.observe` also has
   `"dispatchInDebug": true`. Observe has no Windows part, so an app that
   targets Windows fails to build with it.

2. **Give each build its version.** Observe groups the data by app version and
   build number. An iOS or Android build sends the `EXACT_VERSION` and
   `EXACT_BUILD_NUMBER` it was built with, as the EAS build recipes set them
   ([iOS](expo-build-ios.md), [Android](expo-build-android.md)). Without them,
   every build reports `0.1.0 (1)`.

3. **Mark what is still loading.** Time to interactive ends at the first frame
   where nothing on screen is loading. It waits for placeholders, streams,
   `after` tasks of 1000 ms or less and images. To make it wait for anything
   else, mark the element: `column aria-busy=(not ready)`.

4. **Send your own events** from actions, with a shape built in the call:

   ```contract
   shape Checkout
     items: number

   component App
     state items = 2
     action checkout
       observe("checkout.completed", Checkout(items=items))
     action rate(up: number)
       observeFeedback("checkout", "", up, 0, 1)
     view
       column padding=16 gap=8
         button press=checkout testId="checkout"
           text "Check out"
         button press=rate(1) testId="rate"
           text "Thumbs up"
   ```

   An event name must not start with `expo.`. A rating is a whole number on its
   scale, with 0 ≤ min < max ≤ 10; the dashboard groups feedback by its id.
   Declare feedback text in the iOS privacy manifest, the App Store privacy
   label and the Google Play Data safety form.

5. **Check the data.** Exact sends 5 seconds after the first queued row, and at
   once when the app is hidden or goes to the background, except on Linux.
   Then run, with step 1's `projectId`:

   ```sh
   npx eas-cli observe:metrics-summary --days 1 --project-id <ID>
   npx eas-cli observe:events --days 1 --project-id <ID>
   npx eas-cli observe:events checkout.completed --days 1 --project-id <ID>
   ```

   The summary shows Android and iOS rows `<version> (<build>)`, and macOS and
   tvOS with `--platform apple`; it has no Linux or web rows. `observe:events`
   counts each event name, and with a name lists its records. Observe drops a
   record that breaks its rules and still answers 200, so only the data shows
   what arrived. Feedback is on the dashboard's Feedback page.

The settings, the metrics, the rules and how the hosts differ are in the
guide's [Expo Observe section](../contract-for-agents.md#expo-observe).
