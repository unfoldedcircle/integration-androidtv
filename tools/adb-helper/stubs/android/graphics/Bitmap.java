// A stub of android.graphics.Bitmap to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.graphics;

import java.io.OutputStream;

/** SDK, API 1. */
public final class Bitmap {
    private Bitmap() {
        throw new RuntimeException("stub");
    }

    public static Bitmap createBitmap(int width, int height, Config config) {
        throw new RuntimeException("stub");
    }

    public static Bitmap createScaledBitmap(Bitmap src, int dstWidth, int dstHeight, boolean filter) {
        throw new RuntimeException("stub");
    }

    public int getWidth() {
        throw new RuntimeException("stub");
    }

    public int getHeight() {
        throw new RuntimeException("stub");
    }

    public boolean compress(CompressFormat format, int quality, OutputStream stream) {
        throw new RuntimeException("stub");
    }

    public void recycle() {
        throw new RuntimeException("stub");
    }

    /** SDK, API 1. Only the value the helper names. */
    public enum Config {
        ARGB_8888
    }

    /** SDK, API 1. Only the values the helper names. */
    public enum CompressFormat {
        JPEG,
        PNG
    }
}
