// A stub of android.content.pm.ResolveInfo to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.pm;

/** SDK, API 1. */
public class ResolveInfo {
    public ActivityInfo activityInfo;

    public CharSequence loadLabel(PackageManager pm) {
        throw new RuntimeException("stub");
    }
}
