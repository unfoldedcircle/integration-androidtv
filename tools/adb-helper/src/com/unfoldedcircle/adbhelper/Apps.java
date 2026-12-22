// The apps of the TV's launcher with their names and images (design D10, D11).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.content.res.Resources;
import android.graphics.drawable.Drawable;

import com.unfoldedcircle.adbhelper.core.App;
import com.unfoldedcircle.adbhelper.core.Gone;
import com.unfoldedcircle.adbhelper.core.Picture;
import com.unfoldedcircle.adbhelper.core.Pictures;
import com.unfoldedcircle.adbhelper.core.Server;

import java.util.ArrayList;
import java.util.List;

/** Asks the package manager. */
final class Apps {
    /** The density a banner is asked at: the banner of a TV app is 320 x 180 pixels at it (xhdpi). */
    static final int BANNER_DENSITY = 320;
    /** The density an icon is asked at: the icon of an app is 192 x 192 pixels at it (xxxhdpi). */
    static final int ICON_DENSITY = 640;

    private final PackageManager packages;
    private final Gone gone;

    Apps(PackageManager packages, Gone gone) {
        this.packages = packages;
        this.gone = gone;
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
                gone.check(e);
            }
            apps.add(new App(activity.packageName, activity.name, label, banner));
        }
        return apps;
    }

    /**
     * The banner or the icon of an activity, or of the application when no activity is named. An activity
     * without one of its own has the application's.
     *
     * <p>The image is taken from the app's resources at a density that is named. The helper's process has
     * no configuration of the TV: asked without a density, Android picks the image for the lowest density,
     * a quarter of the pixels of a banner and a sixteenth of those of an icon, and enlarges it.
     *
     * @return the image as PNG, or {@code null} when the app is not there or has no image of that kind
     */
    Picture image(String packageName, String activity, boolean banner) throws Exception {
        Drawable drawable;
        try {
            ApplicationInfo application;
            int id;
            if (activity == null) {
                application = packages.getApplicationInfo(packageName, PackageManager.GET_SHARED_LIBRARY_FILES);
                id = application == null ? 0 : banner ? application.banner : application.icon;
            } else {
                ActivityInfo info = packages.getActivityInfo(new ComponentName(packageName, activity),
                        PackageManager.GET_SHARED_LIBRARY_FILES);
                application = info == null ? null : info.applicationInfo;
                id = info == null ? 0 : banner ? info.getBannerResource() : info.getIconResource();
            }
            if (application == null || id == 0) {
                return null;
            }
            Resources resources = packages.getResourcesForApplication(application);
            drawable = resources.getDrawableForDensity(id, banner ? BANNER_DENSITY : ICON_DENSITY, null);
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
