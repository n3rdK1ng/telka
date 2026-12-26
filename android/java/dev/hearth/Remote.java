package dev.hearth;

import android.app.Activity;
import android.app.ActivityManager;
import android.app.Application;
import android.app.NotificationManager;
import android.content.ActivityNotFoundException;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaController;
import android.media.session.MediaSessionManager;
import android.media.session.PlaybackState;
import android.media.tv.TvContract;
import android.media.tv.TvInputInfo;
import android.media.tv.TvInputManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.Settings;
import android.util.Log;
import android.view.KeyEvent;
import android.widget.Toast;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * What the phone remote needs from Android. The server itself is in Rust, in src/remote/, and
 * calls these methods from its own threads. Those that act return "" or a message for the user.
 *
 * It holds the application context, because it outlives the activity.
 */
final class Remote {
    private static final String TAG = "hearth";
    private static final int TOASTS = 6;
    private static final long TOAST_MS = 3500;

    private static volatile Remote instance;

    private final Context context;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final AudioManager audio;
    private final MediaSessionManager sessionManager;
    /** Null on devices without TV inputs. */
    private final TvInputManager tv;
    private final ComponentName listener;
    private final Runnable collect = () -> Runtime.getRuntime().gc();

    private volatile boolean foreground = true;
    /** Whether any activity of this app can be seen. */
    private volatile boolean visible = true;
    private volatile int inputsRevision;
    private volatile List<MediaController> sessions = new ArrayList<>();
    /** Main thread only. */
    private boolean listening;
    private Toast toast;

    /** Something in {@link #state} is different now. */
    private static native void changed();

    Remote(Activity activity) {
        context = activity.getApplicationContext();
        audio = context.getSystemService(AudioManager.class);
        sessionManager = context.getSystemService(MediaSessionManager.class);
        tv = context.getSystemService(TvInputManager.class);
        listener = new ComponentName(context, MediaListener.class);
        activity.getApplication().registerActivityLifecycleCallbacks(new Lifecycle());
        main.post(this::watch);
        instance = this;
    }

    static void accessChanged() {
        Remote remote = instance;
        if (remote != null) {
            remote.main.post(remote::listen);
            // In case Android tells the service before it has recorded the change.
            remote.main.postDelayed(remote::listen, 1500);
        }
    }

    private void watch() {
        IntentFilter volume = new IntentFilter("android.media.VOLUME_CHANGED_ACTION");
        volume.addAction("android.media.STREAM_MUTE_CHANGED_ACTION");
        context.registerReceiver(new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent) {
                changed();
            }
        }, volume);
        if (tv != null) {
            tv.registerCallback(new Inputs(), main);
        }
        listen();
    }

    // Launching

    /** Whether hearth is on screen. Its own navigation can only be driven then. */
    boolean foreground() {
        return foreground;
    }

    /**
     * From Android 10, an app that is not on screen may start another only with the "display over
     * other apps" permission. Without it Android drops the request and reports nothing.
     */
    private boolean mayStart() {
        return visible || Build.VERSION.SDK_INT < 29 || Settings.canDrawOverlays(context);
    }

    /**
     * To be asked before starting anything. Android 10 blocks even the home app; later versions
     * vary, so there it is worth a try.
     */
    String startBlocked() {
        return Build.VERSION.SDK_INT == 29 && !mayStart()
                ? "Android blocks this while another app is on screen. The Apps tab shows how to allow it."
                : "";
    }

    String front() {
        return start(new Intent(context, HearthActivity.class));
    }

    /** Opens the first of the URLs that the first able package accepts. Both are lists of lines. */
    String open(String urls, String apps) {
        PackageManager packages = context.getPackageManager();
        for (String app : (apps + "\n").split("\n", -1)) {
            for (String url : urls.split("\n")) {
                Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
                // The last entry is empty: any app will do.
                if (!app.isEmpty()) {
                    intent.setPackage(app);
                }
                if (packages.resolveActivity(intent, 0) != null) {
                    return start(intent);
                }
            }
        }
        return "No app on the TV can open this link.";
    }

    private String start(Intent intent) {
        String blocked = startBlocked();
        if (!blocked.isEmpty()) {
            return blocked;
        }
        try {
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            return "";
        } catch (ActivityNotFoundException e) {
            return "No app on the TV can open this.";
        } catch (RuntimeException e) {
            Log.w(TAG, "cannot start " + intent, e);
            return "Android refused: " + e.getMessage();
        }
    }

    // TV inputs

    /** HDMI ports and the devices found on them over CEC, as a JSON array. */
    String inputs() throws JSONException {
        JSONArray inputs = new JSONArray();
        if (tv == null) {
            Log.i(TAG, "this device has no TV input service");
            return inputs.toString();
        }
        List<TvInputInfo> found = tv.getTvInputList();
        Log.i(TAG, "the TV reports " + found.size() + " inputs");
        for (TvInputInfo info : found) {
            String state = inputState(info.getId());
            boolean hidden = info.isHidden(context);
            String label = inputLabel(info);
            Log.i(TAG, "input " + info.getId() + " label=" + label + " type=" + info.getType()
                    + " parent=" + info.getParentId() + " passthrough=" + info.isPassthroughInput()
                    + " hidden=" + hidden + " state=" + state);
            if (info.isPassthroughInput() && !hidden) {
                inputs.put(new JSONObject()
                        .put("id", info.getId())
                        .put("label", label)
                        .put("hdmi", info.getType() == TvInputInfo.TYPE_HDMI)
                        .put("parent", info.getParentId())
                        .put("state", state));
            }
        }
        return inputs.toString();
    }

    private String inputLabel(TvInputInfo info) {
        CharSequence label = null;
        try {
            label = info.loadCustomLabel(context);
        } catch (RuntimeException e) {
            Log.w(TAG, "no custom label for " + info.getId(), e);
        }
        if (label == null || label.length() == 0) {
            label = info.loadLabel(context);
        }
        return label == null || label.length() == 0 ? info.getId() : label.toString();
    }

    private String inputState(String id) {
        try {
            switch (tv.getInputState(id)) {
                case TvInputManager.INPUT_STATE_CONNECTED: return "connected";
                case TvInputManager.INPUT_STATE_CONNECTED_STANDBY: return "standby";
                case TvInputManager.INPUT_STATE_DISCONNECTED: return "disconnected";
                default: return "unknown";
            }
        } catch (RuntimeException e) {
            return "unknown";
        }
    }

    /** Shows an input in the first of the given apps that can, or in the TV's own. */
    String switchInput(String id, String apps) {
        if (tv == null || tv.getTvInputList().stream().noneMatch(i -> i.getId().equals(id))) {
            return "The TV no longer has this input.";
        }
        Uri channel = TvContract.buildChannelUriForPassthroughInput(id);
        Log.i(TAG, "switching to " + channel);
        PackageManager packages = context.getPackageManager();
        for (String app : apps.split("\n")) {
            Intent intent = new Intent(Intent.ACTION_VIEW, channel).setPackage(app);
            if (!app.isEmpty() && packages.resolveActivity(intent, 0) != null) {
                return start(intent);
            }
        }
        // Avoids a chooser when several apps qualify: the one in the system image is the TV's own.
        Intent intent = new Intent(Intent.ACTION_VIEW, channel);
        for (ResolveInfo app : packages.queryIntentActivities(intent, 0)) {
            if ((app.activityInfo.applicationInfo.flags & ApplicationInfo.FLAG_SYSTEM) != 0) {
                return start(intent.setPackage(app.activityInfo.packageName));
            }
        }
        return start(intent);
    }

    private final class Inputs extends TvInputManager.TvInputCallback {
        private void update() {
            inputsRevision++;
            changed();
        }

        @Override
        public void onInputStateChanged(String id, int state) {
            update();
        }

        @Override
        public void onInputAdded(String id) {
            update();
        }

        @Override
        public void onInputRemoved(String id) {
            update();
        }
    }

    // Media

    private boolean accessGranted() {
        // The setting below is written with a delay, so it is only for Android 8.0.
        if (Build.VERSION.SDK_INT >= 27) {
            return context.getSystemService(NotificationManager.class).isNotificationListenerAccessGranted(listener);
        }
        String granted = Settings.Secure.getString(context.getContentResolver(), "enabled_notification_listeners");
        if (granted != null) {
            for (String name : granted.split(":")) {
                if (listener.equals(ComponentName.unflattenFromString(name))) {
                    return true;
                }
            }
        }
        return false;
    }

    private final MediaSessionManager.OnActiveSessionsChangedListener sessionsChanged = this::follow;

    private final MediaController.Callback sessionChanged = new MediaController.Callback() {
        @Override
        public void onPlaybackStateChanged(PlaybackState state) {
            changed();
        }

        @Override
        public void onMetadataChanged(MediaMetadata metadata) {
            changed();
        }
    };

    /** Starts or stops following media sessions, depending on the permission. */
    private void listen() {
        boolean granted = accessGranted();
        try {
            if (granted && !listening) {
                sessionManager.addOnActiveSessionsChangedListener(sessionsChanged, listener, main);
                listening = true;
                follow(sessionManager.getActiveSessions(listener));
                return;
            }
        } catch (SecurityException e) {
            Log.w(TAG, "no access to media sessions", e);
        }
        if (!granted && listening) {
            sessionManager.removeOnActiveSessionsChangedListener(sessionsChanged);
            listening = false;
            follow(null);
            return;
        }
        changed();
    }

    private void follow(List<MediaController> found) {
        for (MediaController old : sessions) {
            old.unregisterCallback(sessionChanged);
        }
        sessions = found == null ? new ArrayList<>() : new ArrayList<>(found);
        for (MediaController session : sessions) {
            session.registerCallback(sessionChanged, main);
        }
        changed();
    }

    /** The session that plays or, if none does, the one Android ranks first. */
    private MediaController session() {
        MediaController first = null;
        for (MediaController session : sessions) {
            PlaybackState state = session.getPlaybackState();
            if (state == null || state.getState() == PlaybackState.STATE_NONE) {
                continue;
            }
            if (isPlaying(state)) {
                return session;
            }
            // Bluetooth, for one, keeps a session without content.
            if (first == null && session.getMetadata() != null) {
                first = session;
            }
        }
        return first;
    }

    private static boolean isPlaying(PlaybackState state) {
        switch (state.getState()) {
            case PlaybackState.STATE_PLAYING:
            case PlaybackState.STATE_BUFFERING:
            case PlaybackState.STATE_FAST_FORWARDING:
            case PlaybackState.STATE_REWINDING:
            case PlaybackState.STATE_SKIPPING_TO_NEXT:
            case PlaybackState.STATE_SKIPPING_TO_PREVIOUS:
                return true;
            default:
                return false;
        }
    }

    private static Bitmap art(MediaMetadata metadata) {
        if (metadata == null) {
            return null;
        }
        for (String key : new String[] {
            MediaMetadata.METADATA_KEY_ALBUM_ART, MediaMetadata.METADATA_KEY_ART, MediaMetadata.METADATA_KEY_DISPLAY_ICON,
        }) {
            Bitmap art = metadata.getBitmap(key);
            if (art != null) {
                return art;
            }
        }
        return null;
    }

    private static String text(MediaMetadata metadata, String... keys) {
        if (metadata != null) {
            for (String key : keys) {
                CharSequence text = metadata.getText(key);
                if (text != null && text.length() > 0) {
                    return text.toString();
                }
            }
        }
        return "";
    }

    private JSONObject media() throws JSONException {
        MediaController session = session();
        if (session == null) {
            return null;
        }
        PlaybackState state = session.getPlaybackState();
        MediaMetadata metadata = session.getMetadata();
        String title = text(metadata, MediaMetadata.METADATA_KEY_DISPLAY_TITLE, MediaMetadata.METADATA_KEY_TITLE);
        String artist = text(metadata, MediaMetadata.METADATA_KEY_ARTIST, MediaMetadata.METADATA_KEY_ALBUM_ARTIST,
                MediaMetadata.METADATA_KEY_AUTHOR, MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE);
        long duration = metadata == null ? 0 : metadata.getLong(MediaMetadata.METADATA_KEY_DURATION);
        long actions = state == null ? 0 : state.getActions();
        JSONObject media = new JSONObject()
                .put("package", session.getPackageName())
                .put("app", label(session.getPackageName()))
                .put("title", title)
                .put("artist", artist)
                .put("duration", Math.max(0, duration))
                .put("playing", state != null && isPlaying(state))
                .put("position", state == null ? 0 : Math.max(0, state.getPosition()))
                .put("updated", state == null ? 0 : state.getLastPositionUpdateTime())
                .put("speed", state != null && state.getState() == PlaybackState.STATE_PLAYING ? state.getPlaybackSpeed() : 0)
                .put("canSeek", (actions & PlaybackState.ACTION_SEEK_TO) != 0)
                .put("canNext", (actions & PlaybackState.ACTION_SKIP_TO_NEXT) != 0)
                .put("canPrevious", (actions & PlaybackState.ACTION_SKIP_TO_PREVIOUS) != 0);
        Bitmap art = art(metadata);
        if (art != null) {
            media.put("art", Integer.toHexString((title + artist + art.getWidth()).hashCode()));
        }
        return media;
    }

    private String label(String name) {
        PackageManager packages = context.getPackageManager();
        try {
            return packages.getApplicationLabel(packages.getApplicationInfo(name, 0)).toString();
        } catch (PackageManager.NameNotFoundException e) {
            return name;
        }
    }

    /** The cover of what is playing as JPEG, or nothing. */
    byte[] art() {
        MediaController session = session();
        Bitmap art = session == null ? null : art(session.getMetadata());
        if (art == null) {
            return new byte[0];
        }
        float scale = Math.min(1, 320f / Math.max(art.getWidth(), art.getHeight()));
        Bitmap small = Bitmap.createScaledBitmap(art, Math.max(1, Math.round(art.getWidth() * scale)),
                Math.max(1, Math.round(art.getHeight() * scale)), true);
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        small.compress(Bitmap.CompressFormat.JPEG, 85, bytes);
        return bytes.toByteArray();
    }

    /** Without access to sessions, a media key goes to whatever app Android picks. */
    String control(String action, long position) {
        MediaController session = session();
        if (session == null) {
            return pressMediaKey(action);
        }
        MediaController.TransportControls controls = session.getTransportControls();
        PlaybackState state = session.getPlaybackState();
        switch (action) {
            case "play": controls.play(); break;
            case "pause": controls.pause(); break;
            case "toggle":
                if (state != null && isPlaying(state)) {
                    controls.pause();
                } else {
                    controls.play();
                }
                break;
            case "next": controls.skipToNext(); break;
            case "previous": controls.skipToPrevious(); break;
            case "stop": controls.stop(); break;
            case "seek": controls.seekTo(position); break;
            default: return "Unknown action.";
        }
        return "";
    }

    private String pressMediaKey(String action) {
        int code;
        switch (action) {
            case "play": code = KeyEvent.KEYCODE_MEDIA_PLAY; break;
            case "pause": code = KeyEvent.KEYCODE_MEDIA_PAUSE; break;
            case "toggle": code = KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE; break;
            case "next": code = KeyEvent.KEYCODE_MEDIA_NEXT; break;
            case "previous": code = KeyEvent.KEYCODE_MEDIA_PREVIOUS; break;
            case "stop": code = KeyEvent.KEYCODE_MEDIA_STOP; break;
            default: return accessGranted() ? "Nothing is playing." : "This needs notification access.";
        }
        long now = SystemClock.uptimeMillis();
        audio.dispatchMediaKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_DOWN, code, 0));
        audio.dispatchMediaKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_UP, code, 0));
        // Nothing reports the result of a key, so look again once the app has had time to react.
        main.postDelayed(Remote::changed, 600);
        return "";
    }

    // Volume

    private JSONObject volume() throws JSONException {
        return new JSONObject()
                .put("level", audio.getStreamVolume(AudioManager.STREAM_MUSIC))
                .put("max", audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC))
                .put("muted", audio.isStreamMute(AudioManager.STREAM_MUSIC))
                .put("fixed", audio.isVolumeFixed());
    }

    String changeVolume(String action) {
        int direction;
        switch (action) {
            case "up": direction = AudioManager.ADJUST_RAISE; break;
            case "down": direction = AudioManager.ADJUST_LOWER; break;
            case "mute": direction = AudioManager.ADJUST_TOGGLE_MUTE; break;
            default: return "Unknown action.";
        }
        if (audio.isVolumeFixed()) {
            return "The TV does not let apps change its volume.";
        }
        try {
            audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, direction, AudioManager.FLAG_SHOW_UI);
        } catch (SecurityException e) {
            return "Android refused: " + e.getMessage();
        }
        // Some TVs do not announce a change.
        main.postDelayed(Remote::changed, 300);
        return "";
    }

    // State and pictures

    /** Everything the page shows live, as a JSON object. `now` is apart, so that equal states are equal. */
    String state() throws JSONException {
        boolean access = accessGranted();
        JSONObject media = media();
        return new JSONObject()
                .put("foreground", foreground)
                .put("mayStart", mayStart())
                .put("mediaAccess", access)
                .put("lowRam", context.getSystemService(ActivityManager.class).isLowRamDevice())
                .put("sounding", audio.isMusicActive())
                .put("media", media == null ? JSONObject.NULL : media)
                .put("volume", volume())
                .put("inputs", inputsRevision)
                .toString();
    }

    /** The clock that `updated` in the media state is measured by. */
    long now() {
        return SystemClock.elapsedRealtime();
    }

    /** An app's banner or icon as PNG. Kept on disk, because drawing one maps the whole APK. */
    byte[] icon(String name) throws IOException {
        PackageManager packages = context.getPackageManager();
        long updated;
        try {
            updated = packages.getPackageInfo(name, 0).lastUpdateTime;
        } catch (PackageManager.NameNotFoundException e) {
            return new byte[0];
        }
        File file = new File(context.getCacheDir(), "icon-" + name + "-" + updated + ".png");
        if (file.exists()) {
            return Files.readAllBytes(file.toPath());
        }
        Drawable picture = null;
        boolean banner = true;
        try {
            Intent intent = packages.getLeanbackLaunchIntentForPackage(name);
            if (intent != null) {
                picture = packages.getActivityBanner(intent);
            }
            if (picture == null) {
                picture = packages.getApplicationBanner(name);
            }
            if (picture == null) {
                banner = false;
                picture = packages.getApplicationIcon(name);
            }
        } catch (PackageManager.NameNotFoundException e) {
            return new byte[0];
        }
        int width = banner ? 320 : 144;
        int height = banner ? 180 : 144;
        Bitmap bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        picture.setBounds(0, 0, width, height);
        picture.draw(new Canvas(bitmap));
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, bytes);
        bitmap.recycle();
        // Several requests may draw the same icon, so each writes a file of its own first.
        File draft = File.createTempFile("icon", null, context.getCacheDir());
        try (FileOutputStream out = new FileOutputStream(draft)) {
            bytes.writeTo(out);
        }
        draft.renameTo(file);
        main.removeCallbacks(collect);
        main.postDelayed(collect, 3000);
        return bytes.toByteArray();
    }

    // Pairing

    /** Shows the code over other apps; hearth's own screen draws it itself. Empty hides it. */
    void showCode(String code) {
        main.post(() -> {
            main.removeCallbacksAndMessages(TAG);
            if (toast != null) {
                toast.cancel();
                toast = null;
            }
            if (!code.isEmpty()) {
                toastCode(code, TOASTS);
            }
        });
    }

    private void toastCode(String code, int times) {
        if (!foreground) {
            toast = Toast.makeText(context, "Phone remote code: " + code, Toast.LENGTH_LONG);
            toast.show();
        }
        if (times > 1) {
            main.postAtTime(() -> toastCode(code, times - 1), TAG, SystemClock.uptimeMillis() + TOAST_MS);
        }
    }

    private final class Lifecycle implements Application.ActivityLifecycleCallbacks {
        private final Set<Activity> shown = new HashSet<>();

        @Override
        public void onActivityResumed(Activity activity) {
            foreground = activity instanceof HearthActivity;
            show(activity);
            // The permission may have been changed meanwhile.
            listen();
        }

        @Override
        public void onActivityPaused(Activity activity) {
            foreground = false;
            show(activity);
            changed();
        }

        @Override
        public void onActivityCreated(Activity activity, Bundle state) {}

        @Override
        public void onActivityStarted(Activity activity) {
            show(activity);
        }

        @Override
        public void onActivityStopped(Activity activity) {
            shown.remove(activity);
            visible = !shown.isEmpty();
            changed();
        }

        /** Also on resuming and pausing, because the first start came before this was registered. */
        private void show(Activity activity) {
            shown.add(activity);
            visible = true;
        }

        @Override
        public void onActivitySaveInstanceState(Activity activity, Bundle state) {}

        @Override
        public void onActivityDestroyed(Activity activity) {}
    }
}
