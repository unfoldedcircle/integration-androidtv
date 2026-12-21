// A pretend android.media.session.PlaybackState for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.session;

public final class PlaybackState {
    private final int state;
    private final long position;
    private final long updated;
    private final float speed;

    /** For a test. */
    public PlaybackState(int state, long position, long updated, float speed) {
        this.state = state;
        this.position = position;
        this.updated = updated;
        this.speed = speed;
    }

    public int getState() {
        return state;
    }

    public long getPosition() {
        return position;
    }

    public long getLastPositionUpdateTime() {
        return updated;
    }

    public float getPlaybackSpeed() {
        return speed;
    }
}
