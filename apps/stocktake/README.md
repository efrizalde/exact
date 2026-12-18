<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Stocktake

Stocktake counts products on one device. Scan a label or enter a product code.
The code can contain 1 to 48 ASCII letters, digits, dots, underscores or dashes.
Use **+** and **−** to correct the count. The last subtraction removes that
item from **All counts**. The app keeps counts locally and does not save camera images.

## Run the example

Copy this directory outside the checkout and work from the copy. Pin a
toolchain release that includes the example's platform builders. The Swift files in
each `apple/` directory compile for iOS and macOS.

```sh
exact build ios --sdk simulator
exact build macos --release
exact build ios --profile app-drop
```

For web, run `bun install --ignore-scripts --frozen-lockfile` and
`exact build web`. Serve the result over HTTPS or localhost for camera access.

For Linux, run `exact build linux` on a Linux x86-64 machine with GTK 4.
Add `--release` for a Debian package. Because Stocktake has a camera
provider, the package depends on `xdg-desktop-portal` and the GStreamer
PipeWire, base, good and bad plugins.

For Android, both providers use the same ZXing Core 3.5.3 binary. Fetch it
once and verify the digest before copying it to the two provider directories.

```sh
(
  set -eu
  jar=$(mktemp)
  trap 'rm -f "$jar"' EXIT
  curl -fsSL https://repo.maven.apache.org/maven2/com/google/zxing/core/3.5.3/core-3.5.3.jar -o "$jar"
  test "$(shasum -a 256 "$jar" | cut -d ' ' -f1)" = 8d8064c1636fdaef7189dd9055c7d59950a8940a12f2293956446ec3c109fd82
  for provider in labels camera; do
    cp "$jar" "modules/$provider/android/core-3.5.3.jar"
  done
  exact build android --profile app-drop
)
```

The AppDrop builds leave a device IPA and a test-signed APK on disk. Upload
the file shown by the command when ready to share the preview.

## Check the providers

Open Stocktake on two screens. Leave the sample label visible on one.
On the second, deny camera access. Tap **Try LIME-42** and verify a count
of one. Allow camera access, then point the scanner at the first screen.
It should close after one read. Check for two units, copy the code, restart
the app and open **All counts**. The saved row should still show two units.
A simulator without a camera can exercise the manual path.

| Module | Purpose |
| --- | --- |
| `local/camera` | Request access, own the preview, and read a barcode from a live frame. |
| `local/labels` | Render a QR label without opening the camera. |
| `local/stock` | Keep a sorted inventory in user defaults, shared preferences, browser storage or a file under `$XDG_DATA_HOME/exact` on Linux. If the variable is unset, the Linux host uses `.local/share/exact` in the user’s home directory. |
| `local/pasteboard` | Write a label with the public module API and the clipboard write grant. |

The scanner uses Vision on Apple, ZXing with a Camera2 surface on Android,
a browser video stream on web, and the camera portal with GStreamer's
`zbar` element on Linux. Counts are local to the current install or
browser origin. For an Apple archive, supply `PrivacyInfo.xcprivacy`
to the [release worker](../../toolchain/guides/store.md) along with the
application icon. The manifest declares the app's use of its own defaults.
