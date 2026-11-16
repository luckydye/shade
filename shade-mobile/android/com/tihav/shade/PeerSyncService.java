package com.tihav.shade;

import android.app.ForegroundServiceStartNotAllowedException;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.IBinder;
import android.os.PowerManager;
import android.util.Log;

/**
 * Keeps the app running while a paired device syncs pictures from it, also
 * with the screen off: without it, Android freezes the app soon after the
 * phone locks and the sync stalls. Started and stopped by the Rust app (see
 * shade-mobile/src/android.rs).
 */
public final class PeerSyncService extends Service {
    private static final String CHANNEL = "peer-sync";
    private PowerManager.WakeLock wakeLock;

    /** Android only lets an app in the foreground start the service. */
    public static void start(Context context) {
        try {
            context.startForegroundService(new Intent(context, PeerSyncService.class));
        } catch (ForegroundServiceStartNotAllowedException e) {
            // Also refused once the daily data sync time is used up.
            Log.w("shade", "peer sync service not allowed to start", e);
        }
    }

    public static void stop(Context context) {
        context.stopService(new Intent(context, PeerSyncService.class));
    }

    @Override
    public void onCreate() {
        wakeLock = getSystemService(PowerManager.class)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "shade:peer-sync");
        wakeLock.acquire();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        NotificationManager notifications = getSystemService(NotificationManager.class);
        notifications.createNotificationChannel(new NotificationChannel(
                CHANNEL, "Device sync", NotificationManager.IMPORTANCE_LOW));
        Notification notification = new Notification.Builder(this, CHANNEL)
                .setContentTitle("Syncing pictures")
                .setContentText("A paired device is syncing your library")
                .setSmallIcon(android.R.drawable.stat_notify_sync)
                .setOngoing(true)
                .build();
        startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        return START_NOT_STICKY;
    }

    /** Android 15 limits data sync services to 6 hours a day. */
    @Override
    public void onTimeout(int startId, int fgsType) {
        stopSelf();
    }

    @Override
    public void onDestroy() {
        wakeLock.release();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
