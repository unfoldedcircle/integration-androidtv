// A pretend android.content.res.Resources for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.res;

import android.fake.World;
import android.graphics.drawable.Drawable;

/** The resources of one app: its images, by the numbers {@link World} gave them. */
public class Resources {
    private final String packageName;

    public Resources(String packageName) {
        this.packageName = packageName;
    }

    public Drawable getDrawableForDensity(int id, int density, Theme theme) {
        World.call("getDrawableForDensity " + packageName + " " + density);
        Drawable drawable = World.drawable(packageName, id);
        if (drawable == null) {
            throw new IllegalStateException("Resource ID #0x" + Integer.toHexString(id));
        }
        return drawable;
    }

    public final class Theme {
        private Theme() {
        }
    }
}
