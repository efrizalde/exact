package android.graphics;

import android.content.res.AssetManager;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import javax.imageio.ImageIO;

// Use the JVM's PNG reader for bundled assets and app files. Android's target sizing is outside this test.
public class ImageDecoder {
    public record Source(File file, byte[] bytes) {}
    public static class ImageInfo {}
    public interface OnHeaderDecodedListener {
        void onHeaderDecoded(ImageDecoder decoder, ImageInfo info, Source source);
    }

    public static Source createSource(AssetManager assets, String path) {
        return new Source(new File(assets.root(), path), null);
    }

    public static Source createSource(ByteBuffer buffer) {
        byte[] bytes = new byte[buffer.remaining()];
        buffer.get(bytes);
        return new Source(null, bytes);
    }

    public static Bitmap decodeBitmap(Source source, OnHeaderDecodedListener listener) throws IOException {
        var image = source.file() != null
            ? ImageIO.read(source.file())
            : ImageIO.read(new ByteArrayInputStream(source.bytes()));
        if (image == null) throw new IOException("invalid image");
        return Bitmap.createBitmap(image.getWidth(), image.getHeight(), Bitmap.Config.ARGB_8888);
    }
}
