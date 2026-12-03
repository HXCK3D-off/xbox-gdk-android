package com.victory.android;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.util.List;
import java.util.Properties;
import java.util.function.IntConsumer;

/**
 * The launcher: everything in front of the title that is not the title.
 *
 * <p>It owns five screens, and each one has a single job. Play starts a run and
 * shows what the last one did. Settings writes what the loader is told, through the
 * two files the host already reads. Overlay decides what floats above the title and
 * where. Tools writes down what happened, so a bad run can be read later. Status
 * says how far the port has got, in the port's own numbers.
 *
 * <p>The hard rule for all of it: nothing here is on the frame path. A setting is a
 * file, the HUD is a separate window sampled at two hertz, and the one call into the
 * host reads counters it already keeps.
 */
public final class LauncherActivity extends Activity {

    private static final String TAB_PLAY = "play";
    private static final String TAB_SETTINGS = "settings";
    private static final String TAB_OVERLAY = "overlay";
    private static final String TAB_TOOLS = "tools";
    private static final String TAB_STATUS = "status";

    private final Handler ticker = new Handler(Looper.getMainLooper());

    private Store store;
    private Settings settings;
    private LastRun lastRun;
    private Progress progress;
    private final Meters meters = new Meters();
    private Meters.Sample sample = new Meters.Sample();

    private LinearLayout content;
    private TextView pill;
    private LinearLayout bar;
    private String tab = TAB_PLAY;
    private boolean launchedGame;

    private TextView liveRam;
    private TextView liveCpu;
    private TextView liveThreads;
    private TextView liveGpu;
    private TextView liveFrames;
    private TextView liveStop;
    private TextView liveExtent;
    private TextView liveGap;

    private final Runnable tickerTick = new Runnable() {
        @Override
        public void run() {
            sample = meters.sample();
            updatePill();
            if (TAB_STATUS.equals(tab)) {
                updateLive();
            }
            ticker.postDelayed(this, 1000);
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        store = new Store(this);
        lastRun = new LastRun(store);
        progress = Progress.load(this);
        reset();
        buildShell();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (launchedGame) {
            launchedGame = false;
            // The ending is written by the game activity itself, and only when it was
            // really destroyed: a person who went home and came back through the
            // launcher still has a title running behind it, and the HUD must survive
            // that. Only a finished run stops the watching.
            if (!"running".equals(store.properties().getProperty("run.state"))) {
                stopService(OverlayService.stopIntent(this));
            }
            reset();
            setTab(tab);
        }
        ticker.removeCallbacks(tickerTick);
        ticker.post(tickerTick);
    }

    @Override
    protected void onPause() {
        super.onPause();
        ticker.removeCallbacks(tickerTick);
    }

    @Override
    protected void onDestroy() {
        ticker.removeCallbacksAndMessages(null);
        super.onDestroy();
    }

    private void reset() {
        settings = store.load();
    }

    // ---- shell ---------------------------------------------------------

    private void buildShell() {
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setBackgroundColor(Ui.BACKGROUND);

        LinearLayout header = new LinearLayout(this);
        header.setOrientation(LinearLayout.HORIZONTAL);
        header.setGravity(Gravity.CENTER_VERTICAL);
        int pad = Ui.dp(this, 16);
        header.setPadding(pad, Ui.dp(this, 14), pad, Ui.dp(this, 6));
        TextView name = Ui.text(this, "Victory", 22, Ui.TEXT);
        name.setTypeface(Typeface.DEFAULT_BOLD);
        header.addView(name, new LinearLayout.LayoutParams(0,
            ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        pill = Ui.pill(this, "idle", Ui.DIM);
        header.addView(pill);
        column.addView(header);

        ScrollView scroller = new ScrollView(this);
        scroller.setFillViewport(true);
        content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        content.setPadding(pad, Ui.dp(this, 4), pad, Ui.dp(this, 20));
        scroller.addView(content);
        column.addView(scroller, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setBackgroundColor(Ui.CARD);
        bar.setPadding(0, Ui.dp(this, 6), 0, Ui.dp(this, 10));
        addTab(TAB_PLAY, "Play");
        addTab(TAB_SETTINGS, "Settings");
        addTab(TAB_OVERLAY, "Overlay");
        addTab(TAB_TOOLS, "Tools");
        addTab(TAB_STATUS, "Status");
        column.addView(bar);

        // The window is edge to edge on the newer releases, so the bars' heights come
        // from the insets rather than from a guess: the header keeps its own padding
        // and adds the status bar's, the tab bar does the same with the navigation bar.
        column.setOnApplyWindowInsetsListener((view, insets) -> {
            android.graphics.Insets system = insets.getInsets(
                android.view.WindowInsets.Type.systemBars()
                    | android.view.WindowInsets.Type.displayCutout());
            header.setPadding(pad, Ui.dp(this, 14) + system.top, pad, Ui.dp(this, 6));
            bar.setPadding(0, Ui.dp(this, 6), 0, Ui.dp(this, 10) + system.bottom);
            return insets;
        });

        setContentView(column);
        setTab(TAB_PLAY);
    }

    private void addTab(String key, String label) {
        TextView item = Ui.text(this, label, 12, Ui.DIM);
        item.setGravity(Gravity.CENTER);
        item.setPadding(0, Ui.dp(this, 10), 0, Ui.dp(this, 6));
        item.setOnClickListener(view -> setTab(key));
        item.setTag(key);
        bar.addView(item, new LinearLayout.LayoutParams(0,
            ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
    }

    private void setTab(String key) {
        tab = key;
        liveRam = null;
        liveCpu = null;
        liveThreads = null;
        liveGpu = null;
        liveFrames = null;
        liveStop = null;
        liveExtent = null;
        liveGap = null;
        for (int index = 0; index < bar.getChildCount(); index++) {
            TextView item = (TextView) bar.getChildAt(index);
            boolean active = key.equals(item.getTag());
            item.setTextColor(active ? Ui.ACCENT : Ui.DIM);
            item.setTypeface(active ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
        }
        View screen = switch (key) {
            case TAB_SETTINGS -> buildSettings();
            case TAB_OVERLAY -> buildOverlay();
            case TAB_TOOLS -> buildTools();
            case TAB_STATUS -> buildStatus();
            default -> buildPlay();
        };
        content.removeAllViews();
        content.addView(screen);
        updatePill();
    }

    private void rebuild() {
        setTab(tab);
    }

    private void updatePill() {
        if (pill == null) {
            return;
        }
        long age = sample.framesAvailable && Native.available()
            ? Native.lastPresentAgeMillis() : -1;
        if (sample.presents <= 0) {
            pill.setText("idle");
            pill.setTextColor(Ui.DIM);
        } else if (age >= 0 && age < 1200) {
            pill.setText("drawing");
            pill.setTextColor(Ui.ACCENT);
        } else {
            pill.setText("stalled");
            pill.setTextColor(Ui.WARN);
        }
    }

    private void toast(String message) {
        Toast.makeText(this, message, Toast.LENGTH_LONG).show();
    }

    // ---- Play ----------------------------------------------------------

    private View buildPlay() {
        LinearLayout screen = Ui.screen(this);

        LinearLayout run = Ui.card(this, "Run");
        run.addView(Ui.mono(this, settings.summary(), 14, Ui.TEXT));
        File title = store.titleExecutable();
        boolean ready = title.isFile();
        Button play = Ui.wideButton(this, ready ? "Play" : "Title missing",
            view -> play());
        play.setEnabled(ready);
        run.addView(play);
        if (!ready) {
            run.addView(Ui.body(this,
                "The title goes at " + title.getAbsolutePath()
                    + ". Push it once with adb and it stays across runs.", Ui.WARN));
        }
        run.addView(Ui.body(this,
            "The title runs in this process. The HUD, if it is on, floats above it "
                + "and samples twice a second.", Ui.DIM));
        screen.addView(run);

        screen.addView(checksCard());
        screen.addView(lastRunCard());

        LinearLayout state = Ui.card(this, "This build");
        state.addView(Ui.line(this, "Build", BuildConfig.BUILD_STAMP, Ui.TEXT));
        state.addView(Ui.line(this, "Process up", Diagnostics.uptime(), Ui.TEXT));
        state.addView(Ui.line(this, "Host library", Native.available() ? "loaded" : "not loaded",
            Native.available() ? Ui.ACCENT : Ui.DIM));
        screen.addView(state);
        return screen;
    }

    private View checksCard() {
        LinearLayout card = Ui.card(this, "Before Play");
        File title = store.titleExecutable();
        card.addView(Ui.line(this, "Title", title.isFile() ? Util.bytes(title.length()) : "missing",
            title.isFile() ? Ui.ACCENT : Ui.BAD));
        boolean permission = Diagnostics.overlayPermission(this);
        card.addView(Ui.line(this, "Overlay window", permission ? "permitted" : "not permitted",
            permission ? Ui.ACCENT : Ui.WARN));
        if (settings.usesTunnel()) {
            LinearLayout tunnel = Ui.line(this, "Tunnel " + settings.tunnelHost() + ":"
                + settings.tunnelPort(), "checking", Ui.DIM);
            card.addView(tunnel);
            probeTunnel((TextView) tunnel.getChildAt(1));
        } else {
            card.addView(Ui.line(this, "Content", settings.contentDirectory().isEmpty()
                ? "loader default" : settings.contentDirectory(), Ui.TEXT));
        }
        card.addView(Ui.line(this, "Safe mode", settings.safeMode() ? "on" : "off",
            settings.safeMode() ? Ui.WARN : Ui.TEXT));
        card.addView(Ui.line(this, "HUD",
            hudEnabled() ? "on, " + HudLayout.load(store.properties()).corner().label : "off",
            Ui.TEXT));
        return card;
    }

    private View lastRunCard() {
        LinearLayout card = Ui.card(this, "Last run");
        LastRun.Record record = lastRun.read();
        card.addView(Ui.body(this, record.describe(),
            record.endedWithoutStop ? Ui.WARN : Ui.DIM));
        if (record.present) {
            card.addView(Ui.button(this, "Forget this record", view -> {
                lastRun.forget();
                rebuild();
            }));
        }
        return card;
    }

    /** Asks the loopback port whether anything answers, off the UI thread. */
    private void probeTunnel(TextView value) {
        String host = settings.tunnelHost();
        int port = settings.tunnelPort();
        new Thread(() -> {
            boolean open;
            try (Socket socket = new Socket()) {
                socket.connect(new InetSocketAddress(host, port), 400);
                open = true;
            } catch (IOException error) {
                open = false;
            }
            boolean answer = open;
            runOnUiThread(() -> {
                value.setText(answer ? "listening" : "nothing answers");
                value.setTextColor(answer ? Ui.ACCENT : Ui.WARN);
            });
        }, "tunnel-probe").start();
    }

    private void play() {
        if (!store.titleExecutable().isFile()) {
            toast("No title at " + store.titleExecutable().getAbsolutePath());
            return;
        }
        lastRun.started();
        if (!settings.safeMode() && overlayEnabled() && Diagnostics.overlayPermission(this)) {
            startService(OverlayService.startIntent(this));
        }
        launchedGame = true;
        startActivity(new Intent(this, GameActivity.class));
    }

    private boolean overlayEnabled() {
        return Boolean.parseBoolean(store.properties().getProperty("overlay.enabled", "true"));
    }

    /** The frame the title last presented, or why that is not known yet. */
    private String titleExtent() {
        if (!Native.available()) {
            return "unknown: the host library did not load";
        }
        long width = Native.presentWidth();
        long height = Native.presentHeight();
        if (width <= 0 || height <= 0) {
            return "not yet presented";
        }
        return width + "x" + height;
    }

    private boolean hudEnabled() {
        return Boolean.parseBoolean(store.properties().getProperty("hud.enabled", "true"));
    }

    // ---- Settings ------------------------------------------------------

    private View buildSettings() {
        LinearLayout screen = Ui.screen(this);

        LinearLayout source = Ui.card(this, "Where the title's files come from");
        String[] modes = {Settings.Streaming.LOCAL.label, Settings.Streaming.STREAM.label,
            Settings.Streaming.FALLBACK.label};
        source.addView(choiceRow(modes, settings.streaming().ordinal(), index ->
            change(() -> settings.setStreaming(Settings.Streaming.values()[index]))));
        source.addView(Ui.body(this, switch (settings.streaming()) {
            case LOCAL -> "Read from the phone's own files. Nothing else needs to run.";
            case STREAM -> "Read through the adb tunnel's file service. Needs "
                + "'adb reverse tcp:" + settings.tunnelPort() + " tcp:" + settings.tunnelPort()
                + "' on the computer that has the title's data.";
            case FALLBACK -> "Local files first, then the tunnel for anything missing.";
        }, Ui.DIM));

        LinearLayout endpoint = new LinearLayout(this);
        endpoint.setOrientation(LinearLayout.HORIZONTAL);
        endpoint.setGravity(Gravity.CENTER_VERTICAL);
        endpoint.setPadding(0, Ui.dp(this, 10), 0, 0);
        EditText host = field(settings.tunnelHost(), InputType.TYPE_CLASS_TEXT);
        host.setLayoutParams(new LinearLayout.LayoutParams(0,
            ViewGroup.LayoutParams.WRAP_CONTENT, 1.4f));
        EditText port = field(Integer.toString(settings.tunnelPort()), InputType.TYPE_CLASS_NUMBER);
        port.setLayoutParams(new LinearLayout.LayoutParams(0,
            ViewGroup.LayoutParams.WRAP_CONTENT, 0.8f));
        endpoint.addView(host);
        endpoint.addView(port);
        endpoint.addView(Ui.button(this, "Apply", view -> change(() -> {
            settings.setTunnelHost(host.getText().toString());
            try {
                settings.setTunnelPort(Integer.parseInt(port.getText().toString().trim()));
            } catch (NumberFormatException ignored) {
                // A port that is not a number is left as it was, and the field shows it.
            }
        })));
        source.addView(endpoint);
        source.addView(Ui.line(this, "Content root", settings.contentDirectory().isEmpty()
            ? "loader default" : settings.contentDirectory(), Ui.TEXT));
        screen.addView(source);

        LinearLayout profile = Ui.card(this, "Reported console");
        profile.addView(choiceRow(
            new String[]{"Unset", "Series X", "Series S"},
            settings.consoleReported() ? settings.profile().ordinal() + 1 : 0,
            index -> change(() -> {
                if (index == 0) {
                    settings.setConsoleReported(false);
                } else {
                    settings.setProfile(Settings.Profile.values()[index - 1]);
                }
            })));
        profile.addView(Ui.line(this, "Title memory",
            Util.bytes(settings.profile().titleLimitBytes)
                + (settings.consoleReported() ? "" : " (loader default)"), Ui.ACCENT));
        profile.addView(Ui.body(this, settings.profile().memoryLabel, Ui.DIM));
        profile.addView(Ui.body(this,
            "Leaving it unset writes no GDK_CONSOLE at all, so the loader's own default "
                + "applies; the startup line records which console a run used. Choosing one "
                + "writes it. The loader reads it for two members: title memory, through "
                + "XMemGetWorkingSetStatistics, and machine memory, through "
                + "GlobalMemoryStatusEx. Device type is not applied, because this loader refuses "
                + "the registry reads a title would use to ask for it, and this layer has no GPU "
                + "tier member at all.", Ui.DIM));
        screen.addView(profile);

        LinearLayout resolution = Ui.card(this, "Reported resolution");
        String[] labels = new String[Settings.RESOLUTIONS.length];
        int selected = 0;
        for (int index = 0; index < Settings.RESOLUTIONS.length; index++) {
            int width = Settings.RESOLUTIONS[index][0];
            int height = Settings.RESOLUTIONS[index][1];
            labels[index] = width + "x" + height;
            if (width == settings.width() && height == settings.height()) {
                selected = index;
            }
        }
        resolution.addView(choiceRow(labels, selected, index -> change(() ->
            settings.setResolution(Settings.RESOLUTIONS[index][0], Settings.RESOLUTIONS[index][1]))));
        resolution.addView(Ui.line(this, "Title's frame", titleExtent(),
            Native.available() ? Ui.TEXT : Ui.DIM));
        resolution.addView(Ui.body(this,
            "GDK_RESOLUTION is written and nothing in the loader reads it: the title chooses "
                + "its own swap chain, so this changes nothing about what it draws. The line "
                + "above is the frame the title actually presented, read from the host; if the "
                + "two disagree, the title's is the real one.", Ui.WARN));
        screen.addView(resolution);

        LinearLayout safe = Ui.card(this, "Safe mode");
        safe.addView(Ui.toggle(this, "Start without overlays",
            "No HUD, no overlay service, and GDK_SAFE_MODE=1 in loader.env. "
                + "Loader diagnostics that are already in the file are left alone.",
            settings.safeMode(), (button, checked) ->
                change(() -> settings.setSafeMode(checked))));
        screen.addView(safe);

        LinearLayout files = Ui.card(this, "Files the loader reads");
        files.addView(Ui.mono(this, store.envFile().getAbsolutePath(), 12, Ui.DIM));
        files.addView(Ui.mono(this, store.argsFile().getAbsolutePath(), 12, Ui.DIM));
        files.addView(Ui.divider(this));
        files.addView(Ui.mono(this, settings.environmentText(), 12, Ui.TEXT));
        files.addView(Ui.mono(this, settings.argumentsText(), 12, Ui.TEXT));
        files.addView(Ui.button(this, "Reset to defaults", view -> {
            settings = Settings.defaults();
            save();
            rebuild();
        }));
        screen.addView(files);
        return screen;
    }

    private EditText field(String value, int inputType) {
        EditText field = new EditText(this);
        field.setText(value);
        field.setTextSize(14);
        field.setTextColor(Ui.TEXT);
        field.setInputType(inputType);
        field.setSingleLine(true);
        return field;
    }

    private LinearLayout choiceRow(String[] labels, int selected, IntConsumer onPick) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setPadding(0, Ui.dp(this, 8), 0, 0);
        for (int index = 0; index < labels.length; index++) {
            Button button = Ui.button(this, labels[index], null);
            boolean active = index == selected;
            button.setTextColor(active ? Ui.ACCENT : Ui.DIM);
            button.setTypeface(active ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
            int picked = index;
            button.setOnClickListener(view -> onPick.accept(picked));
            LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
            params.rightMargin = Ui.dp(this, 6);
            button.setLayoutParams(params);
            row.addView(button);
        }
        return row;
    }

    /** Applies a change to the model, writes both files, and re-renders the tab. */
    private void change(Runnable mutation) {
        mutation.run();
        save();
        rebuild();
    }

    private void save() {
        try {
            store.save(settings);
        } catch (IOException error) {
            toast("Could not write the loader files: " + error.getMessage());
        }
    }

    private void saveProperties(Properties properties) {
        store.saveProperties(properties);
    }

    // ---- Overlay -------------------------------------------------------

    private View buildOverlay() {
        LinearLayout screen = Ui.screen(this);

        if (!Diagnostics.overlayPermission(this)) {
            LinearLayout permission = Ui.card(this, "Permission");
            permission.addView(Ui.body(this,
                "A window above another app needs the overlay permission. Without it the "
                    + "HUD cannot draw; the run is still recorded.", Ui.WARN));
            permission.addView(Ui.wideButton(this, "Open the permission",
                view -> openOverlaySettings()));
            screen.addView(permission);
        }

        Properties properties = store.properties();
        HudLayout layout = HudLayout.load(properties);

        LinearLayout master = Ui.card(this, "Watching a run");
        master.addView(Ui.toggle(this, "Record every run",
            "Starts with the game and keeps the frame count and any stall, which is what "
                + "the last-run panel shows.",
            Boolean.parseBoolean(properties.getProperty("overlay.enabled", "true")),
            (button, checked) -> writeProperty("overlay.enabled", Boolean.toString(checked))));
        master.addView(Ui.toggle(this, "Show the HUD",
            "A small panel above the title, sampled twice a second.",
            Boolean.parseBoolean(properties.getProperty("hud.enabled", "true")),
            (button, checked) -> {
                writeProperty("hud.enabled", Boolean.toString(checked));
                rebuild();
            }));
        screen.addView(master);

        LinearLayout place = Ui.card(this, "Where it sits");
        int corner = layout.corner().ordinal();
        LinearLayout top = new LinearLayout(this);
        top.setOrientation(LinearLayout.HORIZONTAL);
        top.addView(cornerButton(layout, HudLayout.Corner.TOP_START, corner));
        top.addView(cornerButton(layout, HudLayout.Corner.TOP_END, corner));
        place.addView(top);
        LinearLayout bottom = new LinearLayout(this);
        bottom.setOrientation(LinearLayout.HORIZONTAL);
        bottom.addView(cornerButton(layout, HudLayout.Corner.BOTTOM_START, corner));
        bottom.addView(cornerButton(layout, HudLayout.Corner.BOTTOM_END, corner));
        place.addView(bottom);
        screen.addView(place);
        addHudControls(screen);
        return screen;
    }

    /**
     * The two controls that write one property each, then rebuild so the button that
     * is now selected is the one drawn as selected.
     */
    private View cornerButton(HudLayout layout, HudLayout.Corner corner, int selected) {
        Button button = Ui.button(this, corner.label, view -> {
            Properties properties = store.properties();
            layout.setCorner(corner);
            layout.save(properties);
            saveProperties(properties);
            rebuild();
        });
        boolean active = corner.ordinal() == selected;
        button.setTextColor(active ? Ui.ACCENT : Ui.DIM);
        button.setTypeface(active ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(0,
            ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        params.topMargin = Ui.dp(this, 6);
        params.rightMargin = Ui.dp(this, 6);
        button.setLayoutParams(params);
        return button;
    }

    private void addHudControls(LinearLayout screen) {
        Properties properties = store.properties();
        HudLayout layout = HudLayout.load(properties);

        LinearLayout size = Ui.card(this, "Text size");
        String[] sizes = new String[HudLayout.Scale.values().length];
        for (int index = 0; index < sizes.length; index++) {
            sizes[index] = HudLayout.Scale.values()[index].name().toLowerCase();
        }
        size.addView(choiceRow(sizes, layout.scale().ordinal(), index -> {
            HudLayout reloaded = HudLayout.load(store.properties());
            reloaded.setScale(HudLayout.Scale.values()[index]);
            Properties updated = store.properties();
            reloaded.save(updated);
            saveProperties(updated);
            rebuild();
        }));
        screen.addView(size);

        LinearLayout rows = Ui.card(this, "What it shows");
        for (HudLayout.Row row : HudLayout.Row.values()) {
            HudLayout current = HudLayout.load(store.properties());
            rows.addView(Ui.toggle(this, row.key.toUpperCase(java.util.Locale.US),
                row.explanation, current.shows(row), (button, checked) -> {
                    HudLayout edited = HudLayout.load(store.properties());
                    edited.setShown(row, checked);
                    Properties updated = store.properties();
                    edited.save(updated);
                    saveProperties(updated);
                }));
        }
        rows.addView(Ui.body(this,
            "Every row is something the phone answers for. There is no GPU percentage when "
                + "the driver publishes no busy counter, and no latency row at all: input does "
                + "not reach the title yet, so a latency number would be invented.", Ui.DIM));
        rows.addView(Ui.body(this,
            "A stall line appears under the measurements by itself when the title stops "
                + "presenting; it is not a row and cannot be switched off.", Ui.DIM));
        screen.addView(rows);
    }

    private void writeProperty(String key, String value) {
        Properties properties = store.properties();
        properties.setProperty(key, value);
        saveProperties(properties);
    }

    private void openOverlaySettings() {
        Intent intent = new Intent(android.provider.Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
            Uri.parse("package:" + getPackageName()));
        try {
            startActivity(intent);
        } catch (android.content.ActivityNotFoundException error) {
            toast("This device has no overlay permission screen");
        }
    }

    // ---- Tools ---------------------------------------------------------

    private View buildTools() {
        LinearLayout screen = Ui.screen(this);

        LinearLayout report = Ui.card(this, "Report");
        report.addView(Ui.body(this,
            "Writes everything this app can see, the two loader files and the last run, plus "
                + "the log lines it is allowed to read, to one text file.", Ui.DIM));
        Button export = Ui.wideButton(this, "Export report", view -> export());
        report.addView(export);
        screen.addView(report);

        LinearLayout shot = Ui.card(this, "Screenshot");
        shot.addView(Ui.body(this,
            "Saves the launcher's own window as a PNG. The title's surface is not reachable "
                + "from here without a screen-capture session, which this app does not open, "
                + "so this is a capture of the launcher and not of a frame.", Ui.DIM));
        shot.addView(Ui.wideButton(this, "Capture this screen", view -> capture()));
        screen.addView(shot);

        LinearLayout log = Ui.card(this, "The title's log");
        log.addView(Ui.body(this,
            "The loader and the title log to logcat from this process. An app can read its "
                + "own lines without a permission; the export includes them. To read "
                + "everything, grant READ_LOGS once:", Ui.DIM));
        String command = "adb shell pm grant " + getPackageName()
            + " android.permission.READ_LOGS";
        log.addView(Ui.mono(this, command, 12, Ui.TEXT));
        log.addView(Ui.button(this, "Copy", view -> copy(command, "Command copied")));
        screen.addView(log);

        LinearLayout reset = Ui.card(this, "Reset");
        reset.addView(Ui.button(this, "Forget the last run", view -> {
            lastRun.forget();
            toast("The last run is forgotten");
            rebuild();
        }));
        reset.addView(Ui.body(this,
            "Settings are reset on the Settings tab. Resetting does not touch the title or "
                + "the tunnel.", Ui.DIM));
        screen.addView(reset);
        return screen;
    }

    private void export() {
        toast("Writing the report...");
        new Thread(() -> {
            String[] error = new String[1];
            File file = Diagnostics.export(this, store, error);
            runOnUiThread(() -> {
                if (file == null) {
                    toast(error[0] == null ? "The report could not be written" : error[0]);
                } else {
                    toast("Report written to " + file.getAbsolutePath());
                    copy(file.getAbsolutePath(), "Path copied");
                }
            });
        }, "export-report").start();
    }

    private void capture() {
        try {
            View root = getWindow().getDecorView();
            if (root.getWidth() <= 0 || root.getHeight() <= 0) {
                toast("Nothing has been laid out yet");
                return;
            }
            Bitmap bitmap = Bitmap.createBitmap(root.getWidth(), root.getHeight(),
                Bitmap.Config.ARGB_8888);
            root.draw(new Canvas(bitmap));
            File file = store.screenshot();
            try (FileOutputStream out = new FileOutputStream(file)) {
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out);
            }
            toast("Saved " + file.getAbsolutePath());
            copy(file.getAbsolutePath(), "Path copied");
        } catch (IOException | IllegalArgumentException error) {
            toast("Capture failed: " + error.getMessage());
        }
    }

    private void copy(String text, String said) {
        ClipboardManager clipboard = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (clipboard == null) {
            return;
        }
        clipboard.setPrimaryClip(ClipData.newPlainText("victory", text));
        toast(said);
    }

    // ---- Status --------------------------------------------------------

    private View buildStatus() {
        LinearLayout screen = Ui.screen(this);

        LinearLayout progressCard = Ui.card(this, "How far the port has got");
        progressCard.addView(Ui.text(this, progress.percent + "%", 34, Ui.ACCENT));
        if (!progress.headline.isEmpty()) {
            progressCard.addView(Ui.body(this, progress.headline, Ui.TEXT));
        }
        if (progress.error != null) {
            progressCard.addView(Ui.body(this, progress.error, Ui.WARN));
        }
        addList(progressCard, "Running today", progress.works, Ui.ACCENT);
        addList(progressCard, "Blocked", progress.blocked, Ui.WARN);
        addList(progressCard, "Next", progress.next, Ui.TEXT);
        screen.addView(progressCard);

        LinearLayout phone = Ui.card(this, "This phone, now");
        liveRam = row(phone, "Memory");
        liveCpu = row(phone, "CPU");
        liveThreads = row(phone, "Threads");
        liveGpu = row(phone, "GPU");
        liveFrames = row(phone, "Frames");
        liveStop = Ui.body(this, "", Ui.WARN);
        phone.addView(liveStop);
        liveExtent = row(phone, "Frame size");
        liveGap = row(phone, "Worst gap");
        phone.addView(Ui.body(this,
            "Memory and CPU come from /proc. The GPU number is the driver's own busy counter, "
                + "named per reading; where a kernel publishes none it says unavailable. "
                + "Frames are the title's own presents. When it stops, the host keeps the "
                + "surface alive by re-presenting its last frame, so a steady picture is not "
                + "evidence the title is drawing.", Ui.DIM));
        String model = Util.text("/sys/class/kgsl/kgsl-3d0/gpu_model");
        if (model != null) {
            phone.addView(Ui.line(this, "GPU model", Util.trim(model, 40), Ui.TEXT));
        }
        screen.addView(phone);
        updateLive();

        LinearLayout build = Ui.card(this, "This build");
        build.addView(Ui.line(this, "Stamp", BuildConfig.BUILD_STAMP, Ui.TEXT));
        build.addView(Ui.line(this, "SoC", String.valueOf(android.os.Build.SOC_MODEL), Ui.TEXT));
        build.addView(Ui.line(this, "Android",
            android.os.Build.VERSION.RELEASE + " / " + android.os.Build.VERSION.SDK_INT, Ui.TEXT));
        screen.addView(build);
        return screen;
    }

    private TextView row(LinearLayout card, String label) {
        LinearLayout line = Ui.line(this, label, "--", Ui.TEXT);
        card.addView(line);
        return (TextView) line.getChildAt(1);
    }

    private void addList(LinearLayout card, String heading, List<String> items, int colour) {
        if (items.isEmpty()) {
            return;
        }
        TextView title = Ui.text(this, heading, 12, colour);
        title.setAllCaps(true);
        title.setLetterSpacing(0.06f);
        title.setPadding(0, Ui.dp(this, 12), 0, 0);
        card.addView(title);
        for (String item : items) {
            card.addView(Ui.body(this, "- " + item, Ui.TEXT));
        }
    }

    private void updateLive() {
        Meters.Sample reading = sample;
        if (liveRam != null) {
            liveRam.setText(reading.ramLine());
        }
        if (liveCpu != null) {
            liveCpu.setText(reading.cpuLine());
        }
        if (liveThreads != null) {
            StringBuilder busy = new StringBuilder();
            for (Meters.ThreadCpu thread : reading.threads) {
                if (busy.length() > 0) {
                    busy.append(System.lineSeparator());
                }
                busy.append(thread.name).append(' ')
                    .append(Util.oneDecimal(thread.percent)).append('%');
                if (busy.length() > 48) {
                    break;
                }
            }
            liveThreads.setText(busy.length() == 0 ? "unavailable" : busy.toString());
        }
        if (liveGpu != null) {
            liveGpu.setText(reading.gpuPercent == null ? "unavailable"
                : reading.gpuLine() + " from " + reading.gpuSource);
        }
        if (liveFrames != null) {
            liveFrames.setText(reading.fpsLine());
        }
        if (liveStop != null) {
            if (reading.stalled) {
                liveStop.setText("The title presented " + reading.presents
                    + (reading.presents == 1 ? " frame" : " frames")
                    + " and has not presented another for "
                    + Util.oneDecimal(reading.presentAgeMillis / 1000.0)
                    + " s. The host keeps the surface alive; the picture is the last frame.");
            } else {
                liveStop.setText("");
            }
        }
        if (liveExtent != null) {
            liveExtent.setText(titleExtent());
        }
        if (liveGap != null) {
            liveGap.setText(reading.jitterLine());
        }
    }
}
