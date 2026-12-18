# Develop and build for iOS

Exact builds a native UIKit app for iPhone and iPad. `exact dev ios` runs it in the iOS Simulator while you edit, and `exact build ios` writes an app bundle.

## Install the tools

On a Mac with Apple silicon, follow [Install Exact](../start.md#install-exact), then install Xcode with an iOS Simulator runtime. Add the Rust target for the Simulator from the clone so it matches the pinned Rust version.

```sh
rustup target add aarch64-apple-ios-sim
```

`exact setup` reports `ios ready` when it finds `/Applications/Xcode.app`. It does not check the Simulator runtime. Run `xcrun simctl list devices available` to see which simulators you can use.

## Run the app in the Simulator

```sh
exact dev ios
```

The first run compiles the Simulator host, which can take several minutes. Later runs reuse it. `exact dev ios` then boots a Simulator, installs the app and opens it, and relaunches it after each saved change. It also serves the web build at a local address, as `exact dev` does.

While it runs, press `I` to pick another Simulator, `l` to show the app's logs, `w` to open the web build and `q` to quit. The Simulator you pick is saved in `.exact/simulator` in the app's directory.

The development host cannot do everything a built app can. `exact dev ios` stops with `dev.refused` for features the interactive Simulator host does not link, such as:

- An HTTP data source: `The interactive iOS simulator host cannot send requests for HTTP source`.
- An `app.ts`: the message says that the app's sources `need a data carrier`, or that interactive iOS mode does not yet host app-source carriers.
- App-owned Swift files: `prebuilt iOS development host cannot load app-owned Swift`.
- Gestures, `wakelock`, `scroll-start="end"`, collections or declared game worlds.

For an HTTP data source or an `app.ts`, build a standalone Simulator app from the clone. Install the [TypeScript tools](../start.md#typescript-tools) first if the app uses `app.ts`.

```sh
cargo run --locked -p exact-apple-tool -- build simulator --app ../my-app/app.contract development
```

## App settings

`app.json` sets the app's identity and its iOS settings.

| Key | Sets | Default |
| --- | --- | --- |
| `app.id` | The bundle identifier | Required |
| `short_name`, then `name` | The name under the icon | The app's name |
| `app.version` | The version | `1.0.0` |
| `host.ios.buildNumber`, then `app.buildNumber` | The build number | `1` |
| `host.ios.minimumOS` | The oldest iOS the app supports | `17.0` |
| `host.ios.deviceFamily` | Array of `iphone`, `ipad` or both (for example `["iphone"]`) | `["iphone", "ipad"]` |

The build derives the app's privacy manifest (`PrivacyInfo.xcprivacy`) from the compiled Contract plan and host APIs. It refuses raw `host.ios.infoPlist` and `host.ios.entitlements` dictionaries: an app asks for access through grants and [packages](../../../@main/modules/AUTHORING.md#ask-for-access) instead.

## Build the app

`exact build ios` stamps the app onto a prebuilt iOS host. When you install Exact from a clone, build that host from the clone and pass it with `--host-pack`. The host matches the clone's commit, so build it again after you update the clone. Run this command in the clone to put the Simulator host beside your app's directory.

```sh
cargo run --locked --release -p exact-apple-tool -- pack-dev-sim ../ios-host-simulator
```

Once the host is ready, switch to the app's directory. Stamp the app onto the host and install it in a running Simulator.

```sh
exact build ios --sdk simulator --host-pack ../ios-host-simulator
xcrun simctl install booted .exact/build/ios/simulator/MyApp.app
xcrun simctl launch booted com.example.myapp
```

Replace `MyApp.app` with the bundle name the build prints and `com.example.myapp` with your app's `app.id`. The prebuilt Simulator host cannot send HTTP requests. For an HTTP data source, [build a standalone Simulator app](#run-the-app-in-the-simulator).

For a device preview archive (`.ipa`), start in the clone on a Mac with Xcode. Pack the device host, then switch to the app directory you [created from Hello](../start.md#create-an-app).

```sh
rustup target add aarch64-apple-ios
cargo run --locked --release -p exact-apple-tool -- pack-dev-device ../ios-host-device
cd ../my-app
exact build ios --profile app-drop --host-pack ../ios-host-device
```

This writes the stamped device bundle and `<AppName>.ipa` to `.exact/build/ios/device/`. `--profile app-drop` targets devices (`--sdk device`, the default) and is refused with `--sdk simulator`. Run `exact build ios --profile app-drop --plan --json` to check preview support and inspect blockers without building.

The prebuilt host cannot take every app: features such as an `app.ts`, custom Swift files, collections, canvas worlds, gestures, `wakelock`, `copyText` or `delivery.json` require a native build. When stamping is refused, `exact build ios` stops with `build.stamp-refused` and names the blockers; run `exact build ios --plan --json` to inspect them in advance.

To package the app for phones, the App Store or EAS Submit, follow [Export a mobile package](../../../@main/toolchain/guides/store.md#prepare-on-a-mac).

## Foldable layouts

For foldable and dual-screen layouts, read `devicePosture`, `horizontalViewportSegments` and `verticalViewportSegments` from `exactViewport()` and size panes with `env(viewport-segment-* x y)` lengths. The [Duo Lab example](https://github.com/expo/exact/tree/main/apps/duo-lab) exercises side-by-side and stacked pane arrangements on iOS, Android and the web.
