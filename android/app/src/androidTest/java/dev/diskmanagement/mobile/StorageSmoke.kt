package dev.diskmanagement.mobile

import android.app.Activity
import android.app.Instrumentation
import android.net.Uri
import android.os.Bundle
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import kotlinx.coroutines.runBlocking

class StorageSmoke : Instrumentation() {
    private var receiver: String? = null
    private var navigationOnly = false

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        receiver = arguments?.getString("receiver")
        navigationOnly = arguments?.getString("navigationOnly") == "true"
        start()
    }

    private fun renderWidgets() {
        val snapshot = DiskWidgetProvider.Companion.WidgetSnapshot(targetContext)
        val density = targetContext.resources.displayMetrics.density
        val modes = listOf("Quick Monitor", "Device Health", "Minimal", "Game Booster", "Storage Cleaner")
        val sizes = listOf(110 to 48, 120 to 110, 260 to 48, 260 to 110, 320 to 180)
        val providers = android.appwidget.AppWidgetManager.getInstance(targetContext).installedProviders
        check(providers.count { it.provider.packageName == targetContext.packageName } >= modes.size)
        for ((index, mode) in modes.withIndex()) for ((w, h) in sizes) {
            val width = (w * density).toInt()
            val height = (h * density).toInt()
            val bitmap = android.graphics.Bitmap.createBitmap(width, height, android.graphics.Bitmap.Config.ARGB_8888)
            runOnMainSync {
                val host = android.widget.FrameLayout(targetContext)
                val view = snapshot.render(w, h, mode).apply(targetContext, host)
                fun exact(size: Int) = android.view.View.MeasureSpec.makeMeasureSpec(size, android.view.View.MeasureSpec.EXACTLY)
                view.measure(exact(width), exact(height))
                view.layout(0, 0, width, height)
                view.draw(android.graphics.Canvas(bitmap))
                val image = view.findViewById<android.widget.ImageView>(R.id.widget_art)
                check(image.drawable != null && image.width > 0 && image.height > 0)
                check(image.hasOnClickListeners() || view.hasOnClickListeners())
            }
            java.io.File(targetContext.cacheDir, "widget-$index-$w-$h.png").outputStream().use {
                check(bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it))
            }
        }
    }

    override fun onStart() {
        try {
            renderWidgets()
            val installed = "v" + currentAppVersion(targetContext).removePrefix("v")
            val changelog = targetContext.assets.open("CHANGELOG.md").bufferedReader().use { parseReleaseNotes(it.readText()) }
            check(changelog[installed]?.isNotBlank() == true) { "Missing release notes for $installed" }
            checkNotNull(targetContext.packageManager.getApplicationIcon(targetContext.packageName))
            if (!navigationOnly) {
            val today = java.time.LocalDate.of(2026, 12, 5)
            val history = listOf("2026-11-28", "2026-11-29", "2026-12-05", "2026-12-06")
                .map { SnapshotRecord(it, 1, 10, emptyMap()) }
            check(history.inGrowthRange(7, today).map { it.dateIso } == listOf("2026-11-29", "2026-12-05"))
            val fixture = java.io.File(targetContext.cacheDir, "duplicates-smoke").apply { mkdirs() }.canonicalFile
            val first = java.io.File(fixture, "a.bin").apply { writeText("abc") }
            val keeper = java.io.File(fixture, "b.bin").apply { writeText("abc") }
            try {
                receiver?.split(" ")?.let { (host, pin) ->
                    testLanReceiver(host, pin).getOrThrow()
                    val received = receivePcFile(targetContext, host, pin).getOrThrow()
                    try {
                        check(targetContext.contentResolver.openInputStream(received)?.bufferedReader()?.use { it.readText() } == "download fixture")
                        check(receivePcFile(targetContext, host, pin).isFailure)
                    } finally { targetContext.contentResolver.delete(received, null, null) }
                    offloadFileToPc(first, host, pin) { _, _ -> }.getOrThrow()
                    check(first.readText() == "abc")
                }
                val photos = listOf(128, 64, 128).mapIndexed { i, side ->
                    val bmp = android.graphics.Bitmap.createBitmap(side, side, android.graphics.Bitmap.Config.ARGB_8888)
                    for (x in 0 until side) for (y in 0 until side)
                        bmp.setPixel(x, y, if ((x < side / 2) xor (i == 2)) -1 else android.graphics.Color.BLACK)
                    val file = java.io.File(fixture, if (i == 1) "small.jpg" else "$i.png")
                    file.outputStream().use { bmp.compress(if (i == 1) android.graphics.Bitmap.CompressFormat.JPEG else android.graphics.Bitmap.CompressFormat.PNG, 85, it) }
                    Entry(file.name, 0, file.name, false, file.length(), path = file.path)
                }
                check(photos[0].total != photos[1].total)
                check(runBlocking { similarPhotos(targetContext, null, photos.withIndex().toList()) {} }.map { it.index } == listOf(0, 1))
                photos.forEach { java.io.File(it.path!!).delete() }
                val hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                for ((size, digest) in listOf(3 to hash, 2 to hash, 3 to "bad")) {
                    java.net.ServerSocket(0, 1, java.net.InetAddress.getByName("127.0.0.1")).use { server ->
                        server.soTimeout = 6000
                        val reply = java.util.concurrent.FutureTask<Unit> {
                            server.accept().use { socket ->
                                socket.soTimeout = 6000
                                val reader = socket.getInputStream().bufferedReader()
                                check(reader.readLine().startsWith("POST /upload "))
                                while (reader.readLine().isNotEmpty()) Unit
                                check(String(CharArray(3) { reader.read().toChar() }) == "abc")
                                val body = """{"bytes":$size,"sha256":"$digest"}"""
                                val length = body.length
                                socket.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: $length\r\nConnection: close\r\n\r\n$body".toByteArray())
                            }
                        }
                        Thread(reply).start()
                        val port = server.localPort
                        val sent = offloadFileToPc(first, "127.0.0.1:$port", "123456") { _, _ -> }
                        reply.get()
                        check(sent.isSuccess == (size == 3 && digest == hash))
                        check(first.readText() == "abc")
                    }
                }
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
            checkFileTools()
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
            }
            val intent = targetContext.packageManager.getLaunchIntentForPackage(targetContext.packageName)
                ?: error("Missing launcher")
            val activity = startActivitySync(intent)
            waitForIdleSync()
            check(!activity.isFinishing && !activity.isDestroyed)
            fun hasVersion(node: AccessibilityNodeInfo?): Boolean {
                if (node == null) return false
                if (node.text?.toString() == installed) return true
                return (0 until node.childCount).any { hasVersion(node.getChild(it)) }
            }
            uiAutomation.waitForIdle(300, 5_000)
            check(hasVersion(uiAutomation.rootInActiveWindow)) { "Header is missing installed version $installed" }
            checkUsageNavigation(activity as ComponentActivity)
            runOnMainSync { activity.finish() }
            finish(Activity.RESULT_OK, Bundle().apply { putString("stream", if (navigationOnly) "PASS: Compose navigation and item menu" else "PASS: SAF provider scan, SHA-256, JNI treemap, Trash, ZIP, Compose launch and type navigation") })
        } catch (failure: Throwable) {
            finish(Activity.RESULT_CANCELED, Bundle().apply { putString("stream", failure.stackTraceToString()) })
        }
    }
    private fun checkUsageNavigation(activity: ComponentActivity) {
        val entries = listOf(
            Entry("disk", -1, "Fixture disk", true, null, total = 1536),
            Entry("folder", 0, "Fixture folder", true, null, total = 1536),
            Entry("photo", 1, "sample.JPG", false, 1024),
            Entry("text", 1, "readme.txt", false, 512),
            Entry("nested", 1, "Nested fixture folder", true, null)
        )
        val fixture = Scan(entries, partial = false, unknownSizes = 0)
        var folderChanges = 0
        runOnMainSync {
            activity.setContent {
                UsageScreen(
                    scan = fixture, currentFolder = 1, focusBarEnabled = false,
                    onNavigateFolder = { folderChanges++ }, onBackStep = { folderChanges++ },
                    canGoBack = true, onToggleFocusBar = {}, onDeleteEntry = { false },
                    onBatchTrash = { _, _ -> }, deleting = false, reviewOpen = false, onNeedScan = {}
                )
            }
        }
        fun node(text: String): AccessibilityNodeInfo {
            val deadline = android.os.SystemClock.uptimeMillis() + 5_000
            do {
                fun find(node: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
                    node ?: return null
                    if (node.text?.toString() == text) return node
                    for (i in 0 until node.childCount) find(node.getChild(i))?.let { return it }
                    return null
                }
                val found = find(uiAutomation.rootInActiveWindow)
                if (found != null) return found
                android.os.SystemClock.sleep(75)
            } while (android.os.SystemClock.uptimeMillis() < deadline)
            fun names(node: AccessibilityNodeInfo?, depth: Int = 0): List<String> {
                if (node == null || depth > 12) return emptyList()
                return listOfNotNull(node.text?.toString(), node.contentDescription?.toString()) +
                    (0 until node.childCount).flatMap { names(node.getChild(it), depth + 1) }
            }
            error("Missing Usage control: $text. Screen: ${names(uiAutomation.rootInActiveWindow).take(45)}")
        }
        fun click(text: String) {
            var item: AccessibilityNodeInfo? = node(text)
            while (item != null && !item.isClickable) item = item.parent
            check(item?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true) { "Cannot click $text" }
        }
        uiAutomation.waitForIdle(300, 5_000)
        click("Treemap")
        click("Types")
        click(".jpg")
        node("sample.JPG")
        click("← Back to folder")
        node("≥30%")
        node("Fixture folder")
        click("Types")
        click(".jpg")
        node("sample.JPG")
        runOnMainSync { activity.onBackPressedDispatcher.onBackPressed() }
        node("≥30%")
        click("List")
        click("Types")
        click(".jpg")
        node("sample.JPG")
        click("← Back to folder")
        node("readme.txt")
        node("Fixture folder")
        fun longPress(text: String) {
            uiAutomation.waitForIdle(300, 5000)
            var item: AccessibilityNodeInfo? = node(text)
            while (item != null && !item.isLongClickable) item = item.parent
            check(item?.performAction(AccessibilityNodeInfo.ACTION_LONG_CLICK) == true) { "Cannot long press $text" }
        }
        click("Grid")
        uiAutomation.waitForIdle(300, 5000)
        node("sample.JPG")
        longPress("sample.JPG")
        node("Delete selected (1)")
        click("Done")
        click("List")
        longPress("sample.JPG")
        node("Delete selected (1)")
        longPress("Nested fixture folder")
        node("Delete selected (2)")
        click("Done")
        click("⋯")
        click("Select")
        node("Delete selected (1)")
        click("Done")
        check(folderChanges == 0) { "Backing out of the type filter navigated out of the active folder" }
        val called = java.util.concurrent.atomic.AtomicReference<String>()
        runOnMainSync {
            activity.setContent {
                var browser by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
                var selected by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf<FileTypeSummary?>(null) }
                val types = listOf(FileTypeSummary(".jpg", 1024, 1), FileTypeSummary(".txt", 512, 1),
                    FileTypeSummary(".mp4", 256, 1), FileTypeSummary(".zip", 128, 1))
                androidx.compose.runtime.CompositionLocalProvider(LocalFileReview provides { called.set(it.name) }) {
                    if (browser) FileTypeBrowser(fixture, types, "", {}, selected, { selected = it },
                        back = { if (selected != null) selected = null else browser = false }, reviewOpen = false)
                    else OverviewFileTypes(true, types, "", {}, { browser = true }, { selected = it; browser = true })
                }
            }
        }
        node("View all 4 types")
        click("Images")
        node("← File types")
        node("sample.JPG")
        click("← File types")
        click("← Overview")
        click("View all 4 types")
        node("← Overview")
        click(".jpg")
        node("← File types")
        click("sample.JPG")
        check(called.get() == "sample.JPG")
        click("← File types")
        node(".zip")
        click("← Overview")
        node("View all 4 types")

        val refreshed = java.util.concurrent.atomic.AtomicBoolean()
        val telemetry = readDeviceTelemetry(targetContext).copy(
            lowMemory = true, batteryHealth = android.os.BatteryManager.BATTERY_HEALTH_GOOD,
            deviceThermalStatus = android.os.PowerManager.THERMAL_STATUS_SEVERE
        )
        runOnMainSync {
            activity.setContent {
                Box(Modifier.width(300.dp)) {
                    HardwareHealthCard(telemetry) { refreshed.set(true) }
                }
            }
        }
        node("Hardware Health")
        node("Game Mode")
        node("Safe Clean")
        node("Widget settings")
        node("CPU")
        node("Storage")
        node("Memory")
        node("Battery")
        node("Thermal")
        node("Severe")
        click("Refresh")
        check(refreshed.get())
        click("Game Mode")
        node("Game Center")
        node("Safe mode")
        click("Back")
        click("Safe Clean")
        node("Review cleanup")
        click("Back")
        node("Hardware Health")

    }

    private fun checkFileTools() {
        val root = java.nio.file.Files.createTempDirectory(targetContext.cacheDir.toPath(), "file-tools").toFile().canonicalFile
        try {
            check(fileExtension("PHOTO.JPG") == ".jpg")
            check(fileExtension(".nomedia") == "(no ext)")
            check(fileExtension("report.jpg.txt") == ".txt")
            val original = java.io.File(root, "test.jpg").apply { writeText("photo") }
            val scanner = LocalStorageScanner(root)
            val trash = MobileTrash(java.io.File(root, "trash"))
            val entry = Entry("photo", 0, original.name, false, 5L, path = original.path)
            check(scanner.deleteEntry(entry, trash))
            val item = trash.entries().single()
            check(!original.exists() && item.name == original.name && item.payload.readText() == "photo")
            original.writeText("new")
            check(!trash.restore(item, root) && original.readText() == "new")
            check(original.delete())
            check(trash.restore(item, root) && original.readText() == "photo" && trash.entries().isEmpty())
            check(scanner.deleteEntry(entry, trash))
            check(trash.purge(trash.entries().single()) && trash.entries().isEmpty())

            fun archive(name: String, path: String): java.io.File =
                java.io.File(root, name).also { output ->
                    java.util.zip.ZipOutputStream(output.outputStream()).use {
                        it.putNextEntry(java.util.zip.ZipEntry(path))
                        it.write("example".toByteArray())
                        it.closeEntry()
                    }
                }
            val destination = java.io.File(root, "unzip")
            check(extractZip(archive("good.zip", "folder/notes.txt"), destination) == 1)
            check(java.io.File(destination, "folder/notes.txt").readText() == "example")
            val secret = "fixture-password".toCharArray()
            val zipped = createZip(original.apply { writeText("secret") }, secret)
            check(runCatching { extractZip(zipped, java.io.File(root, "wrong"), "wrong".toCharArray()) }.isFailure)
            val unlocked = java.io.File(root, "unlocked")
            check(extractZip(zipped, unlocked, secret) == 1)
            check(java.io.File(unlocked, original.name).readText() == "secret")
            secret.fill('\u0000')
            val folder = java.io.File(root, "archive-folder").apply { mkdir() }
            java.io.File(folder, "inside.txt").writeText("nested")
            val folderZip = createZip(folder, charArrayOf())
            val expanded = java.io.File(root, "folder-expanded")
            check(extractZip(folderZip, expanded) == 2)
            check(java.io.File(expanded, "archive-folder/inside.txt").readText() == "nested")
            val batch = listOf(
                Entry(original.path, 0, original.name, false, original.length(), path = original.path),
                Entry(folder.path, 0, folder.name, true, null, path = folder.path)
            )
            check(batch.all { scanner.deleteEntry(it, trash) })
            val batchTrash = trash.entries()
            check(batchTrash.size == 2 && batchTrash.all { trash.restore(it, root) })
            check(original.isFile && java.io.File(folder, "inside.txt").isFile)
            val unsafe = java.io.File(root, "unsafe")
            check(runCatching { extractZip(archive("bad.zip", "../escaped.txt"), unsafe) }.isFailure)
            check(!unsafe.exists() && !java.io.File(root, "escaped.txt").exists())

            if (android.os.Build.VERSION.SDK_INT >= 30) {
                if (android.os.Environment.isExternalStorageManager()) {
                    val shared = android.os.Environment.getExternalStorageDirectory().canonicalFile
                    val downloads = android.os.Environment.getExternalStoragePublicDirectory(android.os.Environment.DIRECTORY_DOWNLOADS)
                    val file = java.io.File.createTempFile("diskmanagement-trash-smoke-", ".txt", downloads).canonicalFile
                    val deviceTrash = MobileTrash(targetContext)
                    try {
                        file.writeText("restore")
                        val scanned = Entry(file.path, 0, file.name, false, file.length(), path = file.path)
                        check(LocalStorageScanner(shared).deleteEntry(scanned, deviceTrash))
                        val trashed = deviceTrash.entries().single { it.original == file }
                        check(!file.exists() && deviceTrash.restore(trashed) && file.readText() == "restore")
                    } finally {
                        file.delete()
                    }
                }
                val resolver = targetContext.contentResolver
                val images = android.provider.MediaStore.Images.Media.getContentUri("external_primary")
                val media = requireNotNull(resolver.insert(images, android.content.ContentValues().apply {
                    put("_display_name", "diskmanagement-trash-" + System.nanoTime() + ".jpg")
                    put("mime_type", "image/jpeg")
                }))
                try {
                    requireNotNull(resolver.openOutputStream(media)).use { output ->
                        val bitmap = android.graphics.Bitmap.createBitmap(8, 8, android.graphics.Bitmap.Config.ARGB_8888)
                        try {
                            check(bitmap.compress(android.graphics.Bitmap.CompressFormat.JPEG, 90, output))
                        } finally {
                            bitmap.recycle()
                        }
                    }
                    check(resolver.update(media, android.content.ContentValues().apply { put("is_trashed", 1) }, null, null) == 1)
                    fun awaitTrashState(expected: Boolean) {
                        val deadline = android.os.SystemClock.elapsedRealtime() + 3000
                        while (systemTrash(resolver).any { it.uri == media } != expected) {
                            check(android.os.SystemClock.elapsedRealtime() < deadline) { "MediaStore trash state did not reach $expected" }
                            android.os.SystemClock.sleep(100)
                        }
                    }
                    awaitTrashState(true)
                    check(resolver.update(media, android.content.ContentValues().apply { put("is_trashed", 0) }, null, null) == 1)
                    awaitTrashState(false)
                } finally {
                    resolver.delete(media, null, null)
                }
            }
        } finally {
            root.deleteRecursively()
        }
    }

}
