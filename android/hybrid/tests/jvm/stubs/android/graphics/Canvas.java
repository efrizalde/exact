package android.graphics;

import java.util.ArrayDeque;
import java.util.Deque;

/**
 * Software RGBA8888 Android Canvas implementation for deterministic JVM pixel compositing tests,
 * accurately modeling `save`, `restoreToCount`, `translate`, `scale`, `rotate`, `clipRect`,
 * `saveLayerAlpha` (isolated offscreen alpha layer), `PorterDuff.Mode.CLEAR`, and `SRC_OVER`.
 */
public class Canvas {
    private static final class Frame {
        final Matrix matrix;
        final float clipL, clipT, clipR, clipB;
        final int[] layerPixels;
        final int layerAlpha;

        Frame(Matrix matrix, float cl, float ct, float cr, float cb, int[] layerPixels, int layerAlpha) {
            this.matrix = new Matrix(matrix);
            this.clipL = cl;
            this.clipT = ct;
            this.clipR = cr;
            this.clipB = cb;
            this.layerPixels = layerPixels;
            this.layerAlpha = layerAlpha;
        }
    }

    private final int width;
    private final int height;
    private int[] activePixels;
    private Matrix matrix = new Matrix();
    private float clipL, clipT, clipR, clipB;
    private final Deque<Frame> stack = new ArrayDeque<>();

    public Canvas() {
        this(256, 256, new int[256 * 256]);
    }

    public Canvas(Bitmap bitmap) {
        this(bitmap.getWidth(), bitmap.getHeight(), bitmap.pixels);
    }

    private Canvas(int width, int height, int[] pixels) {
        this.width = width;
        this.height = height;
        this.activePixels = pixels;
        this.clipL = 0f;
        this.clipT = 0f;
        this.clipR = width;
        this.clipB = height;
    }

    public boolean isHardwareAccelerated() {
        return false;
    }

    public int save() {
        int count = stack.size() + 1;
        stack.push(new Frame(matrix, clipL, clipT, clipR, clipB, null, 255));
        return count;
    }

    public int saveLayerAlpha(float left, float top, float right, float bottom, int alpha) {
        int count = stack.size() + 1;
        int[] parent = activePixels;
        stack.push(new Frame(matrix, clipL, clipT, clipR, clipB, parent, Math.max(0, Math.min(255, alpha))));
        activePixels = new int[width * height];
        return count;
    }

    public void restoreToCount(int saveCount) {
        while (stack.size() >= saveCount) {
            Frame f = stack.pop();
            if (f.layerPixels != null) {
                compositeOver(f.layerPixels, activePixels, f.layerAlpha);
                activePixels = f.layerPixels;
            }
            matrix = f.matrix;
            clipL = f.clipL;
            clipT = f.clipT;
            clipR = f.clipR;
            clipB = f.clipB;
        }
    }

    public void translate(float dx, float dy) {
        matrix.preTranslate(dx, dy);
    }

    public void scale(float sx, float sy, float px, float py) {
        matrix.preScale(sx, sy, px, py);
    }

    public void rotate(float degrees, float px, float py) {
        matrix.preRotate(degrees, px, py);
    }

    public boolean clipRect(float left, float top, float right, float bottom) {
        RectF r = new RectF(left, top, right, bottom);
        matrix.mapRect(r);
        clipL = Math.max(clipL, r.left);
        clipT = Math.max(clipT, r.top);
        clipR = Math.min(clipR, r.right);
        clipB = Math.min(clipB, r.bottom);
        return clipR > clipL && clipB > clipT;
    }

    public void drawRect(float left, float top, float right, float bottom, Paint paint) {
        drawQuad(left, top, right, bottom, null, paint);
    }

    public void drawRoundRect(float left, float top, float right, float bottom, float rx, float ry, Paint paint) {
        float[] radii = (rx > 0f && ry > 0f) ? new float[] {rx, ry, rx, ry, rx, ry, rx, ry} : null;
        drawQuad(left, top, right, bottom, radii, paint);
    }

    public void drawPath(Path path, Paint paint) {
        if (path != null && path.hasRoundRect) {
            drawQuad(path.left, path.top, path.right, path.bottom, path.radii, paint);
        }
    }

    private static boolean insideRoundRect(float x, float y, float l, float t, float r, float b, float[] radii) {
        if (radii == null) return true;
        float w = r - l;
        float h = b - t;
        float maxRx = w * 0.5f;
        float maxRy = h * 0.5f;
        float tlX = Math.min(Math.max(radii[0], 0f), maxRx);
        float tlY = Math.min(Math.max(radii[1], 0f), maxRy);
        if (tlX > 0f && tlY > 0f && x < l + tlX && y < t + tlY) {
            float nx = (l + tlX - x) / tlX;
            float ny = (t + tlY - y) / tlY;
            if (nx * nx + ny * ny > 1f) return false;
        }
        float trX = Math.min(Math.max(radii[2], 0f), maxRx);
        float trY = Math.min(Math.max(radii[3], 0f), maxRy);
        if (trX > 0f && trY > 0f && x > r - trX && y < t + trY) {
            float nx = (x - (r - trX)) / trX;
            float ny = (t + trY - y) / trY;
            if (nx * nx + ny * ny > 1f) return false;
        }
        float brX = Math.min(Math.max(radii[4], 0f), maxRx);
        float brY = Math.min(Math.max(radii[5], 0f), maxRy);
        if (brX > 0f && brY > 0f && x > r - brX && y > b - brY) {
            float nx = (x - (r - brX)) / brX;
            float ny = (y - (b - brY)) / brY;
            if (nx * nx + ny * ny > 1f) return false;
        }
        float blX = Math.min(Math.max(radii[6], 0f), maxRx);
        float blY = Math.min(Math.max(radii[7], 0f), maxRy);
        if (blX > 0f && blY > 0f && x < l + blX && y > b - blY) {
            float nx = (l + blX - x) / blX;
            float ny = (y - (b - blY)) / blY;
            if (nx * nx + ny * ny > 1f) return false;
        }
        return true;
    }

    private void drawQuad(float left, float top, float right, float bottom, float[] radii, Paint paint) {
        Matrix inv = new Matrix();
        if (!matrix.invert(inv)) return;
        RectF mapped = new RectF(left, top, right, bottom);
        matrix.mapRect(mapped);
        int x0 = Math.max(0, (int) Math.floor(Math.max(mapped.left, clipL)));
        int y0 = Math.max(0, (int) Math.floor(Math.max(mapped.top, clipT)));
        int x1 = Math.min(width, (int) Math.ceil(Math.min(mapped.right, clipR)));
        int y1 = Math.min(height, (int) Math.ceil(Math.min(mapped.bottom, clipB)));
        boolean isClear = paint != null && paint.getXfermode() instanceof PorterDuffXfermode
            && ((PorterDuffXfermode) paint.getXfermode()).mode == PorterDuff.Mode.CLEAR;
        Shader shader = paint != null ? paint.getShader() : null;
        int solidColor = paint != null ? paint.getColor() : 0;
        float[] pt = new float[2];
        for (int y = y0; y < y1; y++) {
            for (int x = x0; x < x1; x++) {
                pt[0] = x + 0.5f;
                pt[1] = y + 0.5f;
                inv.mapPoints(pt);
                if (pt[0] < left || pt[0] > right || pt[1] < top || pt[1] > bottom) continue;
                if (!insideRoundRect(pt[0], pt[1], left, top, right, bottom, radii)) continue;
                int idx = y * width + x;
                if (isClear) {
                    activePixels[idx] = 0;
                } else {
                    int srcColor = shader != null ? shader.sample(pt[0], pt[1]) : solidColor;
                    activePixels[idx] = blendSrcOver(activePixels[idx], srcColor);
                }
            }
        }
    }

    private static void compositeOver(int[] dst, int[] src, int layerAlpha) {
        float la = layerAlpha / 255f;
        for (int i = 0; i < dst.length; i++) {
            int s = src[i];
            int sa = (s >>> 24) & 0xFF;
            if (sa == 0) continue;
            int effSa = Math.round(sa * la);
            int modulated = (effSa << 24) | (s & 0x00FFFFFF);
            dst[i] = blendSrcOver(dst[i], modulated);
        }
    }

    private static int blendSrcOver(int dst, int src) {
        float sa = ((src >>> 24) & 0xFF) / 255f;
        if (sa <= 0f) return dst;
        if (sa >= 1f) return src;
        float sr = ((src >>> 16) & 0xFF) / 255f;
        float sg = ((src >>> 8) & 0xFF) / 255f;
        float sb = (src & 0xFF) / 255f;

        float da = ((dst >>> 24) & 0xFF) / 255f;
        float dr = ((dst >>> 16) & 0xFF) / 255f;
        float dg = ((dst >>> 8) & 0xFF) / 255f;
        float db = (dst & 0xFF) / 255f;

        float outA = sa + da * (1f - sa);
        if (outA <= 0f) return 0;
        float outR = (sr * sa + dr * da * (1f - sa)) / outA;
        float outG = (sg * sa + dg * da * (1f - sa)) / outA;
        float outB = (sb * sa + db * da * (1f - sa)) / outA;
        return (Math.round(outA * 255f) << 24)
            | (Math.round(outR * 255f) << 16)
            | (Math.round(outG * 255f) << 8)
            | Math.round(outB * 255f);
    }
}
