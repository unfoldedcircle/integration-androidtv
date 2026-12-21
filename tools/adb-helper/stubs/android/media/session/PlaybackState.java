// A stub of android.media.session.PlaybackState to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.session;

/** SDK, API 21. */
public final class PlaybackState {
    private PlaybackState() {
        throw new RuntimeException("stub");
    }

    public int getState() {
        throw new RuntimeException("stub");
    }

    public long getPosition() {
        throw new RuntimeException("stub");
    }

    public long getLastPositionUpdateTime() {
        throw new RuntimeException("stub");
    }

    public float getPlaybackSpeed() {
        throw new RuntimeException("stub");
    }
}
