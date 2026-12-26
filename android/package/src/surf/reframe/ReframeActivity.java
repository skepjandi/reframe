package surf.reframe;

import android.Manifest;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.util.Log;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.webkit.MimeTypeMap;

import org.qtproject.qt.android.bindings.QtActivity;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;

/**
 * The Qt activity plus the Import pickers (crates/app/src/media_picker.rs): the system photo picker
 * for the gallery and the document picker for files. Neither needs a permission. A picked item is a
 * content URI, not a file, so each one is copied into the cache directory and reported by path;
 * the editor's {@code start_import} action then validates it and moves it into the project.
 */
public class ReframeActivity extends QtActivity {
    private static final int REQUEST_PICK = 0x5246;
    private static final int KIND_FILES = 1;
    private static final int KIND_SHARED = 2;
    private static final int MAX_SHARED = 100;
    private static final String STAGING_DIRECTORY = "reframe-imports";
    private static final int REQUEST_NOTIFICATIONS = 0x5247;
    // Qt sets what it wants from the keyboard and shows it 15 ms later.
    private static final int AFTER_QT_MS = 50;
    private static final int IN_PLACE = EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI;

    // Only touched on the main thread. A static reference would leak without onDestroy.
    private static ReframeActivity open;
    private static boolean inFront;
    // What another app shared and the user has not decided about. Only touched on the main thread.
    private List<Uri> shared = new ArrayList<>();

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        open = this;
        if (state == null) {
            keepShared(getIntent());
        }
    }

    /** Back on the first page: the app stays as it is, in the background. */
    static void leave() {
        new Handler(Looper.getMainLooper()).post(() -> {
            if (open != null) {
                open.moveTaskToBack(true);
            }
        });
    }

    /**
     * Keeps the keyboard from covering a phone on its side with a typing view of its own, in which Qt's
     * text does not show. Qt 6.9 cannot say this (Qt.ImhNoFullscreen came later), so it is added to the
     * options of the view that Qt types in.
     */
    static void typeInPlace() {
        new Handler(Looper.getMainLooper()).postDelayed(() -> {
            View typing = open == null ? null : open.getCurrentFocus();
            if (typing == null) {
                return;
            }
            try {
                Field options = typing.getClass().getDeclaredField("m_imeOptions");
                options.setAccessible(true);
                int asked = options.getInt(typing);
                if ((asked & IN_PLACE) != IN_PLACE) {
                    options.setInt(typing, asked | IN_PLACE);
                    open.getSystemService(InputMethodManager.class).restartInput(typing);
                }
            } catch (NoSuchFieldException notText) {
                // The view with the focus is not the one Qt types in.
            } catch (IllegalAccessException error) {
                Log.w("reframe", "the keyboard may cover the window", error);
            }
        }, AFTER_QT_MS);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        keepShared(intent);
        tellShared();
    }

    /** What {@link ShareActivity} passed on. Nothing is copied before the user says what to do with it. */
    private void keepShared(Intent intent) {
        ClipData clip = intent == null || !ShareActivity.ACTION.equals(intent.getAction()) ? null : intent.getClipData();
        if (clip == null) {
            return;
        }
        List<Uri> found = new ArrayList<>();
        for (int i = 0; i < clip.getItemCount() && found.size() < MAX_SHARED; i++) {
            Uri uri = clip.getItemAt(i).getUri();
            // Any app can send this. Our own files must not come back as somebody's media.
            if (uri != null && "content".equals(uri.getScheme()) && uri.getAuthority() != null
                    && !uri.getAuthority().contains(getPackageName())) {
                found.add(uri);
            }
        }
        shared = found;
    }

    /** Called through JNI when the editor is there, and here when something arrives later. */
    public void tellShared() {
        runOnUiThread(() -> {
            if (shared.isEmpty()) {
                return;
            }
            try {
                nativeShared(shared.size());
            } catch (UnsatisfiedLinkError notLoaded) {
                // The editor asks once it is there.
            }
        });
    }

    @Override
    protected void onResume() {
        super.onResume();
        inFront = true;
    }

    @Override
    protected void onPause() {
        inFront = false;
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        if (open == this) {
            open = null;
        }
        super.onDestroy();
    }

    static boolean isInFront() {
        return inFront;
    }

    /**
     * Asked when the first long work begins, never at the start of the app, and once: whoever says no
     * finds it in the system's settings. The work goes on without it, only unseen.
     */
    static void askForNotifications() {
        if (open == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            return;
        }
        String permission = Manifest.permission.POST_NOTIFICATIONS;
        SharedPreferences asked = open.getPreferences(MODE_PRIVATE);
        if (open.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
                || asked.getBoolean(permission, false)) {
            return;
        }
        asked.edit().putBoolean(permission, true).apply();
        open.requestPermissions(new String[] {permission}, REQUEST_NOTIFICATIONS);
    }

    /** Registered from C++ (cpp/media_picker_android.cpp); always answers, also on cancel. */
    private static native void nativePicked(String[] paths, int failed);

    private static native void nativeShared(int count);

    /** Called through JNI from the Qt thread. {@code kind}: 0 gallery, 1 files, 2 what was shared. */
    public void pickMedia(final int kind) {
        runOnUiThread(() -> {
            deleteRecursively(new File(getCacheDir(), STAGING_DIRECTORY));
            if (kind == KIND_SHARED) {
                final List<Uri> uris = shared;
                shared = new ArrayList<>();
                new Thread(() -> stage(uris), "reframe-import").start();
                return;
            }
            try {
                startActivityForResult(pickerIntent(kind), REQUEST_PICK);
            } catch (ActivityNotFoundException e) {
                answer(new String[0], 0);
            }
        });
    }

    private static Intent pickerIntent(int kind) {
        if (kind != KIND_FILES && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Intent photos = new Intent(MediaStore.ACTION_PICK_IMAGES);
            photos.putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, MediaStore.getPickImagesMaxLimit());
            return photos;
        }
        Intent documents = new Intent(kind == KIND_FILES ? Intent.ACTION_OPEN_DOCUMENT : Intent.ACTION_GET_CONTENT);
        documents.addCategory(Intent.CATEGORY_OPENABLE);
        documents.setType("*/*");
        documents.putExtra(Intent.EXTRA_MIME_TYPES, kind == KIND_FILES
                ? new String[] {"video/*", "image/*", "audio/*"}
                : new String[] {"video/*", "image/*"});
        documents.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        return documents;
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        if (requestCode != REQUEST_PICK) {
            super.onActivityResult(requestCode, resultCode, data);
            return;
        }
        final List<Uri> uris = new ArrayList<>();
        if (resultCode == RESULT_OK && data != null) {
            ClipData clip = data.getClipData();
            if (clip != null) {
                for (int i = 0; i < clip.getItemCount(); i++) {
                    uris.add(clip.getItemAt(i).getUri());
                }
            } else if (data.getData() != null) {
                uris.add(data.getData());
            }
        }
        new Thread(() -> stage(uris), "reframe-import").start();
    }

    private void stage(List<Uri> uris) {
        File batch = new File(new File(getCacheDir(), STAGING_DIRECTORY), UUID.randomUUID().toString());
        List<String> paths = new ArrayList<>();
        int failed = 0;
        for (int i = 0; i < uris.size(); i++) {
            try {
                paths.add(copy(uris.get(i), new File(batch, Integer.toString(i))).getAbsolutePath());
            } catch (IOException | SecurityException e) {
                failed++;
            }
        }
        answer(paths.toArray(new String[0]), failed);
    }

    private File copy(Uri uri, File directory) throws IOException {
        if (!directory.mkdirs()) {
            throw new IOException("cannot create " + directory);
        }
        File target = new File(directory, displayName(uri));
        boolean copied = false;
        try (InputStream in = getContentResolver().openInputStream(uri);
             OutputStream out = new FileOutputStream(target)) {
            if (in == null) {
                throw new IOException("cannot open " + uri);
            }
            byte[] buffer = new byte[256 * 1024];
            int read;
            while ((read = in.read(buffer)) > 0) {
                out.write(buffer, 0, read);
            }
            copied = true;
        } finally {
            if (!copied) {
                target.delete();
            }
        }
        return target;
    }

    /** The provider's file name, made safe as one path segment, with an extension (import needs one). */
    private String displayName(Uri uri) {
        String name = null;
        try (Cursor cursor = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                name = cursor.getString(0);
            }
        } catch (RuntimeException e) {
            name = null;
        }
        name = (name == null ? "" : name.replaceAll("[/\\\\\\p{Cntrl}]", "_")).trim();
        if (name.isEmpty() || name.equals(".") || name.equals("..")) {
            name = "media";
        }
        if (name.indexOf('.') <= 0) {
            String extension = MimeTypeMap.getSingleton().getExtensionFromMimeType(getContentResolver().getType(uri));
            if (extension != null) {
                name = name + "." + extension;
            }
        }
        return name;
    }

    private static void answer(String[] paths, int failed) {
        try {
            nativePicked(paths, failed);
        } catch (UnsatisfiedLinkError notLoaded) {
            // The picker outlived the process that asked for it; nobody is waiting for the answer.
        }
    }

    private static void deleteRecursively(File file) {
        File[] children = file.listFiles();
        if (children != null) {
            for (File child : children) {
                deleteRecursively(child);
            }
        }
        file.delete();
    }
}
