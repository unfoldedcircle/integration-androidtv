// The sizes of images and the steps down for one that is too large (design D11).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** Decides at which size and quality an image is encoded; the encoding itself is Android's. */
public final class Pictures {
    /** The most bytes of an image. */
    public static final int MAX_BYTES = 128 * 1024;
    public static final int BANNER_WIDTH = 320;
    public static final int BANNER_HEIGHT = 180;
    public static final int ICON_SIZE = 192;
    public static final int ARTWORK_SIZE = 480;

    private static final int[] QUALITIES = {85, 70, 50};

    /** Draws and encodes an image at a size. */
    public interface Encoder {
        /**
         * @param quality 1 to 100 for a JPEG; a PNG ignores it
         * @return the bytes of the image
         */
        byte[] encode(int width, int height, int quality) throws Exception;
    }

    private Pictures() {
    }

    /**
     * The size of an image scaled down to fit a box: never enlarged, its proportions kept, at least one
     * pixel each way. An image without a size of its own fills the box.
     */
    public static int[] fit(int width, int height, int maxWidth, int maxHeight) {
        if (width <= 0 || height <= 0) {
            return new int[] {maxWidth, maxHeight};
        }
        if (width <= maxWidth && height <= maxHeight) {
            return new int[] {width, height};
        }
        if ((long) width * maxHeight >= (long) height * maxWidth) {
            long scaled = Math.round((double) height * maxWidth / width);
            return new int[] {maxWidth, (int) Math.max(1, Math.min(maxHeight, scaled))};
        }
        long scaled = Math.round((double) width * maxHeight / height);
        return new int[] {(int) Math.max(1, Math.min(maxWidth, scaled)), maxHeight};
    }

    /**
     * A banner or an icon as PNG: at the size that fits the box, and once more at half that size when it
     * is over 128 KiB.
     *
     * @throws Failure {@code too-large} when it stays over the limit
     */
    public static Picture image(Encoder encoder, int width, int height, int maxWidth, int maxHeight)
            throws Exception {
        int[] size = fit(width, height, maxWidth, maxHeight);
        byte[] bytes = encoder.encode(size[0], size[1], 100);
        if (bytes.length > MAX_BYTES) {
            size = half(size);
            bytes = encoder.encode(size[0], size[1], 100);
        }
        if (bytes.length > MAX_BYTES) {
            throw new Failure(Failure.TOO_LARGE);
        }
        return new Picture(Picture.PNG, size[0], size[1], bytes);
    }

    /**
     * Artwork as JPEG: quality 85 at the size that fits 480 x 480, then quality 70, then 50, then quality
     * 50 at half the size.
     *
     * @return the image, or {@code null} when it stays over 128 KiB, and when the encoder gives no byte:
     *         a media line never names artwork of size 0
     */
    public static Picture artwork(Encoder encoder, int width, int height) throws Exception {
        int[] size = fit(width, height, ARTWORK_SIZE, ARTWORK_SIZE);
        for (int quality : QUALITIES) {
            byte[] bytes = encoder.encode(size[0], size[1], quality);
            if (bytes == null || bytes.length == 0) {
                return null;
            }
            if (bytes.length <= MAX_BYTES) {
                return new Picture(Picture.JPEG, size[0], size[1], bytes);
            }
        }
        size = half(size);
        byte[] bytes = encoder.encode(size[0], size[1], QUALITIES[QUALITIES.length - 1]);
        if (bytes != null && bytes.length > 0 && bytes.length <= MAX_BYTES) {
            return new Picture(Picture.JPEG, size[0], size[1], bytes);
        }
        return null;
    }

    private static int[] half(int[] size) {
        return new int[] {Math.max(1, size[0] / 2), Math.max(1, size[1] / 2)};
    }
}
