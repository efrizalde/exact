# Server-driven UI

The server-driven UI demo (`apps/sdui-demo`) shows three ways a server can
put interface on screen: screens the server builds, interactive widgets it
streams, and a sandboxed web artifact. It runs on the web, the iOS Simulator
and Android. Server-driven UI is an opt-in preview: an app that declares no
server-driven surface links none of it.

The demo runs from a checkout of the Exact repository, because its server
builds `apps/sdui-demo` from the repository root.

## What the demo shows

| Route | What it shows |
| --- | --- |
| `/` and `/section/:section` | Screens the server builds and sends as binary `X3RS` frames. The `NoteScratchpad` island keeps its draft and click count across refreshes and section changes. The buttons send the actions `bump_counter`, `refresh_feed` and `toggle_unknown` back to the server, and a component the app does not know (`FutureChartV9`) shows a fallback |
| `/widgets` | Widgets streamed as binary `X3WD` frames, with no JavaScript: a mortgage calculator with a 30-year amortization chart and a multi-step quiz. A widget sends events of at most 4 KiB. On the web, the route also renders a server-lowered math and pipeline diagram delivered as JSON |
| `/artifacts` | A preview card that opens a double pendulum on a separate origin. No web view or iframe exists until the card opens it, and the artifact's policy allows no network connection (`connect-src 'none'`) |

On the web and Android, an open artifact takes at most 60% of the viewport's
height. On iOS, it opens in a medium or large sheet.

The app declares the feed as a remote `X3RS` source:

```contract
source showcaseScreen(section: string) as remote X3RS:
  url "https://sdui-demo.example/api/screen?section={section}"
```

## Run the server

From the repository root, start the demo server:

```sh
cargo run -p exact-sdui-server --example sdui_demo_server
```

It builds the web app and prints its addresses. Open `http://127.0.0.1:8787/`
in a browser. The artifact sandbox listens on the next port, `8788`. To reach
the server from a device on your network, pass the address and port after
`--`:

```sh
cargo run -p exact-sdui-server --example sdui_demo_server -- --bind 0.0.0.0 --port 8787
```

`exact --static-web build apps/sdui-demo --out dist` also builds the web app,
but that build has no feed, widgets, or interactive artifact sandbox: only the
demo server answers their requests and attaches the demo client.

## Run on the iOS Simulator

With the server running, build and launch the iOS app on a booted Simulator:

```sh
apps/sdui-demo/ios/run-ios.sh
```

The script needs a Mac with Apple silicon and Xcode, the Rust target
`aarch64-apple-ios-sim`, and `python3`. Pass a Simulator's UDID as its
argument to choose one, and set `EXACT_SDUI_URL` to use another server. The
script builds a small UIKit app around the server-driven UI library, not the
app in `app.contract`.

When `exact build ios` builds an iOS app whose `app.contract` requests `X3RS`
frames or declares a `remote-surface` or `widget-surface` node, it links the
server-driven UI bridge and WebKit. An iOS app that declares none of those
links neither.

## Run on Android

With the server running, build and launch the Android app:

```sh
apps/sdui-demo/android/run-android.sh
```

The script builds `libsdui_android.so` and a signed `SduiDemo.apk` for
`arm64-v8a`, installs it, and forwards port 8787 with `adb reverse`. It needs
the Rust target `aarch64-linux-android`, the Android SDK (`ANDROID_HOME`,
`$HOME/Library/Android/sdk` by default) with an NDK providing API 35 clang, a
JDK, `python3` and `zip`. Set `EXACT_SDUI_PORT` to use another port. Like the
iOS script, it builds a small app around the library.
