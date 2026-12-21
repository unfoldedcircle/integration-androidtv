// The apps of the TV's launcher with their names and images (design D10, D11).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.drawable.Drawable;

import com.unfoldedcircle.adbhelper.core.App;
import com.unfoldedcircle.adbhelper.core.Picture;
import com.unfoldedcircle.adbhelper.core.Pictures;
import com.unfoldedcircle.adbhelper.core.Server;

import java.util.ArrayList;
import java.util.List;

/** Asks the package manager. */
final class Apps {
    private final PackageManager packages;

    Apps(PackageManager packages) {
        this.packages = packages;
    }

    /** Asks which activities the launcher of a TV offers. The intent is a question: it is never sent. */
    List<ResolveInfo> query() {
        Intent launcher = new Intent(Intent.ACTION_MAIN);
        launcher.addCategory(Intent.CATEGORY_LEANBACK_LAUNCHER);
        return packages.queryIntentActivities(launcher, 0);
    }

    /** The activities the launcher of a TV offers, with their names. */
    List<App> list() {
        List<App> apps = new ArrayList<App>();
        List<ResolveInfo> found = query();
        if (found == null) {
            return apps;
        }
        for (ResolveInfo info : found) {
            if (apps.size() == Server.MAX_APPS) {
                break;
            }
            ActivityInfo activity = info == null ? null : info.activityInfo;
            if (activity == null) {
                continue;
            }
            String label = "";
            boolean banner = false;
            try {
                CharSequence loaded = info.loadLabel(packages);
                label = loaded == null ? "" : loaded.toString();
                banner = activity.getBannerResource() != 0;
            } catch (RuntimeException | LinkageError e) {
                // An app whose resources cannot be read is listed without a name.
            }
            apps.add(new App(activity.packageName, activity.name, label, banner));
        }
        return apps;
    }

    /**
     * The banner or the icon of an activity, or of the application when no activity is named. Android
     * gives the application's for an activity without one of its own.
     *
     * @return the image as PNG, or {@code null} when the app is not there or has no banner
     */
    Picture image(String packageName, String activity, boolean banner) throws Exception {
        Drawable drawable;
        try {
            if (banner) {
                drawable = activity == null ? packages.getApplicationBanner(packageName)
                        : packages.getActivityBanner(new ComponentName(packageName, activity));
            } else {
                drawable = activity == null ? packages.getApplicationIcon(packageName)
                        : packages.getActivityIcon(new ComponentName(packageName, activity));
            }
        } catch (PackageManager.NameNotFoundException e) {
            return null;
        }
        if (drawable == null) {
            return null;
        }
        if (banner) {
            return Draw.drawable(drawable, Pictures.BANNER_WIDTH, Pictures.BANNER_HEIGHT);
        }
        return Draw.drawable(drawable, Pictures.ICON_SIZE, Pictures.ICON_SIZE);
    }
}
