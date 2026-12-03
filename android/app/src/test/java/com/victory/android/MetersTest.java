package com.victory.android;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

/**
 * The frame row, which is the one number in this app the person has already been misled by.
 *
 * <p>The host keeps re-presenting the title's last frame for as long as the app lives, so
 * "the title is presenting" cannot be read from the picture or from a rate that was measured
 * while presents were still arriving. When the counter stops, the row must say the count and
 * how long it has been still, and it must not print a rate at all.
 */
public final class MetersTest {

    private static Meters.Sample presenting(long presents, double fps, double frameMillis) {
        Meters.Sample sample = new Meters.Sample();
        sample.framesAvailable = presents > 0;
        sample.presents = presents;
        sample.fps = fps;
        sample.frameMillis = frameMillis;
        sample.presentAgeMillis = 16;
        sample.stalled = false;
        return sample;
    }

    @Test
    public void nothingPresentedIsUnavailableRatherThanZero() {
        Meters.Sample sample = new Meters.Sample();
        sample.framesAvailable = false;
        sample.presents = 0;
        sample.presentAgeMillis = -1;
        assertEquals("unavailable: the title has presented nothing", sample.fpsLine());
    }

    @Test
    public void aStoppedTitleReportsItsCountAndHowLongItHasBeenStill() {
        Meters.Sample sample = presenting(4, 60.5, 16.5);
        sample.stalled = true;
        sample.presentAgeMillis = 55_200;
        assertEquals("stopped after 4 frames, none for 55.2 s", sample.fpsLine());
    }

    @Test
    public void aPresentingTitleReportsTheCountBeforeTheRate() {
        assertEquals("4 frames so far, 60.5 fps, 16.5 ms", presenting(4, 60.5, 16.5).fpsLine());
    }

    @Test
    public void oneFrameIsSingular() {
        Meters.Sample sample = presenting(1, -1, -1);
        assertEquals("measuring", sample.fpsLine());
        sample.stalled = true;
        sample.presentAgeMillis = 1_200;
        assertEquals("stopped after 1 frame, none for 1.2 s", sample.fpsLine());
    }
}
