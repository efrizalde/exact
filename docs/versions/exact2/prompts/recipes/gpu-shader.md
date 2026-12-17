```prompt Draw a WGSL shader in my app
Add a canvas that a WGSL fragment shader draws to the Exact app in this folder. Use https://github.com/expo/exact/blob/main/docs/recipes/gpu-shader.md as the source for each step. The Exact checkout has the same page at docs/recipes/gpu-shader.md.

1. If this folder is not an Exact app (it has no exact.mjs and app.contract), stop and tell me.

2. If I did not say what the shader draws (or give a Shadertoy shader to port) and which screen holds it, ask me before you write code. If it needs texture channels or multiple passes, stop and tell me: the gpu-module recipe's Rust surface does those.

3. Install the package: `bun exact.mjs add @exact/shader`. Write the shader as a file in `assets/`, with one fragment entry and the recipe's `Uniforms` struct.

4. To port a Shadertoy `mainImage`, follow the recipe's example. `u.resolution` is `iResolution.xy` in device pixels, and `u.time` is `iTime` in seconds. WGSL's pixel origin is the top left: subtract `pixel.y` from the height to get Shadertoy's `fragCoord`. Return the colour that the shader assigns to `fragColor`.

5. In app.contract, import the package and give the canvas the shader's asset path, as the recipe's `canvas surface=shader(src="assets/gradient.wgsl") width=240 height=160 aria-hidden=true` does. To add a parameter, declare a member in `Uniforms` and supply it beside `src` (`brightness=0.5`). Give every WGSL `override` that the fragment uses a default value.

6. Read `exactSurface("shader")` as a resource, and show its `error` with `role="alert"` when it is not empty. A shader that reads time animates, and Reduce Motion holds it still. To cap its frame rate, write `maxFps=30`. If its speed changes while it runs, bind the speed as `playbackRate=` beside `src` and do not multiply `u.time` by a member: that product makes the picture jump. Where a full-screen picture is soft, such as fog, `renderScale=0.5` draws a quarter of the pixels and stretches the picture to the canvas.

7. The canvas is opaque, and the alpha that the shader returns is ignored. Only for a soft or irregular edge over the page, write `alphaMode="premultiplied"` beside `src` and return colour already multiplied by alpha, with no channel above `a`. On Android, keep a full-window shader opaque if it can be.

8. Follow the platform checks in docs/start-here.md (`bun exact.mjs docs platform checks`) for the targets in the app's AGENTS.md and app.json until they pass. Read the reports, including counted findings; a zero exit code alone does not mean clean. Fix the app, not the test. If the browser rejects the shader while `bun exact.mjs web` runs, the development page shows the file and the error. If a finding stays after three rounds of fixes, or the app had it before you changed anything, record it (step 9) and report it; do not keep trying.

9. When a doc was wrong or missing, or a step needed a workaround, read `bun exact.mjs feedback status`. Under `never`, keep no note. Otherwise record it: `bun exact.mjs feedback note "<what happened>"`, which goes to Expo only as that status says. Do not change the policy; tell me how many notes you kept.

10. Tell me the shader's file and its parameters, what the tests and checks reported, and the launch command for each target platform.
```
