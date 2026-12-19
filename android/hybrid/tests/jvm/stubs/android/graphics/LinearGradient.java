package android.graphics;

public class LinearGradient extends Shader {
    public final float x0;
    public final float y0;
    public final float x1;
    public final float y1;
    public final int[] colors;
    public final float[] positions;
    public final TileMode tile;

    public LinearGradient(
        float x0,
        float y0,
        float x1,
        float y1,
        int[] colors,
        float[] positions,
        TileMode tile
    ) {
        if (colors == null || colors.length < 2) {
            throw new IllegalArgumentException("LinearGradient requires at least 2 colors");
        }
        if (positions != null && positions.length != colors.length) {
            throw new IllegalArgumentException("LinearGradient colors and positions length mismatch");
        }
        this.x0 = x0;
        this.y0 = y0;
        this.x1 = x1;
        this.y1 = y1;
        this.colors = colors.clone();
        if (positions != null) {
            this.positions = positions.clone();
        } else {
            this.positions = new float[colors.length];
            for (int i = 0; i < colors.length; i++) {
                this.positions[i] = (float) i / (float) (colors.length - 1);
            }
        }
        this.tile = tile;
    }

    public LinearGradient(
        float x0,
        float y0,
        float x1,
        float y1,
        int color0,
        int color1,
        TileMode tile
    ) {
        this(x0, y0, x1, y1, new int[] {color0, color1}, null, tile);
    }

    @Override
    int sample(float x, float y) {
        float dx = x1 - x0;
        float dy = y1 - y0;
        float lenSq = dx * dx + dy * dy;
        if (lenSq <= 0f) {
            return colors[colors.length - 1];
        }
        float t = ((x - x0) * dx + (y - y0) * dy) / lenSq;
        if (t <= positions[0]) return colors[0];
        int last = colors.length - 1;
        if (t >= positions[last]) return colors[last];
        for (int i = 0; i < last; i++) {
            float p0 = positions[i];
            float p1 = positions[i + 1];
            if (t <= p1) {
                float span = p1 - p0;
                if (span <= 0f) return colors[i + 1];
                float f = (t - p0) / span;
                return lerpArgb(colors[i], colors[i + 1], f);
            }
        }
        return colors[last];
    }

    private static int lerpArgb(int c0, int c1, float f) {
        int a0 = (c0 >>> 24) & 0xFF;
        int r0 = (c0 >>> 16) & 0xFF;
        int g0 = (c0 >>> 8) & 0xFF;
        int b0 = c0 & 0xFF;
        int a1 = (c1 >>> 24) & 0xFF;
        int r1 = (c1 >>> 16) & 0xFF;
        int g1 = (c1 >>> 8) & 0xFF;
        int b1 = c1 & 0xFF;
        int a = Math.round(a0 + (a1 - a0) * f);
        int r = Math.round(r0 + (r1 - r0) * f);
        int g = Math.round(g0 + (g1 - g0) * f);
        int b = Math.round(b0 + (b1 - b0) * f);
        return (a << 24) | (r << 16) | (g << 8) | b;
    }
}
