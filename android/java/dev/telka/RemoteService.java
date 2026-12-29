package dev.telka;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.os.IBinder;
import android.util.Log;

/**
 * Does nothing itself. While it runs, Android counts telka among the apps in use. Otherwise it kills
 * telka behind an app that needs much memory, and the phone remote is gone until telka is opened again.
 */
public final class RemoteService extends Service {
    private static final String CHANNEL = "remote";

    static void start(Context context) {
        try {
            context.startForegroundService(new Intent(context, RemoteService.class));
        } catch (IllegalStateException | SecurityException e) {
            // Android 12 and later allow this only while telka is on screen.
            Log.w("telka", "cannot keep the phone remote running", e);
        }
    }

    @Override
    public void onCreate() {
        NotificationChannel channel =
                new NotificationChannel(CHANNEL, "Phone remote", NotificationManager.IMPORTANCE_MIN);
        getSystemService(NotificationManager.class).createNotificationChannel(channel);
        startForeground(1, new Notification.Builder(this, CHANNEL)
                .setSmallIcon(getResources().getIdentifier("icon_mark", "drawable", getPackageName()))
                .setContentTitle("The phone remote is on")
                .build());
    }

    /** Without telka's own process there is no server that would be worth a restart. */
    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        return START_NOT_STICKY;
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
