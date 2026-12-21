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
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.drawable.Drawable;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/** The package manager: answers from {@link World}. */
public final class Packages extends PackageManager {
    @Override
    public List<ResolveInfo> queryIntentActivities(Intent intent, int flags) {
        World.call("queryIntentActivities " + intent.action + " " + intent.categories + " " + flags);
        synchronized (World.class) {
            return new ArrayList<ResolveInfo>(World.launcher);
        }
    }

    private static Drawable find(Map<String, Drawable> images, String key, String packageName)
            throws NameNotFoundException {
        synchronized (World.class) {
            boolean known = false;
            for (ResolveInfo info : World.launcher) {
                known |= info.activityInfo.packageName.equals(packageName);
            }
            if (!known) {
                throw new NameNotFoundException();
            }
            // As Android: an activity without an image of its own has the application's.
            Drawable image = images.get(key);
            return image != null ? image : images.get(packageName);
        }
    }

    @Override
    public Drawable getActivityBanner(ComponentName activityName) throws NameNotFoundException {
        return find(World.banners, activityName.getPackageName() + "/" + activityName.getClassName(),
                activityName.getPackageName());
    }

    @Override
    public Drawable getApplicationBanner(String packageName) throws NameNotFoundException {
        return find(World.banners, packageName, packageName);
    }

    @Override
    public Drawable getActivityIcon(ComponentName activityName) throws NameNotFoundException {
        return find(World.icons, activityName.getPackageName() + "/" + activityName.getClassName(),
                activityName.getPackageName());
    }

    @Override
    public Drawable getApplicationIcon(String packageName) throws NameNotFoundException {
        return find(World.icons, packageName, packageName);
    }
}
