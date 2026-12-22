// Tests of the sizes of images and of the steps down for one that is too large.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.util.ArrayList;
import java.util.List;

final class PicturesTest {
    private PicturesTest() {
    }

    /** Stands for Android's encoder: the size of what it returns is set by the test. */
    private static final class Sized implements Pictures.Encoder {
        final List<String> calls = new ArrayList<String>();
        private final int[] sizes;

        Sized(int... sizes) {
            this.sizes = sizes;
        }

        @Override
        public byte[] encode(int width, int height, int quality) {
            calls.add(width + "x" + height + "@" + quality);
            return new byte[sizes[Math.min(calls.size(), sizes.length) - 1]];
        }
    }

    private static void fits(int width, int height, int maxWidth, int maxHeight, int toWidth, int toHeight) {
        int[] size = Pictures.fit(width, height, maxWidth, maxHeight);
        Check.equal(toWidth + "x" + toHeight, size[0] + "x" + size[1], width + "x" + height);
    }

    static void testAnImageIsScaledDownToFitAndNeverEnlarged() {
        fits(320, 180, 320, 180, 320, 180);
        fits(640, 360, 320, 180, 320, 180);
        fits(100, 50, 320, 180, 100, 50);
        fits(1, 1, 192, 192, 1, 1);
        fits(1920, 1080, 480, 480, 480, 270);
        fits(1080, 1920, 480, 480, 270, 480);
        fits(1000, 1000, 480, 480, 480, 480);
        fits(400, 400, 320, 180, 180, 180);
        fits(640, 100, 320, 180, 320, 50);
        fits(100, 640, 320, 180, 28, 180);
        fits(321, 180, 320, 180, 320, 179);
    }

    static void testAnImageHasAtLeastOnePixelEachWay() {
        fits(10000, 1, 320, 180, 320, 1);
        fits(1, 10000, 320, 180, 1, 180);
        fits(Integer.MAX_VALUE, Integer.MAX_VALUE, 480, 480, 480, 480);
    }

    static void testAnImageWithoutASizeOfItsOwnFillsTheBox() {
        fits(-1, -1, 192, 192, 192, 192);
        fits(0, 100, 320, 180, 320, 180);
    }

    static void testABannerThatFitsIsEncodedOnce() throws Exception {
        Sized encoder = new Sized(5000);
        Picture picture = Pictures.image(encoder, 640, 360, Pictures.BANNER_WIDTH, Pictures.BANNER_HEIGHT);
        Check.equal("[320x180@100]", encoder.calls.toString());
        Check.equal("png 320x180 5000", picture.format + " " + picture.width + "x" + picture.height + " "
                + picture.bytes.length);
    }

    static void testABannerOver128KiBIsDrawnOnceMoreAtHalfTheSize() throws Exception {
        Sized encoder = new Sized(Pictures.MAX_BYTES + 1, Pictures.MAX_BYTES);
        Picture picture = Pictures.image(encoder, 640, 360, Pictures.BANNER_WIDTH, Pictures.BANNER_HEIGHT);
        Check.equal("[320x180@100, 160x90@100]", encoder.calls.toString());
        Check.equal("160x90 131072", picture.width + "x" + picture.height + " " + picture.bytes.length);
    }

    static void testAnImageThatStaysTooLargeIsAnsweredTooLarge() throws Exception {
        Sized encoder = new Sized(Pictures.MAX_BYTES + 1);
        try {
            Pictures.image(encoder, 192, 192, Pictures.ICON_SIZE, Pictures.ICON_SIZE);
            throw new AssertionError("an image over the limit");
        } catch (Failure failure) {
            Check.equal(Failure.TOO_LARGE, failure.code);
        }
        Check.equal("[192x192@100, 96x96@100]", encoder.calls.toString());
    }

    static void testArtworkStepsDownInQualityThenInSize() throws Exception {
        int over = Pictures.MAX_BYTES + 1;
        Sized encoder = new Sized(40000);
        Picture picture = Pictures.artwork(encoder, 1000, 1000);
        Check.equal("[480x480@85]", encoder.calls.toString());
        Check.equal("jpeg 480x480", picture.format + " " + picture.width + "x" + picture.height);

        encoder = new Sized(over, 100000);
        Check.equal(100000, Pictures.artwork(encoder, 1000, 500).bytes.length);
        Check.equal("[480x240@85, 480x240@70]", encoder.calls.toString());

        encoder = new Sized(over, over, 90000);
        Check.equal(90000, Pictures.artwork(encoder, 300, 300).bytes.length);
        Check.equal("[300x300@85, 300x300@70, 300x300@50]", encoder.calls.toString());

        encoder = new Sized(over, over, over, 80000);
        picture = Pictures.artwork(encoder, 480, 480);
        Check.equal("[480x480@85, 480x480@70, 480x480@50, 240x240@50]", encoder.calls.toString());
        Check.equal("240x240", picture.width + "x" + picture.height);

        encoder = new Sized(over);
        Check.equal(null, Pictures.artwork(encoder, 480, 480));
        Check.equal(4, encoder.calls.size());
    }

    /** A media line never names artwork of size 0: the client asks for an image of 1 byte at least. */
    static void testAnEncoderThatGivesNoByteGivesNoArtwork() throws Exception {
        Sized encoder = new Sized(0);
        Check.equal(null, Pictures.artwork(encoder, 480, 480));
        Check.equal("[480x480@85]", encoder.calls.toString());
        int over = Pictures.MAX_BYTES + 1;
        encoder = new Sized(over, over, over, 0);
        Check.equal(null, Pictures.artwork(encoder, 480, 480));
        Check.equal(4, encoder.calls.size());
    }
}
