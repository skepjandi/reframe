package surf.reframe;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;

/**
 * Keeps the app running while an export or the agent works and the user is elsewhere
 * (crates/app/src/background.rs). It does no work itself: it holds the notification that lets the
 * process go on, with its progress and a Stop button.
 */
public class WorkService extends Service {
    private static final int AGENT = 1;
    private static final int EXPORT = 2;
    private static final int WORK_ID = 1;
    private static final int NEWS_ID = 2;
    private static final String WORK = "work";
    private static final String NEWS = "news";
    private static final String STOP = "surf.reframe.STOP";
    private static final Handler MAIN = new Handler(Looper.getMainLooper());

    // Only touched on the main thread.
    private static WorkService running;
    private static boolean wanted;
    private static String title = "";
    private static int kinds;
    private static int percent = -1;

    /** Registered from C++ (cpp/background_android.cpp). */
    private static native void nativeStopped(boolean bySystem);

    /** Begins or changes what is shown. Called through JNI from the Qt thread. */
    public static void show(Context context, String newTitle, int newKinds, int newPercent) {
        final Context app = context.getApplicationContext();
        MAIN.post(() -> {
            boolean otherKinds = kinds != newKinds;
            title = newTitle;
            kinds = newKinds;
            percent = newPercent;
            if (running != null) {
                if (otherKinds) {
                    running.stayInFront();
                } else {
                    manager(app).notify(WORK_ID, running.progress());
                }
            } else if (!wanted) {
                begin(app);
            }
        });
    }

    private static void begin(Context app) {
        ReframeActivity.askForNotifications();
        try {
            app.startForegroundService(new Intent(app, WorkService.class));
            wanted = true;
        } catch (IllegalStateException notInFront) {
            // Only what the user starts in the app may go on without it. It works on while the app is
            // open, and the next change asks again.
            wanted = false;
        }
    }

    public static void end(Context context) {
        final Context app = context.getApplicationContext();
        MAIN.post(() -> {
            wanted = false;
            if (running != null) {
                running.leave();
            }
            // One that was asked for and has not begun yet ends itself in onStartCommand.
        });
    }

    /** Says something if the user is not looking at the app. */
    public static void tell(Context context, String text) {
        final Context app = context.getApplicationContext();
        MAIN.post(() -> {
            if (ReframeActivity.isInFront()) {
                return;
            }
            channel(app, NEWS, "Finished work and questions", NotificationManager.IMPORTANCE_DEFAULT);
            // Without the permission this shows nothing.
            manager(app).notify(NEWS_ID, new Notification.Builder(app, NEWS)
                    .setSmallIcon(icon(app))
                    .setContentTitle(text)
                    .setContentIntent(openApp(app))
                    .setAutoCancel(true)
                    .build());
        });
    }

    @Override
    public void onCreate() {
        super.onCreate();
        running = this;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && STOP.equals(intent.getAction())) {
            stopped(false);
            return START_NOT_STICKY;
        }
        // The system insists on this, even if the work ended in between.
        stayInFront();
        if (!wanted) {
            leave();
        }
        // What was interrupted goes on when the user opens the app, not by itself.
        return START_NOT_STICKY;
    }

    /** From Android 15 on, the time of these services is limited. */
    @Override
    public void onTimeout(int startId, int type) {
        stopped(true);
        leave();
    }

    /** The user swiped the app away. */
    @Override
    public void onTaskRemoved(Intent rootIntent) {
        stopped(true);
        leave();
    }

    @Override
    public void onDestroy() {
        running = null;
        wanted = false;
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void leave() {
        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
    }

    private static void stopped(boolean bySystem) {
        try {
            nativeStopped(bySystem);
        } catch (UnsatisfiedLinkError notLoaded) {
            // The service outlived the process that asked for it: there is nothing to stop.
        }
    }

    private void stayInFront() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(WORK_ID, progress(), type());
        } else {
            startForeground(WORK_ID, progress());
        }
    }

    private static int type() {
        int type = 0;
        if ((kinds & EXPORT) != 0 && Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            type |= ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING;
        }
        if (type == 0 || (kinds & AGENT) != 0) {
            type |= ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC;
        }
        return type;
    }

    private Notification progress() {
        channel(this, WORK, "Work in progress", NotificationManager.IMPORTANCE_LOW);
        PendingIntent stop = PendingIntent.getService(this, 1,
                new Intent(this, WorkService.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder builder = new Notification.Builder(this, WORK)
                .setSmallIcon(icon(this))
                .setContentTitle(title)
                .setContentIntent(openApp(this))
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setCategory(Notification.CATEGORY_PROGRESS)
                .setProgress(100, Math.max(percent, 0), percent < 0)
                .addAction(new Notification.Action.Builder(null, "Stop", stop).build());
        return builder.build();
    }

    private static NotificationManager manager(Context context) {
        return context.getSystemService(NotificationManager.class);
    }

    private static void channel(Context context, String id, String name, int importance) {
        NotificationChannel channel = new NotificationChannel(id, name, importance);
        channel.setShowBadge(false);
        manager(context).createNotificationChannel(channel);
    }

    private static PendingIntent openApp(Context context) {
        Intent open = new Intent(context, ReframeActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE);
    }

    private static int icon(Context context) {
        return context.getResources().getIdentifier("ic_work", "drawable", context.getPackageName());
    }
}
