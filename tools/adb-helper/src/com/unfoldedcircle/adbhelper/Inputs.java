// The TV's inputs with their labels (design D10).
//
// :copyright: (c) 2026 by Unfolded Circle ApS.
// :license: MPL-2.0, see LICENSE for more details.

package com.unfoldedcircle.adbhelper;

import android.content.Context;
import android.media.tv.TvInputInfo;
import android.media.tv.TvInputManager;

import com.unfoldedcircle.adbhelper.core.Gone;
import com.unfoldedcircle.adbhelper.core.Input;
import com.unfoldedcircle.adbhelper.core.Server;

import java.util.ArrayList;
import java.util.List;

/** Asks the TV input manager. */
final class Inputs {
    private final Context context;
    private final TvInputManager manager;
    /**
     * Whether the label the user gave an input and whether they hid it are still asked for. Android reads
     * both from a secure setting, which it may refuse the helper: after the first refusal they are left
     * out for good.
     */
    private boolean userValues = true;
    private final Gone gone;

    Inputs(Context context, TvInputManager manager, Gone gone) {
        this.context = context;
        this.manager = manager;
        this.gone = gone;
    }

    synchronized List<Input> list() {
        List<Input> inputs = new ArrayList<Input>();
        List<TvInputInfo> infos = manager.getTvInputList();
        if (infos == null) {
            return inputs;
        }
        for (TvInputInfo info : infos) {
            if (inputs.size() == Server.MAX_INPUTS) {
                break;
            }
            String id = info == null ? null : info.getId();
            if (id == null) {
                continue;
            }
            String label = "";
            try {
                CharSequence loaded = info.loadLabel(context);
                label = loaded == null ? "" : loaded.toString();
            } catch (RuntimeException | LinkageError e) {
                // An input whose label cannot be read is listed without one.
                gone.check(e);
            }
            String custom = null;
            Boolean hidden = null;
            if (userValues) {
                try {
                    CharSequence loaded = info.loadCustomLabel(context);
                    custom = loaded == null ? null : loaded.toString();
                    hidden = Boolean.valueOf(info.isHidden(context));
                } catch (RuntimeException | LinkageError e) {
                    gone.check(e);
                    userValues = false;
                    custom = null;
                    hidden = null;
                }
            }
            inputs.add(new Input(id, info.getType(), manager.getInputState(id), label, custom, info.getParentId(),
                    info.isPassthroughInput(), hidden));
        }
        return inputs;
    }
}
