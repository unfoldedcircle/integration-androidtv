// A stub of android.content.AttributionSource to compile the helper against.
//
// Written from the public API reference: only the members the helper uses, with bodies that throw.
// It is never shipped: the dex names the TV's class instead.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content;

/** SDK, API 31. */
public final class AttributionSource {
    private AttributionSource() {
        throw new RuntimeException("stub");
    }

    /** SDK, API 31. */
    public static final class Builder {
        public Builder(int uid) {
            throw new RuntimeException("stub");
        }

        public Builder setPackageName(String value) {
            throw new RuntimeException("stub");
        }

        public AttributionSource build() {
            throw new RuntimeException("stub");
        }
    }
}
