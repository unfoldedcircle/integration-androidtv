// A stub of android.content.Intent to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content;

/** SDK, API 1. */
public class Intent {
    public static final String ACTION_MAIN = "android.intent.action.MAIN";
    /** SDK, API 21. */
    public static final String CATEGORY_LEANBACK_LAUNCHER = "android.intent.category.LEANBACK_LAUNCHER";

    public Intent(String action) {
        throw new RuntimeException("stub");
    }

    public Intent addCategory(String category) {
        throw new RuntimeException("stub");
    }
}
