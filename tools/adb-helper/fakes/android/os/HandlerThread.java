// A pretend android.os.HandlerThread for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.os;

/** The callbacks of the pretend Android are called by the test itself; this thread only has a looper. */
public class HandlerThread extends Thread {
    private final Looper looper = new Looper();
    private boolean started;

    public HandlerThread(String name) {
        super(name);
    }

    @Override
    public synchronized void start() {
        started = true;
    }

    public synchronized Looper getLooper() {
        return started ? looper : null;
    }
}
