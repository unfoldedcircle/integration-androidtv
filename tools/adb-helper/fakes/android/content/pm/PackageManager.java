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
import android.content.res.Resources;
import java.util.List;

public abstract class PackageManager {
    public static final int GET_SHARED_LIBRARY_FILES = 0x00000400;

    public static final int PERMISSION_GRANTED = 0;

    public abstract List<ResolveInfo> queryIntentActivities(Intent intent, int flags);

    public abstract int checkPermission(String permName, String packageName);

    public abstract ActivityInfo getActivityInfo(ComponentName component, int flags) throws NameNotFoundException;

    public abstract ApplicationInfo getApplicationInfo(String packageName, int flags) throws NameNotFoundException;

    public abstract Resources getResourcesForApplication(ApplicationInfo app) throws NameNotFoundException;

    public abstract boolean isSafeMode();

    public static class NameNotFoundException extends Exception {
        private static final long serialVersionUID = 1L;
    }
}
