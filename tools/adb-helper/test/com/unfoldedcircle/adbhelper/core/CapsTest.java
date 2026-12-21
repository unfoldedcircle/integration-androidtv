// Tests of the capabilities of the greeting.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper.core;

final class CapsTest {
    private CapsTest() {
    }

    static void testTheReasonFollowsWhatATryThrew() {
        Check.equal(Caps.NO_PERMISSION, Caps.reason(new SecurityException("refused")));
        Check.equal(Caps.NO_API, Caps.reason(new NoSuchMethodError("gone")));
        Check.equal(Caps.NO_API, Caps.reason(new NoClassDefFoundError("gone")));
        Check.equal(Caps.ERROR, Caps.reason(new IllegalStateException("other")));
        Check.equal(Caps.ERROR, Caps.reason(new OutOfMemoryError()));
    }

    static void testACapabilityThatWasNeverTriedIsMissing() {
        Caps caps = new Caps();
        Check.that(!caps.has(Caps.MEDIA), "never tried");
        Check.equal("", caps.caps());
        Check.equal("apps:error,images:error,inputs:error,foreground:error,media:error,artwork:error",
                caps.nocaps());
    }

    static void testTheListsAreInTheOrderOfTheDesign() {
        Caps caps = new Caps();
        caps.works(Caps.ARTWORK);
        caps.missing(Caps.MEDIA, Caps.NO_PERMISSION);
        caps.works(Caps.INPUTS);
        caps.missing(Caps.FOREGROUND, Caps.NO_SERVICE);
        caps.works(Caps.APPS);
        caps.works(Caps.IMAGES);
        Check.equal("apps,images,inputs,artwork", caps.caps());
        Check.equal("foreground:no-service,media:no-permission", caps.nocaps());
        Check.that(caps.has(Caps.APPS) && !caps.has(Caps.MEDIA), "has");
        Check.equal(null, caps.reason(Caps.APPS));
        Check.equal("- hello v=1 helper=1.2.3 sdk=30 caps=apps,images,inputs,artwork "
                + "nocaps=foreground:no-service,media:no-permission", Lines.hello("1.2.3", 30, caps));
    }
}
