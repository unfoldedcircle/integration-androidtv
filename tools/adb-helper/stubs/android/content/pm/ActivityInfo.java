// A stub of android.content.pm.ActivityInfo to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.pm;

/**
 * SDK, API 1. {@code packageName} and {@code name} are fields of its parent PackageItemInfo,
 * {@code applicationInfo} is one of its parent ComponentInfo.
 */
public class ActivityInfo {
    public String packageName;
    public String name;
    public ApplicationInfo applicationInfo;

    /** SDK, API 20, of its parent ComponentInfo: the activity's banner, else the application's, else 0. */
    public final int getBannerResource() {
        throw new RuntimeException("stub");
    }

    /** SDK, API 1, of its parent ComponentInfo: the activity's icon, else the application's, else 0. */
    public final int getIconResource() {
        throw new RuntimeException("stub");
    }
}
