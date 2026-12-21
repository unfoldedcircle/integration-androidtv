// The app in front and whether the TV is in use (design D13).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.app.ActivityManager;
import android.content.ComponentName;
import android.os.PowerManager;

import com.unfoldedcircle.adbhelper.core.Front;

import java.util.List;

/** Asks the activity manager for the top task and the power manager whether the TV is interactive. */
final class Foreground {
    private final ActivityManager activities;
    private final PowerManager power;

    Foreground(ActivityManager activities, PowerManager power) {
        this.activities = activities;
        this.power = power;
    }

    /** Whether Android tells the helper a task at all; without the shell's right to see tasks it tells none. */
    boolean tellsTasks() {
        List<ActivityManager.RunningTaskInfo> tasks = activities.getRunningTasks(1);
        return tasks != null && !tasks.isEmpty();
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
