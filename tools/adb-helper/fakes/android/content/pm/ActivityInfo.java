// A pretend android.content.pm.ActivityInfo for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.pm;

public class ActivityInfo {
    public String packageName;
    public String name;
    public int banner;
    public int icon;
    public ApplicationInfo applicationInfo;

    /** As Android: an activity without a banner of its own has the application's. */
    public final int getBannerResource() {
        return banner != 0 || applicationInfo == null ? banner : applicationInfo.banner;
    }

    public final int getIconResource() {
        return icon != 0 || applicationInfo == null ? icon : applicationInfo.icon;
    }
}
