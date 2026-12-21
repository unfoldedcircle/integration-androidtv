// What the helper can do on this TV, and why not (design D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.util.HashMap;
import java.util.Map;

/** The capabilities of the greeting. One that was never tried counts as missing with an error. */
public final class Caps {
    public static final String APPS = "apps";
    public static final String IMAGES = "images";
    public static final String INPUTS = "inputs";
    public static final String FOREGROUND = "foreground";
    public static final String MEDIA = "media";
    public static final String ARTWORK = "artwork";

    public static final String NO_PERMISSION = "no-permission";
    public static final String NO_SERVICE = "no-service";
    public static final String NO_API = "no-api";
    public static final String ERROR = "error";

    private static final String[] ALL = {APPS, IMAGES, INPUTS, FOREGROUND, MEDIA, ARTWORK};

    /** A capability that was tried: {@code null} when it works, else the reason. */
    private final Map<String, String> tried = new HashMap<String, String>();

    /** The capability works. */
    public synchronized void works(String capability) {
        tried.put(capability, null);
    }

    /** The capability is missing. */
    public synchronized void missing(String capability, String reason) {
        tried.put(capability, reason);
    }

    public synchronized boolean has(String capability) {
        return tried.containsKey(capability) && tried.get(capability) == null;
    }

    /** The reason a capability is missing; {@code null} when it works. */
    public synchronized String reason(String capability) {
        if (!tried.containsKey(capability)) {
            return ERROR;
        }
        return tried.get(capability);
    }

    /** The reason for what a try of a capability threw. */
    public static String reason(Throwable error) {
        if (error instanceof SecurityException) {
            return NO_PERMISSION;
        }
        if (error instanceof LinkageError) {
            // A class or a member the helper was compiled against is not there on this TV.
            return NO_API;
        }
        return ERROR;
    }

    /** The value of {@code caps}: what works, in the order of the design, separated by commas. */
    public synchronized String caps() {
        StringBuilder out = new StringBuilder();
        for (String capability : ALL) {
            if (has(capability)) {
                out.append(out.length() > 0 ? "," : "").append(capability);
            }
        }
        return out.toString();
    }

    /** The value of {@code nocaps}: the rest as {@code capability:reason}. */
    public synchronized String nocaps() {
        StringBuilder out = new StringBuilder();
        for (String capability : ALL) {
            if (!has(capability)) {
                out.append(out.length() > 0 ? "," : "").append(capability).append(':').append(reason(capability));
            }
        }
        return out.toString();
    }
}
