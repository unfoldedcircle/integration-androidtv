// A stub of android.os.SystemClock to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.os;

/** SDK, API 1. */
public final class SystemClock {
    private SystemClock() {
        throw new RuntimeException("stub");
    }

    public static long elapsedRealtime() {
        throw new RuntimeException("stub");
    }
}
