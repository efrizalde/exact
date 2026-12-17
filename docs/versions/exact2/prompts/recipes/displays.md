```prompt Read the displays and the pointer position
Make the Exact app in this folder read the displays and where the pointer is, and place its UI by them. Use https://github.com/expo/exact/blob/main/docs/recipes/displays.md as the source for each step. The Exact checkout has the same page at docs/recipes/displays.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. If I did not say what the app does with the displays or the pointer, propose it (for example, a toolbar on the display that holds the pointer) and ask me before you write code. The web cannot ask where the pointer is.

3. Install the package: `bun exact.mjs add @exact/window-management`. In app.ts, add `device.window-management` to the grants.

4. In app.contract, read `getScreenDetails()` and `windowManagementStatus()` as resources, and send `getPointerPosition()` from an action. `getScreenDetails()` is a live source: it answers again when a display or the window's display changes, so do not poll it. Coordinates are CSS pixels whose origin is the primary display's top left.

5. On the web the browser asks the person, and Chrome asks only from a press. While `state` is `prompt`, show a button that refreshes the resource: a read at load fails `NotAllowedError` there.

6. To place UI on the display that holds the pointer, ask once and place it inside that display's `clientRect`, as the recipe's `Overlay` shows. Handle `none` for the pointer's answer and for `clientRect` (no window).

7. In app.test.contract, use `test "…" on web` for the display list, led by `prefer permission.window-management granted`. Expect one 1440 by 900 display at scale 2. Use `test "…" on macos, linux, windows` for the same display and a pointer at its centre, with the window at its top left. Only the web test sets the permission. For other answers, use `prefer extension window-management.getScreenDetails={…}` or `prefer extension window-management.getPointerPosition={…}` in a drive on a host that supports the call, with each answer supplied as a whole value.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me what the app reads and where it places its UI, what the tests, the drive and the checks reported, and how a drive reads the real displays: `--bind window-management` (macOS, Linux and Windows).
```
