// A pretend android.content.Intent for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content;

import java.util.ArrayList;
import java.util.List;

public class Intent {
    public static final String ACTION_MAIN = "android.intent.action.MAIN";
    public static final String CATEGORY_LEANBACK_LAUNCHER = "android.intent.category.LEANBACK_LAUNCHER";

    public final String action;
    public final List<String> categories = new ArrayList<String>();

    public Intent(String action) {
        this.action = action;
    }

    public Intent addCategory(String category) {
        categories.add(category);
        return this;
    }
}
