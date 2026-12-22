// A pretend android.media.session.MediaSessionManager for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.session;

import android.content.ComponentName;
import android.content.Context;
import android.fake.Session;
import android.fake.World;
import android.os.Build;
import android.os.Handler;
import java.util.ArrayList;
import java.util.List;

public final class MediaSessionManager {
    /** The name of this field is what the helper sets by reflection. */
    private Context mContext;
    private final List<OnActiveSessionsChangedListener> listeners = new ArrayList<OnActiveSessionsChangedListener>();

    public MediaSessionManager(Context context) {
        mContext = context;
    }

    private List<MediaController> controllers() {
        List<MediaController> controllers = new ArrayList<MediaController>();
        synchronized (World.class) {
            for (Session session : World.sessions) {
                controllers.add(new MediaController(mContext, session.token));
            }
        }
        return controllers;
    }

    public List<MediaController> getActiveSessions(ComponentName notificationListener) {
        World.system();
        if (World.mediaRefused) {
            throw new SecurityException("Missing permission to control media.");
        }
        return controllers();
    }

    public void addOnActiveSessionsChangedListener(OnActiveSessionsChangedListener sessionListener,
            ComponentName notificationListener, Handler handler) {
        if (World.mediaRefused) {
            throw new SecurityException("Missing permission to control media.");
        }
        if (handler == null) {
            throw new IllegalArgumentException("the pretend Android wants a handler");
        }
        synchronized (this) {
            listeners.add(sessionListener);
        }
        World.call("addOnActiveSessionsChangedListener");
    }

    public MediaSession.Token getMediaKeyEventSession() {
        World.call("getMediaKeyEventSession as " + mContext.getPackageName());
        World.system();
        if (Build.VERSION.SDK_INT < 33) {
            throw new NoSuchMethodError("getMediaKeyEventSession");
        }
        // As Android 13 and 14 in AOSP: any package is taken from the shell user. A TV that checks the
        // package all the same wants one of the caller's uid.
        if (World.buttonChecksPackage && !"com.android.shell".equals(mContext.getPackageName())) {
            throw new IllegalArgumentException("packageName is not owned by the calling process");
        }
        if (World.buttonRefused) {
            throw new SecurityException("Missing permission to control media.");
        }
        synchronized (World.class) {
            return World.button == null ? null : World.button.token;
        }
    }

    /** For {@code World}: tells the listeners the list. */
    public void changed() {
        List<OnActiveSessionsChangedListener> tell;
        synchronized (this) {
            tell = new ArrayList<OnActiveSessionsChangedListener>(listeners);
        }
        for (OnActiveSessionsChangedListener listener : tell) {
            listener.onActiveSessionsChanged(controllers());
        }
    }

    /** For a test: the package the manager names in its calls. */
    public String names() {
        return mContext.getPackageName();
    }

    public interface OnActiveSessionsChangedListener {
        void onActiveSessionsChanged(List<MediaController> controllers);
    }
}
