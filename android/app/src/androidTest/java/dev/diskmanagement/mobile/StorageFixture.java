package dev.diskmanagement.mobile;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.List;

public final class StorageFixture extends ContentProvider {
    @Override public boolean onCreate() { return true; }

    @Override public Cursor query(Uri uri, String[] columns, String selection, String[] args, String sort) {
        MatrixCursor cursor = new MatrixCursor(columns);
        List<String> segments = uri.getPathSegments();
        String parent = segments.get(segments.size() - 2);
        if ("root".equals(parent)) {
            cursor.addRow(new Object[]{"folder", "Nested", "vnd.android.document/directory", null});
            cursor.addRow(new Object[]{"first", "First", "application/octet-stream", 3L});
            cursor.addRow(new Object[]{"different", "Different", "application/octet-stream", 3L});
            cursor.addRow(new Object[]{"unknown", "Unknown", "application/octet-stream", null});
        } else if ("folder".equals(parent)) {
            cursor.addRow(new Object[]{"second", "Second", "application/octet-stream", 3L});
        }
        return cursor;
    }

    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) throw new FileNotFoundException("Read-only fixture");
        try {
            ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createPipe();
            new Thread(() -> {
                try (var output = new ParcelFileDescriptor.AutoCloseOutputStream(pipe[1])) {
                    String sample = "different".equals(uri.getLastPathSegment()) ? "xyz" : "abc";
                    output.write(sample.getBytes(StandardCharsets.UTF_8));
                } catch (IOException ignored) {
                    // The reader can close a cancelled stream.
                }
            }).start();
            return pipe[0];
        } catch (IOException error) {
            throw new FileNotFoundException(error.getMessage());
        }
    }

    @Override public String getType(Uri uri) { return null; }
    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String selection, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String selection, String[] args) { throw new UnsupportedOperationException(); }
}
