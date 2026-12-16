# Frame

Frame is a camera and color picker for iOS, Android and Linux. Take a picture, tap a color and copy its hex value. Retake discards the picture. The app keeps the visible crop in memory and never writes to the photo library or sends the image over the network.

## Try it on iOS

Start an iPhone simulator. With Xcode and an Exact toolchain that includes the iOS module SDK, run these commands from this directory.

```sh
exact build ios --sdk simulator
xcrun simctl install booted .exact/build/ios/simulator/Frame.app
xcrun simctl launch booted dev.exact.framecamera
```

For a phone, run `exact build ios --profile app-drop`. The command writes `.exact/build/ios/device/Frame.ipa` for AppDrop to re-sign. It leaves upload and distribution to you.

To build the host from source, run these commands at the repository root.

```sh
cargo run -p exact-apple-tool --bin exact-apple-tool -- build simulator core development --app "$PWD/apps/frame/app.contract"
bundle=target/skelios/simulator-frame-core-development/Hello.app
xcrun simctl install booted "$bundle"
xcrun simctl launch booted "$(plutil -extract CFBundleIdentifier raw "$bundle/Info.plist")"
```

The simulator opens a sample scene. Turn on **Grid** and **3 sec**, press the shutter and tap the center of the orange sun. Copy the color and paste it into a text field. Expect `#FF4F27`. Choose **Retake** to try again.

To exercise a provider edit, change the sun color in `modules/camera/ios/Sample.swift` and repeat the build and launch. On a compiler with job caching the development host can reuse its object while the new provider changes the scene.

On a phone, **Enable camera** requests access to the rear camera. Tap the live preview to focus. **Try sample** works without access. Check that a countdown stops when the app leaves the foreground and that the previous shot stays hidden in the app switcher.

## Try it on Android

Start one arm64 emulator with a synthetic rear camera. From the repository root with the Android SDK and JDK 17 configured, run

```sh
android/hybrid/build.sh apps/frame --core --profile host-dev --out target/android/frame.apk
adb -e install -r target/android/frame.apk
adb -e shell am start -n dev.exact.framecamera/exact.android.ExactActivity
```

Choose **Try sample** to keep the camera off. Take a shot, tap the sun and copy `#FF4F27`. To test an update, change the sun color in `modules/camera/android/Sample.kt` and repeat the commands. The new color should appear after reinstalling.

Choose **Retake**, then **Return to camera**. Denying access should offer **Open Settings** and keep the sample available. Granting access should start a live rear preview. Press Home during a countdown and reopen Frame to check that the camera restarts without taking a shot.

## Try it on Linux

From this directory, use an x86-64 Linux toolchain with the GTK 4.14
and GStreamer development files and the Exact native module SDK.
The SDK needs the combined clipboard and camera lockfile.

```sh
exact check linux
exact build linux --release --version 0.1.0
```

Run the resulting executable beside its `app.exact` file.
Choose **Try sample** to leave the camera off. Turn on **Grid** and
**3 sec**, press the shutter and click the sun. Copy the color and
paste it into a text field. Expect `#FF4F27`.

Choose **Retake**, **Return to camera** and **Enable camera** to
request a live preview through the desktop portal. The preview uses
PipeWire and the camera's own focus settings. The shutter captures
the visible crop and releases the camera. Switch windows during
the countdown to cancel the shot. Return to Frame and choose
**Enable camera** to request another preview.

## How it fits together

- `app.contract` owns the controls, selection and clipboard action.
- `app.json` selects the local package and the shared clipboard writer. It declares the camera purpose and grants.
- `modules/camera/module.contract` declares a permission request, the preview view, its events and its commands.
- `modules/camera/ios` implements the provider with AVFoundation. The mounted view owns the capture session. It ignores a late result after an interruption or unmount.
- `modules/camera/android` uses Camera2. The shutter freezes the visible preview without the grid or focus marker. The provider releases the camera on capture, pause and unmount.
- `modules/camera/linux` draws the sample, grid and timer in GTK. It hides the picture on focus loss and discards the shot on retake or unmount.
