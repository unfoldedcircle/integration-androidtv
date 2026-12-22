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
import android.os.DeadSystemException;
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
    /** Whether the shell's package holds the right to see the tasks of other apps. */
    public static boolean seesTasks;
    public static boolean mediaRefused;
    /** Whether the session of the media keys is told only to a package of the caller's uid. */
    public static boolean buttonChecksPackage;
    /** Whether the session of the media keys is refused also for the shell's package. */
    public static boolean buttonRefused;
    public static boolean userLabelsRefused;
    /** Whether a bitmap cannot be created. */
    public static boolean noBitmaps;
    /** The bytes a bitmap is encoded to, by the number of its pixels: {@code pixels * bytesPerPixel}. */
    public static int bytesPerPixel;
    public static boolean interactive;
    /** Whether the system process is gone: every question to it fails as Android makes it fail. */
    public static boolean systemGone;
    public static long elapsed;
    public static final List<ActivityManager.RunningTaskInfo> tasks = new ArrayList<ActivityManager.RunningTaskInfo>();
    public static final List<ResolveInfo> launcher = new ArrayList<ResolveInfo>();
    /** The banners of the apps, by {@code package/activity} for an activity's and by {@code package}. */
    public static final Map<String, Drawable> banners = new HashMap<String, Drawable>();
    /** The icons of the apps, by the same. */
    public static final Map<String, Drawable> icons = new HashMap<String, Drawable>();
    /** The images that have a resource number: the number is the place in this list, from 1. */
    private static final List<Drawable> resources = new ArrayList<Drawable>();
    private static final List<String> resourceOwners = new ArrayList<String>();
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
        seesTasks = true;
        mediaRefused = false;
        buttonChecksPackage = false;
        buttonRefused = false;
        userLabelsRefused = false;
        noBitmaps = false;
        bytesPerPixel = 1;
        interactive = true;
        systemGone = Boolean.getBoolean("fake.systemgone");
        elapsed = 1000000;
        tasks.clear();
        launcher.clear();
        banners.clear();
        icons.clear();
        resources.clear();
        resourceOwners.clear();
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

    /** The resource number of an image of an app; 0 when the app has none under this key. */
    public static synchronized int resource(Map<String, Drawable> images, String key) {
        Drawable image = images.get(key);
        if (image == null) {
            return 0;
        }
        for (int i = 0; i < resources.size(); i++) {
            if (resources.get(i) == image) {
                return i + 1;
            }
        }
        resources.add(image);
        int slash = key.indexOf('/');
        resourceOwners.add(slash < 0 ? key : key.substring(0, slash));
        return resources.size();
    }

    /** The image with a resource number in the resources of an app; {@code null} when it has none. */
    public static synchronized Drawable drawable(String packageName, int id) {
        if (id < 1 || id > resources.size() || !resourceOwners.get(id - 1).equals(packageName)) {
            return null;
        }
        return resources.get(id - 1);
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

    /**
     * A question to the system process: fails when it is gone, as a manager of Android does, with a
     * {@code RuntimeException} that was caused by a {@code DeadSystemException}.
     */
    public static synchronized void system() {
        if (systemGone) {
            throw new RuntimeException(new DeadSystemException());
        }
    }

    public static synchronized List<String> calls() {
        return new ArrayList<String>(calls);
    }
}
