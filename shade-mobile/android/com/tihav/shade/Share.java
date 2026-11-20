package com.tihav.shade;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.media.MediaScannerConnection;

/** The system share sheet for the Rust app (see shade-mobile/src/android.rs). */
public final class Share {
    private Share() {}

    /**
     * Shares the JPEG at `path` in shared storage. Other apps read it through
     * its MediaStore URI, which the media scanner returns once it is indexed.
     * The URI also goes in the intent's ClipData: the share sheet previews
     * and offers Copy only for content shared that way.
     */
    public static void photo(Activity activity, String path) {
        MediaScannerConnection.scanFile(activity, new String[] {path}, null, (scanned, uri) -> {
            if (uri == null) {
                throw new IllegalStateException("the media scanner did not index " + scanned);
            }
            Intent send = new Intent(Intent.ACTION_SEND)
                    .setType("image/jpeg")
                    .putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            send.setClipData(ClipData.newUri(activity.getContentResolver(), null, uri));
            activity.runOnUiThread(() -> activity.startActivity(Intent.createChooser(send, null)));
        });
    }
}
