```prompt Show a 3D model in my app
Add a 3D model viewer to the Exact app in this folder: a glTF model with a camera, picking and labels. Use https://github.com/expo/exact/blob/main/docs/recipes/model-viewer.md as the source for each step. The Exact checkout has the same page at docs/recipes/model-viewer.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is.

2. If I did not give a GLB file, or did not say which parts a person can pick and which views the app offers, ask me before you write code. If I have no file, offer the recipe's `assembly.glb` (`packages/model-viewer/test/fixture/assets/` in the Exact checkout).

3. Install the package: `bun exact.mjs add <exact2>/packages/model-viewer`. Copy the GLB into the app's `assets/`. A URL as `src` is refused: for a downloaded GLB, bind its `app:/data/`, `app:/cache/` or `app:/tmp/` path.

4. In app.contract, import `ModelNode`, `ModelHotspot` and `ModelViewerState` from `@exact/model-viewer`, and place a `canvas` with the `modelViewer` surface as the recipe shows, with a size, `role="group"` and an `aria-label`. Write `cameraControls=true` for orbit and zoom. Handle a pick with `message=`: the action gets a mesh node name, or `""`.

5. Style parts with `nodes`, and label them with `hotspots`: a hotspot matches a direct child of the canvas by `testId`. Give each hotspot button the same picking action as the model. Add view buttons that set `cameraOrbit` and run `postMessage("reset", "modelViewer")`.

6. Read `exactSurface("modelViewer")` as a resource. Show a loading text while `presented` is false, and show its `error`. Controls reserve touches and wheels at mount: leave room beside the canvas to scroll.

7. Add a test in app.test.contract that taps a hotspot button and expects the picked name.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. Also build with `bun exact.mjs web-build` or `EXACT_IDENTITY=- bun exact.mjs mac`, run `bun exact.mjs agent web "clock settle" state` (or `macos`), and confirm that the model is presented with no error. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me the model, its parts, hotspots and views, what the tests and checks reported, and the launch command for each target platform.
```
