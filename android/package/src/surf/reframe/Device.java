package surf.reframe;

import android.content.BroadcastReceiver;
import android.content.ComponentCallbacks2;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.res.Configuration;
import android.os.Build;
import android.os.PowerManager;

/** Tells the app how warm the phone is, whether it saves power, and when memory runs short. */
final class Device {
    private static final int CALM = 0;
    private static final int WARM = 1;
    private static final int HOT = 2;

    private Device() {}

    /** Registered from C++ (cpp/background_android.cpp). */
    private static native void nativeStrain(int level);

    private static native void nativeMemoryLow();

    /** Called once through JNI. Everything lives as long as the process. */
    static void watch(Context context) {
        final Context app = context.getApplicationContext();
        final PowerManager power = app.getSystemService(PowerManager.class);
        app.registerReceiver(new BroadcastReceiver() {
            @Override
            public void onReceive(Context from, Intent intent) {
                report(power);
            }
        }, new IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED));
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            power.addThermalStatusListener(status -> report(power));
        }
        app.registerComponentCallbacks(new ComponentCallbacks2() {
            @Override
            public void onTrimMemory(int level) {
                nativeMemoryLow();
            }

            // Part of the interface, and still called by old systems.
            @SuppressWarnings("deprecation")
            @Override
            public void onLowMemory() {
                nativeMemoryLow();
            }

            @Override
            public void onConfigurationChanged(Configuration changed) {}
        });
        report(power);
    }

    private static void report(PowerManager power) {
        int level = power.isPowerSaveMode() ? WARM : CALM;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            int heat = power.getCurrentThermalStatus();
            if (heat >= PowerManager.THERMAL_STATUS_SEVERE) {
                level = HOT;
            } else if (heat >= PowerManager.THERMAL_STATUS_MODERATE) {
                level = WARM;
            }
        }
        nativeStrain(level);
    }
}
