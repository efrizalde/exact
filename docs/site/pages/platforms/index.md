# Choose a platform

Start with `exact dev` on the web. You can keep the same app directory for other platforms. The terminal uses its own view in `terminal.contract`. Each guide lists the tools a platform needs, how to run the app while you work and how to build it.

| Platform | Build on | Run while you work | Status |
| --- | --- | --- | --- |
| [Web](../../../@main/web/AUTHORING.md) | Any computer | `exact dev web` | Most mature |
| [iOS](ios.md) | A Mac with Apple silicon and Xcode | `exact dev ios` | Most mature |
| [macOS](macos.md) | A Mac with Apple silicon and Xcode | `exact dev macos` | Most mature, in active bring-up |
| [Android](android.md) | A Mac or Linux computer with the Android SDK | Rebuild and reinstall | Ready to try |
| [Windows](windows.md) | Windows x64 with the Visual Studio C++ build tools | `exact-windows app.plan` | Ready to try, as a preview |
| [Terminal](terminal.md) | A Mac or Linux computer | `exact tui dev` | Ready to try |
| [Linux](linux.md) | Linux x86-64 with GTK 4 | `exact dev linux` | Alpha |

`exact setup` checks the main build tools for the web, iOS, macOS, Linux and Android. It does not check Windows or the terminal.

## Check a platform without its tools

Run `exact check` for each platform you plan to ship. It catches unsupported features without a platform SDK or device. Apps with `app.ts` still need the [TypeScript tools](../start.md#typescript-tools) for the macOS and Linux checks.

Try the app on the target platform too. [Controls on each host](../controls.md) lists the controls that each platform accepts and which ones it draws. For example, [Android](android.md#what-android-shows) accepts a switch but does not draw it.

```sh
exact check web
exact check ios
exact check macos
exact check android
exact check linux
```

Windows and the terminal have no `exact check` host. `exact-windows` checks a plan before it opens a window, and `exact tui build` refuses styles a terminal cannot draw.

## Not in the beta

The beta release targets the web, iOS and Android, and work on macOS, Windows and Linux continues in stages beside it. These are out of scope until after the beta:

- **watchOS and tvOS.** No `exact` command accepts them. Two trial apps, a watchOS counter and a tvOS scorekeeper, run on the shared runtime. Other work for these platforms waits.
- **Direct3D 12.** Games draw with Metal, Vulkan and WebGPU on the web. The Windows preview draws with Exact's CPU painter.
- **More Android controls.** The [Android guide](android.md#what-android-shows) lists what Android shows today. The rest are decided by measurement on phones.
- **A Windows package.** `exact build windows` refuses: no Windows packager exists yet. Run a compiled plan with `exact-windows`.

See the [beta scope](https://github.com/expo/exact/blob/main/rules/DEFERRED.md) for other deferrals.
