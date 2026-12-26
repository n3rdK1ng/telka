package dev.hearth;

import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.ResolveInfo;
import android.media.tv.TvContract;
import android.media.tv.TvInputInfo;
import android.media.tv.TvInputManager;

/** HDMI ports and other inputs of the TV. Rust decides which one a tile means. */
final class TvInputs {
    private TvInputs() {}

    /** One line per input: ID, tab, "hdmi" or nothing, tab, label. Empty on devices without inputs. */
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
            CharSequence label = input.loadCustomLabel(context);
            if (label == null || label.length() == 0) {
                label = input.loadLabel(context);
            }
            text.append(input.getId())
                    .append('\t').append(input.getType() == TvInputInfo.TYPE_HDMI ? "hdmi" : "")
                    .append('\t').append(label == null ? "" : label.toString().replaceAll("\\s+", " "))
                    .append('\n');
        }
        return text.toString();
    }

    /** Shows the input in the TV's own live TV app, or in whichever app can. */
    static Intent viewIntent(Context context, String id) {
        Intent intent = new Intent(Intent.ACTION_VIEW, TvContract.buildChannelUriForPassthroughInput(id))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        for (ResolveInfo app : context.getPackageManager().queryIntentActivities(intent, 0)) {
            if ((app.activityInfo.applicationInfo.flags & ApplicationInfo.FLAG_SYSTEM) != 0) {
                return intent.setPackage(app.activityInfo.packageName);
            }
        }
        return intent;
    }
}
