package com.victory.android;

import android.view.Gravity;

import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Properties;
import java.util.Set;

/**
 * What the floating HUD shows, where it sits, and how big it is.
 *
 * <p>The rows are a fixed set that the app can actually measure. Nothing is in this
 * list that the phone will not answer for: there is no "GPU load" row when the
 * driver publishes no busy counter, and there is no latency row at all, because
 * input is not wired to the title yet and a number invented for it would be the
 * worst thing this overlay could do.
 *
 * <p>Stored in {@code launcher.properties}, one line per setting, so the HUD's
 * layout survives a relaunch without touching the files the loader reads.
 */
final class HudLayout {

    /** One measured line. The order of this enum is the order on screen. */
    enum Row {
        FPS("fps", "frames per second"),
        FRAME("frame", "time per frame"),
        JITTER("jitter", "worst present gap over the mean"),
        GPU("gpu", "GPU busy, read from the driver"),
        RAM("ram", "memory in use across the phone"),
        CPU("cpu", "CPU busy across all cores"),
        PRESENTS("presents", "frames presented this run");

        final String key;
        final String explanation;

        Row(String key, String explanation) {
            this.key = key;
            this.explanation = explanation;
        }

        static Row fromKey(String key) {
            for (Row row : values()) {
                if (row.key.equalsIgnoreCase(key == null ? "" : key.trim())) {
                    return row;
                }
            }
            return null;
        }
    }

    /** Where the HUD sits on the screen. */
    enum Corner {
        TOP_START("top left"), TOP_END("top right"),
        BOTTOM_START("bottom left"), BOTTOM_END("bottom right");

        final String label;

        Corner(String label) {
            this.label = label;
        }

        int gravity() {
            return switch (this) {
                case TOP_START -> Gravity.TOP | Gravity.START;
                case TOP_END -> Gravity.TOP | Gravity.END;
                case BOTTOM_START -> Gravity.BOTTOM | Gravity.START;
                case BOTTOM_END -> Gravity.BOTTOM | Gravity.END;
            };
        }

        static Corner fromKey(String key) {
            for (Corner corner : values()) {
                if (corner.name().equalsIgnoreCase(key == null ? "" : key.trim())) {
                    return corner;
                }
            }
            return TOP_START;
        }
    }

    /** Text sizes, in scaled pixels, kept to three because more is a preference. */
    enum Scale {
        SMALL(11), MEDIUM(13), LARGE(16);

        final float size;

        Scale(float size) {
            this.size = size;
        }

        static Scale fromKey(String key) {
            for (Scale scale : values()) {
                if (scale.name().equalsIgnoreCase(key == null ? "" : key.trim())) {
                    return scale;
                }
            }
            return MEDIUM;
        }
    }

    private final Set<Row> shown = new LinkedHashSet<>();
    private Corner corner = Corner.TOP_START;
    private Scale scale = Scale.MEDIUM;

    static HudLayout defaults() {
        HudLayout layout = new HudLayout();
        layout.shown.add(Row.FPS);
        layout.shown.add(Row.FRAME);
        layout.shown.add(Row.JITTER);
        layout.shown.add(Row.GPU);
        layout.shown.add(Row.RAM);
        layout.shown.add(Row.CPU);
        return layout;
    }

    static HudLayout load(Properties properties) {
        HudLayout layout = defaults();
        String rows = properties.getProperty("hud.rows");
        if (rows != null) {
            layout.shown.clear();
            for (String key : rows.split(",")) {
                Row row = Row.fromKey(key);
                if (row != null) {
                    layout.shown.add(row);
                }
            }
        }
        layout.corner = Corner.fromKey(properties.getProperty("hud.corner"));
        layout.scale = Scale.fromKey(properties.getProperty("hud.scale"));
        return layout;
    }

    void save(Properties properties) {
        StringBuilder rows = new StringBuilder();
        for (Row row : shown) {
            if (rows.length() > 0) {
                rows.append(',');
            }
            rows.append(row.key);
        }
        properties.setProperty("hud.rows", rows.toString());
        properties.setProperty("hud.corner", corner.name());
        properties.setProperty("hud.scale", scale.name());
    }

    boolean shows(Row row) {
        return shown.contains(row);
    }

    void setShown(Row row, boolean show) {
        if (show) {
            shown.add(row);
        } else {
            shown.remove(row);
        }
    }

    Corner corner() {
        return corner;
    }

    void setCorner(Corner corner) {
        this.corner = corner;
    }

    Scale scale() {
        return scale;
    }

    void setScale(Scale scale) {
        this.scale = scale;
    }

    /** The lines this layout asks for, in row order, without the stall warning. */
    List<String> lines(Meters.Sample sample) {
        List<String> lines = new ArrayList<>();
        for (Row row : Row.values()) {
            if (!shown.contains(row)) {
                continue;
            }
            lines.add(valueOf(row, sample));
        }
        return lines;
    }

    /** The stall warning, or null when frames are arriving or none ever did. */
    static String stall(long lastPresentAgeMillis, long presents) {
        if (presents <= 0 || lastPresentAgeMillis < 0 || lastPresentAgeMillis < 1200) {
            return null;
        }
        return String.format(Locale.US, "no present for %.1f s", lastPresentAgeMillis / 1000.0);
    }

    private static String valueOf(Row row, Meters.Sample sample) {
        return switch (row) {
            // A stopped title has no frame rate: the host keeps re-presenting its last
            // frame, so a rate here would describe the host and be read as the title's.
            case FPS -> sample.fps < 0 || sample.stalled ? "fps      --"
                : String.format(Locale.US, "fps  %5.1f", sample.fps);
            case FRAME -> sample.frameMillis < 0 || sample.stalled ? "frame      --"
                : String.format(Locale.US, "frame %5.1f ms", sample.frameMillis);
            case JITTER -> sample.jitterMillis < 0 ? "jitter     --"
                : String.format(Locale.US, "jitter %5.1f ms", sample.jitterMillis);
            case GPU -> sample.gpuPercent == null ? "gpu        --"
                : String.format(Locale.US, "gpu  %5.1f %%", sample.gpuPercent);
            case RAM -> sample.ramTotal <= 0 ? "ram        --"
                : String.format(Locale.US, "ram  %5.1f GiB",
                    (sample.ramTotal - sample.ramAvailable) / 1073741824.0);
            case CPU -> sample.cpuPercent < 0 ? "cpu        --"
                : String.format(Locale.US, "cpu  %5.1f %%", sample.cpuPercent);
            case PRESENTS -> String.format(Locale.US, "frames %5d", sample.presents);
        };
    }
}
