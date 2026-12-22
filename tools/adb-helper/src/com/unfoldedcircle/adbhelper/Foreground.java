// The app in front and whether the TV is in use (design D13).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.app.ActivityManager;
import android.content.ComponentName;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.PowerManager;

import com.unfoldedcircle.adbhelper.core.Front;

import java.util.List;

/** Asks the activity manager for the top task and the power manager whether the TV is interactive. */
final class Foreground {
    /** Android 11, the last version that tells a caller without the right the home task in place of none. */
    private static final int API_30 = 30;
    /** The right to see the tasks of other apps, which the shell's package holds on a TV as Android is built. */
    private static final String SEE_TASKS = "android.permission.REAL_GET_TASKS";

    private final ActivityManager activities;
    private final PowerManager power;
    private final PackageManager packages;

    Foreground(ActivityManager activities, PowerManager power, PackageManager packages) {
        this.activities = activities;
        this.power = power;
        this.packages = packages;
    }

    /**
     * Whether Android tells the helper the task in front. To a caller without the right to see tasks,
     * Android 12 and later tell no task. Android 11 and earlier tell the home task whatever is in front:
     * there the task told says nothing, so the helper looks up whether the shell's package holds the
     * right. It only looks: it asks for no right.
     */
    boolean tellsTasks() {
        List<ActivityManager.RunningTaskInfo> tasks = activities.getRunningTasks(1);
        if (tasks == null || tasks.isEmpty()) {
            return false;
        }
        if (Build.VERSION.SDK_INT > API_30) {
            return true;
        }
        return packages != null
                && packages.checkPermission(SEE_TASKS, Shell.PACKAGE) == PackageManager.PERMISSION_GRANTED;
    }

    Front read() {
        String packageName = "";
        String activity = "";
        List<ActivityManager.RunningTaskInfo> tasks = activities.getRunningTasks(1);
        if (tasks != null && !tasks.isEmpty() && tasks.get(0) != null) {
            ComponentName top = tasks.get(0).topActivity;
            if (top != null) {
                packageName = top.getPackageName();
                activity = top.getClassName();
            }
        }
        return new Front(packageName, activity, power.isInteractive());
    }
}
