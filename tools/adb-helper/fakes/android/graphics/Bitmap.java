// A pretend android.graphics.Bitmap for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.graphics;

import android.fake.World;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/** A bitmap is its size. It is encoded to a number of bytes a test sets, which tell how it was encoded. */
public final class Bitmap {
    private final int width;
    private final int height;
    private boolean recycled;
    /** How many bitmaps were created and not recycled. */
    public static int alive;

    private Bitmap(int width, int height) {
        if (World.noBitmaps) {
            throw new IllegalStateException("no bitmaps on this TV");
        }
        if (width <= 0 || height <= 0) {
            throw new IllegalArgumentException("width and height must be > 0");
        }
        this.width = width;
        this.height = height;
        synchronized (Bitmap.class) {
            alive++;
        }
    }

    /** For a test: the bitmap an app put into its metadata. */
    public static Bitmap of(int width, int height) {
        Bitmap bitmap = new Bitmap(width, height);
        synchronized (Bitmap.class) {
            alive--;
        }
        return bitmap;
    }

    public static Bitmap createBitmap(int width, int height, Config config) {
        return new Bitmap(width, height);
    }

    public static Bitmap createScaledBitmap(Bitmap src, int dstWidth, int dstHeight, boolean filter) {
        if (src.recycled) {
            throw new IllegalStateException("a recycled bitmap");
        }
        return new Bitmap(dstWidth, dstHeight);
    }

    public int getWidth() {
        return width;
    }

    public int getHeight() {
        return height;
    }

    public boolean compress(CompressFormat format, int quality, OutputStream stream) {
        if (recycled) {
            throw new IllegalStateException("a recycled bitmap");
        }
        byte[] text = (format + " " + width + "x" + height + " q" + quality + " ")
                .getBytes(StandardCharsets.US_ASCII);
        int size = Math.max(text.length, width * height * World.bytesPerPixel);
        byte[] bytes = new byte[size];
        System.arraycopy(text, 0, bytes, 0, text.length);
        try {
            stream.write(bytes);
        } catch (IOException e) {
            return false;
        }
        return true;
    }

    public void recycle() {
        if (!recycled) {
            recycled = true;
            synchronized (Bitmap.class) {
                alive--;
            }
        }
    }

    public boolean isRecycled() {
        return recycled;
    }

    public enum Config {
        ARGB_8888
    }

    public enum CompressFormat {
        JPEG,
        PNG
    }
}
