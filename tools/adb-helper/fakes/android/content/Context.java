// A pretend android.content.Context for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content;

import android.content.pm.PackageManager;

public abstract class Context {
    public static final String ACTIVITY_SERVICE = "activity";
    public static final String POWER_SERVICE = "power";
    public static final String MEDIA_SESSION_SERVICE = "media_session";
    public static final String TV_INPUT_SERVICE = "tv_input";

    public abstract String getPackageName();

    public abstract String getOpPackageName();

    public abstract Context getApplicationContext();

    public abstract Object getSystemService(String name);

    public abstract PackageManager getPackageManager();

    public abstract AttributionSource getAttributionSource();
}
