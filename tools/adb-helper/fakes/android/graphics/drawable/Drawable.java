// A pretend android.graphics.drawable.Drawable for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.graphics.drawable;

import android.graphics.Canvas;

public abstract class Drawable {
    public abstract void draw(Canvas canvas);

    public abstract void setBounds(int left, int top, int right, int bottom);

    public abstract int getIntrinsicWidth();

    public abstract int getIntrinsicHeight();
}
