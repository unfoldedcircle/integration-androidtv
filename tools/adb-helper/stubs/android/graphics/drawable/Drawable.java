// A stub of android.graphics.drawable.Drawable to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.graphics.drawable;

import android.graphics.Canvas;

/** SDK, API 1. */
public abstract class Drawable {
    public abstract void draw(Canvas canvas);

    public void setBounds(int left, int top, int right, int bottom) {
        throw new RuntimeException("stub");
    }

    public int getIntrinsicWidth() {
        throw new RuntimeException("stub");
    }

    public int getIntrinsicHeight() {
        throw new RuntimeException("stub");
    }
}
