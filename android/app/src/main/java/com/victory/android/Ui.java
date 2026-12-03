package com.victory.android;

import android.content.Context;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.CompoundButton;
import android.widget.LinearLayout;
import android.widget.Switch;
import android.widget.TextView;

/**
 * The launcher's whole look, in one file.
 *
 * <p>Platform views only: this APK has no Kotlin, no Compose and no AndroidX, and
 * every view here is built in code so the build has nothing to resolve beyond the
 * SDK it already needs. The point of the design is readability on a phone held at
 * arm's length: one column, cards, monospace for anything that is a measurement,
 * and colour used only to say "this is fine", "this needs you" or "this is wrong".
 */
final class Ui {

    static final int BACKGROUND = 0xFF0B0D10;
    static final int CARD = 0xFF15181D;
    static final int STROKE = 0xFF23272E;
    static final int TEXT = 0xFFE9ECEF;
    static final int DIM = 0xFF9AA3AE;
    static final int ACCENT = 0xFF7FD4A1;
    static final int WARN = 0xFFE8B15A;
    static final int BAD = 0xFFE07070;

    private Ui() {
    }

    static int dp(Context context, float value) {
        return Math.round(value * context.getResources().getDisplayMetrics().density);
    }

    /** The background every screen sits on, with room for the system bars. */
    static LinearLayout screen(Context context) {
        LinearLayout column = new LinearLayout(context);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setBackgroundColor(BACKGROUND);
        int pad = dp(context, 16);
        column.setPadding(pad, pad, pad, dp(context, 96));
        return column;
    }

    /** A card: a heading and whatever the caller adds under it. */
    static LinearLayout card(Context context, String heading) {
        LinearLayout card = new LinearLayout(context);
        card.setOrientation(LinearLayout.VERTICAL);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(CARD);
        shape.setCornerRadius(dp(context, 14));
        shape.setStroke(Math.max(1, dp(context, 0.5f) / 2), STROKE);
        card.setBackground(shape);
        int pad = dp(context, 14);
        card.setPadding(pad, pad, pad, pad);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.bottomMargin = dp(context, 12);
        card.setLayoutParams(params);
        if (heading != null && !heading.isEmpty()) {
            TextView title = text(context, heading, 13, DIM);
            title.setAllCaps(true);
            title.setLetterSpacing(0.08f);
            card.addView(title);
        }
        return card;
    }

    static TextView text(Context context, String value, float size, int colour) {
        TextView view = new TextView(context);
        view.setText(value);
        view.setTextSize(size);
        view.setTextColor(colour);
        view.setLineSpacing(dp(context, 2), 1f);
        return view;
    }

    static TextView mono(Context context, String value, float size, int colour) {
        TextView view = text(context, value, size, colour);
        view.setTypeface(Typeface.MONOSPACE);
        return view;
    }

    static TextView body(Context context, String value, int colour) {
        TextView view = text(context, value, 14, colour);
        view.setPadding(0, dp(context, 6), 0, 0);
        return view;
    }

    /** A key on the left and its value on the right, monospace value. */
    static LinearLayout line(Context context, String key, String value, int valueColour) {
        LinearLayout row = new LinearLayout(context);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setPadding(0, dp(context, 5), 0, 0);
        TextView name = text(context, key, 14, DIM);
        row.addView(name, new LinearLayout.LayoutParams(0,
            ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        TextView shown = mono(context, value, 14, valueColour);
        shown.setGravity(Gravity.END);
        row.addView(shown, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT,
            ViewGroup.LayoutParams.WRAP_CONTENT));
        return row;
    }

    /** A switch with a title and one line of explanation under it. */
    static LinearLayout toggle(Context context, String title, String explanation, boolean checked,
                               CompoundButton.OnCheckedChangeListener listener) {
        LinearLayout row = new LinearLayout(context);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setPadding(0, dp(context, 8), 0, 0);

        LinearLayout words = new LinearLayout(context);
        words.setOrientation(LinearLayout.VERTICAL);
        words.addView(text(context, title, 15, TEXT));
        if (explanation != null && !explanation.isEmpty()) {
            words.addView(text(context, explanation, 12, DIM));
        }
        row.addView(words, new LinearLayout.LayoutParams(0,
            ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        Switch control = new Switch(context);
        control.setChecked(checked);
        control.setOnCheckedChangeListener(listener);
        row.addView(control, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return row;
    }

    static Button button(Context context, String label, View.OnClickListener listener) {
        Button button = new Button(context);
        button.setText(label);
        button.setAllCaps(false);
        button.setTextSize(15);
        button.setOnClickListener(listener);
        return button;
    }

    /** A button that fills the row, for the one action a screen is really about. */
    static Button wideButton(Context context, String label, View.OnClickListener listener) {
        Button button = button(context, label, listener);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, dp(context, 52));
        params.topMargin = dp(context, 10);
        button.setLayoutParams(params);
        return button;
    }

    static View divider(Context context) {
        View view = new View(context);
        view.setBackgroundColor(STROKE);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, Math.max(1, dp(context, 0.5f)));
        params.topMargin = dp(context, 10);
        params.bottomMargin = dp(context, 2);
        view.setLayoutParams(params);
        return view;
    }

    /** The small rounded state label in the header. */
    static TextView pill(Context context, String value, int colour) {
        TextView pill = mono(context, value, 12, colour);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(Color.argb(30, Color.red(colour), Color.green(colour), Color.blue(colour)));
        shape.setCornerRadius(dp(context, 20));
        shape.setStroke(Math.max(1, dp(context, 0.5f) / 2), colour);
        pill.setBackground(shape);
        pill.setPadding(dp(context, 10), dp(context, 3), dp(context, 10), dp(context, 3));
        return pill;
    }
}
