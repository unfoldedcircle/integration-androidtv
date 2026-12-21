// A pretend android.media.session.MediaController for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.session;

import android.content.Context;
import android.media.MediaMetadata;
import android.os.Handler;

public final class MediaController {
    private final Context context;
    private final MediaSession.Token token;

    public MediaController(Context context, MediaSession.Token token) {
        if (context == null || token == null) {
            throw new IllegalArgumentException("context and token shouldn't be null");
        }
        this.context = context;
        this.token = token;
    }

    public MediaSession.Token getSessionToken() {
        return token;
    }

    public String getPackageName() {
        return token.session.packageName;
    }

    public PlaybackState getPlaybackState() {
        synchronized (token.session) {
            return token.session.state;
        }
    }

    public MediaMetadata getMetadata() {
        synchronized (token.session) {
            return token.session.metadata;
        }
    }

    public void registerCallback(Callback callback, Handler handler) {
        if (callback == null || handler == null) {
            throw new IllegalArgumentException("callback and handler");
        }
        synchronized (token.session) {
            token.session.callbacks.add(callback);
            token.session.registeredAs.add(context.getPackageName());
        }
    }

    public void unregisterCallback(Callback callback) {
        synchronized (token.session) {
            token.session.callbacks.remove(callback);
        }
    }

    public abstract static class Callback {
        public void onSessionDestroyed() {
        }

        public void onPlaybackStateChanged(PlaybackState state) {
        }

        public void onMetadataChanged(MediaMetadata metadata) {
        }
    }
}
