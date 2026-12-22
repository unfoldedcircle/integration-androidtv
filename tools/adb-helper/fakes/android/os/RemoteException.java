// A pretend android.os.RemoteException for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.os;

import android.util.AndroidException;

public class RemoteException extends AndroidException {
    private static final long serialVersionUID = 1L;

    public RemoteException() {
    }

    public RemoteException(String message) {
        super(message);
    }
}
