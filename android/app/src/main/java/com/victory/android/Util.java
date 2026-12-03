package com.victory.android;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.Locale;

/** Small things the screens and the overlay both need. */
public final class Util {

    private Util() {
    }

    public static String bytes(long value) {
        if (value < 0) {
            return "unavailable";
        }
        if (value < 1024) {
            return value + " B";
        }
        double scaled = value;
        String[] units = {"KiB", "MiB", "GiB", "TiB"};
        int unit = -1;
        do {
            scaled /= 1024.0;
            unit++;
        } while (scaled >= 1024.0 && unit < units.length - 1);
        return String.format(Locale.US, "%.1f %s", scaled, units[unit]);
    }

    public static String oneDecimal(double value) {
        return String.format(Locale.US, "%.1f", value);
    }

    /** Reads a small text file, or returns null when it cannot be read at all. */
    public static String text(String path) {
        return text(new File(path));
    }

    public static String text(File file) {
        if (!file.isFile() || !file.canRead()) {
            return null;
        }
        try (InputStream in = new FileInputStream(file)) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[4096];
            int read;
            while ((read = in.read(buffer)) > 0) {
                out.write(buffer, 0, read);
                if (out.size() > 1 << 20) {
                    break;
                }
            }
            return out.toString(StandardCharsets.UTF_8.name());
        } catch (IOException error) {
            return null;
        }
    }

    /** Runs a command and returns stdout plus stderr, or null when it could not run. */
    public static String shell(String... command) {
        try {
            Process process = new ProcessBuilder(command).redirectErrorStream(true).start();
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[4096];
            int read;
            InputStream in = process.getInputStream();
            while ((read = in.read(buffer)) > 0) {
                out.write(buffer, 0, read);
                if (out.size() > 1 << 20) {
                    break;
                }
            }
            process.waitFor();
            return out.toString(StandardCharsets.UTF_8.name());
        } catch (IOException | InterruptedException error) {
            if (error instanceof InterruptedException) {
                Thread.currentThread().interrupt();
            }
            return null;
        }
    }

    /** A fixed-width label so lines in a column do not jump as values change. */
    public static String labelled(String label, String value, int labelWidth) {
        StringBuilder line = new StringBuilder(label);
        while (line.length() < labelWidth) {
            line.append(' ');
        }
        return line.append(' ').append(value).toString();
    }

    /** An epoch-millisecond time as local wall-clock text, or "unknown" when absent. */
    public static String stamp(long epochMillis) {
        if (epochMillis <= 0) {
            return "unknown";
        }
        return new java.text.SimpleDateFormat("yyyy-MM-dd HH:mm:ss", java.util.Locale.US)
            .format(new java.util.Date(epochMillis));
    }

    public static String trim(String text, int limit) {
        if (text == null) {
            return "";
        }
        String flat = text.replace('\n', ' ').replace('\r', ' ').trim();
        return flat.length() <= limit ? flat : flat.substring(0, limit) + "...";
    }
}
