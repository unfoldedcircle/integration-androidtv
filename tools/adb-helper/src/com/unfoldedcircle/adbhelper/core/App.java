// An app of the TV's launcher, as the helper lists it.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/** One activity the launcher offers. */
public final class App {
    public final String packageName;
    public final String activity;
    public final String label;
    public final boolean banner;

    public App(String packageName, String activity, String label, boolean banner) {
        this.packageName = packageName;
        this.activity = activity;
        this.label = label;
        this.banner = banner;
    }
}
