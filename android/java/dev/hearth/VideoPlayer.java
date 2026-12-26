package dev.hearth;

import android.graphics.Bitmap;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.util.Base64;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.SurfaceView;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.Format;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.TrackSelectionOverride;
import androidx.media3.common.TrackSelectionParameters;
import androidx.media3.common.Tracks;
import androidx.media3.common.VideoSize;
import androidx.media3.common.text.Cue;
import androidx.media3.common.text.CueGroup;
import androidx.media3.exoplayer.DefaultLoadControl;
import androidx.media3.exoplayer.DefaultRenderersFactory;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.SeekParameters;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.extractor.Extractor;
import androidx.media3.extractor.ExtractorsFactory;
import androidx.media3.extractor.avi.AviExtractor;
import androidx.media3.extractor.mkv.MatroskaExtractor;
import androidx.media3.extractor.mp4.FragmentedMp4Extractor;
import androidx.media3.extractor.mp4.Mp4Extractor;
import androidx.media3.extractor.text.DefaultSubtitleParserFactory;
import androidx.media3.extractor.text.SubtitleParser;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * Decodes videos onto a surface of their own, below hearth's window. It decides nothing: Rust tells
 * it what to do, and hears about everything that changes. Used on the main thread only.
 */
final class VideoPlayer implements Player.Listener {
    /** The media buffer, in the Java heap. ExoPlayer's default could take well over 100 MB. */
    private static final int BUFFER_BYTES = 32 << 20;
    private static final int REPORT_MS = 500;

    private final HearthActivity activity;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable report = this::report;

    /** What is open, kept while the decoders are released in the background. Null if nothing is. */
    private MediaItem item;
    private int session;
    private String title;
    private long position;
    private TrackSelectionParameters selection;

    private ExoPlayer player;
    private SurfaceView view;
    private MediaSession mediaSession;
    /** What {@link #select} can choose from. The index is the id that Rust knows. */
    private final List<TrackSelectionOverride> choices = new ArrayList<>();

    VideoPlayer(HearthActivity activity) {
        this.activity = activity;
    }

    // Implemented in playback.rs.

    private static native void progress(
            int session, long position, long duration, boolean paused, boolean loading);

    private static native void shape(int session, float aspect);

    private static native void tracks(int session, String tracks, String warning);

    private static native void subtitles(int session, String top, String bottom);

    private static native void subtitlePicture(
            int session, float x, float y, float width, float height, int pixelWidth, byte[] pixels);

    private static native void ended(int session);

    private static native void failed(int session, String message);

    private static native boolean mediaKey(int keyCode, boolean repeat);

    private static native void seekRequested(long position);

    void open(int session, String path, String title, long from,
            List<MediaItem.SubtitleConfiguration> subtitles) {
        close();
        this.session = session;
        this.title = title;
        position = from;
        // Not Uri.parse: a file name may contain % and #.
        Uri uri = new Uri.Builder().scheme("file").path(path).build();
        item = new MediaItem.Builder().setUri(uri).setSubtitleConfigurations(subtitles).build();
        start(true);
    }

    /** The text goes into a data URI, so that all subtitles take the same way through the player. */
    static MediaItem.SubtitleConfiguration subtitles(String tag, String text) {
        String data = Base64.encodeToString(text.getBytes(StandardCharsets.UTF_8), Base64.NO_WRAP);
        Uri uri = Uri.parse("data:" + MimeTypes.APPLICATION_SUBRIP + ";base64," + data);
        return new MediaItem.SubtitleConfiguration.Builder(uri)
                .setMimeType(MimeTypes.APPLICATION_SUBRIP)
                .setLanguage(tag.matches("[a-z]{2,3}") ? tag : null)
                .setLabel(tag.isEmpty() ? "File" : "File: " + tag)
                // Somebody put the plain file there in order to see it.
                .setSelectionFlags(tag.isEmpty() ? C.SELECTION_FLAG_DEFAULT : 0)
                .build();
    }

    private void start(boolean play) {
        view = new SurfaceView(activity);
        view.setFocusable(false);
        // Below the view of NativeActivity. Above it, Android would take the whole window for
        // transparent and stop showing the controls.
        ViewGroup content = activity.findViewById(android.R.id.content);
        content.addView(view, 0, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT, Gravity.CENTER));

        SubtitleParser.Factory parsers = new DefaultSubtitleParserFactory();
        ExtractorsFactory extractors = () -> new Extractor[] {
            new MatroskaExtractor(parsers),
            new Mp4Extractor(parsers),
            new FragmentedMp4Extractor(parsers),
            new AviExtractor(0, parsers),
        };
        AudioAttributes audio = new AudioAttributes.Builder()
                .setUsage(C.USAGE_MEDIA)
                .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
                .build();
        player = new ExoPlayer.Builder(
                        activity,
                        new DefaultRenderersFactory(activity).setEnableDecoderFallback(true),
                        new DefaultMediaSourceFactory(activity, extractors))
                .setLoadControl(new DefaultLoadControl.Builder()
                        .setBufferDurationsMs(5_000, 15_000, 500, 1_000)
                        .setTargetBufferBytes(BUFFER_BYTES)
                        .setPrioritizeTimeOverSizeThresholds(false)
                        .build())
                // A key frame near the target shows much sooner than the exact frame.
                .setSeekParameters(new SeekParameters(3_000_000, 3_000_000))
                .setAudioAttributes(audio, true)
                .setHandleAudioBecomingNoisy(true)
                .build();
        if (selection != null) {
            player.setTrackSelectionParameters(selection);
        }
        player.addListener(this);
        player.setVideoSurfaceView(view);

        mediaSession = new MediaSession(activity, "hearth");
        mediaSession.setCallback(new SessionCallback(), handler);
        mediaSession.setActive(true);

        player.setMediaItem(item, position);
        player.setPlayWhenReady(play);
        player.prepare();
        report();
    }

    /** Releases the decoders but remembers the place. */
    void suspend() {
        if (player == null) {
            return;
        }
        position = player.getCurrentPosition();
        selection = player.getTrackSelectionParameters();
        handler.removeCallbacks(report);
        player.removeListener(this);
        player.release();
        player = null;
        choices.clear();
        mediaSession.release();
        mediaSession = null;
        ((ViewGroup) view.getParent()).removeView(view);
        view = null;
        // The media buffer is garbage now, but Android might not notice for minutes.
        handler.postDelayed(Runtime.getRuntime()::gc, 1_000);
    }

    /** Undoes {@link #suspend}. The video stays paused until somebody is there to press play. */
    void resume() {
        if (item != null && player == null) {
            start(false);
        }
    }

    void close() {
        suspend();
        item = null;
        selection = null;
    }

    private void finish(Runnable tell) {
        close();
        tell.run();
    }

    boolean isOpen() {
        return player != null;
    }

    void setPlaying(int session, boolean playing) {
        if (player != null && session == this.session) {
            player.setPlayWhenReady(playing);
        }
    }

    void pause() {
        if (player != null) {
            player.pause();
        }
    }

    void seek(int session, long position) {
        if (player != null && session == this.session) {
            player.seekTo(position);
        }
    }

    /** Selects an audio or subtitle track, or no subtitles if the id is negative. */
    void select(int session, int id) {
        if (player == null || session != this.session || id >= choices.size()) {
            return;
        }
        TrackSelectionParameters.Builder parameters = player.getTrackSelectionParameters().buildUpon();
        if (id < 0) {
            parameters.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true);
        } else {
            TrackSelectionOverride choice = choices.get(id);
            parameters.setTrackTypeDisabled(choice.getType(), false).setOverrideForType(choice);
        }
        player.setTrackSelectionParameters(parameters.build());
    }

    /** Returns false for keys that are not for the player. */
    boolean onMediaKey(KeyEvent event) {
        // Asking the player only on the way down is enough, but the way up must not go elsewhere.
        if (event.getAction() == KeyEvent.ACTION_DOWN) {
            return mediaKey(event.getKeyCode(), event.getRepeatCount() > 0);
        }
        return isMediaKey(event.getKeyCode());
    }

    private static boolean isMediaKey(int code) {
        return code == KeyEvent.KEYCODE_HEADSETHOOK
                || (code >= KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE && code <= KeyEvent.KEYCODE_MEDIA_FAST_FORWARD)
                || code == KeyEvent.KEYCODE_MEDIA_PLAY
                || code == KeyEvent.KEYCODE_MEDIA_PAUSE;
    }

    private void report() {
        handler.removeCallbacks(report);
        if (player == null) {
            return;
        }
        boolean paused = !player.getPlayWhenReady()
                || player.getPlaybackSuppressionReason() != Player.PLAYBACK_SUPPRESSION_REASON_NONE;
        boolean loading = player.getPlaybackState() != Player.STATE_READY;
        long duration = player.getDuration() == C.TIME_UNSET ? 0 : player.getDuration();
        progress(session, player.getCurrentPosition(), duration, paused, loading);
        if (player.isPlaying()) {
            handler.postDelayed(report, REPORT_MS);
        }
    }

    private void updateSession() {
        int state = player.getPlaybackState() == Player.STATE_BUFFERING ? PlaybackState.STATE_BUFFERING
                : player.isPlaying() ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        mediaSession.setPlaybackState(new PlaybackState.Builder()
                .setState(state, player.getCurrentPosition(), player.isPlaying() ? 1 : 0)
                .setActions(PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE
                        | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_STOP
                        | PlaybackState.ACTION_REWIND | PlaybackState.ACTION_FAST_FORWARD
                        | PlaybackState.ACTION_SEEK_TO)
                .build());
    }

    @Override
    public void onEvents(Player player, Player.Events events) {
        if (this.player == null) {
            return;
        }
        if (events.contains(Player.EVENT_TIMELINE_CHANGED)) {
            mediaSession.setMetadata(new MediaMetadata.Builder()
                    .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                    .putLong(MediaMetadata.METADATA_KEY_DURATION, Math.max(0, player.getDuration()))
                    .build());
        }
        if (events.containsAny(Player.EVENT_PLAYBACK_STATE_CHANGED, Player.EVENT_PLAY_WHEN_READY_CHANGED,
                Player.EVENT_IS_PLAYING_CHANGED, Player.EVENT_POSITION_DISCONTINUITY,
                Player.EVENT_TIMELINE_CHANGED)) {
            view.setKeepScreenOn(player.isPlaying());
            updateSession();
            report();
        }
    }

    @Override
    public void onPlaybackStateChanged(int state) {
        Tracks tracks = player.getCurrentTracks();
        if (state == Player.STATE_READY && !tracks.isTypeSupported(C.TRACK_TYPE_VIDEO, true)) {
            // The extractors leave out formats they do not know, so there may be no video track.
            String codecs = codecs(tracks, C.TRACK_TYPE_VIDEO);
            fail("This device cannot decode this video" + (codecs.isEmpty() ? "." : " (" + codecs + ")."));
            return;
        }
        if (state == Player.STATE_ENDED) {
            int ended = session;
            // Not from inside a callback of the player that this releases.
            handler.post(() -> {
                if (item != null && session == ended) {
                    finish(() -> ended(ended));
                }
            });
        }
    }

    @Override
    public void onPlayerError(PlaybackException error) {
        android.util.Log.w("hearth", "playback failed", error);
        fail(message(error));
    }

    private void fail(String message) {
        int failed = session;
        handler.post(() -> {
            if (item != null && session == failed) {
                finish(() -> failed(failed, message));
            }
        });
    }

    private static String message(PlaybackException error) {
        int code = error.errorCode;
        if (code >= 2000 && code < 3000) {
            return "This video cannot be read. Is the drive still connected?";
        }
        if (code >= 3000 && code < 4000) {
            return "This video is damaged, or its format is not supported.";
        }
        if (code >= 4000 && code < 5000) {
            return "This device cannot decode this video.";
        }
        if (code >= 5000 && code < 6000) {
            return "The sound of this video cannot be played.";
        }
        return "This video cannot be played (" + error.getErrorCodeName() + ").";
    }

    @Override
    public void onVideoSizeChanged(VideoSize size) {
        if (size.width == 0 || size.height == 0) {
            return;
        }
        // The surface gets the shape of the video. Rust paints everything around it black.
        ViewGroup content = (ViewGroup) view.getParent();
        float aspect = size.width * size.pixelWidthHeightRatio / size.height;
        int width = Math.min(content.getWidth(), Math.round(content.getHeight() * aspect));
        int height = Math.min(content.getHeight(), Math.round(content.getWidth() / aspect));
        view.setLayoutParams(new FrameLayout.LayoutParams(width, height, Gravity.CENTER));
        shape(session, aspect);
    }

    @Override
    public void onTracksChanged(Tracks tracks) {
        if (tracks.isEmpty()) {
            return;
        }
        choices.clear();
        StringBuilder lines = new StringBuilder();
        for (Tracks.Group group : tracks.getGroups()) {
            boolean audio = group.getType() == C.TRACK_TYPE_AUDIO;
            if (!audio && group.getType() != C.TRACK_TYPE_TEXT) {
                continue;
            }
            for (int i = 0; i < group.length; i++) {
                lines.append(audio ? 'a' : 's').append('\t').append(choices.size()).append('\t')
                        .append(group.isTrackSelected(i) ? "+" : group.isTrackSupported(i) ? "" : "-").append('\t')
                        .append(label(group.getTrackFormat(i), choices.size() + 1)).append('\n');
                choices.add(new TrackSelectionOverride(group.getMediaTrackGroup(), i));
            }
        }
        boolean silent = tracks.containsType(C.TRACK_TYPE_AUDIO) && !tracks.isTypeSupported(C.TRACK_TYPE_AUDIO);
        tracks(session, lines.toString(),
                silent ? "No sound: cannot decode " + codecs(tracks, C.TRACK_TYPE_AUDIO) : "");
    }

    /** The codecs of all tracks of a type, like "HEVC, AVC". */
    private static String codecs(Tracks tracks, int type) {
        List<String> names = new ArrayList<>();
        for (Tracks.Group group : tracks.getGroups()) {
            if (group.getType() == type) {
                String name = codec(group.getTrackFormat(0));
                if (!names.contains(name)) {
                    names.add(name);
                }
            }
        }
        return String.join(", ", names);
    }

    private static String codec(Format format) {
        String type = format.sampleMimeType == null ? "?" : format.sampleMimeType;
        switch (type) {
            case MimeTypes.AUDIO_AAC: return "AAC";
            case MimeTypes.AUDIO_AC3: return "Dolby Digital";
            case MimeTypes.AUDIO_E_AC3: case MimeTypes.AUDIO_E_AC3_JOC: return "Dolby Digital Plus";
            case MimeTypes.AUDIO_TRUEHD: return "Dolby TrueHD";
            case MimeTypes.AUDIO_DTS: case MimeTypes.AUDIO_DTS_HD: return "DTS";
            case MimeTypes.AUDIO_MPEG: return "MP3";
            default: return type.substring(type.indexOf('/') + 1).toUpperCase(Locale.ROOT);
        }
    }

    /** Language, name, codec and channels, as far as they are known. */
    private static String label(Format format, int number) {
        List<String> parts = new ArrayList<>();
        if (format.language != null && !format.language.equals(C.LANGUAGE_UNDETERMINED)) {
            String language = Locale.forLanguageTag(format.language).getDisplayLanguage();
            parts.add(language.substring(0, 1).toUpperCase(Locale.getDefault()) + language.substring(1));
        }
        if (format.label != null && !format.label.isEmpty()) {
            parts.add(format.label);
        }
        if (parts.isEmpty()) {
            parts.add("Track " + number);
        }
        if (MimeTypes.isAudio(format.sampleMimeType)) {
            parts.add(codec(format));
            if (format.channelCount > 2) {
                parts.add(format.channelCount == 6 ? "5.1" : format.channelCount == 8 ? "7.1" : format.channelCount + " ch");
            }
        }
        return String.join(" · ", parts).replaceAll("\\s+", " ");
    }

    @Override
    public void onCues(CueGroup group) {
        StringBuilder top = new StringBuilder();
        StringBuilder bottom = new StringBuilder();
        for (Cue cue : group.cues) {
            if (cue.text != null) {
                boolean above = cue.line != Cue.DIMEN_UNSET && cue.line >= 0
                        && (cue.lineType == Cue.LINE_TYPE_NUMBER || cue.line < 0.5f);
                StringBuilder text = above ? top : bottom;
                text.append(text.length() == 0 ? "" : "\n").append(cue.text.toString().trim());
            }
        }
        subtitles(session, top.toString(), bottom.toString());
        for (Cue cue : group.cues) {
            if (cue.bitmap != null) {
                showPicture(cue);
            }
        }
    }

    /** Blu-ray and DVD subtitles are pictures. */
    private void showPicture(Cue cue) {
        Bitmap bitmap = cue.bitmap.getConfig() == Bitmap.Config.ARGB_8888
                ? cue.bitmap : cue.bitmap.copy(Bitmap.Config.ARGB_8888, false);
        float width = cue.size == Cue.DIMEN_UNSET ? 0.8f : cue.size;
        float shape = (float) bitmap.getHeight() / bitmap.getWidth();
        float height = cue.bitmapHeight == Cue.DIMEN_UNSET ? width * shape * 16 / 9 : cue.bitmapHeight;
        float x = cue.position == Cue.DIMEN_UNSET ? (1 - width) / 2 : anchored(cue.position, width, cue.positionAnchor);
        float y = cue.line == Cue.DIMEN_UNSET ? 0.95f - height : anchored(cue.line, height, cue.lineAnchor);
        ByteBuffer pixels = ByteBuffer.allocate(bitmap.getByteCount());
        bitmap.copyPixelsToBuffer(pixels);
        subtitlePicture(session, x, y, width, height, bitmap.getWidth(), pixels.array());
    }

    private static float anchored(float position, float size, int anchor) {
        return anchor == Cue.ANCHOR_TYPE_END ? position - size
                : anchor == Cue.ANCHOR_TYPE_MIDDLE ? position - size / 2 : position;
    }

    /** Orders from other apps, and media keys that did not go to hearth's window. */
    private final class SessionCallback extends MediaSession.Callback {
        @Override
        public boolean onMediaButtonEvent(android.content.Intent intent) {
            KeyEvent event = intent.getParcelableExtra(android.content.Intent.EXTRA_KEY_EVENT);
            return event != null && onMediaKey(event);
        }

        @Override
        public void onPlay() {
            mediaKey(KeyEvent.KEYCODE_MEDIA_PLAY, false);
        }

        @Override
        public void onPause() {
            mediaKey(KeyEvent.KEYCODE_MEDIA_PAUSE, false);
        }

        @Override
        public void onStop() {
            mediaKey(KeyEvent.KEYCODE_MEDIA_STOP, false);
        }

        @Override
        public void onRewind() {
            mediaKey(KeyEvent.KEYCODE_MEDIA_REWIND, false);
        }

        @Override
        public void onFastForward() {
            mediaKey(KeyEvent.KEYCODE_MEDIA_FAST_FORWARD, false);
        }

        @Override
        public void onSeekTo(long position) {
            seekRequested(position);
        }
    }
}
