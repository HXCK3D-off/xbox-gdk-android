package com.victory.android;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

/** The progress card's data file: if it is wrong, the launcher must say so. */
public final class ProgressTest {

    @Test
    public void readsEveryRecordKind() {
        Progress progress = Progress.parse("""
            # a comment
            percent 65
            headline The title runs, and stops at its own barrier.
            works one thing
            works another thing
            blocked one thing it cannot do
            next one thing to do next
            """);
        assertEquals(65, progress.percent);
        assertEquals("The title runs, and stops at its own barrier.", progress.headline);
        assertEquals(2, progress.works.size());
        assertEquals(1, progress.blocked.size());
        assertEquals(1, progress.next.size());
        assertNull(progress.error);
    }

    @Test
    public void clampsThePercentageIntoRange() {
        assertEquals(100, Progress.parse("percent 140\nworks something\n").percent);
        assertEquals(0, Progress.parse("percent -5\nworks something\n").percent);
    }

    @Test
    public void anEmptyFileIsAnErrorNotZeroPercent() {
        Progress progress = Progress.parse("# nothing here\n");
        assertEquals(0, progress.percent);
        assertNotNull(progress.error);
    }

    @Test
    public void unknownKeysAreCountedAndSaidOutLoud() {
        Progress progress = Progress.parse("""
            percent 40
            works something
            headline something
            colour blue
            """);
        assertEquals(40, progress.percent);
        assertNotNull(progress.error);
        assertTrue(progress.error.contains("1 line"));
    }
}
