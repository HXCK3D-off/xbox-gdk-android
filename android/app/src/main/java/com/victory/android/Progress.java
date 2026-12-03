package com.victory.android;

import android.content.Context;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * The port's own progress, read from {@code assets/progress.properties}.
 *
 * <p>The figure and the sentences that justify it live in one file so they cannot
 * drift apart: the number is not a score, it is a summary of the lists underneath
 * it, and the blocked list is what stops the number from being optimistic.
 *
 * <p>If the file is missing or unreadable the launcher says exactly that rather
 * than showing a default percentage. A wrong number here would be the one place in
 * this app where an invented value could look like a measurement.
 */
public final class Progress {

    public final int percent;
    public final String headline;
    public final List<String> works;
    public final List<String> blocked;
    public final List<String> next;
    /** Non-null when the asset could not be read; the lists are then empty. */
    public final String error;

    private Progress(int percent, String headline, List<String> works, List<String> blocked,
                     List<String> next, String error) {
        this.percent = percent;
        this.headline = headline;
        this.works = works;
        this.blocked = blocked;
        this.next = next;
        this.error = error;
    }

    public static Progress load(Context context) {
        String text;
        try (InputStream in = context.getAssets().open("progress.properties")) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[4096];
            int read;
            while ((read = in.read(buffer)) > 0) {
                out.write(buffer, 0, read);
            }
            text = out.toString(StandardCharsets.UTF_8.name());
        } catch (IOException error) {
            return new Progress(0, "", Collections.emptyList(), Collections.emptyList(),
                Collections.emptyList(), "assets/progress.properties is missing from this build");
        }
        return parse(text);
    }

    static Progress parse(String text) {
        int percent = 0;
        String headline = "";
        List<String> works = new ArrayList<>();
        List<String> blocked = new ArrayList<>();
        List<String> next = new ArrayList<>();
        int malformed = 0;
        for (String line : text.split("\n")) {
            String trimmed = line.trim();
            if (trimmed.isEmpty() || trimmed.startsWith("#")) {
                continue;
            }
            int space = trimmed.indexOf(' ');
            if (space < 0) {
                malformed++;
                continue;
            }
            String key = trimmed.substring(0, space);
            String value = trimmed.substring(space + 1).trim();
            switch (key) {
                case "percent" -> {
                    try {
                        percent = Math.max(0, Math.min(100, Integer.parseInt(value)));
                    } catch (NumberFormatException error) {
                        malformed++;
                    }
                }
                case "headline" -> headline = value;
                case "works" -> works.add(value);
                case "blocked" -> blocked.add(value);
                case "next" -> next.add(value);
                default -> malformed++;
            }
        }
        String error = null;
        if (percent == 0 && works.isEmpty() && blocked.isEmpty()) {
            error = "assets/progress.properties has no records this build understands";
        } else if (malformed > 0) {
            error = malformed + " line(s) in assets/progress.properties were not understood";
        }
        return new Progress(percent, headline, works, blocked, next, error);
    }
}
