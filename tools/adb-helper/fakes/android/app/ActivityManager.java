// A pretend android.app.ActivityManager for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.app;

import android.content.ComponentName;
import android.fake.World;
import java.util.ArrayList;
import java.util.List;

public class ActivityManager {
    public List<RunningTaskInfo> getRunningTasks(int maxNum) {
        World.system();
        synchronized (World.class) {
            return new ArrayList<RunningTaskInfo>(World.tasks.subList(0, Math.min(maxNum, World.tasks.size())));
        }
    }

    public static class RunningTaskInfo {
        public ComponentName topActivity;
    }
}
