// A pretend android.content.pm.ResolveInfo for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.pm;

public class ResolveInfo {
    public ActivityInfo activityInfo;
    /** The name the app has in the TV's language; {@code null} for an app whose resources cannot be read. */
    public String label;

    public CharSequence loadLabel(PackageManager pm) {
        if (label == null) {
            throw new IllegalStateException("the resources of the app cannot be read");
        }
        return label;
    }
}
