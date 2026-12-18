# Exact SDUI Showcase (`apps/sdui-demo`)

Cross-platform demo app exercising **LLP 1210.000** (FirstParty `X3RS` + Sandboxed `X3WD`) and
**LLP 1020** (Tier 2b Hardened WebView / iframe sandbox) across **Web**, **iOS** and **Android**.
The published guide is `docs/site/pages/sdui.md` (`/docs/examples/sdui`).

## What it demonstrates

1. **Live Feed (`/` and `/section/:section`): FirstParty `X3RS`:**
   - Binary `application/vnd.exact.x3rs+bin` frames built by Rust `ScreenTemplate` (with
     `ScreenBuilder::encode_slot_delta` for deltas).
   - Persistent **Client Island** (`NoteScratchpad`): local draft input and click counter survive
     server refreshes and section switches.
   - **Server Actions** (`bump_counter`, `refresh_feed`, `toggle_unknown`) dispatched back to the
     server, plus graceful fallback when the server references an unknown component (`FutureChartV9`).
2. **Interactive Widgets (`/widgets`): Sandboxed `X3WD` (0 JS):**
   - **Mortgage Calculator & 30-Year Amortization Chart:** sliders update acyclic State Cell formulas
     and live SVG / native `VectorScene` charts with 120 Hz scrubbing and zero extra HTTP requests.
   - **SDUI Architecture Quiz:** table-backed multi-step quiz with pure State Cell transitions and
     gesture-gated `<= 4 KiB` `WidgetEvent` emission.
   - **Math & Pipeline Diagram (Web only, JSON):** server-lowered TeX (`MathBox` AST -> MathML Core)
     and auto-laid-out SDUI architecture flowchart served as JSON from `/api/widget/math-diagram`.
3. **Jailed Sandbox (`/artifacts`): Tier 2b (`LLP 1020`):**
   - Renders only a lightweight preview card (`0` live WebViews / iframes) until opened.
   - Launches an interactive orbital double-pendulum `<canvas>` on a separate sandbox origin with
     strict zero-egress CSP (`connect-src 'none'`), `<= 60%` viewport height clamping on Web and
     Android (medium and large sheet detents on iOS), `<= 4 KiB` verified `WidgetEvent` posting on
     Web and iOS (the standalone Android Java demo omits the JS bridge listener), and an in-sandbox
     exfiltration probe (`fetch` + `localStorage`).

## Run on Web (right now)

```sh
cargo run -p exact-sdui-server --example sdui_demo_server
```

Then open `http://127.0.0.1:8787/` in your browser. The artifact sandbox listens on the next
port (8788). Append `-- --bind 0.0.0.0 --port 8787` to connect physical iOS/Android devices on
your local network.

`exact --static-web build apps/sdui-demo --out dist` also builds the web bundle, but only the
demo server answers the feed, widget, and artifact sandbox requests and attaches the demo client.

## Run on iOS Simulator (macOS + Xcode)

`apps/sdui-demo/app.contract` automatically selects the opt-in SDUI Apple bridge via
`apple/tool/src/selection.rs` (`Links.swift` -> `ExactSduiSessionBridge`, `ExactVectors`,
`libexact_sdui_host.a`, and `-framework WebKit`), while `apps/hello` pays 0 bytes. `run-ios.sh`
builds a hand-written UIKit app around the library and does not use this path.

1. Start the server: `cargo run -p exact-sdui-server --example sdui_demo_server`
2. Build and launch the native iOS app on a booted Simulator:
   ```sh
   apps/sdui-demo/ios/run-ios.sh
   ```

## Run on Android (Android SDK + NDK)

1. Start the server: `cargo run -p exact-sdui-server --example sdui_demo_server`
2. Build `libsdui_android.so` + signed `SduiDemo.apk`, forward port `8787`, and launch:
   ```sh
   apps/sdui-demo/android/run-android.sh
   ```
