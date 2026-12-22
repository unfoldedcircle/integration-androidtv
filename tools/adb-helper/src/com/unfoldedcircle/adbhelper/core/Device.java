// What the request loop asks of the TV; the one place where the helper meets Android.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

import java.util.List;

/**
 * The TV as the requests see it. A method throws a {@link Failure} to answer its request with that
 * code; anything else it throws is answered as {@code failed}.
 */
public interface Device {
    /**
     * Asks Android's system process a small question, and throws what the call threw: when that process
     * is gone, nothing else tells a helper that only waits for changes.
     */
    void alive() throws Exception;

    /** The activities of the TV's launcher. */
    List<App> apps() throws Exception;

    /**
     * The banner or the icon of an app.
     *
     * @param activity the activity, or {@code null} for the application's image
     * @return the image, or {@code null} when the app has none of that kind
     */
    Picture image(String packageName, String activity, boolean banner) throws Exception;

    /** The TV's inputs. */
    List<Input> inputs() throws Exception;

    /** The app in front. */
    Front front() throws Exception;

    /**
     * Starts or stops listening to the media sessions. Nothing is reported yet: {@link #mediaReport} does
     * that, after the request was answered.
     */
    void mediaWatch(boolean on) throws Exception;

    /** Reports every active session as an event, and from now on every change. */
    void mediaReport();

    /**
     * The artwork a media line named.
     *
     * @return the image, or {@code null} when the session shows another one by now or is gone
     */
    Picture artwork(int session, String hash) throws Exception;
}
