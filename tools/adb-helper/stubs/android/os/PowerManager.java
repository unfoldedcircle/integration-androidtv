// A stub of android.os.PowerManager to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.os;

/** SDK, API 1. */
public final class PowerManager {
    private PowerManager() {
        throw new RuntimeException("stub");
    }

    /** SDK, API 20. */
    public boolean isInteractive() {
        throw new RuntimeException("stub");
    }
}
