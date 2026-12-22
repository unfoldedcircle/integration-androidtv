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
import android.content.res.Resources;
import java.util.List;

/** SDK, API 1. */
public abstract class PackageManager {
    /** SDK, API 1: the files of the shared libraries of an app, which its resources may need. */
    public static final int GET_SHARED_LIBRARY_FILES = 0x00000400;

    public static final int PERMISSION_GRANTED = 0;

    public abstract List<ResolveInfo> queryIntentActivities(Intent intent, int flags);

    /** Whether a package holds a permission: {@link #PERMISSION_GRANTED} or not. It asks for nothing. */
    public abstract int checkPermission(String permName, String packageName);

    public abstract ActivityInfo getActivityInfo(ComponentName component, int flags) throws NameNotFoundException;

    public abstract ApplicationInfo getApplicationInfo(String packageName, int flags) throws NameNotFoundException;

    public abstract Resources getResourcesForApplication(ApplicationInfo app) throws NameNotFoundException;

    /** SDK, API 3: whether the TV was started in safe mode. A question to the system process. */
    public abstract boolean isSafeMode();

    /** SDK, API 1. */
    public static class NameNotFoundException extends Exception {
        private static final long serialVersionUID = 1L;
    }
}
