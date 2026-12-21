// A pretend android.fake.SystemContext for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.fake;

import android.app.ActivityManager;
import android.content.AttributionSource;
import android.content.Context;
import android.content.pm.PackageManager;
import android.media.session.MediaSessionManager;
import android.media.tv.TvInputManager;
import android.os.Build;
import android.os.PowerManager;

/** The system context: its package is {@code android}, which is not a package of uid 2000. */
public final class SystemContext extends Context {
    public MediaSessionManager media;
    private ActivityManager activities;
    private PowerManager power;
    private TvInputManager inputs;
    private final Packages packages = new Packages();

    @Override
    public String getPackageName() {
        return "android";
    }

    @Override
    public String getOpPackageName() {
        return "android";
    }

    @Override
    public Context getApplicationContext() {
        return null;
    }

    @Override
    public synchronized Object getSystemService(String name) {
        switch (name) {
            case Context.ACTIVITY_SERVICE:
                if (activities == null) {
                    activities = new ActivityManager();
                }
                return activities;
            case Context.POWER_SERVICE:
                if (power == null) {
                    power = new PowerManager();
                }
                return power;
            case Context.TV_INPUT_SERVICE:
                if (World.noTvInputService) {
                    return null;
                }
                if (inputs == null) {
                    inputs = new TvInputManager();
                }
                return inputs;
            case Context.MEDIA_SESSION_SERVICE:
                if (media == null) {
                    // As from Android 12: the manager finds its service through what
                    // initializeMainlineModules sets.
                    if (Build.VERSION.SDK_INT >= 31 && !World.modules) {
                        throw new NullPointerException("no media service manager");
                    }
                    media = new MediaSessionManager(this);
                }
                return media;
            default:
                return null;
        }
    }

    @Override
    public PackageManager getPackageManager() {
        return packages;
    }

    @Override
    public AttributionSource getAttributionSource() {
        return null;
    }
}
