// A stub of android.content.res.Resources to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.res;

import android.graphics.drawable.Drawable;

/** SDK, API 1. */
public class Resources {
    private Resources() {
        throw new RuntimeException("stub");
    }

    /** SDK, API 21. */
    public Drawable getDrawableForDensity(int id, int density, Theme theme) {
        throw new RuntimeException("stub");
    }

    /** SDK, API 1. The helper passes none. */
    public final class Theme {
        private Theme() {
            throw new RuntimeException("stub");
        }
    }
}
