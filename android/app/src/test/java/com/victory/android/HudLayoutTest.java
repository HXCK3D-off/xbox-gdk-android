package com.victory.android;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

import java.util.List;
import java.util.Properties;

/**
 * The HUD's layout: which rows, where, how big. The measurement formatting is tested
 * too, because a HUD that shows a wrong number is worse than one that shows none.
 */
public final class HudLayoutTest {

    @Test
    public void defaultsShowTheMeasuredRowsAndNothingInvented() {
        HudLayout layout = HudLayout.defaults();
        assertTrue(layout.shows(HudLayout.Row.FPS));
        assertTrue(layout.shows(HudLayout.Row.GPU));
        assertFalse(layout.shows(HudLayout.Row.PRESENTS));
        assertEquals(HudLayout.Corner.TOP_START, layout.corner());
        assertEquals(HudLayout.Scale.MEDIUM, layout.scale());
    }

    @Test
    public void survivesAPropertiesRoundTrip() {
        Properties properties = new Properties();
        HudLayout layout = HudLayout.defaults();
        layout.setShown(HudLayout.Row.GPU, false);
        layout.setShown(HudLayout.Row.PRESENTS, true);
        layout.setCorner(HudLayout.Corner.BOTTOM_END);
        layout.setScale(HudLayout.Scale.LARGE);
        layout.save(properties);

        HudLayout loaded = HudLayout.load(properties);
        assertFalse(loaded.shows(HudLayout.Row.GPU));
        assertTrue(loaded.shows(HudLayout.Row.PRESENTS));
        assertEquals(HudLayout.Corner.BOTTOM_END, loaded.corner());
        assertEquals(HudLayout.Scale.LARGE, loaded.scale());
    }

    @Test
    public void unknownStoredValuesFallBackInsteadOfFailing() {
        Properties properties = new Properties();
        properties.setProperty("hud.rows", "fps,not-a-row,presents");
        properties.setProperty("hud.corner", "middle");
        properties.setProperty("hud.scale", "enormous");
        HudLayout loaded = HudLayout.load(properties);
        assertTrue(loaded.shows(HudLayout.Row.FPS));
        assertTrue(loaded.shows(HudLayout.Row.PRESENTS));
        assertEquals(HudLayout.Corner.TOP_START, loaded.corner());
        assertEquals(HudLayout.Scale.MEDIUM, loaded.scale());
    }

    @Test
    public void unavailableMeasurementsReadAsUnavailable() {
        Meters.Sample sample = new Meters.Sample();
        sample.gpuPercent = null;
        sample.fps = -1;
        List<String> lines = HudLayout.defaults().lines(sample);
        String all = String.join("\n", lines);
        assertTrue(all.contains("gpu        --"));
        assertTrue(all.contains("fps      --"));
    }

    @Test
    public void theStallLineAppearsOnlyWhenFramesStopped() {
        assertNull(HudLayout.stall(300, 1200));
        assertNull(HudLayout.stall(5000, 0));
        assertNull(HudLayout.stall(-1, 1200));
        assertEquals("no present for 2.5 s", HudLayout.stall(2500, 1200));
    }
}
