// A stub of android.os.HandlerThread to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.os;

/** SDK, API 1. */
public class HandlerThread extends Thread {
    public HandlerThread(String name) {
        throw new RuntimeException("stub");
    }

    public Looper getLooper() {
        throw new RuntimeException("stub");
    }
}
