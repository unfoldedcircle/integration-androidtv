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

    public final int getBannerResource() {
        return banner;
    }
}
