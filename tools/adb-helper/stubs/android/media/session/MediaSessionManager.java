// A stub of android.media.session.MediaSessionManager to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.session;

import android.content.ComponentName;
import android.os.Handler;
import java.util.List;

/** SDK, API 21. */
public final class MediaSessionManager {
    private MediaSessionManager() {
        throw new RuntimeException("stub");
    }

    public List<MediaController> getActiveSessions(ComponentName notificationListener) {
        throw new RuntimeException("stub");
    }

    public void addOnActiveSessionsChangedListener(OnActiveSessionsChangedListener sessionListener,
            ComponentName notificationListener, Handler handler) {
        throw new RuntimeException("stub");
    }

    /** SDK, API 33. */
    public MediaSession.Token getMediaKeyEventSession() {
        throw new RuntimeException("stub");
    }

    /** SDK, API 21. */
    public interface OnActiveSessionsChangedListener {
        void onActiveSessionsChanged(List<MediaController> controllers);
    }
}
