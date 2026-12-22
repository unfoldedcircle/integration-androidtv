// A pretend android.fake.Picture for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.fake;

import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import java.util.ArrayList;
import java.util.List;

/** A drawable of a size, which records at which size it was drawn. */
public final class Picture extends Drawable {
    private final int width;
    private final int height;
    public final List<String> drawn = new ArrayList<String>();
    /** An adaptive icon, as most apps have one: Android reads its mask through the process's application. */
    public boolean adaptive;
    private int boundsWidth;
    private int boundsHeight;

    public Picture(int width, int height) {
        this.width = width;
        this.height = height;
    }

    @Override
    public void draw(Canvas canvas) {
        drawn.add(boundsWidth + "x" + boundsHeight + " on " + canvas.bitmap.getWidth() + "x"
                + canvas.bitmap.getHeight());
    }

    @Override
    public void setBounds(int left, int top, int right, int bottom) {
        boundsWidth = right - left;
        boundsHeight = bottom - top;
    }

    @Override
    public int getIntrinsicWidth() {
        return width;
    }

    @Override
    public int getIntrinsicHeight() {
        return height;
    }
}
