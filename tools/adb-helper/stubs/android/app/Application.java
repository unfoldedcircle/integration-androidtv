// A stub of android.app.Application to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.app;

import android.content.ContextWrapper;

/** SDK, API 1. Its constructor gives it no base context; {@code attachBaseContext} of its parent does. */
public class Application extends ContextWrapper {
    public Application() {
        super(null);
        throw new RuntimeException("stub");
    }
}
