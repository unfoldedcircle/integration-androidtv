// A stub of android.content.ComponentName to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content;

/** SDK, API 1. */
public final class ComponentName {
    public ComponentName(String pkg, String cls) {
        throw new RuntimeException("stub");
    }

    public String getPackageName() {
        throw new RuntimeException("stub");
    }

    public String getClassName() {
        throw new RuntimeException("stub");
    }
}
