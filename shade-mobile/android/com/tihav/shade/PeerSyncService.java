package com.tihav.shade;

import android.app.ForegroundServiceStartNotAllowedException;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.util.Log;

/**
 * Keeps the app running while this phone syncs its libraries or a paired
 * device syncs pictures from it, also with the screen off: without it, Android
 * freezes the app soon after the phone locks and the sync stalls. Its
 * notification shows the running sync's progress. Started, updated and
 * stopped by the Rust app (see shade-mobile/src/android.rs).
 */
public final class PeerSyncService extends Service {
    private static final String CHANNEL = "peer-sync";
    private static final int NOTIFICATION_ID = 1;

    /** The running service, if any: update posts to it directly. */
    private static PeerSyncService running;

    private PowerManager.WakeLock wakeLock;
    private boolean foreground;
    private String title = "Syncing library";
    private String text = "";
    private int completed;
    private int total;

    /** Android only lets an app in the foreground start the service. */
    public static boolean start(Context context, String title, String text, int completed, int total) {
        PeerSyncService service = running;
        if (service != null) {
            service.show(title, text, completed, total);
            return true;
        }
        Intent intent = new Intent(context, PeerSyncService.class)
                .putExtra("title", title)
                .putExtra("text", text)
                .putExtra("completed", completed)
                .putExtra("total", total);
        try {
            context.startForegroundService(intent);
            return true;
        } catch (ForegroundServiceStartNotAllowedException e) {
            // Also refused once the daily data sync time is used up.
            Log.w("shade", "device sync service not allowed to start", e);
            return false;
        }
    }

    /** Whether the running service took the new notification. */
    public static boolean update(Context context, String title, String text, int completed, int total) {
        PeerSyncService service = running;
        if (service == null) {
            return false;
        }
        service.show(title, text, completed, total);
        return true;
    }

    public static void stop(Context context) {
        context.stopService(new Intent(context, PeerSyncService.class));
    }

    @Override
    public void onCreate() {
        running = this;
        wakeLock = getSystemService(PowerManager.class)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "shade:device-sync");
        wakeLock.acquire();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null) {
            title = intent.getStringExtra("title");
            text = intent.getStringExtra("text");
            completed = intent.getIntExtra("completed", 0);
            total = intent.getIntExtra("total", 0);
        }
        post();
        return START_NOT_STICKY;
    }

    /** Replace the notification with one for the current progress. */
    private void show(String title, String text, int completed, int total) {
        this.title = title;
        this.text = text;
        this.completed = completed;
        this.total = total;
        post();
    }

    private void post() {
        NotificationManager notifications = getSystemService(NotificationManager.class);
        notifications.createNotificationChannel(new NotificationChannel(
                CHANNEL, "Device sync", NotificationManager.IMPORTANCE_LOW));
        Notification.Builder builder = new Notification.Builder(this, CHANNEL)
                .setContentTitle(title)
                .setContentText(text)
                .setSmallIcon(android.R.drawable.stat_notify_sync)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setShowWhen(false)
                .setCategory(Notification.CATEGORY_PROGRESS);
        if (total > 0) {
            builder.setProgress(total, completed, false)
                    .setSubText(completed + " of " + total);
        } else {
            builder.setProgress(0, 0, true);
        }
        if (Build.VERSION.SDK_INT >= 31) {
            // Show it now; low-importance foreground notifications are otherwise
            // held back by up to 10 s.
            builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        }
        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            builder.setContentIntent(PendingIntent.getActivity(this, 0, launch,
                    PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
        }
        Notification notification = builder.build();
        if (foreground) {
            notifications.notify(NOTIFICATION_ID, notification);
        } else {
            startForeground(
                    NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            foreground = true;
        }
    }

    /** Android 15 limits data sync services to 6 hours a day. */
    @Override
    public void onTimeout(int startId, int fgsType) {
        stopSelf();
    }

    @Override
    public void onDestroy() {
        running = null;
        stopForeground(STOP_FOREGROUND_REMOVE);
        wakeLock.release();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
