// A pretend android.graphics.Canvas for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.graphics;

public class Canvas {
    public final Bitmap bitmap;

    public Canvas(Bitmap bitmap) {
        if (bitmap.isRecycled()) {
            throw new IllegalStateException("a recycled bitmap");
        }
        this.bitmap = bitmap;
    }
}
