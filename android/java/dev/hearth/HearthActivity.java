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
import android.graphics.PixelFormat;
import android.graphics.drawable.Drawable;
import android.os.Build;
import android.os.Bundle;
import android.os.Process;
import android.provider.Settings;
import android.view.KeyEvent;
import android.view.WindowManager;
import androidx.media3.common.MediaItem;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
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

    private final VideoPlayer video = new VideoPlayer(this);
    /** For the next video. Main thread only. */
    private final List<MediaItem.SubtitleConfiguration> subtitles = new ArrayList<>();
    private boolean stopped = true;

    /** The Home button was pressed while hearth was already on screen. */
    private static native void homePressed();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // There is nothing to type here, yet Android may show the on-screen keyboard.
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM);
        // Videos are shown below the window. Android would switch to this format by itself when
        // the first one starts, but only by replacing the window's surface.
        getWindow().setFormat(PixelFormat.TRANSLUCENT);
    }

    @Override
    protected void onStart() {
        super.onStart();
        video.resume();
    }

    @Override
    protected void onResume() {
        super.onResume();
        stopped = false;
    }

    @Override
    protected void onPause() {
        video.pause();
        super.onPause();
    }

    @Override
    protected void onStop() {
        // The app in front may need the decoders, of which a TV often has only one.
        video.suspend();
        super.onStop();
        stopped = true;
    }

    @Override
    protected void onDestroy() {
        video.close();
        super.onDestroy();
    }

    /** Gets the keys that Rust did not use. */
    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        return (video.isOpen() && video.onMediaKey(event)) || super.dispatchKeyEvent(event);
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

    String openInput(String id, String preferredApp) {
        return start(TvInputs.viewIntent(this, id, preferredApp), "This TV has no app that can show the input.");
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

    /** The app's icon as premultiplied RGBA. Apps made only for TV may have just a banner. */
    byte[] icon(String name, int size) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND);
        PackageManager packages = getPackageManager();
        try {
            Drawable banner = packages.getApplicationInfo(name, 0).icon == 0
                    ? packages.getApplicationBanner(name)
                    : null;
            Bitmap bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
            Drawable picture = banner == null ? packages.getApplicationIcon(name) : banner;
            int height = banner == null ? size : size * 9 / 16;
            picture.setBounds(0, (size - height) / 2, size, (size + height) / 2);
            picture.draw(new Canvas(bitmap));
            ByteBuffer pixels = ByteBuffer.allocate(bitmap.getByteCount());
            bitmap.copyPixelsToBuffer(pixels);
            bitmap.recycle();
            return pixels.array();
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

    /** Adds a subtitle file, in SubRip format, to the video that {@link #openVideo} opens next. */
    void addSubtitles(String tag, String text) {
        MediaItem.SubtitleConfiguration file = VideoPlayer.subtitles(tag, text);
        runOnUiThread(() -> subtitles.add(file));
    }

    void openVideo(int session, String path, String title, long from) {
        runOnUiThread(() -> {
            // Whoever started a video wants to see it, unless something came in front since.
            if (!stopped) {
                video.open(session, path, title, from, new ArrayList<>(subtitles));
            }
            subtitles.clear();
        });
    }

    void setPlaying(int session, boolean playing) {
        runOnUiThread(() -> video.setPlaying(session, playing));
    }

    void seek(int session, long position) {
        runOnUiThread(() -> video.seek(session, position));
    }

    void selectTrack(int session, int id) {
        runOnUiThread(() -> video.select(session, id));
    }

    void closeVideo() {
        runOnUiThread(video::close);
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
