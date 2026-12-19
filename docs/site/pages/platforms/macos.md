# Develop and build for macOS

Exact builds a native AppKit app for Macs with Apple silicon. `exact dev macos` runs it while you edit, and `exact build macos` writes an app bundle.

## Install the tools

On a Mac with Apple silicon, follow [Install Exact](../start.md#install-exact) and install Xcode. `exact setup` reports `macos ready` once it finds Xcode. An app with an `app.ts` also needs the [TypeScript tools](../start.md#typescript-tools).

## Run the app

```sh
exact dev macos
```

The first run can take a few minutes to compile a development host. Exact reuses a compatible host across apps. Run `exact why macos/publication` in the app directory to see what the last build reused.

The app opens in its own window and relaunches after each saved change. The keys from [Run the app](../start.md#run-the-app) work here too. Press `w` to serve the web build or `i` to add the iOS Simulator.

The development copy keeps its data where the built app does, in `$HOME/Library/Application Support/<app.id>`.

## Window and system version

In `app.json`, set `width` and `height` under `host.macos.window` to choose the main window's opening content size in points. The main window and windows opened by name share `minWidth` and `minHeight`. In this example, each window leaves at least 320 by 420 points for content below the title bar.

Set the oldest macOS the app supports in `host.macos.minimumOS`. The default is macOS 14.0.

```json
{
  "host": {
    "macos": {
      "minimumOS": "14.0",
      "window": { "width": 402, "height": 700, "minWidth": 320, "minHeight": 420 }
    }
  }
}
```

## Build the app

```sh
exact build macos
```

The build writes an ad hoc signed app bundle, `.exact/build/macos/<name>.app`, which runs on the Mac that built it.

To share the app, build a release signed with a Developer ID and notarize it:

```sh
exact build macos --release --profile direct --dmg \
  --sign-identity "Developer ID Application: Example (TEAMID)" \
  --notary-profile example-notary
```

`--release` adds a zip of the debug symbols. `--dmg` also writes a disk image. `--notary-profile` names a profile that `xcrun notarytool store-credentials` saved in your Keychain: the build submits the app to Apple, waits and staples the ticket. `--dmg`, `--sign-identity` and `--notary-profile` need `--release`.

## Wait for a control in a background probe

If a native view mounts a button after a callback, wait for its `testId` before pressing it. This example gives the `Step` button up to two seconds to appear.

```sh
.exact/build/macos/Probe.app/Contents/MacOS/Probe \
  --exact-background --exact-probe report.json --exact-exit-after-probe \
  --exact-script 'press:playtest;wait-for:Step:2000;press:Step'
```

`wait-for:<testId>:<milliseconds>` uses the same lookup as `press` and continues immediately if the target is mounted. Supply a whole number from 1 to 5000. A missing target name or invalid deadline puts the step in `script.missed` without waiting.

On timeout, the probe adds the step to `script.missed` and records the target and elapsed time in `script.timeouts`, for example `[{"test_id":"Step","waited_ms":2000}]`. The remaining steps still run. Check `report.json` for the final state. A plain `press` tries once, and `wait:250` always waits for the full 250 milliseconds.

## Known limits

- Only Macs with Apple silicon. There is no Intel build.
- Keyframe animations support `opacity`, `translate` and rotation about the z axis (`rotate`) with fixed timing choices. `exact check macos` refuses other tracks, such as `scale`.
- Pull-to-refresh (`refresh=` / `refreshing=`) and tactile press feedback (`-exact-press-opacity` or `:active` scale, opacity or background) are refused by `exact check macos`.
- Unsupported `input` types, AppKit roles outside the presented set and non-planar (x/y) rotations are also refused by `exact check macos`.
