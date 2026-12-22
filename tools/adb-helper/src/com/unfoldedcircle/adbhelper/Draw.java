// Draws a banner, an icon or artwork into a bitmap and encodes it (design D11).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;

import com.unfoldedcircle.adbhelper.core.Picture;
import com.unfoldedcircle.adbhelper.core.Pictures;

import java.io.ByteArrayOutputStream;

/** Android's part of an image; the sizes and the steps down are decided by {@link Pictures}. */
final class Draw {
    private Draw() {
    }

    /** Tries what {@link #drawable} needs. Throws when this TV does not let the helper draw. */
    static void tryPng() {
        Bitmap bitmap = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888);
        try {
            new Canvas(bitmap);
            encode(bitmap, Bitmap.CompressFormat.PNG, 100);
        } finally {
            bitmap.recycle();
        }
    }

    /** Tries what {@link #artwork} needs. */
    static void tryJpeg() {
        Bitmap bitmap = Bitmap.createBitmap(2, 2, Bitmap.Config.ARGB_8888);
        try {
            Bitmap scaled = Bitmap.createScaledBitmap(bitmap, 1, 1, true);
            try {
                encode(scaled, Bitmap.CompressFormat.JPEG, 85);
            } finally {
                if (scaled != bitmap) {
                    scaled.recycle();
                }
            }
        } finally {
            bitmap.recycle();
        }
    }

    /** A banner or an icon as PNG, scaled down to fit. */
    static Picture drawable(final Drawable drawable, int maxWidth, int maxHeight) throws Exception {
        Pictures.Encoder encoder = new Pictures.Encoder() {
            @Override
            public byte[] encode(int width, int height, int quality) {
                Bitmap bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
                try {
                    drawable.setBounds(0, 0, width, height);
                    drawable.draw(new Canvas(bitmap));
                    return Draw.encode(bitmap, Bitmap.CompressFormat.PNG, quality);
                } finally {
                    bitmap.recycle();
                }
            }
        };
        return Pictures.image(encoder, drawable.getIntrinsicWidth(), drawable.getIntrinsicHeight(), maxWidth,
                maxHeight);
    }

    /**
     * The bitmap of a session's metadata as JPEG, scaled down to fit. The bitmap is the app's and is left
     * as it is.
     *
     * @return the image, or {@code null} when it stays over the limit
     */
    static Picture artwork(final Bitmap source) throws Exception {
        final int sourceWidth = source.getWidth();
        final int sourceHeight = source.getHeight();
        Pictures.Encoder encoder = new Pictures.Encoder() {
            @Override
            public byte[] encode(int width, int height, int quality) {
                if (width == sourceWidth && height == sourceHeight) {
                    return Draw.encode(source, Bitmap.CompressFormat.JPEG, quality);
                }
                Bitmap scaled = Bitmap.createScaledBitmap(source, width, height, true);
                try {
                    return Draw.encode(scaled, Bitmap.CompressFormat.JPEG, quality);
                } finally {
                    if (scaled != source) {
                        scaled.recycle();
                    }
                }
            }
        };
        return Pictures.artwork(encoder, sourceWidth, sourceHeight);
    }

    private static byte[] encode(Bitmap bitmap, Bitmap.CompressFormat format, int quality) {
        // Into memory: the helper writes no file.
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        if (!bitmap.compress(format, quality, bytes)) {
            throw new IllegalStateException("the image could not be encoded");
        }
        return bytes.toByteArray();
    }
}
