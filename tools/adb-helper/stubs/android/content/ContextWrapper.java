// A stub of android.content.ContextWrapper to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content;

import android.content.pm.PackageManager;

/** SDK, API 1. */
public class ContextWrapper extends Context {
    public ContextWrapper(Context base) {
        throw new RuntimeException("stub");
    }

    protected void attachBaseContext(Context base) {
        throw new RuntimeException("stub");
    }

    @Override
    public String getPackageName() {
        throw new RuntimeException("stub");
    }

    @Override
    public Context getApplicationContext() {
        throw new RuntimeException("stub");
    }

    @Override
    public Object getSystemService(String name) {
        throw new RuntimeException("stub");
    }

    @Override
    public PackageManager getPackageManager() {
        throw new RuntimeException("stub");
    }
}
