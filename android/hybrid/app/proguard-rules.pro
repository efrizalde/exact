-keep class exact.android.ExactApplication {
    public *;
}
-keep interface exact.android.ExactAppHost {
    public *;
}
-keep interface exact.android.AuthFenceWaker {
    public void onAuthFenceWake();
}
-keep class exact.android.ExactFoldBridge {
    public *;
}
-keep class exact.android.ExactPickerHost
-keep class exact.android.ExactActivity {
    public *;
}
-keep class exact.android.OpenUrlNative {
    public static native <methods>;
}
-keep class exact.android.SettingsNative {
    public native <methods>;
    public java.lang.String setting(java.lang.String, java.lang.String, int);
}
-keep class exact.android.power.WakeNative {
    public static native <methods>;
}
-keep class exact.android.WallClockNative {
    public static native <methods>;
}
-keep class exact.android.ClipboardNative {
    public static native <methods>;
}
-keep class exact.android.Native {
    public static native <methods>;
    public static <methods>;
}
-keep class exact.android.PlacementNative {
    public static native <methods>;
}
-keep class exact.android.LayoutNative {
    public static native <methods>;
}
-keep class exact.android.DialogNative {
    public static native <methods>;
    public static <methods>;
}
-keep class exact.android.DynamicPaletteNative {
    public static native <methods>;
}
-keep class exact.android.TextMeasurer {
    public java.lang.Object tier2Shaper;
    public void measure(java.lang.String, float, int, int, boolean, float, boolean, float, int, float[]);
}
-keepclassmembers class exact.android.PlanTextMeasurer {
    public void measureRuns(java.lang.String, float, int, int, boolean, float, boolean, float, int, float[], byte[]);
}
-keep class exact.android.Tier2Shaper {
    public <methods>;
}
-dontwarn androidx.window.extensions.**
-dontwarn android.net.http.**
-dontwarn kotlin.**
-dontwarn org.jetbrains.**
-dontobfuscate
-keep class dev.exact.shell.ExactWorldSurface {
    private static native <methods>;
    private void onNativeStatus(java.lang.String);
    private void onNativeRecord(java.lang.String);
    private void onNativeHapticsAvailable();
    private byte[] onNativeShapeLine(java.lang.String, float, boolean);
    private byte[] onNativeRasterizeGlyph(int, int, float);
}
-keep class dev.exact.shell.ExactWorldGlyphs {
    *;
}
-keep class exact.android.ExactNativeViewHost
-keep class exact.android.ExactModule
-keep class exact.android.ExactNativeInstance
-keep class exact.android.ExactNativeEvents
-keep interface exact.android.ExactModuleEntry {
    *;
}
-keep class exact.android.app.GeneratedExactModuleEntry {
    public <init>();
}
-keep class exact.android.LocalCalls {
    private native <methods>;
}
-keep class exact.android.app.GeneratedLocalCalls {
    public <init>();
}
-keep class exact.android.app.ExactModuleRelease_*
-keep class exact.android.NativeMeasurement {
    public static native <methods>;
}
