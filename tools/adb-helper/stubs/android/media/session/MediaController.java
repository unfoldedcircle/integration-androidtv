// A stub of android.media.session.MediaController to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.session;

import android.content.Context;
import android.media.MediaMetadata;
import android.os.Handler;

/** SDK, API 21. */
public final class MediaController {
    public MediaController(Context context, MediaSession.Token token) {
        throw new RuntimeException("stub");
    }

    public MediaSession.Token getSessionToken() {
        throw new RuntimeException("stub");
    }

    public String getPackageName() {
        throw new RuntimeException("stub");
    }

    public PlaybackState getPlaybackState() {
        throw new RuntimeException("stub");
    }

    public MediaMetadata getMetadata() {
        throw new RuntimeException("stub");
    }

    public void registerCallback(Callback callback, Handler handler) {
        throw new RuntimeException("stub");
    }

    public void unregisterCallback(Callback callback) {
        throw new RuntimeException("stub");
    }

    /** SDK, API 21. */
    public abstract static class Callback {
        public void onSessionDestroyed() {
            throw new RuntimeException("stub");
        }

        public void onPlaybackStateChanged(PlaybackState state) {
            throw new RuntimeException("stub");
        }

        public void onMetadataChanged(MediaMetadata metadata) {
            throw new RuntimeException("stub");
        }
    }
}
