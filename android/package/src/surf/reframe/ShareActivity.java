package surf.reframe;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

import java.util.ArrayList;
import java.util.List;

/**
 * Receives what the user shares from another app and passes it on. It has no window. The editor cannot
 * be the target itself: Android would start a second one inside the other app's task, and Qt can run
 * only once in a process.
 */
public class ShareActivity extends Activity {
    static final String ACTION = "surf.reframe.SHARED";

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        ClipData clip = null;
        for (Uri uri : streams(getIntent())) {
            if (clip == null) {
                clip = ClipData.newRawUri(null, uri);
            } else {
                clip.addItem(new ClipData.Item(uri));
            }
        }
        if (clip != null) {
            Intent editor = new Intent(this, ReframeActivity.class);
            editor.setAction(ACTION);
            editor.setClipData(clip);
            // The task that is there comes to the front, and what lies over the editor is closed.
            editor.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP
                    | Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_GRANT_READ_URI_PERMISSION);
            try {
                startActivity(editor);
            } catch (SecurityException notTheirs) {
                // The other app has no right to share this.
            }
        }
        finish();
    }

    // The typed variants exist from Android 13 on.
    @SuppressWarnings("deprecation")
    private static List<Uri> streams(Intent intent) {
        List<Uri> uris = new ArrayList<>();
        try {
            if (Intent.ACTION_SEND_MULTIPLE.equals(intent.getAction())) {
                List<Uri> all = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
                if (all != null) {
                    uris.addAll(all);
                }
            } else {
                uris.add(intent.getParcelableExtra(Intent.EXTRA_STREAM));
            }
        } catch (RuntimeException notReadable) {
            // Whatever another app put there instead of addresses.
            return new ArrayList<>();
        }
        uris.removeIf(uri -> uri == null);
        return uris;
    }
}
