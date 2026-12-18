# Badge

Badge turns an illustration into a round avatar on Linux and iOS.
On iOS it presents the native editor from [TOCropViewController 3.3.0](https://github.com/TimOliver/TOCropViewController/releases/tag/3.3.0).
The image stays in memory. The app uses no network or photo library.

[Contract](app.contract) opens the editor from a button, handles
cancellation and selects the preview. The [Swift provider](modules/cropper/ios/Cropper.swift)
presents from the calling scene and dismisses the editor before replying.
It returns a session-local image token and pixel dimensions. The preview
reads the image from the same module instance. Only the latest crop is kept.

## Linux

With the Linux CLI, its matching SDK and GTK development packages
installed, run `exact dev linux` from this directory. The [GTK provider](modules/cropper/linux/lib.rs)
draws the same illustration and opens a modal editor in the calling
window. No external crop library is required.

1. Choose **Crop badge** and then **Cancel**. The original stays visible.
2. Reopen the editor. Zoom with the slider, wheel or a pinch. Drag the
   image or focus it and use the arrow keys. **Rotate** turns it clockwise.
3. Choose **Done**. The preview should be circular and its size should
   match the selected width. Edit again and press Escape to keep that crop.
4. **Reset** restores the square original. Quit during editing and relaunch.
   The new session starts with the original.

The token describes the selected rectangle and rotation for this
session. The preview redraws the illustration at that position. A
malformed or expired token selects the original.

## Build the iOS dependency

Run these commands at the repository root on an Apple silicon Mac with
Xcode. Work in a temporary copy so both the SDK source and its binary
stay outside the checkout.

```sh
work=$(mktemp -d)
cp -R apps/badge "$work/badge"
mkdir "$work/sdk"
revision=ed49bd95ed34debf02968fe1ec0d9bdb3577ba93
curl -fLsS "https://api.github.com/repositories/36997653/tarball/$revision" -o "$work/source.tgz"
checksum=75cb2841b20c43b5a598f7f9f5703d651727dd5e19dd06fdbb45cabf714726bb
printf '%s  %s\n' "$checksum" "$work/source.tgz" | shasum -a 256 -c -
```

Continue only if the archive verifies. Build the upstream dynamic
framework for the simulator. For a device build use `platform=iphoneos`
and repeat the build and copy steps. Keep the upstream license and
privacy manifest inside each framework.

```sh
tar -xzf "$work/source.tgz" --strip-components 1 -C "$work/sdk"
platform=iphonesimulator
xcodebuild -project "$work/sdk/TOCropViewControllerExample.xcodeproj" \
  -scheme TOCropViewController -configuration Release -sdk "$platform" \
  -derivedDataPath "$work/build-sdk" CODE_SIGNING_ALLOWED=NO ARCHS=arm64 \
  IPHONEOS_DEPLOYMENT_TARGET=16.0 build
framework=TOCropViewController.framework
inputs="$work/badge/modules/cropper/ios/Frameworks/$platform"
mkdir -p "$inputs"
ditto "$work/build-sdk/Build/Products/Release-$platform/$framework" "$inputs/$framework"
cp "$work/sdk/LICENSE" "$inputs/$framework/LICENSE.txt"
```

## Run the app

Start one iPhone simulator. With multiple simulators running, replace
`booted` with the device identifier shown by `xcrun simctl list devices booted`.
With the iOS module SDK installed, build from the temporary app directory.

```sh
(cd "$work/badge" && exact build ios --sdk simulator)
bundle="$work/badge/.exact/build/ios/simulator/Badge.app"
codesign --verify --deep --strict "$bundle"
xcrun simctl install booted "$bundle"
xcrun simctl launch booted dev.exact.badge
```

To build the host from source, run these commands at the repository root.

```sh
cargo run -p exact-apple-tool --bin exact-apple-tool -- build simulator core development \
  --app "$work/badge/app.contract"
bundle=target/skelios/simulator-badge-core-development/Badge.app
codesign --verify --deep --strict "$bundle"
xcrun otool -L "$bundle/Badge" | grep TOCropViewController
xcrun simctl install booted "$bundle"
xcrun simctl launch booted "$(plutil -extract CFBundleIdentifier raw "$bundle/Info.plist")"
```

1. Choose **Crop badge**, then **Cancel**. The square original stays visible.
2. Open the editor again and pinch to zoom in. Leave the app and return.
   Choose **Done**. Expect a round crop and a width below the original 960 pixels.
3. Choose **Edit again**, then **Cancel**. The previous crop and dimensions
   should remain. **Reset** restores the square original.
4. Quit with the editor open. Relaunch and open it again. The new session
   starts with the original image.

To check that the app needs the SDK, repeat the simulator build with
`--app "$PWD/apps/badge/app.contract"` from a clean checkout. Expect a
missing `TOCropViewController` import. The temporary copy remains runnable.
