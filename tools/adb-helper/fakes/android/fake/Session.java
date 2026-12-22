// A pretend android.fake.Session for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.fake;

import android.media.MediaMetadata;
import android.media.session.MediaController;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import java.util.ArrayList;
import java.util.List;

/** A media session of an app, as the system keeps it. */
public final class Session {
    public final MediaSession.Token token = new MediaSession.Token();
    public final String packageName;
    public PlaybackState state;
    public MediaMetadata metadata;
    /** The callbacks registered, each with the package its controller named. */
    public final List<MediaController.Callback> callbacks = new ArrayList<MediaController.Callback>();
    public final List<String> registeredAs = new ArrayList<String>();

    public Session(String packageName) {
        this.packageName = packageName;
        token.session = this;
    }

    /** The app sets its playback state; Android tells the callbacks. */
    public void state(PlaybackState state) {
        List<MediaController.Callback> tell;
        synchronized (this) {
            this.state = state;
            tell = new ArrayList<MediaController.Callback>(callbacks);
        }
        for (MediaController.Callback callback : tell) {
            callback.onPlaybackStateChanged(state);
        }
    }

    /** The app sets its metadata; Android tells the callbacks. */
    public void metadata(MediaMetadata metadata) {
        List<MediaController.Callback> tell;
        synchronized (this) {
            this.metadata = metadata;
            tell = new ArrayList<MediaController.Callback>(callbacks);
        }
        for (MediaController.Callback callback : tell) {
            callback.onMetadataChanged(metadata);
        }
    }

    /** The app releases the session; Android tells the callbacks. */
    public void destroy() {
        List<MediaController.Callback> tell;
        synchronized (this) {
            tell = new ArrayList<MediaController.Callback>(callbacks);
        }
        for (MediaController.Callback callback : tell) {
            callback.onSessionDestroyed();
        }
    }

    public synchronized int callbacks() {
        return callbacks.size();
    }
}
