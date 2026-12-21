// A pretend android.content.pm.PackageManager for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.pm;

import android.content.ComponentName;
import android.content.Intent;
import android.graphics.drawable.Drawable;
import java.util.List;

public abstract class PackageManager {
    public abstract List<ResolveInfo> queryIntentActivities(Intent intent, int flags);

    public abstract Drawable getActivityBanner(ComponentName activityName) throws NameNotFoundException;

    public abstract Drawable getApplicationBanner(String packageName) throws NameNotFoundException;

    public abstract Drawable getActivityIcon(ComponentName activityName) throws NameNotFoundException;

    public abstract Drawable getApplicationIcon(String packageName) throws NameNotFoundException;

    public static class NameNotFoundException extends Exception {
        private static final long serialVersionUID = 1L;
    }
}
