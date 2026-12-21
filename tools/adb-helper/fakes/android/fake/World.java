// A pretend android.fake.World for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.fake;

import android.app.ActivityManager;
import android.content.ComponentName;
import android.content.pm.ActivityInfo;
import android.content.pm.ResolveInfo;
import android.graphics.drawable.Drawable;
import android.media.session.MediaSessionManager;
import android.media.tv.TvInputInfo;
import android.os.Build;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * The pretend TV: what the pretend classes of Android answer, set by a test. One for the process;
 * {@link #reset} before each test.
 */
public final class World {
    /** The system context the pretend ActivityThread gives. */
    public static SystemContext context;
    /** Whether {@code initializeMainlineModules} was called, which the media session manager needs from API 31. */
    public static boolean modules;
    /** Whether the main looper was prepared, which the ActivityThread needs. */
    public static boolean looper;
    public static boolean noTvInputService;
    public static boolean mediaRefused;
    /** Whether the session of the media keys is refused also for the shell's package. */
    public static boolean buttonRefused;
    public static boolean userLabelsRefused;
    /** Whether a bitmap cannot be created. */
    public static boolean noBitmaps;
    /** The bytes a bitmap is encoded to, by the number of its pixels: {@code pixels * bytesPerPixel}. */
    public static int bytesPerPixel;
    public static boolean interactive;
    public static long elapsed;
    public static final List<ActivityManager.RunningTaskInfo> tasks = new ArrayList<ActivityManager.RunningTaskInfo>();
    public static final List<ResolveInfo> launcher = new ArrayList<ResolveInfo>();
    public static final Map<String, Drawable> banners = new HashMap<String, Drawable>();
    public static final Map<String, Drawable> icons = new HashMap<String, Drawable>();
    public static final List<TvInputInfo> inputs = new ArrayList<TvInputInfo>();
    public static final Map<String, Integer> inputStates = new HashMap<String, Integer>();
    /** The active sessions in the system's order. */
    public static final List<Session> sessions = new ArrayList<Session>();
    public static Session button;
    /** What the helper asked that a test wants to know of. */
    public static final List<String> calls = new ArrayList<String>();

    static {
        reset();
    }

    private World() {
    }

    public static synchronized void reset() {
        context = new SystemContext();
        modules = false;
        looper = false;
        noTvInputService = false;
        mediaRefused = false;
        buttonRefused = false;
        userLabelsRefused = false;
        noBitmaps = false;
        bytesPerPixel = 1;
        interactive = true;
        elapsed = 1000000;
        tasks.clear();
        launcher.clear();
        banners.clear();
        icons.clear();
        inputs.clear();
        inputStates.clear();
        sessions.clear();
        button = null;
        calls.clear();
        Build.VERSION.SDK_INT = Integer.getInteger("fake.sdk", 34).intValue();
    }

    /** Puts a task in front. */
    public static synchronized void front(String packageName, String activity) {
        ActivityManager.RunningTaskInfo task = new ActivityManager.RunningTaskInfo();
        task.topActivity = new ComponentName(packageName, activity);
        tasks.clear();
        tasks.add(task);
    }

    /** Adds an activity to the launcher. */
    public static synchronized void app(String packageName, String activity, String label, int bannerResource) {
        ResolveInfo info = new ResolveInfo();
        info.label = label;
        info.activityInfo = new ActivityInfo();
        info.activityInfo.packageName = packageName;
        info.activityInfo.name = activity;
        info.activityInfo.banner = bannerResource;
        launcher.add(info);
    }

    /** Tells the listeners of the session list its new content, as Android does on its callback thread. */
    public static void sessionsChanged() {
        MediaSessionManager manager = context.media;
        if (manager != null) {
            manager.changed();
        }
    }

    public static synchronized void call(String what) {
        calls.add(what);
    }

    public static synchronized List<String> calls() {
        return new ArrayList<String>(calls);
    }
}
