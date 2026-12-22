// A pretend android.media.tv.TvInputManager for the helper's tests on the JDK.
//
// Its behaviour is invented by the tests from the public API reference; nothing of Android is in it,
// and it is never shipped.
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package android.media.tv;

import android.fake.World;
import java.util.ArrayList;
import java.util.List;

public final class TvInputManager {
    public List<TvInputInfo> getTvInputList() {
        World.system();
        synchronized (World.class) {
            return new ArrayList<TvInputInfo>(World.inputs);
        }
    }

    public int getInputState(String inputId) {
        synchronized (World.class) {
            Integer state = World.inputStates.get(inputId);
            return state == null ? 2 : state.intValue();
        }
    }
}
