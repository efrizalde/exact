# Recipe: a GPU module (a canvas drawn in Rust)

WGSL alone: [fragment shaders](gpu-shader.md). [Device requirements](../reference.md#gpu-device-requirements).

A `canvas surface=name(…)` no data module draws loads `gpu/` beside `app.json` after
first pixel (`exact_gpu::Surface`, `apps/caltrain/gpu`; `exact_gpu::wgpu` is wgpu 30,
`gpu/README.md`).

Set `[package] name` to `<prefix>-gpu` (Exact finds the library by name): `<prefix>` is
an authored host crate prefix, else `package.json` `name` (or folder name) as a lowercase
hyphenated slug, with `app-` before a leading digit and `-app` on an SDK crate collision
(`"@acme/field-log"` -> `acme-field-log-gpu`, `"exact"` -> `exact-app-gpu`). Omit
`[lib] name` or match `[package] name` with hyphens as underscores (`field_log_gpu`). If
renaming the app's package changes `<prefix>`, rename the GPU crate (and `[lib] name` if
set), run `bun exact.mjs lock`, and commit any lock file it writes.

1. Add `gpu/Cargo.toml` (workspace versions: `exact-gpu`, wasm32 deps). Exact generates
   `.exact/gpu/` (LLP 1153.003 D5.1); no root `Cargo.toml`.
2. Add the canvas; run `bun exact.mjs web-build` or `bun exact.mjs mac`.
3. Uses Exact's lockfile; for other crates/versions, run `bun exact.mjs lock` and commit
   `Cargo.gpu.lock` if written.

```toml
[package]
name = "field-log-gpu"
version.workspace = true
edition.workspace = true
license.workspace = true
publish = false
workspace = "../.exact/gpu"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
exact-gpu.workspace = true

[target.'cfg(target_arch = "wasm32")'.dependencies]
wasm-bindgen.workspace = true
wasm-bindgen-futures.workspace = true
web-sys.workspace = true
```

`gpu/src/lib.rs`:

```rust
use exact_gpu::{wgpu, Frame, Registry, Surface, SurfaceError, Value};
struct Clear;
impl Surface for Clear {
    fn bind(&mut self, _: &[Value], _: Option<f64>) -> Result<(), SurfaceError> { Ok(()) }
    fn render(&mut self, _: &Frame, _: &wgpu::Device, _: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, _: wgpu::TextureFormat) -> bool {
        use wgpu::*;
        enc.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view, depth_slice: None, resolve_target: None,
                ops: Operations { load: LoadOp::Clear(Color::BLUE), store: StoreOp::Store },
            })], ..Default::default()
        });
        false
    }
}
pub static REGISTRY: Registry = Registry { surfaces: &[("clear", 0, || Box::new(Clear))], shaders: &[] };
exact_gpu::module!(REGISTRY);
```

```text
canvas surface=clear() width=200 height=120 testId="sky"
```

Register the positional limit; match any `Surface::arguments()` fields (short calls fill
trailing defaults). Return `true` from `wants_input` for `Surface::input`. On macOS,
Contract's `pointerdown` (before the surface), `pointermove`, `pointerup`, `wheel` and
`contextmenu` also run; update a camera in one handler. Native paths:
[`Surface::storage`](../reference.md#gpu-storage); web: browser storage APIs.
