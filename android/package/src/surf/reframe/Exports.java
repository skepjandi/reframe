package surf.reframe;

import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.provider.MediaStore;
import android.webkit.MimeTypeMap;

import androidx.core.content.FileProvider;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Finished exports (crates/app/src/share.rs). They are written to the app's own folder, which no other app
 * sees and which goes away with the app. {@link #keep} moves them to the shared folders of the device, through
 * the media store and so without a permission; {@link #share} hands them to another app.
 */
final class Exports {
    private static final String FOLDER = "Reframe";
    /** Where a file went that was moved, by the path it had. */
    private static final Map<String, Uri> MOVED = new ConcurrentHashMap<>();

    private Exports() {
    }

    /** Registered from C++ (cpp/share_android.cpp). {@code place} is empty when the files stayed where they were. */
    private static native void nativeKept(String place, int failed);

    /** Called through JNI. Always answers with {@link #nativeKept}. */
    static void keep(Context context, String[] paths) {
        new Thread(() -> {
            // Before Android 10 this takes a permission for all files. Sharing works without.
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
                nativeKept("", 0);
                return;
            }
            String place = "";
            int failed = 0;
            for (String path : paths) {
                try {
                    String folder = move(context.getContentResolver(), new File(path));
                    place = place.isEmpty() ? folder : place;
                } catch (IOException | RuntimeException e) {
                    failed++;
                }
            }
            nativeKept(place, failed);
        }, "reframe-keep").start();
    }

    private static String mimeType(File file) {
        String name = file.getName();
        String ending = name.substring(name.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT);
        String type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ending);
        if (type != null) {
            return type;
        }
        return "mkv".equals(ending) ? "video/x-matroska" : "application/octet-stream";
    }

    /** Copies the file to the shared folder for its kind, deletes the original and returns the folder. */
    @android.annotation.TargetApi(Build.VERSION_CODES.Q)
    private static String move(ContentResolver resolver, File file) throws IOException {
        String type = mimeType(file);
        Uri collection;
        String folder;
        if (type.startsWith("video/")) {
            collection = MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
            folder = Environment.DIRECTORY_MOVIES;
        } else if (type.startsWith("image/")) {
            collection = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
            folder = Environment.DIRECTORY_PICTURES;
        } else if (type.startsWith("audio/")) {
            collection = MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
            folder = Environment.DIRECTORY_MUSIC;
        } else {
            collection = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
            folder = Environment.DIRECTORY_DOWNLOADS;
        }
        folder = folder + "/" + FOLDER;
        ContentValues values = new ContentValues();
        values.put(MediaStore.MediaColumns.DISPLAY_NAME, file.getName());
        values.put(MediaStore.MediaColumns.MIME_TYPE, type);
        values.put(MediaStore.MediaColumns.RELATIVE_PATH, folder);
        // Nobody else sees it before it is complete.
        values.put(MediaStore.MediaColumns.IS_PENDING, 1);
        Uri uri = resolver.insert(collection, values);
        if (uri == null) {
            throw new IOException("the media store took no " + type);
        }
        boolean complete = false;
        try {
            try (InputStream in = new FileInputStream(file); OutputStream out = resolver.openOutputStream(uri)) {
                if (out == null) {
                    throw new IOException("cannot write " + uri);
                }
                byte[] buffer = new byte[1024 * 1024];
                int read;
                while ((read = in.read(buffer)) > 0) {
                    out.write(buffer, 0, read);
                }
            }
            ContentValues done = new ContentValues();
            done.put(MediaStore.MediaColumns.IS_PENDING, 0);
            resolver.update(uri, done, null, null);
            complete = true;
        } finally {
            if (!complete) {
                resolver.delete(uri, null, null);
            }
        }
        MOVED.put(file.getPath(), uri);
        file.delete();
        return folder;
    }

    /** Called through JNI. Files that were moved are shared from where they are now. */
    static void share(Context context, String[] paths) {
        ArrayList<Uri> uris = new ArrayList<>();
        String type = null;
        for (String path : paths) {
            File file = new File(path);
            Uri uri = MOVED.get(path);
            uris.add(uri != null ? uri : FileProvider.getUriForFile(context, context.getPackageName() + ".qtprovider", file));
            String one = mimeType(file);
            type = type == null || type.equals(one) ? one : "*/*";
        }
        Intent send = new Intent(uris.size() == 1 ? Intent.ACTION_SEND : Intent.ACTION_SEND_MULTIPLE);
        send.setType(type);
        if (uris.size() == 1) {
            send.putExtra(Intent.EXTRA_STREAM, uris.get(0));
        } else {
            send.putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris);
        }
        ClipData clip = ClipData.newRawUri(null, uris.get(0));
        for (Uri uri : uris.subList(1, uris.size())) {
            clip.addItem(new ClipData.Item(uri));
        }
        // The receiver may read these files and nothing else.
        send.setClipData(clip);
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        new Handler(Looper.getMainLooper()).post(() -> {
            try {
                context.startActivity(Intent.createChooser(send, null));
            } catch (ActivityNotFoundException nobody) {
                // The chooser itself says when no app takes the file.
            }
        });
    }
}
