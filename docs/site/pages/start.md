# Run your first Exact app

The [Hello example](https://github.com/expo/exact/tree/main/apps/hello) displays one line of text. Start with the web to check your setup, then try another platform. You can skip the platform and TypeScript tools for Hello on the web.

If you already use Exact 2, keep that checkout and [start in a separate directory](migrate.md).

## Install Exact

Exact builds from source. Install [Git](https://git-scm.com), [rustup](https://rustup.rs/) and the version of [Bun](https://bun.com/) in [package.json](https://github.com/expo/exact/blob/main/package.json). You also need a C compiler and linker. On Windows, install the [C++ build tools](platforms/windows.md#install-the-tools) and run the shell commands in Git Bash.

### Get the source

Clone the repository and install the `exact` command.

```sh
git clone https://github.com/expo/exact.git
cd exact
bun install --frozen-lockfile
cargo install --locked --path cli
exact setup
```

The first `cargo` command makes `rustup` fetch the Rust version that [rust-toolchain.toml](https://github.com/expo/exact/blob/main/rust-toolchain.toml) pins. The install takes several minutes and puts `exact` in Cargo's `bin` directory, which `rustup` adds to your `PATH`. Keep the clone because `exact` uses its sources to build apps. To update, run `git pull` in the clone and repeat the `bun install` and `cargo install` commands.

`exact setup` checks for the main build tools on this computer. On a Mac with Xcode and the Android SDK, the platform list looks like this.

```text
setup (aarch64-apple-darwin)
  web ready (local-no-platform-sdk)
  ios ready (local-xcode)
  macos ready (local-xcode)
  linux unavailable — Linux alpha builds require a Linux x86-64 machine with GTK 4
  android ready (local-android-sdk)
```

Some guides run commands from the clone with `target/debug/exact` instead of the installed command. `cargo build --locked -p exact-cli --bin exact` builds that copy.

## Install platform tools

For the web, [create an app](#create-an-app) now. For other platforms, follow the guide for your target.

| Platform | Build on | Tools |
| --- | --- | --- |
| [Web](../../@main/web/AUTHORING.md) | Any computer | Nothing more |
| [iOS](platforms/ios.md) | A Mac with Apple silicon | Xcode and the Rust target `aarch64-apple-ios-sim` |
| [macOS](platforms/macos.md) | A Mac with Apple silicon | Xcode |
| [Android](platforms/android.md) | A Mac or Linux computer | JDK 17 or later, the Android SDK and NDK, Kotlin and the Rust target `aarch64-linux-android` |
| [Linux](platforms/linux.md) | Linux x86-64 | GTK 4.14 development files, and the Linux presenters from the clone |
| [Windows](platforms/windows.md) | Windows x64 | The Visual Studio C++ build tools, and `contract` and `exact-windows` from the clone |
| [Terminal](platforms/terminal.md) | A Mac or Linux computer | `exact-tui-build` and `exact-tui-stub` from the clone |

From the clone, add the Rust targets for the platforms you plan to use. To add both the iOS Simulator and Android targets, run the following command.

```sh
rustup target add aarch64-apple-ios-sim aarch64-linux-android
```

### TypeScript tools

Skip this step for Hello and for terminal apps. Install esbuild and the TypeScript compiler if you use `app.ts` on macOS, Linux, Android or in a standalone iOS build. Android also needs `exact-ts-build` from the clone.

- The web can build ordinary relative imports such as `./text` without these tools, but reports `web.ts-check-skipped`. You need the tools to import app-owned `local/*` modules or bundle [trusted browser sources](../../@main/web/DATA.md#trusted-browser-sources) from `app.ts`.
- `exact test` runs a single-file `app.ts` without the tools. Install them for tests that import other files.

Run these commands from the clone. Set `platform` to `darwin-arm64` on Apple silicon or `linux-x64` on Linux x86-64. The last command is only for Android.

```sh
platform=darwin-arm64
tools="${XDG_CACHE_HOME:-$HOME/.cache}/exact/ts-tools"
root="$tools/esbuild-0.28.2-tsc-7.0.2"
mkdir -p "$root"
echo '{}' > "$root/package.json"
bun add --cwd "$root" --exact "@esbuild/$platform@0.28.2" "@typescript/typescript-$platform@7.0.2"
cp -R "$root/node_modules/@esbuild/$platform/bin" "$root/bin"
cp -R "$root/node_modules/@typescript/typescript-$platform/lib" "$root/lib"
cargo install --locked --path js/ts-build --root "$tools"
```

`exact` finds the tools in the cache. Leave `EXACT_TS_TOOLS_DIR` unset to use it. You can ignore Cargo's warning about `PATH` for `exact-ts-build`. Reinstall it after updating the clone. If `exact check macos` or `exact check linux` reports `contract-ts-tools-missing`, check the installation and the [tool search path](typescript.md#check-your-code).

## Create an app

Copy Hello's two files out of the clone into a new directory.

```sh
mkdir ../my-app
cp apps/hello/app.json apps/hello/app.contract ../my-app
cd ../my-app
```

In `app.json`, replace `Hello` with your app's name and `com.exact.hello` with an identifier you own, such as `com.example.myapp`. `app.id` is the app's identity on every platform. The table lists the files you can add as your app grows.

| File | Contents |
| --- | --- |
| `app.json` | The app's name and identity, and settings for each platform under `host`. Required. |
| `app.contract` | The app's views, state, routes and actions, written in [Contract](contract.md). Required. |
| `app.ts` | [TypeScript functions](typescript.md) that the app's resources call. |
| `app.forma` | Design tokens for colors and lengths that styles read. |
| `app.test.contract` | Tests that `exact test` runs. |
| `terminal.contract` | The [terminal](platforms/terminal.md) app's view, with sizes in character cells. |

### Build Hello

In `my-app`, build a static copy of Hello.

```sh
exact --static-web build . --out hello-site
```

Open `hello-site/index.html` in your browser. You should see **Hello world**. Choose a new output directory each time you run a static build.

## Run the app

Run `exact dev` in the app's directory. It builds the app, serves the web build at a local address such as `http://127.0.0.1:8765` and rebuilds after each saved change. Open the address to see **Hello world**. While it runs, press a key to open the app on another platform.

| Key | Action |
| --- | --- |
| `w` | Open the web build in your browser. |
| `i` | Build the app and open it in the iOS Simulator. |
| `I` | Pick an iOS Simulator, then open the app in it. |
| `m` | Build and open the native macOS app. |
| `r` | Rebuild now. |
| `l` | Show or hide the iOS Simulator's logs. |
| `?` | List the keys. |
| `q` | Quit. |

To start on one platform, name it. Use `exact dev web` for the browser or `exact dev ios` for the iOS Simulator. Use `exact dev macos` or `exact dev linux` to open a native desktop window. Android, Windows and the terminal have their own commands in their guides.

## Edit, check and test

Give the greeting a test ID in `app.contract` so a test can find it.

```contract
component Hello:
  view:
    text "Hello world" testId="greeting"
```

Then add `app.test.contract` beside it.

```contract
test "Hello greets the world":
  expect text "greeting" == "Hello world"
```

In a second terminal, run these commands in the app's directory. They need no device, simulator or platform SDK. The last two commands require macOS or Linux.

```sh
exact check
exact check ios
exact fmt
exact test
exact verify
```

- `exact check` reports syntax and type errors in `app.contract` and its imports. Look up an error's ID, such as `type-unknown-name`, in the [compiler diagnostic reference](../../@main/contract/reference/DIAGNOSTICS.md). Pass a platform name, as in `exact check android`, to catch [unsupported features](platforms/index.md#check-a-platform-without-its-tools).
- `exact fmt` formats `app.contract`. Pass a file name to format another file, or `--check` to report without writing.
- `exact test` runs each test in `app.test.contract` in a fresh session and prints `1 tests, 0 failed`.
- `exact verify` explores the app's states and checks for runtime errors, unreachable routes, controls without names, URLs that do not reopen the same state and requests answered out of order.

### Change the message

In `app.contract`, change `Hello world` to `Hello Exact`. Check the new greeting in the browser at the address printed by `exact dev`. Run `exact test` again to see the mismatch. Update the expected text in `app.test.contract` and rerun the test.

## Build for a platform

`exact dev` runs development builds. To produce something to share or install, build for one platform.

| Platform | Command | Output |
| --- | --- | --- |
| Web | `exact --static-web build . --out dist` | A static site in `dist`, ready to [serve and deploy](../../@main/web/AUTHORING.md#serve-and-deploy) |
| iOS | `exact build ios --sdk simulator --host-pack ../ios-host-simulator` | An app bundle in `.exact/build/ios/simulator/`, after you [build the iOS host](platforms/ios.md#build-the-app) |
| macOS | `exact build macos` | An app bundle in `.exact/build/macos/` |
| Android | `exact build android --profile app-drop` | `.exact/build/android/app.apk`, to install with `adb install -r` |
| Linux | `exact build linux` | An executable in `target/exact-linux/build/`, and a Debian package with `--release` |
| Windows | `contract build app.contract --target windows -o app.plan` | A plan that `exact-windows` opens |
| Terminal | `exact tui build terminal.contract app.ts -o my-app` | One executable, after you [write the terminal view and data function](platforms/terminal.md#write-a-terminal-app) |

The [iOS](platforms/ios.md), [Android](platforms/android.md), [macOS](platforms/macos.md) and [Linux](platforms/linux.md) guides cover release builds.

See the [command reference](../../@main/cli/REFERENCE.md) or run `exact help build` to look up build options.

## Where to go next

- [Learn Contract: a guide for humans](contract.md)
- [Build a website](../../@main/web/AUTHORING.md)
- [Choose a platform](platforms/index.md)
- [Explore the Notes app](../../@main/apps/notes/README.md)
