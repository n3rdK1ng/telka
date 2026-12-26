package dev.hearth;

import android.service.notification.NotificationListenerService;

/**
 * Android shows media sessions only to an app with notification access, and this service is what
 * that access is granted to. hearth ignores the notifications themselves.
 */
public final class MediaListener extends NotificationListenerService {
    @Override
    public void onListenerConnected() {
        Remote.accessChanged();
    }

    @Override
    public void onListenerDisconnected() {
        Remote.accessChanged();
    }
}
