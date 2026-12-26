package dev.telka;

import android.app.Activity;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.WindowManager;

/** Has nothing to show. Android turns the screen on for its window, and then it is gone. */
public final class WakeActivity extends Activity {
    private static final long LIFETIME_MS = 1500;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // The manifest says the same, but Android 8.0 knows only the flags.
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON
                | WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
                | WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        // Not when it is resumed, which may never happen if the screen stays off.
        new Handler(Looper.getMainLooper()).postDelayed(this::finish, LIFETIME_MS);
    }

    @Override
    public void finish() {
        super.finish();
        overridePendingTransition(0, 0);
    }
}
