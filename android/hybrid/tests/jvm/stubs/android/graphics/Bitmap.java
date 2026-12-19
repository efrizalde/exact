package android.graphics;

public class Bitmap {
    public enum Config {
        ARGB_8888
    }

    private final int width;
    private final int height;
    final int[] pixels;

    private Bitmap(int width, int height) {
        this.width = width;
        this.height = height;
        this.pixels = new int[width * height];
    }

    public static Bitmap createBitmap(int width, int height, Config config) {
        return new Bitmap(width, height);
    }

    public void prepareToDraw() {}

    public int getWidth() {
        return width;
    }

    public int getHeight() {
        return height;
    }

    public int getPixel(int x, int y) {
        return pixels[y * width + x];
    }

    public void setPixel(int x, int y, int color) {
        pixels[y * width + x] = color;
    }
}
