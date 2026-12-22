// The active media sessions, their changes and their artwork (design D11, D12).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.content.Context;
import android.graphics.Bitmap;
import android.media.MediaMetadata;
import android.media.session.MediaController;
import android.media.session.MediaSession;
import android.media.session.MediaSessionManager;
import android.media.session.PlaybackState;
import android.os.Handler;
import android.os.SystemClock;

import com.unfoldedcircle.adbhelper.core.Events;
import com.unfoldedcircle.adbhelper.core.Gone;
import com.unfoldedcircle.adbhelper.core.MediaState;
import com.unfoldedcircle.adbhelper.core.Picture;
import com.unfoldedcircle.adbhelper.core.Text;

import java.util.ArrayList;
import java.util.List;

/**
 * Follows the first 8 active sessions with a controller and a callback each. The controllers are only
 * asked and listened to: the helper never calls their transport controls, sends them no key and no
 * command.
 *
 * <p>The callbacks of Android only keep the newest state and mark the session as changed; the line is
 * made when the events thread writes it ({@link #state}).
 */
final class Media implements MediaSessionManager.OnActiveSessionsChangedListener {
    /** The most sessions reported. */
    static final int MAX_SESSIONS = 8;

    private final Context context;
    private final MediaSessionManager manager;
    private final Handler handler;
    private final Events events;
    private final Gone gone;
    /** Whether the TV tells which session gets the media keys (API 33 and later). */
    private final boolean button;
    /** Whether artwork can be encoded on this TV. */
    private final boolean artwork;
    private final List<Session> sessions = new ArrayList<Session>();
    private boolean listening;
    private boolean watching;
    private int nextId = 1;

    /** One followed session. Guarded by the lock of {@link Media}. */
    private static final class Session {
        final int id;
        final MediaSession.Token token;
        final MediaController controller;
        Watcher watcher;
        int rank;
        boolean button;
        String packageName;
        PlaybackState state;
        MediaMetadata metadata;
        /** The metadata {@link #art} was made from. */
        MediaMetadata drawn;
        /** The artwork kept for the client to fetch; {@code null} without one. */
        Picture art;

        Session(int id, MediaSession.Token token, MediaController controller, int rank) {
            this.id = id;
            this.token = token;
            this.controller = controller;
            this.rank = rank;
        }
    }

    /** Told by Android, on the callback thread, when a session changes. */
    private final class Watcher extends MediaController.Callback {
        private final Session session;

        Watcher(Session session) {
            this.session = session;
        }

        @Override
        public void onPlaybackStateChanged(PlaybackState state) {
            synchronized (Media.this) {
                if (sessions.contains(session)) {
                    session.state = state;
                    events.mediaChanged(session.id);
                }
            }
        }

        @Override
        public void onMetadataChanged(MediaMetadata metadata) {
            synchronized (Media.this) {
                if (sessions.contains(session)) {
                    session.metadata = metadata;
                    events.mediaChanged(session.id);
                }
            }
        }

        @Override
        public void onSessionDestroyed() {
            synchronized (Media.this) {
                if (sessions.remove(session)) {
                    close(session);
                    events.mediaGone(session.id);
                }
            }
        }
    }

    Media(Context context, MediaSessionManager manager, Handler handler, Events events, Gone gone,
            boolean button, boolean artwork) {
        this.context = context;
        this.manager = manager;
        this.handler = handler;
        this.events = events;
        this.gone = gone;
        this.button = button;
        this.artwork = artwork;
    }

    /** Starts or stops listening. Nothing is reported before {@link #report}. */
    void watch(boolean on) {
        synchronized (this) {
            if (on) {
                if (!listening) {
                    manager.addOnActiveSessionsChangedListener(this, null, handler);
                    listening = true;
                }
                return;
            }
            // The listener stays, unheard: Android drops it when the process ends.
            watching = false;
            for (Session session : sessions) {
                close(session);
            }
            sessions.clear();
        }
        // Without the lock: this waits for a line that is being written, and a callback of Android must
        // never wait for the client. No session is followed any more, so no callback marks one.
        events.mediaOff();
    }

    /** Reports the active sessions now, and from now on their changes. */
    synchronized void report() {
        watching = true;
        try {
            follow(manager.getActiveSessions(null));
        } catch (RuntimeException | LinkageError e) {
            // The sessions followed so far stay; the next change of the list is another try.
            gone.check(e);
        }
        events.mediaAgain();
    }

    /** Android tells the new list of active sessions, on the callback thread. */
    @Override
    public synchronized void onActiveSessionsChanged(List<MediaController> controllers) {
        if (watching) {
            follow(controllers);
        }
    }

    /** Makes the followed sessions the first 8 of the list. The caller holds the lock. */
    private void follow(List<MediaController> active) {
        List<MediaSession.Token> tokens = new ArrayList<MediaSession.Token>();
        if (active != null) {
            for (MediaController controller : active) {
                if (tokens.size() == MAX_SESSIONS) {
                    break;
                }
                MediaSession.Token token = controller == null ? null : controller.getSessionToken();
                if (token != null && !tokens.contains(token)) {
                    tokens.add(token);
                }
            }
        }
        for (int i = sessions.size() - 1; i >= 0; i--) {
            Session session = sessions.get(i);
            if (!tokens.contains(session.token)) {
                sessions.remove(i);
                close(session);
                events.mediaGone(session.id);
            }
        }
        for (int rank = 0; rank < tokens.size(); rank++) {
            MediaSession.Token token = tokens.get(rank);
            Session session = find(token);
            if (session == null) {
                session = open(token, rank);
                if (session != null) {
                    sessions.add(session);
                    events.mediaChanged(session.id);
                }
            } else if (session.rank != rank) {
                session.rank = rank;
                events.mediaChanged(session.id);
            }
        }
    }

    private Session find(MediaSession.Token token) {
        for (Session session : sessions) {
            if (session.token.equals(token)) {
                return session;
            }
        }
        return null;
    }

    /** A controller of the helper's own for a session, with the shell's context, and its callback. */
    private Session open(MediaSession.Token token, int rank) {
        Session session = null;
        try {
            session = new Session(nextId, token, new MediaController(context, token), rank);
            session.watcher = new Watcher(session);
            session.controller.registerCallback(session.watcher, handler);
            session.packageName = session.controller.getPackageName();
            session.state = session.controller.getPlaybackState();
            session.metadata = session.controller.getMetadata();
            // A session whose package the client would not take is not reported.
            if (!Text.identifier(session.packageName)) {
                close(session);
                return null;
            }
            nextId++;
            return session;
        } catch (RuntimeException | LinkageError e) {
            gone.check(e);
            if (session != null) {
                close(session);
            }
            return null;
        }
    }

    private void close(Session session) {
        try {
            if (session.watcher != null) {
                session.controller.unregisterCallback(session.watcher);
            }
        } catch (RuntimeException | LinkageError e) {
            // The session is gone already.
        }
        session.art = null;
        session.drawn = null;
    }

    /** The state of a session for its line, read now; {@code null} when it is not followed any more. */
    synchronized MediaState state(int id) {
        Session session = null;
        for (Session candidate : sessions) {
            if (candidate.id == id) {
                session = candidate;
            }
        }
        if (session == null) {
            return null;
        }
        marks();
        MediaState out = new MediaState();
        out.id = session.id;
        out.rank = session.rank;
        out.button = session.button;
        out.packageName = session.packageName;
        PlaybackState state = session.state;
        if (state != null) {
            out.state = state.getState();
            out.position = state.getPosition();
            out.updated = state.getLastPositionUpdateTime();
            out.speed = state.getPlaybackSpeed();
        }
        out.now = SystemClock.elapsedRealtime();
        MediaMetadata metadata = session.metadata;
        if (metadata != null) {
            try {
                out.duration = metadata.getLong(MediaMetadata.METADATA_KEY_DURATION);
                out.title = first(metadata, MediaMetadata.METADATA_KEY_TITLE,
                        MediaMetadata.METADATA_KEY_DISPLAY_TITLE);
                out.artist = first(metadata, MediaMetadata.METADATA_KEY_ARTIST,
                        MediaMetadata.METADATA_KEY_ALBUM_ARTIST);
                out.album = first(metadata, MediaMetadata.METADATA_KEY_ALBUM);
                out.subtitle = first(metadata, MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE);
                out.artUri = address(metadata);
            } catch (RuntimeException | LinkageError | OutOfMemoryError e) {
                // Metadata that cannot be read, or that is too large to unpack: the line tells what was
                // read so far.
            }
        }
        draw(session, metadata);
        if (session.art != null && session.art.bytes.length > 0) {
            out.artHash = session.art.hash();
            out.artSize = session.art.bytes.length;
        }
        return out;
    }

    /** Marks the session the TV sends media keys to, and has the lines written of those whose mark changed. */
    private void marks() {
        if (!button) {
            return;
        }
        MediaSession.Token token;
        try {
            token = manager.getMediaKeyEventSession();
        } catch (RuntimeException | LinkageError e) {
            gone.check(e);
            return;
        }
        for (Session session : sessions) {
            boolean marked = token != null && session.token.equals(token);
            if (session.button != marked) {
                session.button = marked;
                events.mediaChanged(session.id);
            }
        }
    }

    private static String first(MediaMetadata metadata, String... keys) {
        for (String key : keys) {
            String text = metadata.getString(key);
            if (text != null && !text.isEmpty()) {
                return text;
            }
        }
        return null;
    }

    /** The first address of artwork that is in the internet. One behind {@code content:} is not passed on. */
    private static String address(MediaMetadata metadata) {
        for (String key : new String[] {MediaMetadata.METADATA_KEY_ART_URI,
            MediaMetadata.METADATA_KEY_ALBUM_ART_URI, MediaMetadata.METADATA_KEY_DISPLAY_ICON_URI}) {
            String text = metadata.getString(key);
            if (Text.address(text)) {
                return text;
            }
        }
        return null;
    }

    /** Keeps the artwork of the session's metadata, encoded once for each metadata the app set. */
    private void draw(Session session, MediaMetadata metadata) {
        if (!artwork || metadata == session.drawn) {
            return;
        }
        session.drawn = metadata;
        session.art = null;
        if (metadata == null) {
            return;
        }
        try {
            for (String key : new String[] {MediaMetadata.METADATA_KEY_ART, MediaMetadata.METADATA_KEY_ALBUM_ART,
                MediaMetadata.METADATA_KEY_DISPLAY_ICON}) {
                Bitmap bitmap = metadata.getBitmap(key);
                if (bitmap != null) {
                    session.art = Draw.artwork(bitmap);
                    return;
                }
            }
        } catch (Exception | LinkageError | OutOfMemoryError e) {
            // No artwork for this metadata.
            session.art = null;
        }
    }

    /** The artwork the last line of a session named, when it still is the one with this hash. */
    synchronized Picture artwork(int id, String hash) {
        for (Session session : sessions) {
            if (session.id == id && session.art != null && session.art.bytes.length > 0
                    && session.art.hash().equals(hash)) {
                return session.art;
            }
        }
        return null;
    }
}
