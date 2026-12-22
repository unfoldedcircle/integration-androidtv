// A stub of android.os.Build to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.os;

/** SDK, API 1. */
public class Build {
    /** SDK, API 1. */
    public static class VERSION {
        /** SDK, API 4. Not a constant of the compiler, so the dex reads the TV's value. */
        public static final int SDK_INT = stub();

        private static int stub() {
            throw new RuntimeException("stub");
        }
    }
}
