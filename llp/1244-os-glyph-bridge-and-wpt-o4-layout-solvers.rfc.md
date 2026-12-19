# LLP 1244: OS-Font GPU Painter Glyph Bridge (`exact-game-os-text`) and WPT CSS Layout `O4` Solver Expansion

**Type:** RFC
**Status:** Implemented, 2026-12-09
**Systems:** `game/os-text/`, `game/host/src/text.rs`, `game/hosted/src/lib.rs`, `game/android/src/product.rs`, `android/shell/`, `android/hybrid/`, `android/tool/`, `apple/tool/src/build/world.rs`, `game/fixtures/vector-swarm/`, `apps/vector-swarm/`, `layout/api/`, `layout/block/`, `layout/flex/`, `layout/grid/`, `layout/corpus/`, `layout/parity/`, `layout/wpt/`, `engine/core-layout/tests/`, `rules/DEFERRED.md`, `pieces.toml`, `llp/0000-exact3.explainer.md`
**Governs:** `game/os-text/`, `android/shell/java/dev/exact/shell/ExactWorldGlyphs.java`, `layout/block/src/logical.rs`, `layout/grid/src/oof.rs`, `layout/wpt/tests/replaced.rs`, `layout/wpt/tests/mutations.rs`, `layout/wpt/tests/runner.rs`, `layout/wpt/tests/model_names.rs`
**Related:** LLP 0000, LLP 1177.010, LLP 1186, LLP 1186.000, LLP 1207, LLP 1221.000, LLP 1236, LLP 1236.001, LLP 1239

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1244/os-glyph-bridge` | `exact-game-os-text` shapes and rasterizes real OS typography (`Alpha8`) and color emoji (`Rgba8` premultiplied) into `exact-gpu-painter`'s dual glyph atlases via session-scoped CoreText/CoreGraphics FFI on Apple, API 31+ `TextRunShaper` + `Canvas.drawGlyphs` (`ExactWorldGlyphs`) over JNI on Android, and deterministic fallback on headless Linux — with zero root workspace dependencies, zero process-wide mutable state (`P12`), bounded 512-entry memo caching, fail-closed `"EXSL"`/`"EXOG"` wire decoding, and `0 B` in `apps/hello` and non-text worlds (`P9`) (D1). | `cargo test --manifest-path game/Cargo.toml -p exact-game-os-text` | holds |
| `1244/wpt-o4-layout-solvers` | Production solvers (`layout/{api,block,flex,grid}`) natively implement vertical writing modes (`vertical-rl`, `vertical-lr`), orthogonal block/flex/grid items, non-flex intrinsic keywords (`min-content`, `max-content`, `fit-content`, `stretch`), `LastBaseline` alignment, clearing `<br>`, `display: flow-root`, multi-occurrence/unknown named grid lines, `fit-content()` grid tracks, and abspos self-alignment, expanding honest held-out WPT coverage from `49 / 1,056` to `345 / 1,056` (`4,187` elements, `11,381` assertions) with `0` differs and `345 / 345` pinned `HeadlessChrome/156.0.8078.4` reading-replay passes while holding all `7,703` `exact-layout-parity` cases green (D2). | `cargo test --release -p exact-layout-wpt` | holds |

## Summary

Following `LLP 1236` and `LLP 1239`, two owner-waived follow-ups close the remaining OS glyph rendering and CSS layout parity gaps:

1. **D1 (`exact-game-os-text` + `apps/vector-swarm`):** Replaces Vector Swarm's hardcoded 5×7 bitmap glyph table with a session-scoped OS text shaping & glyph rasterization bridge for `exact-gpu-painter` Slice 2 — using CoreText/CoreGraphics (`CTLine` + `CGBitmapContext` + `CTFontDrawGlyphs`) on macOS/iOS and API 31+ `TextRunShaper` + `Canvas.drawGlyphs` (`ExactWorldGlyphs.java`) over JNI on Android — while keeping `gpu/` a pure leaf workspace, keeping `game/` independent of root crates (`LLP 1221.000 D1`), and adding `0 B` to `apps/hello`.
2. **D2 (`layout/{api,block,flex,grid,wpt}` `O4` solver expansion):** Closes the high-ROI `O4` layout gaps recorded in `LLP 1236` honestly in the production solvers (no converter hacks) and expands `layout/wpt` coverage from `49 / 1,056` to **`345 / 1,056` (`7.04×` baseline)** at **`0` differs** against pinned `HeadlessChrome/156.0.8078.4`.

## Decisions (D1–D2)

### D1. Session-scoped OS `GlyphRasterizer` bridge (`exact-game-os-text`)

- Add zero-dependency `OsTextBridge` trait to `exact-game-host` (`game/host/src/text.rs`), forwarded through `HostedWorld::set_os_text_bridge` → `FrameOverlay::set_os_text_bridge`, and wired from `android/shell` (`Boot.os_text`) in `game/android/src/product.rs`.
- Add `game/os-text` (`exact-game-os-text`), depending only on `exact-game-host` and `exact-gpu-painter` (zero root deps, zero external crates).
  - **Apple (`apple_ffi.rs`):** Direct CoreFoundation/CoreText/CoreGraphics C FFI with RAII `OwnedCf` guards, session-local PostScript font interning, `kCTFontTraitColorGlyphs` detection (`AppleColorEmoji` → premultiplied `Rgba8`, outline glyphs → `DeviceGray` `Alpha8`), and `-framework CoreText -framework CoreGraphics -framework CoreFoundation` linked strictly for world builds in `apple/tool/src/build/world.rs`.
  - **Web:** The browser writes each shaped line or bitmap into an exclusive caller-owned buffer. The bridge reuses a session buffer for serial calls and allocates a temporary buffer when calls overlap. Both paths retry at most once, up to 256 KiB per packet.
  - The game unsafe inventory names the individual CoreText, CoreGraphics and WebAssembly bridge functions that cross the host boundary. Vector Swarm's custom WebAssembly session exports are listed individually.
  - **Android (`ExactWorldGlyphs.java`, `world_surface.rs`):** Session-owned instance on `ExactWorldSurface` compiled strictly when `world_game` is set (`P9` verified in `android/tool/src/hybrid_verify.rs`), using `TextRunShaper.shapeTextRun`, `Font.getGlyphBounds` (with scratch-box + transparent-border trim fallback for color emoji), and `Canvas.drawGlyphs` into `ARGB_8888` bitmaps packed as fail-closed `"EXSL"` / `"EXOG"` buffers (`decode.rs`).
  - **Linux game trial.** Enable `system-text` only for the GTK build.
    Shape a line in visual order with Pango at absolute pixel sizes.
    Rasterize each new glyph with the resolved font and Cairo. Use
    grey antialiasing so subpixel fringes cannot turn a mask into
    coloured ink. Retain at most 64 faces, 512 glyphs and 2 MiB of
    bitmap packets per window. Keep the fallback face indices
    separate so a line refused at capacity can still draw. A test
    reassembles the packets and compares the pixels with Pango.
  - **Fallback (`fallback.rs`):** Deterministic 5×7 ASCII + procedural `Rgba8` emoji badges (`⚡`, `🔥`, `🛡️`, `★`) for headless Linux / offline shader baking, retiring duplicated `game/fixtures/vector-swarm/src/glyphs.rs`.
- Memoize rasterized glyphs in a bounded 512-entry per-session cache on `OsGlyphEngine` (`P12`) so warm frames perform zero CoreGraphics / zero JNI calls.
- Wire `OsGlyphEngine` into `game/fixtures/vector-swarm`, rendering live OS system typography + real OS color emoji (`⚡`, `🛡️`, `🔥`) inside the GPU Gaussian blurred HUD banner and publishing `glyphBackend` (`"CoreText"` / `"AndroidCanvas"` / `"Fallback"`) in the HUD telemetry record.

### D2. Honest WPT CSS Layout `O4` solver expansion (`49 → 345 / 1,056`, `0` differs)

- **Replaced elements (`layout/wpt/tests/replaced.rs`, `layout/api/src/leaf.rs`, `layout/grid/src/geometry.rs`):** Wire `<canvas>`, `<img>` (pure-Rust PNG/GIF/SVG dimension parsing from verified `Files`), and inline `<svg>` onto production `LeafSizing::Replaced`.
- Replaced elements suppress `::before` children even when a selector also matches ordinary boxes ([CSS Pseudo 4 §4.1](https://drafts.csswg.org/css-pseudo-4/#generated-content)). Preserve the generated rule in the browser reading and keep the measured leaf childless.
- Two positive absolute SVG dimensions supply the natural ratio before the `viewBox` ([SVG 2 §8.12](https://www.w3.org/TR/SVG2/coords.html#IntrinsicSizing)). A `viewBox` alone supplies a ratio. Seven sizing files check 120 assertions across inline, block and flex layout, including the distinction between an intrinsic contribution and a definite offer (LLP 1186.000 S3.3, S5.3).
- **Native intrinsic sizing keywords (`layout/{api,block,flex,grid}`):** Admit `SizeKeyword::{MinContent, MaxContent, FitContent, Stretch}` natively across block, flex, grid, positioned, and replaced-leaf solvers (keeping `SizeKeyword::Content` as the refusal sentinel).
- The converter follows Chrome 156 for static size declarations. It discards `-moz-available` before priority comparison and treats `-webkit-fill-available` as `stretch`. Five flex-line files check 17 dimensions with definite, indefinite and intrinsic container sizes (LLP 1186.000 S5.5).
- **Vertical writing modes & orthogonal flows (`layout/{api,block,flex,grid}`):** Admit `WritingMode::{VerticalRl, VerticalLr}` (keeping `SidewaysRl`/`SidewaysLr` refused as `LayoutRefusal::UnsupportedWritingMode`); logicalize `layout/block` via `layout/block/src/logical.rs`; complete orthogonal child axis-swapping, two-axis `GridBaselines`, and vertical baseline export across `layout/grid` and `layout/flex`.
- Flex and grid use the same baseline projection for horizontal and vertical text. Parallel children supply line offsets. Perpendicular children synthesize a border-box baseline in the container's writing mode. Group children by their sharing edge, pairing opposite preferences when their lines progress in opposite directions (CSS Align 3 §9, CSS Grid 2 §11.5).
- **Alignment, clearance, grid syntax, and BFC polish:** Implement `LastBaseline` across `AlignItems`/`AlignSelf`/`AlignContent`, clearing `<br>` in `layout/block`, `Display::FlowRoot`, multi-occurrence & unknown named grid lines in `layout/grid/src/named_lines.rs`, `fit-content()` grid tracks, and abspos `align-self` / between-insets `justify-self`.
- **Declarative multi-phase & `::before` WPT replay (`layout/wpt/tests/{mutations,runner,reading}.rs`):** Drive declarative `support/style-change.js` and bounded straight-line `.style.*` mutations through real incremental `LayoutJob::begin_txn`/`txn_set_style`/`commit_txn` and emit scoped `.exact-before-*::before` reading rules verified by live `HeadlessChrome/156.0.8078.4` (`0` `reading-differs` regressions).
- Resolve default margins and padding on `hr`, `fieldset` and `legend` in each element’s writing mode. Apply defaults only to physical sides the author left unset (LLP 1236.001 D2).
- For a literal `.style.fontSize` change, apply direct and inherited sizes through `txn_set_text_style`. The Ahem shaper reads the current font instance for both advances and line metrics. Four grid files check 16 offsets before and after auto margins redistribute free space on the inline and block axes (LLP 1186.000 S6.8).
- Bind literal grid template, size and placement arguments directly to ordered writes. Recheck placement after changes to a grid container's `grid-auto-flow` or an in-flow grid item's `order`, including values from literal record fields. A `for…of` over the helper's rest parameter may only set expectations from flat records before one checker call for the list. Count every expanded write and check toward the 256-action limit. Both browser documents execute the original script (LLP 1236.001 D2).
- Recompute automatic repetition after an item resize or a change of intrinsic grid width (LLP 1186.000 S6.1). Apply a class change as a width transaction only when both cascades prove it has no other effect. The reading scopes the new width to the grid ID and replacement class so the original script triggers the change. A seed removes that rule and requires the browser to detect the stale width (LLP 1236.001 D2).
- An item's grid area can change while the grid and item widths stay fixed. Read the area’s inline size from the published fragment’s constraint space for percentage margins on all four sides (LLP 1186.000 S6.8). Keep fractional results outside the reader's integer pixel serialization rule (LLP 1236.001 D2).
- A check after a style transaction reads overflow from the accepted layout. Changing a 180 px container from `overflow: auto` to `visible` exposes its 1,200 px child to the viewport check (LLP 1236.001 D2).

## Hardware & Browser Qualification Readings (2026-12-09)

- **iOS Simulator (`iPhone 17 Pro`, iOS 26.5, Metal):** `exact-apple-tool build simulator --app vector-swarm` passed (`0` findings, `exact_game_os_text` `18 KiB` in release binary); live frames (`F131` → `F274`) confirmed `IND` (`DrawIndexedIndirect`), `Painter 1024 KiB`, frosted GPU Gaussian blur glass banner, and real CoreText SF Pro typography + Apple Color Emoji (`⚡`, `🛡️`, `🔥`).
- **Physical Pixel 10a (`Mali-G715`, Android 16, Vulkan 1.3) & Pixel 5 (`Adreno 620`, Android 14, Vulkan 1.1 legacy):** Verified `6.0 MiB` ARM64 APK (`verify-hybrid` pass, `0` WGSL/naga symbols). Confirmed live `AndroidCanvas` (`ExactWorldGlyphs`) rendering with Android sans-serif + full-color `NotoColorEmoji` (`⚡`, `🛡️`, `🔥`) in the frosted GPU blur banner (`IND` on Pixel 10a at `102 ms` cold start, honest `DIR` fallback on Pixel 5 at `232 ms` cold start) and live `PULSE`/`BLUR` Contract HUD interaction.
- **Linux Vulkan validation (`expo-build-1000`):** `exact-game-os-text` (3/3) and `exact-game-vector-swarm` (4/4, 0 Vulkan validation errors) passing.
- **Held-out WPT CSS layout (`HeadlessChrome/156.0.8078.4`):** **`345 / 1,056` matched (`+296`, `7.04×` baseline)**, `4,187` elements / `11,381` assertions, **`0` differs**, `0` refused, `0` trapped, `345 / 345` Chrome 156 reading-replay verified; `exact-layout-parity` `159/159` (`7,703` recorded cases) green.
