// A pretend android.media.session.MediaSession for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.session;

import android.fake.Session;

public final class MediaSession {
    private MediaSession() {
    }

    /** Names a session; two tokens are equal when they name the same one. */
    public static final class Token {
        public Session session;

        @Override
        public boolean equals(Object other) {
            return other instanceof Token && ((Token) other).session == session;
        }

        @Override
        public int hashCode() {
            return System.identityHashCode(session);
        }
    }
}
