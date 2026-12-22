// A stub of android.content.Context to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content;

import android.content.pm.PackageManager;

/** SDK, API 1. */
public abstract class Context {
    public static final String ACTIVITY_SERVICE = "activity";
    public static final String POWER_SERVICE = "power";
    /** SDK, API 21. */
    public static final String MEDIA_SESSION_SERVICE = "media_session";
    /** SDK, API 21. */
    public static final String TV_INPUT_SERVICE = "tv_input";

    public abstract String getPackageName();

    /** SDK, API 29. */
    public String getOpPackageName() {
        throw new RuntimeException("stub");
    }

    public abstract Context getApplicationContext();

    public abstract Object getSystemService(String name);

    public abstract PackageManager getPackageManager();

    /** SDK, API 31. */
    public AttributionSource getAttributionSource() {
        throw new RuntimeException("stub");
    }
}
