package com.tihav.shade;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.DialogInterface;

/** Native alert dialogs for the Rust app (see shade-mobile/src/android.rs). */
public final class Alert {
    private Alert() {}

    /** The user chose button `index` of alert `token`; registered by the app. */
    static native void answered(long token, int index);

    /**
     * Shows `message` with `answers` as its buttons (at most three: positive,
     * negative, neutral). It cannot be dismissed without choosing one.
     */
    public static void show(Activity activity, String message, String[] answers, long token) {
        activity.runOnUiThread(() -> {
            AlertDialog.Builder builder =
                    new AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                            .setMessage(message)
                            .setCancelable(false);
            for (int i = 0; i < answers.length; i++) {
                int index = i;
                DialogInterface.OnClickListener listener = (dialog, which) -> answered(token, index);
                switch (i) {
                    case 0:
                        builder.setPositiveButton(answers[i], listener);
                        break;
                    case 1:
                        builder.setNegativeButton(answers[i], listener);
                        break;
                    default:
                        builder.setNeutralButton(answers[i], listener);
                        break;
                }
            }
            builder.show();
        });
    }
}
