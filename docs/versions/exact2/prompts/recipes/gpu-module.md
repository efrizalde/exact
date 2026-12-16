```prompt Draw a canvas in Rust on the GPU
Give the Exact app in this folder a GPU module: a canvas that Rust code draws with wgpu. Use https://github.com/expo/exact/blob/main/docs/recipes/gpu-module.md as the source for each step. The Exact checkout has the same page at docs/recipes/gpu-module.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me. Find the Exact checkout (the folder with scripts/exact.mjs); if you cannot find it, ask me where it is.

2. If I did not say what the canvas draws and which screen holds it, ask me before you write code. If one WGSL fragment shader can draw it, with no texture channels and no multiple passes, use the gpu-shader recipe instead and write no Rust.

3. Create `gpu/Cargo.toml` beside app.json, as the recipe shows. Set `[package] name` to `<prefix>-gpu`, where `<prefix>` is the app's resolved crate prefix: an authored host crate's prefix takes precedence; otherwise `package.json`'s `name` (or the folder name) normalized to a lowercase hyphenated slug, prefixed with `app-` if it starts with a digit, and suffixed with `-app` if `<prefix>-<host>` would collide with an Exact SDK crate (e.g. `"field-log"` -> `field-log-gpu`, `"exact"` -> `exact-app-gpu`). Omit `[lib] name` or set it to `[package] name` with hyphens as underscores (`field_log_gpu`); Exact finds the module's library by that name. If renaming the app's package changes `<prefix>`, rename the GPU crate with it (and `[lib] name` if set) and run `bun exact.mjs lock`, committing any lock file it creates or updates. Use the workspace versions for `exact-gpu` and for all three web dependencies. Add no root `Cargo.toml`: Exact generates the workspace at `.exact/gpu/`.

4. In `gpu/src/lib.rs`, implement `exact_gpu::Surface` for each surface, name each in `REGISTRY`, and end with `exact_gpu::module!(REGISTRY);`. `exact_gpu::wgpu` is wgpu 30: read `gpu/README.md` in the Exact checkout for its use, and `apps/caltrain/gpu` there for a whole module.

5. In app.contract, place the canvas by its surface name with a size and a `testId`, as the recipe's `canvas surface=clear() width=200 height=120 testId="sky"` does. Add a test in app.test.contract that expects the canvas in the tree.

6. For raw events, return `true` from `Surface::wants_input` and read them in `Surface::input`. On macOS, Contract's `pointerdown` runs before the surface receives the press: update a camera in one handler, so each gesture moves it once. For files, native surfaces get paths through `Surface::storage`; on the web, use browser storage APIs.

7. Run `bun exact.mjs web-build` or `bun exact.mjs mac` to build the module. If a dependency needs a crate or version outside Exact's lockfile, run `bun exact.mjs lock`; if it creates or updates `Cargo.gpu.lock` beside app.json, tell me to commit it.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me each surface and what it draws, what the builds, tests and checks reported, whether I must commit `Cargo.gpu.lock`, and the launch command for each target platform.
```
