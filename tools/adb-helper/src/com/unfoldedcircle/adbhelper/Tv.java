// The TV as the requests see it: what works here, and the calls into Android (design D9, D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.app.ActivityManager;
import android.content.Context;
import android.content.pm.PackageManager;
import android.media.session.MediaSessionManager;
import android.media.tv.TvInputManager;
import android.os.Build;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.PowerManager;

import com.unfoldedcircle.adbhelper.core.App;
import com.unfoldedcircle.adbhelper.core.Caps;
import com.unfoldedcircle.adbhelper.core.Device;
import com.unfoldedcircle.adbhelper.core.Events;
import com.unfoldedcircle.adbhelper.core.Failure;
import com.unfoldedcircle.adbhelper.core.Front;
import com.unfoldedcircle.adbhelper.core.Gone;
import com.unfoldedcircle.adbhelper.core.Input;
import com.unfoldedcircle.adbhelper.core.MediaState;
import com.unfoldedcircle.adbhelper.core.Picture;

import java.util.List;

/**
 * Tries every capability once, each inside a guard: what Android refuses, lacks or throws turns that
 * capability off and nothing else. A request for a capability that is off never reaches this class.
 * One error is not a capability that is off: when Android's system process is gone, the helper ends
 * ({@link Gone}).
 */
final class Tv implements Device, Events.Source {
    /** Android 13, the first version that tells the session of the media keys. */
    private static final int API_33 = 33;

    private final Context context;
    private final Events events;
    private final Gone gone;
    private Apps apps;
    private Inputs inputs;
    private Foreground foreground;
    private Media media;

    Tv(Context context, Events events, Gone gone) {
        this.context = context;
        this.events = events;
        this.gone = gone;
    }

    /** Finds out what works on this TV. Call once, before the first request. */
    Caps probe() {
        Caps caps = new Caps();
        try {
            PackageManager packages = context.getPackageManager();
            if (packages == null) {
                caps.missing(Caps.APPS, Caps.NO_SERVICE);
            } else {
                Apps tried = new Apps(packages, gone);
                tried.query();
                apps = tried;
                caps.works(Caps.APPS);
            }
        } catch (Throwable error) {
            gone.check(error);
            caps.missing(Caps.APPS, Caps.reason(error));
        }

        if (apps == null) {
            caps.missing(Caps.IMAGES, caps.reason(Caps.APPS));
        } else {
            try {
                Draw.tryPng();
                caps.works(Caps.IMAGES);
            } catch (Throwable error) {
                gone.check(error);
                caps.missing(Caps.IMAGES, Caps.reason(error));
            }
        }

        try {
            Object service = context.getSystemService(Context.TV_INPUT_SERVICE);
            if (service == null) {
                caps.missing(Caps.INPUTS, Caps.NO_SERVICE);
            } else {
                TvInputManager manager = (TvInputManager) service;
                manager.getTvInputList();
                inputs = new Inputs(context, manager, gone);
                caps.works(Caps.INPUTS);
            }
        } catch (Throwable error) {
            gone.check(error);
            caps.missing(Caps.INPUTS, Caps.reason(error));
        }

        try {
            Object activities = context.getSystemService(Context.ACTIVITY_SERVICE);
            Object power = context.getSystemService(Context.POWER_SERVICE);
            if (activities == null || power == null) {
                caps.missing(Caps.FOREGROUND, Caps.NO_SERVICE);
            } else {
                Foreground tried = new Foreground((ActivityManager) activities, (PowerManager) power,
                        context.getPackageManager());
                tried.read();
                if (tried.tellsTasks()) {
                    foreground = tried;
                    caps.works(Caps.FOREGROUND);
                } else {
                    caps.missing(Caps.FOREGROUND, Caps.NO_PERMISSION);
                }
            }
        } catch (Throwable error) {
            gone.check(error);
            caps.missing(Caps.FOREGROUND, Caps.reason(error));
        }

        boolean jpeg = false;
        String noJpeg = Caps.ERROR;
        try {
            Draw.tryJpeg();
            jpeg = true;
        } catch (Throwable error) {
            noJpeg = Caps.reason(error);
        }
        try {
            Object service = context.getSystemService(Context.MEDIA_SESSION_SERVICE);
            if (service == null) {
                caps.missing(Caps.MEDIA, Caps.NO_SERVICE);
            } else {
                MediaSessionManager manager = (MediaSessionManager) service;
                // The call Android checks the shell's rights for (design D9).
                manager.getActiveSessions(null);
                boolean button = Build.VERSION.SDK_INT >= API_33 && tellsButton(manager);
                HandlerThread thread = new HandlerThread("uc-adb-helper-callbacks");
                thread.start();
                media = new Media(context, manager, new Handler(thread.getLooper()), events, gone, button, jpeg);
                caps.works(Caps.MEDIA);
            }
        } catch (Throwable error) {
            gone.check(error);
            caps.missing(Caps.MEDIA, Caps.reason(error));
        }

        if (media == null) {
            caps.missing(Caps.ARTWORK, caps.reason(Caps.MEDIA));
        } else if (jpeg) {
            caps.works(Caps.ARTWORK);
        } else {
            caps.missing(Caps.ARTWORK, noJpeg);
        }
        return caps;
    }

    /**
     * Whether the TV tells the session of the media keys. The manager names the package of its context
     * with the question. Android 13 and 14 as AOSP builds them take any package from the shell user, so
     * the manager is asked as Android made it first. Only a TV that refuses that is asked again with the
     * helper's context in the manager, which names the shell's package; the manager's own context is put
     * back when that does not work either.
     */
    private boolean tellsButton(MediaSessionManager manager) {
        try {
            manager.getMediaKeyEventSession();
            return true;
        } catch (Throwable error) {
            // Refused with the package of the system context.
        }
        Object before = Shell.swap(manager, context);
        if (before == null) {
            return false;
        }
        try {
            manager.getMediaKeyEventSession();
            manager.getActiveSessions(null);
            return true;
        } catch (Throwable error) {
            Shell.swap(manager, before);
            return false;
        }
    }

    @Override
    public void alive() {
        PackageManager packages = context.getPackageManager();
        if (packages != null) {
            // A question the system process answers from what it has, and that changes nothing.
            packages.isSafeMode();
        }
    }

    @Override
    public List<App> apps() {
        return apps.list();
    }

    @Override
    public Picture image(String packageName, String activity, boolean banner) throws Exception {
        return apps.image(packageName, activity, banner);
    }

    @Override
    public List<Input> inputs() {
        return inputs.list();
    }

    @Override
    public Front front() throws Failure {
        if (foreground == null) {
            throw new Failure(Failure.UNSUPPORTED);
        }
        return foreground.read();
    }

    @Override
    public void mediaWatch(boolean on) {
        media.watch(on);
    }

    @Override
    public void mediaReport() {
        media.report();
    }

    @Override
    public Picture artwork(int session, String hash) {
        return media.artwork(session, hash);
    }

    @Override
    public MediaState media(int id) {
        return media == null ? null : media.state(id);
    }
}
