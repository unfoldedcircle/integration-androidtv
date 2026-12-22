// A pretend android.app.ActivityThread for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.app;

import android.content.Context;
import android.fake.World;

/** Not public API in Android: what the helper reaches by reflection. */
public final class ActivityThread {
    private static volatile ActivityThread sCurrentActivityThread;
    boolean mSystemThread = false;
    Application mInitialApplication;

    private ActivityThread() {
        if (Boolean.getBoolean("fake.nocontext")) {
            throw new IllegalStateException("this TV has another ActivityThread");
        }
        if (!World.looper) {
            throw new RuntimeException("Can't create handler inside thread that has not called Looper.prepare()");
        }
    }

    public static ActivityThread currentActivityThread() {
        return sCurrentActivityThread;
    }

    /** As Android: {@code null} in a process that is not an app, unless the process sets one. */
    public Application getApplication() {
        return mInitialApplication;
    }

    public static void initializeMainlineModules() {
        World.modules = true;
    }

    public Context getSystemContext() {
        if (sCurrentActivityThread != this || !mSystemThread) {
            throw new IllegalStateException("not the current system thread");
        }
        return World.context;
    }
}
