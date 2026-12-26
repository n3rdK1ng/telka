package dev.hearth;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Intent;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.util.Locale;

/**
 * Hands video files to a player as content URIs, because Android forbids file URIs between apps.
 * It is not exported: a player can only read a URI that hearth granted to it.
 */
public final class VideoProvider extends ContentProvider {
    static Intent viewIntent(String path) {
        Uri uri = new Uri.Builder().scheme("content").authority("dev.hearth.videos").path(path).build();
        return new Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, mimeType(path))
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
    }

    private static String mimeType(String path) {
        switch (path.substring(path.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT)) {
            case "mkv": return "video/x-matroska";
            case "mp4": case "m4v": return "video/mp4";
            case "avi": return "video/x-msvideo";
            case "mov": return "video/quicktime";
            case "webm": return "video/webm";
            default: return "video/*";
        }
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public String getType(Uri uri) {
        return mimeType(uri.getPath());
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!mode.equals("r")) {
            throw new SecurityException("read only");
        }
        return ParcelFileDescriptor.open(new File(uri.getPath()), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(Uri uri, String[] columns, String where, String[] args, String order) {
        File file = new File(uri.getPath());
        if (columns == null) {
            columns = new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        }
        Object[] row = new Object[columns.length];
        for (int i = 0; i < columns.length; i++) {
            if (columns[i].equals(OpenableColumns.DISPLAY_NAME)) {
                row[i] = file.getName();
            } else if (columns[i].equals(OpenableColumns.SIZE)) {
                row[i] = file.length();
            }
        }
        MatrixCursor cursor = new MatrixCursor(columns, 1);
        cursor.addRow(row);
        return cursor;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri uri, ContentValues values, String where, String[] args) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String where, String[] args) {
        throw new UnsupportedOperationException();
    }
}
