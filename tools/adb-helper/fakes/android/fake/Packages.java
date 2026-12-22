// A pretend android.fake.Packages for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.fake;

import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.content.res.Resources;

import java.util.ArrayList;
import java.util.List;

/** The package manager: answers from {@link World}. */
public final class Packages extends PackageManager {
    @Override
    public List<ResolveInfo> queryIntentActivities(Intent intent, int flags) {
        World.call("queryIntentActivities " + intent.action + " " + intent.categories + " " + flags);
        World.system();
        synchronized (World.class) {
            return new ArrayList<ResolveInfo>(World.launcher);
        }
    }

    @Override
    public int checkPermission(String permName, String packageName) {
        World.call("checkPermission " + permName + " " + packageName);
        boolean held = "android.permission.REAL_GET_TASKS".equals(permName) && "com.android.shell".equals(packageName)
                && World.seesTasks;
        return held ? PERMISSION_GRANTED : -1;
    }

    /** An app is one with an activity in the launcher. */
    private static void known(String packageName) throws NameNotFoundException {
        for (ResolveInfo info : World.launcher) {
            if (info.activityInfo.packageName.equals(packageName)) {
                return;
            }
        }
        throw new NameNotFoundException();
    }

    @Override
    public ActivityInfo getActivityInfo(ComponentName component, int flags) throws NameNotFoundException {
        synchronized (World.class) {
            known(component.getPackageName());
            String key = component.getPackageName() + "/" + component.getClassName();
            ActivityInfo info = new ActivityInfo();
            info.packageName = component.getPackageName();
            info.name = component.getClassName();
            info.banner = World.resource(World.banners, key);
            info.icon = World.resource(World.icons, key);
            info.applicationInfo = getApplicationInfo(component.getPackageName(), flags);
            return info;
        }
    }

    @Override
    public ApplicationInfo getApplicationInfo(String packageName, int flags) throws NameNotFoundException {
        synchronized (World.class) {
            known(packageName);
            ApplicationInfo info = new ApplicationInfo();
            info.packageName = packageName;
            info.banner = World.resource(World.banners, packageName);
            info.icon = World.resource(World.icons, packageName);
            return info;
        }
    }

    @Override
    public boolean isSafeMode() {
        World.system();
        return false;
    }

    @Override
    public Resources getResourcesForApplication(ApplicationInfo app) throws NameNotFoundException {
        synchronized (World.class) {
            known(app.packageName);
        }
        return new Resources(app.packageName);
    }
}
