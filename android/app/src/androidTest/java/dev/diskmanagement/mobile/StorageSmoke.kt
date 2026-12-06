package dev.diskmanagement.mobile

import android.app.Activity
import android.app.Instrumentation
import android.net.Uri
import android.os.Bundle
import kotlinx.coroutines.runBlocking

class StorageSmoke : Instrumentation() {
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        start()
    }

    override fun onStart() {
        try {
            val today = java.time.LocalDate.of(2026, 12, 5)
            val history = listOf("2026-11-28", "2026-11-29", "2026-12-05", "2026-12-06")
                .map { SnapshotRecord(it, 1, 10, emptyMap()) }
            check(history.inGrowthRange(7, today).map { it.dateIso } == listOf("2026-11-29", "2026-12-05"))
            val fixture = java.io.File(targetContext.cacheDir, "duplicates-smoke").apply { mkdirs() }.canonicalFile
            val first = java.io.File(fixture, "a.bin").apply { writeText("abc") }
            val keeper = java.io.File(fixture, "b.bin").apply { writeText("abc") }
            try {
                val local = LocalStorageScanner(fixture)
                val a = Entry("a", 0, first.name, false, 3L, path = first.path)
                val b = Entry("b", 0, keeper.name, false, 3L, path = keeper.path)
                check(local.stillMatches(a, b))
                keeper.writeText("xyz")
                check(!local.stillMatches(a, b))
                check(local.deleteEntry(a) && keeper.isFile)
            } finally {
                first.delete()
                keeper.delete()
                fixture.delete()
            }
            runBlocking {
                val scanner = DocumentScanner(targetContext.contentResolver, Uri.parse("content://dev.diskmanagement.mobile.fixture/tree/root"))
                val capture = scanner.scan {}
                check(capture.entries.first().total == 9L)
                check(capture.entries.size == 6 && capture.unknownSizes == 1 && !capture.partial)
                val (duplicates, skipped) = scanner.duplicates(capture) {}
                check(skipped == 0 && duplicates.single().map { it.id }.toSet() == setOf("first", "second"))
                val tiles = Treemap.layout(longArrayOf(6, 3)) ?: error("JNI returned no layout")
                check(tiles.size == 8 && kotlin.math.abs(tiles[2] * tiles[3] - 2f / 3f) < .001f)
            }
            val intent = targetContext.packageManager.getLaunchIntentForPackage(targetContext.packageName)
                ?: error("Missing launcher")
            val activity = startActivitySync(intent)
            waitForIdleSync()
            check(!activity.isFinishing && !activity.isDestroyed)
            runOnMainSync { activity.finish() }
            finish(Activity.RESULT_OK, Bundle().apply { putString("stream", "PASS: SAF provider scan, SHA-256, JNI treemap and Compose launch") })
        } catch (failure: Throwable) {
            finish(Activity.RESULT_CANCELED, Bundle().apply { putString("stream", failure.stackTraceToString()) })
        }
    }
}
