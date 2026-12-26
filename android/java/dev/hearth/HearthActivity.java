package dev.hearth;

import android.Manifest;
import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Path;
import android.graphics.drawable.Drawable;
import android.os.Build;
import android.os.Bundle;
import android.os.Process;
import android.provider.Settings;
import android.view.WindowManager;
import java.nio.ByteBuffer;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/** The parts of hearth that need the Android framework. Rust calls these from its own threads. */
public final class HearthActivity extends NativeActivity {
    static {
        System.loadLibrary("hearth_android");
    }

    /** Labels by APK path and language. Reading one maps the app's whole APK into memory. */
    private static final Map<String, String> LABELS = new ConcurrentHashMap<>();

    private boolean stopped = true;

    /** The Home button was pressed while hearth was already on screen. */
    private static native void homePressed();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // There is nothing to type here, yet Android may show the on-screen keyboard.
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM);
    }

    @Override
    protected void onResume() {
        super.onResume();
        stopped = false;
    }

    @Override
    protected void onStop() {
        super.onStop();
        stopped = true;
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        // Coming back from another app must keep the focus, so only a second press counts.
        if (!stopped && intent.hasCategory(Intent.CATEGORY_HOME)) {
            homePressed();
        }
    }

    /** A home screen has nothing to go back to. */
    @Override
    public void onBackPressed() {}

    /** One line per app: package, tab, label. */
    String apps() {
        PackageManager packages = getPackageManager();
        Map<String, String> labels = new LinkedHashMap<>();
        for (String category : new String[] {Intent.CATEGORY_LEANBACK_LAUNCHER, Intent.CATEGORY_LAUNCHER}) {
            Intent intent = new Intent(Intent.ACTION_MAIN).addCategory(category);
            for (ResolveInfo app : packages.queryIntentActivities(intent, 0)) {
                addApp(labels, app, packages);
            }
        }
        // TV settings have no launcher intent, and without them nobody could change the launcher back.
        ResolveInfo settings = packages.resolveActivity(new Intent(Settings.ACTION_SETTINGS), 0);
        if (settings != null) {
            addApp(labels, settings, packages);
        }
        labels.remove(getPackageName());
        StringBuilder text = new StringBuilder();
        for (Map.Entry<String, String> app : labels.entrySet()) {
            text.append(app.getKey()).append('\t').append(app.getValue().replaceAll("\\s+", " ")).append('\n');
        }
        return text.toString();
    }

    private static void addApp(Map<String, String> labels, ResolveInfo app, PackageManager packages) {
        String name = app.activityInfo.packageName;
        if (!labels.containsKey(name)) {
            String key = app.activityInfo.applicationInfo.sourceDir + Locale.getDefault();
            labels.put(name, LABELS.computeIfAbsent(key, k -> app.loadLabel(packages).toString()));
        }
    }

    private Intent launchIntent(String name) {
        PackageManager packages = getPackageManager();
        Intent intent = packages.getLeanbackLaunchIntentForPackage(name);
        if (intent == null) {
            intent = packages.getLaunchIntentForPackage(name);
        }
        if (intent == null) {
            Intent settings = new Intent(Settings.ACTION_SETTINGS);
            ResolveInfo resolved = packages.resolveActivity(settings, 0);
            if (resolved != null && resolved.activityInfo.packageName.equals(name)) {
                intent = settings;
            }
        }
        return intent;
    }

    /** Returns an empty string, or a message for the user. */
    String launch(String name) {
        Intent intent = launchIntent(name);
        if (intent == null) {
            return name + " is not installed.";
        }
        return start(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), name + " cannot be started.");
    }

    String play(String path) {
        return start(VideoProvider.viewIntent(path), "No video player is installed. Install VLC, for example.");
    }

    String inputs() {
        return TvInputs.list(this);
    }

    String openInput(String id) {
        return start(TvInputs.viewIntent(this, id), "This TV has no app that can show the input.");
    }

    String openSettings() {
        return start(new Intent(Settings.ACTION_SETTINGS), "This TV has no settings app.");
    }

    private String start(Intent intent, String notFound) {
        try {
            startActivity(intent);
            return "";
        } catch (ActivityNotFoundException e) {
            return notFound;
        } catch (SecurityException e) {
            return "Android refused: " + e.getMessage();
        }
    }

    /**
     * The app's banner (bannerWidth x bannerHeight) or, without one, its icon (iconSize squared) as
     * premultiplied RGBA. The corners are cut here once, because clipping every frame is slow;
     * the UI draws its border with the same radius.
     */
    byte[] picture(String name, int bannerWidth, int bannerHeight, int iconSize) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND);
        PackageManager packages = getPackageManager();
        try {
            Intent intent = launchIntent(name);
            Drawable banner = intent == null ? null : packages.getActivityBanner(intent);
            if (banner == null) {
                banner = packages.getApplicationBanner(name);
            }
            return banner != null
                    ? render(banner, bannerWidth, bannerHeight, bannerWidth * 3 / 80)
                    : render(packages.getApplicationIcon(name), iconSize, iconSize, 0);
        } catch (PackageManager.NameNotFoundException e) {
            return new byte[0];
        }
    }

    private static byte[] render(Drawable drawable, int width, int height, int radius) {
        Bitmap bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(bitmap);
        if (radius > 0) {
            Path corners = new Path();
            corners.addRoundRect(0, 0, width, height, radius, radius, Path.Direction.CW);
            canvas.clipPath(corners);
        }
        drawable.setBounds(0, 0, width, height);
        drawable.draw(canvas);
        ByteBuffer pixels = ByteBuffer.allocate(bitmap.getByteCount());
        bitmap.copyPixelsToBuffer(pixels);
        bitmap.recycle();
        return pixels.array();
    }

    /** Unmaps the APKs that labels and pictures were read from: tens of megabytes. */
    void releaseApks() {
        Runtime.getRuntime().gc();
    }

    /** Whether videos can be read. Asks for the permission if not. */
    boolean storageAllowed() {
        String permission = Build.VERSION.SDK_INT >= 33
                ? Manifest.permission.READ_MEDIA_VIDEO
                : Manifest.permission.READ_EXTERNAL_STORAGE;
        if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        runOnUiThread(() -> requestPermissions(new String[] {permission}, 0));
        return false;
    }
}
