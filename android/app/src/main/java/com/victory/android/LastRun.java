package com.victory.android;

import java.util.Properties;

/**
 * What the launcher knows about the last run, and what it does not.
 *
 * <p>A run is recorded in three places because three things can end it, and only
 * two of them can write anything: the launcher writes the start, the overlay
 * service writes the last frame count and any stall it saw, and the game activity
 * writes the end when it finishes. A run whose process was killed writes no end at
 * all, and the record says so - that absence is the honest signal of a crash, not
 * an unknown to be guessed at.
 *
 * <p>The stop line is the timestamped thing that happened last, never a diagnosis.
 */
public final class LastRun {

    /** One run as recorded. Every field may be absent; {@link #present} says whether any is. */
    public static final class Record {
        public boolean present;
        public boolean endedWithoutStop;
        public long started;
        public long frames;
        public String stall;
        public String answer;

        public String describe() {
            if (!present) {
                return "No run has been recorded since this app was installed.";
            }
            StringBuilder text = new StringBuilder();
            text.append("Started ").append(Util.stamp(started)).append(".\n");
            if (frames > 0) {
                text.append("It presented ").append(frames).append(" frames before this line was written.\n");
            } else {
                text.append("No frame was presented during it.\n");
            }
            if (stall != null) {
                text.append(stall).append('\n');
            }
            if (answer != null) {
                text.append(answer).append('\n');
            }
            if (endedWithoutStop) {
                text.append("No ending was written: the process was killed or the phone restarted "
                    + "before this launcher came back.\n");
            }
            return text.toString().trim();
        }
    }

    private final Store store;

    public LastRun(Store store) {
        this.store = store;
    }

    public Record read() {
        Properties properties = store.properties();
        Record record = new Record();
        record.started = parseLong(properties.getProperty("run.started"), -1);
        record.frames = parseLong(properties.getProperty("run.frames"), -1);
        record.stall = emptyToNull(properties.getProperty("run.stall"));
        record.answer = emptyToNull(properties.getProperty("run.answer"));
        record.present = record.started > 0 || record.stall != null;
        record.endedWithoutStop = "running".equals(properties.getProperty("run.state"));
        return record;
    }

    /** Called before the game activity is started. */
    public void started() {
        Properties properties = store.properties();
        properties.setProperty("run.state", "running");
        properties.setProperty("run.started", Long.toString(System.currentTimeMillis()));
        properties.remove("run.stall");
        properties.remove("run.answer");
        properties.remove("run.frames");
        store.saveProperties(properties);
    }

    /** Called by the overlay while the game runs, and once more as it stops. */
    public void note(long frames, String stall) {
        Properties properties = store.properties();
        if (!"running".equals(properties.getProperty("run.state"))) {
            return;
        }
        if (frames >= 0) {
            properties.setProperty("run.frames", Long.toString(frames));
        }
        if (stall != null) {
            properties.setProperty("run.stall", stall);
        }
        store.saveProperties(properties);
    }

    /** Called when the game activity finishes with something to say about why. */
    public void ended(String answer) {
        Properties properties = store.properties();
        if (properties.getProperty("run.started") == null) {
            return;
        }
        properties.setProperty("run.state", "ended");
        properties.setProperty("run.answer", answer);
        store.saveProperties(properties);
    }

    /** Called after the person has seen the panel, so it does not stay for ever. */
    public void forget() {
        Properties properties = store.properties();
        properties.remove("run.started");
        properties.remove("run.state");
        properties.remove("run.frames");
        properties.remove("run.stall");
        properties.remove("run.answer");
        store.saveProperties(properties);
    }

    private static long parseLong(String text, long fallback) {
        if (text == null) {
            return fallback;
        }
        try {
            return Long.parseLong(text.trim());
        } catch (NumberFormatException error) {
            return fallback;
        }
    }

    private static String emptyToNull(String text) {
        return text == null || text.trim().isEmpty() ? null : text.trim();
    }
}
