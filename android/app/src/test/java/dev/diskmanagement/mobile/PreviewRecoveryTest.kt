package dev.diskmanagement.mobile

import java.io.File
import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Test

class PreviewRecoveryTest {
    @Test fun reviewOnlyStalePreviewsAndRecoverWithoutOverwrite() {
        val cache = Files.createTempDirectory("preview-test").toFile()
        val bin = File(cache, "preview-recovery")
        val now = System.currentTimeMillis()
        fun fixture(name: String) = File(cache, name).apply {
            writeText("original")
            assertTrue(setLastModified(now - 90_000_000L))
        }
        fixture("save.zip")
        fixture("preview-1.zip").setLastModified(now)
        val old = fixture("preview-2.zip")
        val changed = fixture("preview-3.zip")
        val approved = oldPreviews(cache, now)
        assertEquals(setOf(old, changed), approved.map { it.file }.toSet())
        changed.appendText("new")
        assertEquals(1, movePreviews(cache, bin, approved))
        assertTrue(changed.exists())
        val recover = oldPreviews(bin, now)
        assertEquals(1, movePreviews(bin, cache, recover))
        assertEquals("original", old.readText())
        assertEquals(1, movePreviews(cache, bin, approved))
        old.writeText("replacement")
        assertEquals(0, movePreviews(bin, cache, recover))
        assertEquals("replacement", old.readText())
    }
}
