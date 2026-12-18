# Caltrain

The app shows departures, a station picker, search, nearby stations and a line map.
Its authored views, data source, module entry, manifest and tests form a compiler
and runner corpus. The Linux adapter lives in `projector/src/`.

The departures are at `/`, the picker at `/stations`, and the bundled iframe at
`/web-deck`. Each URL opens directly.

Run the compiler and tests from the repository root.

```sh
cargo run -p contract -- build apps/caltrain/app.contract -o target/caltrain.plan
cargo test -p caltrain -p caltrain-data
```

`app.contract` owns the views and routes. `app.test.contract` holds the
authored tests. The Rust tests in `tests/` cover compilation, baking, plan
round trips and runner behavior. The Rust data source lives in `data/`,
and `logic/src/lib.rs` exports the module. The manifest in `app.json`
declares the widgets, watch app and live activities.

## Build for Linux

The GTK app draws the map, positions the train cards, paints the
background and opens the bundled web deck. The service alert requires
a public HTTPS publisher. The release publisher supplies a separate
signed update channel. Both services are deployment choices.

1. Copy this directory to your build workspace. Point the paths for
   `exact-data-seam` in `data/Cargo.toml` and `exact-logic-abi` in
   `logic/Cargo.toml` at `data/seam` and `logic/abi` in the same Linux SDK.
   The SDK supplies the projector manifest.
2. Place the release publisher's Linux bootstrap for
   `com.exact.caltrain` in `delivery.json` beside `app.json`.
3. Keep `host.linux.drawing` in `app.json`. Add these two fields beside
   `drawing`, replacing the example URL with the public service bulletin.

```json
{
  "updates": { "mode": "live", "slots": {} },
  "activityUpdates": { "service-alert": "https://example.org/service" }
}
```

Run these commands in the copy with the Linux SDK's CLI on the path.

```sh
exact check linux
exact build linux --release --version 0.12.0 --plan
exact build linux --release --version 0.12.0
```

Keep WebKitGTK 6 sandboxing enabled and use a GTK renderer with
perspective support for the cards. The train runs locally. Service
alerts follow the [public bulletin protocol](../../llp/1231.000-linux-desktop-alpha.rfc.md#public-activity-updates)
while the session is open. Changing the publisher URL requires a new
native installation.
