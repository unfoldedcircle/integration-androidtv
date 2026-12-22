// A pretend android.content.AttributionSource for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.content;

public final class AttributionSource {
    public final int uid;
    public final String packageName;

    AttributionSource(int uid, String packageName) {
        this.uid = uid;
        this.packageName = packageName;
    }

    public static final class Builder {
        private final int uid;
        private String packageName;

        public Builder(int uid) {
            this.uid = uid;
        }

        public Builder setPackageName(String value) {
            packageName = value;
            return this;
        }

        public AttributionSource build() {
            return new AttributionSource(uid, packageName);
        }
    }
}
