// The app in front and whether the TV is in use.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

/**
 * The activity in front, and whether the TV is interactive. Both texts are empty when there is none,
 * and when the package and the class Android names are not both names the client takes: a package
 * without its activity tells a client nothing.
 */
public final class Front {
    public final String packageName;
    public final String activity;
    public final boolean interactive;

    public Front(String packageName, String activity, boolean interactive) {
        boolean known = Text.name(packageName) && Text.name(activity);
        this.packageName = known ? packageName : "";
        this.activity = known ? activity : "";
        this.interactive = interactive;
    }

    @Override
    public boolean equals(Object other) {
        if (!(other instanceof Front)) {
            return false;
        }
        Front front = (Front) other;
        return interactive == front.interactive && packageName.equals(front.packageName)
                && activity.equals(front.activity);
    }

    @Override
    public int hashCode() {
        return packageName.hashCode() * 31 + activity.hashCode() + (interactive ? 1 : 0);
    }
}
