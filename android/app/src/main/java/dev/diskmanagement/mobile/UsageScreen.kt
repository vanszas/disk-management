@file:OptIn(ExperimentalLayoutApi::class)

package dev.diskmanagement.mobile

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

private enum class UsageViewMode(val label: String) { LIST("List"), TREEMAP("Treemap"), TYPES("Types") }

private enum class FileFilter(val label: String) {
    ALL("All"),
    FOLDERS("Folders"),
    VIDEO("Video"),
    IMAGE("Images"),
    AUDIO("Audio"),
    APK("APK/Zip"),
    DOCS("Docs")
}

private fun matchesFilter(entry: Entry, filter: FileFilter): Boolean {
    if (filter == FileFilter.ALL) return true
    if (filter == FileFilter.FOLDERS) return entry.folder
    if (entry.folder) return false
    val ext = entry.name.substringAfterLast('.', "").lowercase()
    return when (filter) {
        FileFilter.VIDEO -> ext in setOf("mp4", "mkv", "mov", "avi", "webm", "3gp")
        FileFilter.IMAGE -> ext in setOf("jpg", "jpeg", "png", "webp", "gif", "heic", "dng")
        FileFilter.AUDIO -> ext in setOf("mp3", "wav", "flac", "ogg", "m4a", "aac")
        FileFilter.APK -> ext in setOf("apk", "apks", "xapk", "zip", "rar", "7z", "tar", "gz")
        FileFilter.DOCS -> ext in setOf("pdf", "doc", "docx", "xls", "xlsx", "ppt", "txt", "md", "csv")
        else -> true
    }
}

@Composable
internal fun UsageScreen(
    scan: Scan?,
    currentFolder: Int,
    focusBarEnabled: Boolean,
    onNavigateFolder: (Int) -> Unit,
    onBackStep: () -> Unit,
    canGoBack: Boolean,
    onToggleFocusBar: () -> Unit,
    onDeleteEntry: (Entry) -> Boolean,
    onNeedScan: () -> Unit
) {
    val c = LocalDmColors.current
    if (scan == null) {
        Box(modifier = Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
            BentoCard(modifier = Modifier.fillMaxWidth()) {
                Text("No scan results yet", color = c.fg, fontSize = 16.sp, fontWeight = FontWeight.Bold)
                Spacer(Modifier.height(6.dp))
                Text(
                    "Run 'Scan Full Storage' or choose a folder from Overview to browse sizes and the Treemap.",
                    color = c.muted,
                    fontSize = 12.sp
                )
                Spacer(Modifier.height(12.dp))
                Button(
                    onClick = onNeedScan,
                    colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                    shape = RoundedCornerShape(999.dp)
                ) {
                    Text("Go to Overview", fontWeight = FontWeight.Bold)
                }
            }
        }
        return
    }

    val safeFolder = currentFolder.coerceIn(0, scan.entries.lastIndex)
    val current = scan.entries[safeFolder]
    val review = LocalFileReview.current
    var viewMode by remember { mutableStateOf(UsageViewMode.LIST) }
    var search by remember { mutableStateOf("") }
    var filter by remember { mutableStateOf(FileFilter.ALL) }
    var focusedIndex by remember(safeFolder) { mutableStateOf<Int?>(null) }

    val breadcrumbs = remember(scan, safeFolder) {
        val trail = mutableListOf<Pair<Int, String>>()
        var cursor = safeFolder
        var guard = 0
        while (cursor >= 0 && cursor < scan.entries.size && guard++ < 64) {
            val node = scan.entries[cursor]
            trail += cursor to (if (cursor == 0) "Root" else node.name)
            cursor = node.parent
        }
        trail.reversed()
    }

    val children = remember(scan, safeFolder, search, filter) {
        val q = search.trim().lowercase()
        scan.entries.withIndex()
            .filter { (_, e) ->
                e.parent == safeFolder &&
                    matchesFilter(e, filter) &&
                    (q.isEmpty() || e.name.lowercase().contains(q))
            }
            .sortedByDescending { it.value.total }
    }
    val parentTotal = current.total.coerceAtLeast(1L)
    val maxChildTotal = children.firstOrNull()?.value?.total?.coerceAtLeast(1L) ?: 1L
    val focusedEntry = focusedIndex?.let { idx -> scan.entries.getOrNull(idx) }

    Column(
        modifier = Modifier.fillMaxSize().padding(horizontal = 12.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        // Responsive wrapping toolbar
        FlowRow(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            PillChip("← Back", selected = false, onClick = { if (canGoBack) onBackStep() })
            PillChip("↑ Up", selected = false, onClick = { if (current.parent >= 0) onNavigateFolder(current.parent) })
            PillChip("Root", selected = safeFolder == 0, onClick = { onNavigateFolder(0) })
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(c.elevated)
                    .border(1.dp, c.border, RoundedCornerShape(999.dp))
                    .padding(2.dp)
            ) {
                UsageViewMode.entries.forEach { m ->
                    val active = viewMode == m
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(if (active) c.primary else Color.Transparent)
                            .clickable { viewMode = m }
                            .padding(horizontal = 11.dp, vertical = 5.dp)
                    ) {
                        Text(
                            m.label,
                            color = if (active) Color(0xFF06120A) else c.muted,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Bold
                        )
                    }
                }
            }
        }

        // Scrollable clickable Breadcrumbs
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            breadcrumbs.forEachIndexed { idx, (nodeIdx, label) ->
                val isLast = idx == breadcrumbs.lastIndex
                Text(
                    label,
                    color = if (isLast) c.primary else c.muted,
                    fontSize = 12.sp,
                    fontWeight = if (isLast) FontWeight.Bold else FontWeight.Medium,
                    modifier = Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .clickable { onNavigateFolder(nodeIdx) }
                        .padding(horizontal = 5.dp, vertical = 2.dp)
                )
                if (!isLast) Text("›", color = c.dim, fontSize = 12.sp)
            }
        }

        FlowRow(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Text(
                "${fmtBytes(current.total)} · ${children.size} items" + if (scan.partial) " · protected dirs skipped" else "",
                color = c.muted,
                fontSize = 11.sp
            )
            Text(
                if (focusBarEnabled) "Focus Bar: On" else "Focus Bar: Off",
                color = if (focusBarEnabled) c.primary else c.dim,
                fontSize = 11.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.clickable(onClick = onToggleFocusBar)
            )
        }

        OutlinedTextField(
            value = search,
            onValueChange = { search = it },
            singleLine = true,
            placeholder = { Text("Filter file or folder name...", fontSize = 12.sp, color = c.dim) },
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(10.dp),
            colors = OutlinedTextFieldDefaults.colors(
                focusedBorderColor = c.primary,
                unfocusedBorderColor = c.border,
                focusedContainerColor = c.surface,
                unfocusedContainerColor = c.surface
            )
        )

        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            FileFilter.entries.forEach { f ->
                PillChip(f.label, selected = filter == f, onClick = { filter = f })
            }
        }

        if (focusBarEnabled && focusedEntry != null) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(c.primarySubtle)
                    .border(1.dp, c.primary.copy(alpha = 0.5f), RoundedCornerShape(10.dp))
                    .padding(horizontal = 10.dp, vertical = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        "• Focus: ${focusedEntry.name}",
                        color = c.primary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Bold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        focusedEntry.path ?: focusedEntry.id,
                        color = c.muted,
                        fontSize = 10.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Spacer(Modifier.width(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (focusedEntry.folder && !focusedEntry.isProtected && focusedIndex != null) {
                        StatusPill("Drill", c.primary, Color(0xFF06120A), modifier = Modifier.clickable {
                            onNavigateFolder(focusedIndex!!)
                        })
                    }
                    StatusPill("⋯", c.elevated, c.fg, c.border, modifier = Modifier.clickable {
                        review(focusedEntry)
                    })
                }
            }
        }

        when (viewMode) {
            UsageViewMode.LIST -> {
                LazyColumn(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    if (children.isEmpty()) {
                        item {
                            Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) {
                                Text("No matching items in this folder.", color = c.dim, fontSize = 13.sp)
                            }
                        }
                    }
                    itemsIndexed(children, key = { _, pair -> pair.index }) { rowPos, (entryIdx, entry) ->
                        val isFocused = focusBarEnabled && focusedIndex == entryIdx
                        val bg = when {
                            isFocused -> c.primarySubtle
                            rowPos % 2 == 0 -> c.rowEven
                            else -> c.rowOdd
                        }
                        val rowBorder = if (isFocused) c.primary.copy(alpha = 0.55f) else c.border.copy(alpha = 0.45f)
                        val share = (entry.total.toFloat() / maxChildTotal.toFloat()).coerceIn(0f, 1f)
                        val pctOfFolder = ((entry.total.toFloat() / parentTotal.toFloat()) * 100f).roundToInt()

                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(10.dp))
                                .background(bg)
                                .border(1.dp, rowBorder, RoundedCornerShape(10.dp))
                                .clickable {
                                    focusedIndex = entryIdx
                                    if (entry.folder && !entry.isProtected) {
                                        onNavigateFolder(entryIdx)
                                    } else {
                                        review(entry)
                                    }
                                }
                                .padding(horizontal = 10.dp, vertical = 9.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            MediaThumbnail(entry)
                            Column(modifier = Modifier.weight(1f)) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                                ) {
                                    if (entry.isProtected) LockBadgeIcon(c.warn, size = 12.dp)
                                    Text(
                                        entry.name,
                                        color = if (isFocused) c.primary else c.fg,
                                        fontSize = 13.sp,
                                        fontWeight = if (entry.folder) FontWeight.SemiBold else FontWeight.Normal,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                                Spacer(Modifier.height(4.dp))
                                ShareBar(
                                    fraction = share,
                                    color = if (entry.isProtected) c.warn else c.primary,
                                    height = 4.dp
                                )
                            }
                            Column(horizontalAlignment = Alignment.End) {
                                Text(
                                    if (entry.isProtected) "Protected" else fmtBytes(entry.total),
                                    color = if (entry.isProtected) c.warn else c.fg,
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Bold
                                )
                                Text(
                                    if (entry.folder) "Folder · $pctOfFolder%" else "$pctOfFolder%",
                                    color = c.dim,
                                    fontSize = 10.sp
                                )
                            }
                            Box(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(8.dp))
                                    .background(c.elevated)
                                    .clickable { review(entry) }
                                    .padding(horizontal = 8.dp, vertical = 6.dp)
                            ) {
                                Text("⋯", color = c.fg, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                            }
                        }
                    }
                }
            }

            UsageViewMode.TREEMAP -> {
                val visible = children.filter { it.value.total > 0L }.take(120)
                val weights = remember(visible) { visible.map { it.value.total }.toLongArray() }
                val rawRects = remember(weights) {
                    if (weights.isEmpty()) floatArrayOf() else Treemap.layout(weights) ?: floatArrayOf()
                }
                val measurer = rememberTextMeasurer()

                val coral = Color(0xFFE05353)
                val amber = Color(0xFFD99429)
                val blue = Color(0xFF3B82C4)
                val slate = Color(0xFF475569)

                FlowRow(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    listOf(
                        "≥30%" to coral,
                        "15–30%" to amber,
                        "5–15%" to blue,
                        "<5%" to slate,
                        "Protected" to c.warn
                    ).forEach { (label, col) ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            Box(Modifier.size(9.dp).clip(RoundedCornerShape(2.dp)).background(col))
                            Text(label, color = c.muted, fontSize = 10.sp)
                        }
                    }
                }

                BentoCard(modifier = Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(6.dp)) {
                    if (visible.isEmpty() || rawRects.size < visible.size * 4) {
                        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            Text("No non-empty items in this folder.", color = c.dim, fontSize = 12.sp)
                        }
                    } else {
                        Canvas(
                            modifier = Modifier
                                .fillMaxSize()
                                .pointerInput(visible, rawRects) {
                                    detectTapGestures { pos ->
                                        for (i in visible.indices) {
                                            val rx = rawRects[i * 4] * size.width
                                            val ry = rawRects[i * 4 + 1] * size.height
                                            val rw = rawRects[i * 4 + 2] * size.width
                                            val rh = rawRects[i * 4 + 3] * size.height
                                            if (pos.x in rx..(rx + rw) && pos.y in ry..(ry + rh)) {
                                                val (idx, entry) = visible[i]
                                                focusedIndex = idx
                                                if (entry.folder && !entry.isProtected) {
                                                    onNavigateFolder(idx)
                                                } else {
                                                    review(entry)
                                                }
                                                break
                                            }
                                        }
                                    }
                                }
                        ) {
                            val totalInView = visible.sumOf { it.value.total }.coerceAtLeast(1L).toFloat()
                            for (i in visible.indices) {
                                val (entryIdx, entry) = visible[i]
                                val x = rawRects[i * 4] * size.width
                                val y = rawRects[i * 4 + 1] * size.height
                                val w = (rawRects[i * 4 + 2] * size.width - 3f).coerceAtLeast(0f)
                                val h = (rawRects[i * 4 + 3] * size.height - 3f).coerceAtLeast(0f)
                                if (w < 2f || h < 2f) continue

                                val frac = entry.total / totalInView
                                val fill = when {
                                    entry.isProtected -> c.elevated
                                    frac >= 0.30f -> coral
                                    frac >= 0.15f -> amber
                                    frac >= 0.05f -> blue
                                    else -> slate
                                }
                                val isSel = focusBarEnabled && focusedIndex == entryIdx
                                drawRoundRect(
                                    color = fill,
                                    topLeft = Offset(x + 1.5f, y + 1.5f),
                                    size = Size(w, h),
                                    cornerRadius = CornerRadius(6f, 6f)
                                )
                                if (isSel || entry.isProtected) {
                                    drawRoundRect(
                                        color = if (isSel) c.primary else c.warn,
                                        topLeft = Offset(x + 1.5f, y + 1.5f),
                                        size = Size(w, h),
                                        cornerRadius = CornerRadius(6f, 6f),
                                        style = Stroke(width = if (isSel) 3f else 1.5f)
                                    )
                                }
                                if (w > 54f && h > 28f) {
                                    val title = if (entry.isProtected) "[Protected] ${entry.name}" else "${entry.name}\n${fmtBytes(entry.total)}"
                                    val measured = measurer.measure(
                                        text = title,
                                        style = TextStyle(color = Color.White, fontSize = 11.sp, fontWeight = FontWeight.Medium),
                                        maxLines = if (h > 44f) 2 else 1,
                                        overflow = TextOverflow.Ellipsis,
                                        constraints = Constraints(maxWidth = (w - 10f).toInt(), maxHeight = (h - 8f).toInt())
                                    )
                                    drawText(measured, topLeft = Offset(x + 6f, y + 5f))
                                }
                            }
                        }
                    }
                }
            }

            UsageViewMode.TYPES -> {
                val typeStats = remember(scan, safeFolder) {
                    val map = linkedMapOf<String, Pair<Long, Int>>()
                    var totalBytes = 0L
                    for (i in 1 until scan.entries.size) {
                        val e = scan.entries[i]
                        if (e.folder) continue
                        var cursor = e.parent
                        var underCurrent = false
                        var guard = 0
                        while (cursor >= 0 && cursor < scan.entries.size && guard++ < 64) {
                            if (cursor == safeFolder) {
                                underCurrent = true
                                break
                            }
                            cursor = scan.entries[cursor].parent
                        }
                        if (!underCurrent && safeFolder != 0) continue
                        val sz = e.size ?: e.total
                        totalBytes += sz
                        val ext = e.name.substringAfterLast('.', "").lowercase().let {
                            if (it.isEmpty() || it.length > 10) "(no ext)" else ".$it"
                        }
                        val prev = map[ext]
                        map[ext] = ((prev?.first ?: 0L) + sz) to ((prev?.second ?: 0) + 1)
                    }
                    val denom = totalBytes.coerceAtLeast(1L).toFloat()
                    map.entries
                        .map { (ext, pair) -> Triple(ext, pair.first, pair.second to ((pair.first * 100f) / denom)) }
                        .sortedByDescending { it.second }
                        .take(50)
                }

                LazyColumn(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    if (typeStats.isEmpty()) {
                        item {
                            Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) {
                                Text("No file type data inside this folder.", color = c.dim, fontSize = 13.sp)
                            }
                        }
                    }
                    itemsIndexed(typeStats, key = { _, row -> row.first }) { _, (ext, bytes, countShare) ->
                        val (cnt, pct) = countShare
                        BentoCard(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable {
                                    search = if (ext == "(no ext)") "" else ext
                                    filter = FileFilter.ALL
                                    viewMode = UsageViewMode.LIST
                                },
                            contentPadding = PaddingValues(10.dp)
                        ) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                StatusPill(ext, c.primarySubtle, c.primary)
                                Text(
                                    "${fmtBytes(bytes)} · $cnt files · ${pct.roundToInt()}%",
                                    color = c.fg,
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.SemiBold
                                )
                            }
                            Spacer(Modifier.height(6.dp))
                            ShareBar(fraction = (pct / 100f).coerceIn(0f, 1f), color = c.primary, height = 5.dp)
                        }
                    }
                }
            }
        }
    }
}
