package com.victory.android;

import java.io.File;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * What the phone will tell us about itself, and nothing it will not.
 *
 * <p>Every number here is read from a file the kernel or the driver publishes:
 * {@code /proc/meminfo}, {@code /proc/self/statm}, {@code /proc/stat},
 * {@code /proc/self/task/<tid>/stat} and, for the GPU, Adreno's kgsl nodes. Where a node
 * does not exist or does not answer, the value is {@code null} and the screens say
 * "unavailable" rather than showing an estimate dressed as a measurement.
 *
 * <p>Frame rate and jitter come from the loader's own present callback, through
 * {@link Native}: the title presents through the host's Vulkan path, so nothing in the
 * Java process sees those frames.
 */
public final class Meters {

    /** One reading. Fields are filled as far as the platform allows. */
    public static final class Sample {
        public long ramTotal;
        public long ramAvailable;
        public long processRss;
        public double cpuPercent = -1;
        public List<ThreadCpu> threads = Collections.emptyList();
        public Double gpuPercent;
        public long gpuClockHz = -1;
        public long gpuMaxClockHz = -1;
        public String gpuSource = "";
        public boolean framesAvailable;
        public long presents;
        /** Milliseconds since the title's last present, or -1 when it has never presented. */
        public long presentAgeMillis = -1;
        /** True when the title has presented and then stopped; the host keeps its last frame. */
        public boolean stalled;
        public long maxGapNanos;
        public double fps = -1;
        public double frameMillis = -1;
        public double jitterMillis = -1;

        public String ramLine() {
            if (ramTotal <= 0) {
                return "unavailable";
            }
            return Util.bytes(ramTotal - ramAvailable) + " of " + Util.bytes(ramTotal)
                + " used, this app " + Util.bytes(processRss);
        }

        public String cpuLine() {
            if (cpuPercent < 0) {
                return "unavailable";
            }
            return Util.oneDecimal(cpuPercent) + "% of " + Runtime.getRuntime().availableProcessors()
                + " cores";
        }

        public String gpuLine() {
            if (gpuPercent == null) {
                return "unavailable";
            }
            String clock = gpuClockHz > 0 ? " at " + (gpuClockHz / 1_000_000) + " MHz" : "";
            return Util.oneDecimal(gpuPercent) + "%" + clock;
        }

        /**
         * The title's own present count, and its rate only while it is still presenting.
         *
         * <p>A rate computed from the first few frames and then frozen is the one lie this
         * row could tell: the host re-presents its last frame for as long as the app lives,
         * so frames keep reaching the display after the title has stopped drawing. When the
         * presents counter has stopped moving there is no rate to report, only the count and
         * how long it has been still.
         */
        public String fpsLine() {
            if (!framesAvailable) {
                return "unavailable: the title has presented nothing";
            }
            String frames = presents == 1 ? "1 frame" : presents + " frames";
            if (stalled) {
                return "stopped after " + frames + ", none for "
                    + Util.oneDecimal(presentAgeMillis / 1000.0) + " s";
            }
            if (fps < 0) {
                return "measuring";
            }
            return frames + " so far, " + Util.oneDecimal(fps) + " fps, "
                + Util.oneDecimal(frameMillis) + " ms";
        }

        public String jitterLine() {
            if (!framesAvailable || jitterMillis < 0) {
                return "unavailable";
            }
            return Util.oneDecimal(jitterMillis) + " ms worst gap over the mean";
        }
    }

    /** One thread's share of one core, over the sampling interval. */
    public static final class ThreadCpu {
        public final String name;
        public final double percent;

        ThreadCpu(String name, double percent) {
            this.name = name;
            this.percent = percent;
        }
    }

    /** The same threshold the HUD's stall line uses, so the two never disagree. */
    static final long STALL_MILLIS = 1200;

    private long lastPresents = -1;
    private long lastPresentSampleNanos;
    private double lastFps = -1;
    private double lastFrameMillis = -1;

    private long lastTotalJiffies = -1;
    private double lastCpuPercent = -1;
    private final java.util.Map<String, Long> lastThreadJiffies = new java.util.HashMap<>();

    /** Reads everything. Cheap enough for a few hertz; never call it per frame. */
    public Sample sample() {
        Sample sample = new Sample();
        readMemory(sample);
        readCpu(sample);
        readGpu(sample);
        readFrames(sample);
        return sample;
    }

    private void readMemory(Sample sample) {
        String meminfo = Util.text("/proc/meminfo");
        if (meminfo != null) {
            for (String line : meminfo.split("\n")) {
                long kib = firstNumber(line);
                if (kib < 0) {
                    continue;
                }
                if (line.startsWith("MemTotal:")) {
                    sample.ramTotal = kib * 1024;
                } else if (line.startsWith("MemAvailable:")) {
                    sample.ramAvailable = kib * 1024;
                }
            }
        }
        String statm = Util.text("/proc/self/statm");
        if (statm != null) {
            String[] fields = statm.trim().split("\\s+");
            if (fields.length > 1) {
                long pages = parseLong(fields[1], -1);
                if (pages > 0) {
                    sample.processRss = pages * 4096L;
                }
            }
        }
    }

    private void readCpu(Sample sample) {
        long total = totalJiffies();
        long busy = busyJiffies();
        long totalDelta = lastTotalJiffies > 0 ? total - lastTotalJiffies : -1;
        if (totalDelta > 0 && lastBusyJiffies > 0) {
            double busyDelta = busy - lastBusyJiffies;
            lastCpuPercent = 100.0 * busyDelta / totalDelta;
        }
        sample.cpuPercent = lastCpuPercent;

        // Every thread's share is its jiffies over the same interval's jiffies, and
        // the interval counts every core, so the result is a share of one core.
        if (totalDelta > 0) {
            List<ThreadCpu> threads = new ArrayList<>();
            File tasks = new File("/proc/self/task");
            String[] tids = tasks.list();
            if (tids != null) {
                for (String tid : tids) {
                    String stat = Util.text("/proc/self/task/" + tid + "/stat");
                    if (stat == null) {
                        continue;
                    }
                    int close = stat.lastIndexOf(')');
                    if (close < 0) {
                        continue;
                    }
                    String name = stat.substring(stat.indexOf('(') + 1, close);
                    String[] fields = stat.substring(close + 1).trim().split("\\s+");
                    if (fields.length < 13) {
                        continue;
                    }
                    long jiffies = parseLong(fields[11], 0) + parseLong(fields[12], 0);
                    Long before = lastThreadJiffies.put(name + "/" + tid, jiffies);
                    if (before != null && jiffies >= before) {
                        threads.add(new ThreadCpu(name, 100.0 * (jiffies - before) / totalDelta));
                    }
                }
            }
            Collections.sort(threads, (a, b) -> Double.compare(b.percent, a.percent));
            sample.threads = threads.subList(0, Math.min(4, threads.size()));
        }

        lastTotalJiffies = total;
        lastBusyJiffies = busy;
    }

    private long lastBusyJiffies;

    private long totalJiffies() {
        String stat = Util.text("/proc/stat");
        if (stat == null) {
            return -1;
        }
        for (String line : stat.split("\n")) {
            if (!line.startsWith("cpu ")) {
                continue;
            }
            String[] fields = line.trim().split("\\s+");
            long total = 0;
            for (int i = 1; i < fields.length; i++) {
                total += parseLong(fields[i], 0);
            }
            return total;
        }
        return -1;
    }

    private long busyJiffies() {
        String stat = Util.text("/proc/stat");
        if (stat == null) {
            return -1;
        }
        for (String line : stat.split("\n")) {
            if (!line.startsWith("cpu ")) {
                continue;
            }
            String[] fields = line.trim().split("\\s+");
            long busy = 0;
            // user nice system irq softirq steal; idle and iowait are not busy.
            for (int i = 1; i < fields.length && i <= 6; i++) {
                if (i == 4 || i == 5) {
                    continue;
                }
                busy += parseLong(fields[i], 0);
            }
            return busy;
        }
        return -1;
    }

    private void readGpu(Sample sample) {
        String busy = Util.text("/sys/class/kgsl/kgsl-3d0/gpubusy");
        if (busy != null) {
            String[] parts = busy.trim().split("\\s+");
            if (parts.length >= 2) {
                long used = parseLong(parts[0], -1);
                long total = parseLong(parts[1], -1);
                if (used >= 0 && total > 0) {
                    sample.gpuPercent = 100.0 * used / total;
                    sample.gpuSource = "kgsl/gpubusy";
                }
            }
        }
        if (sample.gpuPercent == null) {
            String percentage = Util.text("/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage");
            if (percentage != null) {
                long value = firstNumber(percentage);
                if (value >= 0 && value <= 100) {
                    sample.gpuPercent = (double) value;
                    sample.gpuSource = "kgsl/gpu_busy_percentage";
                }
            }
        }
        sample.gpuClockHz = firstNumber(Util.text("/sys/class/kgsl/kgsl-3d0/gpuclk"));
        sample.gpuMaxClockHz = firstNumber(Util.text("/sys/class/kgsl/kgsl-3d0/max_gpuclk"));
        if (sample.gpuMaxClockHz <= 0) {
            sample.gpuMaxClockHz = firstNumber(Util.text("/sys/class/kgsl/kgsl-3d0/devfreq/max_freq"));
        }
    }

    private void readFrames(Sample sample) {
        if (!Native.available()) {
            sample.framesAvailable = false;
            return;
        }
        try {
            sample.presents = Native.presents();
            sample.maxGapNanos = Native.maxPresentGapNanos();
            sample.presentAgeMillis = Native.lastPresentAgeMillis();
            sample.framesAvailable = sample.presents > 0;
            sample.stalled = sample.framesAvailable && sample.presentAgeMillis >= STALL_MILLIS;
        } catch (UnsatisfiedLinkError | NoClassDefFoundError error) {
            sample.framesAvailable = false;
            return;
        }
        long now = System.nanoTime();
        if (lastPresents >= 0 && sample.presents > lastPresents && lastPresentSampleNanos > 0) {
            long frames = sample.presents - lastPresents;
            double seconds = (now - lastPresentSampleNanos) / 1e9;
            if (seconds > 0.05) {
                lastFps = frames / seconds;
                lastFrameMillis = 1000.0 / lastFps;
            }
        }
        lastPresents = sample.presents;
        lastPresentSampleNanos = now;
        sample.fps = lastFps;
        sample.frameMillis = lastFrameMillis;
        if (lastFps > 0 && sample.maxGapNanos > 0) {
            sample.jitterMillis = sample.maxGapNanos / 1e6 - lastFrameMillis;
            if (sample.jitterMillis < 0) {
                sample.jitterMillis = 0;
            }
        }
    }

    private static long firstNumber(String text) {
        if (text == null) {
            return -1;
        }
        StringBuilder digits = new StringBuilder();
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c >= '0' && c <= '9') {
                digits.append(c);
            } else if (digits.length() > 0) {
                break;
            }
        }
        return digits.length() == 0 ? -1 : parseLong(digits.toString(), -1);
    }

    private static long parseLong(String text, long fallback) {
        try {
            return Long.parseLong(text.trim());
        } catch (NumberFormatException error) {
            return fallback;
        }
    }
}
