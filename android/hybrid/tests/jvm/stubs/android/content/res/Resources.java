package android.content.res;

public class Resources {
    public static Resources getSystem() { return new Resources(); }
    public AssetManager getAssets() { return new AssetManager(null); }
}
