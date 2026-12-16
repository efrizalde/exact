# Recipe: a fragment shader in WGSL

Run `bun exact.mjs add @exact/shader`. In `app.contract`, import the package and give the
canvas the shader's asset path. A surface reports its first draw and any error through
`exactSurface("shader")`. If the browser rejects a shader while you run `bun exact.mjs web`,
the development page shows the file and the error. Click the message to dismiss it.
With a literal `src`, the build also checks that any WGSL `override` used by the fragment
has a default value.

```text
use ShaderState from "@exact/shader"

component App
  resource fx = exactSurface("shader") as shape ShaderState
  view
    column
      canvas surface=shader(src="assets/gradient.wgsl") width=240 height=160 aria-hidden=true
      if fx.error != ""
        text fx.error role="alert"
```

Write `assets/gradient.wgsl` with one fragment entry. This ports a Shadertoy
`mainImage(out vec4 fragColor, in vec2 fragCoord)` that colours pixels by position and time.

```wgsl
struct Uniforms {
    time: f32,
    resolution: vec2f,
}
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn main(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let fragCoord = vec2f(pixel.x, u.resolution.y - pixel.y);
    let uv = fragCoord / u.resolution;
    return vec4f(uv, 0.5 + 0.5 * cos(u.time), 1.0);
}
```

`u.resolution` is Shadertoy's `iResolution.xy` in device pixels. WGSL's pixel origin is the
top left, so subtracting `pixel.y` from the height gives Shadertoy's bottom-left `fragCoord`.
`u.time` is `iTime` in seconds. Return the colour you would assign to `fragColor`.
To add a parameter, declare a member such as `brightness: f32` in `Uniforms`, then supply
`brightness=0.5` beside `src`. A shader that reads time animates. `maxFps=30` caps its frame
rate, and Reduce Motion holds it still. `playbackRate=2` doubles its speed. A changed rate
keeps the picture in place, where a member multiplied by `u.time` makes it jump. For
texture channels or multiple passes, use the [Rust GPU surface](gpu-module.md).

Where a full-screen picture is soft, such as fog, write `renderScale=0.5` beside `src`: the
shader draws a quarter of the pixels and the host stretches the picture to the canvas, whose
layout does not change. The value is above 0 and at most 1, the default. `u.resolution` and
`devicePixelRatio` are then the smaller picture's, so `pixel.xy / u.resolution` still works.

A shader's canvas is opaque: the alpha it returns is ignored. For a soft or irregular edge
over the page, write `alphaMode="premultiplied"` beside `src` (WebGPU's
[canvas alpha mode](https://www.w3.org/TR/webgpu/#enumdef-gpucanvasalphamode)) and return
colour already multiplied by alpha, as in `vec4f(color * a, a)`, with no channel above `a`.
The canvas then starts each frame transparent, and its `background-color` and the page show
where alpha is below one. Every host that draws shaders composes it. On Android a
premultiplied canvas is drawn into the window, so a full-window shader that can be opaque
should stay opaque.
