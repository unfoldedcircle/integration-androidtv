// A stub of android.app.ActivityManager to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.app;

import android.content.ComponentName;
import java.util.List;

/** SDK, API 1. */
public class ActivityManager {
    private ActivityManager() {
        throw new RuntimeException("stub");
    }

    public List<RunningTaskInfo> getRunningTasks(int maxNum) {
        throw new RuntimeException("stub");
    }

    /** SDK, API 1. */
    public static class RunningTaskInfo {
        public ComponentName topActivity;
    }
}
