package dev.hearth;

import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.media.tv.TvContract;
import android.media.tv.TvInputInfo;
import android.media.tv.TvInputManager;
import android.util.Log;

/**
 * HDMI ports and other inputs of the TV, for the tiles and the phone remote. Rust decides which
 * one a tile means.
 */
final class TvInputs {
    private static final String TAG = "hearth";

    private TvInputs() {}

    /**
     * One line per input, with tabs between: ID, "hdmi" or nothing, label, ID of the port that a
     * CEC device is on, state, "hidden" or nothing. Empty on devices without inputs.
     */
    static String list(Context context) {
        TvInputManager manager = context.getSystemService(TvInputManager.class);
        StringBuilder text = new StringBuilder();
        if (manager == null) {
            return "";
        }
        for (TvInputInfo input : manager.getTvInputList()) {
            if (!input.isPassthroughInput()) {
                continue;
            }
            String parent = input.getParentId();
            String line = input.getId()
                    + '\t' + (input.getType() == TvInputInfo.TYPE_HDMI ? "hdmi" : "")
                    + '\t' + label(context, input)
                    + '\t' + (parent == null ? "" : parent)
                    + '\t' + state(manager, input.getId())
                    + '\t' + (isHidden(context, input) ? "hidden" : "");
            Log.i(TAG, "input " + line.replace('\t', '|'));
            text.append(line).append('\n');
        }
        return text.toString();
    }

    private static String label(Context context, TvInputInfo input) {
        CharSequence label = null;
        try {
            label = input.loadCustomLabel(context);
        } catch (RuntimeException e) {
            Log.w(TAG, "no custom label for " + input.getId(), e);
        }
        if (label == null || label.length() == 0) {
            label = input.loadLabel(context);
        }
        return label == null || label.length() == 0 ? input.getId() : label.toString().replaceAll("\\s+", " ");
    }

    /** Like the custom label, this reads a system setting that a later Android may refuse. */
    private static boolean isHidden(Context context, TvInputInfo input) {
        try {
            return input.isHidden(context);
        } catch (RuntimeException e) {
            Log.w(TAG, "cannot tell whether " + input.getId() + " is hidden", e);
            return false;
        }
    }

    private static String state(TvInputManager manager, String id) {
        try {
            switch (manager.getInputState(id)) {
                case TvInputManager.INPUT_STATE_CONNECTED: return "connected";
                case TvInputManager.INPUT_STATE_CONNECTED_STANDBY: return "standby";
                case TvInputManager.INPUT_STATE_DISCONNECTED: return "disconnected";
                default: return "unknown";
            }
        } catch (RuntimeException e) {
            return "unknown";
        }
    }

    /**
     * Shows the input in the preferred app if that is given and can, else in the TV's own live TV
     * app, else in whichever app can.
     */
    static Intent viewIntent(Context context, String id, String preferredApp) {
        PackageManager packages = context.getPackageManager();
        Intent intent = new Intent(Intent.ACTION_VIEW, TvContract.buildChannelUriForPassthroughInput(id))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        if (!preferredApp.isEmpty()) {
            Intent preferred = new Intent(intent).setPackage(preferredApp);
            if (packages.resolveActivity(preferred, 0) != null) {
                return preferred;
            }
            Log.w(TAG, preferredApp + " cannot show inputs");
        }
        for (ResolveInfo app : packages.queryIntentActivities(intent, 0)) {
            if ((app.activityInfo.applicationInfo.flags & ApplicationInfo.FLAG_SYSTEM) != 0) {
                return intent.setPackage(app.activityInfo.packageName);
            }
        }
        return intent;
    }
}
