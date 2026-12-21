// A pretend android.media.MediaMetadata for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media;

import android.graphics.Bitmap;
import java.util.HashMap;
import java.util.Map;

public final class MediaMetadata {
    public static final String METADATA_KEY_TITLE = "android.media.metadata.TITLE";
    public static final String METADATA_KEY_ARTIST = "android.media.metadata.ARTIST";
    public static final String METADATA_KEY_DURATION = "android.media.metadata.DURATION";
    public static final String METADATA_KEY_ALBUM = "android.media.metadata.ALBUM";
    public static final String METADATA_KEY_ALBUM_ARTIST = "android.media.metadata.ALBUM_ARTIST";
    public static final String METADATA_KEY_ART = "android.media.metadata.ART";
    public static final String METADATA_KEY_ART_URI = "android.media.metadata.ART_URI";
    public static final String METADATA_KEY_ALBUM_ART = "android.media.metadata.ALBUM_ART";
    public static final String METADATA_KEY_ALBUM_ART_URI = "android.media.metadata.ALBUM_ART_URI";
    public static final String METADATA_KEY_DISPLAY_TITLE = "android.media.metadata.DISPLAY_TITLE";
    public static final String METADATA_KEY_DISPLAY_SUBTITLE = "android.media.metadata.DISPLAY_SUBTITLE";
    public static final String METADATA_KEY_DISPLAY_ICON = "android.media.metadata.DISPLAY_ICON";
    public static final String METADATA_KEY_DISPLAY_ICON_URI = "android.media.metadata.DISPLAY_ICON_URI";

    private final Map<String, Object> values = new HashMap<String, Object>();
    /** Whether reading a text fails, as for metadata Android cannot unpack. */
    public boolean broken;

    /** For a test: sets a text, a Long or a Bitmap. */
    public MediaMetadata put(String key, Object value) {
        values.put(key, value);
        return this;
    }

    public String getString(String key) {
        if (broken) {
            throw new IllegalStateException("the metadata cannot be unpacked");
        }
        Object value = values.get(key);
        return value instanceof String ? (String) value : null;
    }

    public long getLong(String key) {
        Object value = values.get(key);
        return value instanceof Long ? ((Long) value).longValue() : 0;
    }

    public Bitmap getBitmap(String key) {
        Object value = values.get(key);
        return value instanceof Bitmap ? (Bitmap) value : null;
    }
}
