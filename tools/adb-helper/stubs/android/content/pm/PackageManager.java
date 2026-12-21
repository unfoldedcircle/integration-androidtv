// A stub of android.content.pm.PackageManager to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content.pm;

import android.content.ComponentName;
import android.content.Intent;
import android.graphics.drawable.Drawable;
import java.util.List;

/** SDK, API 1. */
public abstract class PackageManager {
    public abstract List<ResolveInfo> queryIntentActivities(Intent intent, int flags);

    /** SDK, API 20. */
    public abstract Drawable getActivityBanner(ComponentName activityName) throws NameNotFoundException;

    /** SDK, API 20. */
    public abstract Drawable getApplicationBanner(String packageName) throws NameNotFoundException;

    public abstract Drawable getActivityIcon(ComponentName activityName) throws NameNotFoundException;

    public abstract Drawable getApplicationIcon(String packageName) throws NameNotFoundException;

    /** SDK, API 1. */
    public static class NameNotFoundException extends Exception {
        private static final long serialVersionUID = 1L;
    }
}
