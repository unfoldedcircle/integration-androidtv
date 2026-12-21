// A pretend android.os.Build for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.os;

public class Build {
    public static class VERSION {
        /** Set by {@code World.reset}. */
        public static int SDK_INT = 34;
    }
}
