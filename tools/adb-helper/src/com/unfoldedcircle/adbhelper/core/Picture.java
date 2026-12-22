// An encoded image with its size in pixels and its hash (design D10, D11).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

/** The bytes of a PNG or JPEG image, at most 128 KiB. */
public final class Picture {
    public static final String PNG = "png";
    public static final String JPEG = "jpeg";

    public final String format;
    public final int width;
    public final int height;
    public final byte[] bytes;
    private String hash;

    public Picture(String format, int width, int height, byte[] bytes) {
        this.format = format;
        this.width = width;
        this.height = height;
        this.bytes = bytes;
    }

    /** The first 16 hexadecimal digits of the SHA-256 of the bytes. */
    public synchronized String hash() {
        if (hash == null) {
            try {
                hash = Text.hex(MessageDigest.getInstance("SHA-256").digest(bytes), 8);
            } catch (NoSuchAlgorithmException e) {
                throw new IllegalStateException(e);
            }
        }
        return hash;
    }
}
