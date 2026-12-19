# Android canvas accessibility

Run from the repository root with Kotlin 2, JDK 17 or newer and the Android 36 SDK.
Set `KOTLIN_HOME` to the compiler distribution and put the SDK build tools and
platform tools on `PATH`.

The JVM check exercises fractional offsets near the end of a page. The device
check uses the hybrid host's no-image selection. Its activity renders a small
shop scene in a separate process. The test reads Android's tree, presses through
a label's parent and scrolls through the containing panel. It needs no native
library or network.

```sh
set -eu
out=$(mktemp -d)
sdk=$ANDROID_HOME/platforms/android-36/android.jar
std=$KOTLIN_HOME/lib/kotlin-stdlib.jar
host=android/hybrid/app/src/main/java/exact/android
probe=android/hybrid/tests/assistive
set --
for file in "$host"/*.kt; do
    [ "$file" = "$host/Tier2Shaper.kt" ] || set -- "$@" "$file"
done
kotlinc -jvm-target 17 -classpath "$sdk" -d "$out/test.jar" "$@" \
    "$host/dialogs/SheetDetentState.kt" "$probe/CanvasProbe.kt" android/hybrid/tests/jvm/AccessibilityScrollTest.kt
java -cp "$out/test.jar:$sdk:$std" exact.android.AccessibilityScrollTest
d8 --lib "$sdk" --min-api 29 --output "$out" "$out/test.jar" "$std"
aapt2 link -I "$sdk" --manifest "$probe/AndroidManifest.xml" -o "$out/probe.apk"
(cd "$out" && zip -q probe.apk classes.dex)
keytool -genkeypair -alias test -keyalg RSA -keystore "$out/keys" -storepass testonly -dname CN=Test
apksigner sign --ks "$out/keys" --ks-pass pass:testonly --out "$out/signed.apk" "$out/probe.apk"
adb install -t "$out/signed.apk"
trap 'adb uninstall org.exact.canvasprobe' EXIT
adb shell am instrument -w org.exact.canvasprobe/exact.android.CanvasProbe | tee "$out/result"
grep -q 'result=passed' "$out/result"
```
