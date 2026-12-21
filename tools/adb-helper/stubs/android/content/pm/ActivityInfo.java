// A stub of android.content.pm.ActivityInfo to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.pm;

/** SDK, API 1. {@code packageName} and {@code name} are fields of its parent PackageItemInfo. */
public class ActivityInfo {
    public String packageName;
    public String name;

    /** SDK, API 20, of its parent ComponentInfo. */
    public final int getBannerResource() {
        throw new RuntimeException("stub");
    }
}
