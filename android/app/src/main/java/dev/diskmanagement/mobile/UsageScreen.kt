@file:OptIn(ExperimentalLayoutApi::class)

package dev.diskmanagement.mobile

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.ui.platform.LocalContext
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

private enum class UsageViewMode(val label: String) { LIST("List"), GRID("Grid"), TREEMAP("Treemap"), TYPES("Types") }

internal enum class FileFilter(val label: String) {
    ALL("All"),
    FOLDERS("Folders"),
    VIDEO("Video"),
    IMAGE("Images"),
    AUDIO("Audio"),
    APK("APK/Zip"),
    MODELS("AI models"), PHOTOS("Similar photos"), SIMILAR("Same-size media"), DOCS("Docs")
}

internal fun matchesFilter(entry: Entry, filter: FileFilter): Boolean {
    if (filter == FileFilter.ALL) return true
    if (filter == FileFilter.FOLDERS) return entry.folder
    if (entry.folder) return false
    val ext = entry.name.substringAfterLast('.', "").lowercase()
    return when (filter) {
        FileFilter.MODELS -> ext in setOf("gguf", "onnx", "safetensors", "tflite", "ggml")
        FileFilter.PHOTOS -> !entry.isProtected && matchesFilter(entry, FileFilter.IMAGE)
        FileFilter.SIMILAR -> entry.total > 0 && (matchesFilter(entry, FileFilter.IMAGE) || matchesFilter(entry, FileFilter.VIDEO))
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
    startPhotos: Boolean = false, onPhotosStarted: () -> Unit = {},
    lanHost: String = "", lanPin: String = "",
    scan: Scan?,
    currentFolder: Int,
    focusBarEnabled: Boolean,
    onNavigateFolder: (Int) -> Unit,
    onBackStep: () -> Unit,
    canGoBack: Boolean,
    onToggleFocusBar: () -> Unit,
    onDeleteEntry: (Entry) -> Boolean,
    onBatchTrash: (List<Entry>, Boolean) -> Unit,
    deleting: Boolean,
    reviewOpen: Boolean,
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
    val context = LocalContext.current
    val tree = LocalPreviewTree.current
    var archive by remember { mutableStateOf<Entry?>(null) }
    var tileMenu by remember { mutableStateOf<Entry?>(null) }
    val review = LocalFileReview.current
    val scopeId = scan.entries.first().id
    var viewMode by remember(scopeId) { mutableStateOf(UsageViewMode.LIST) }
    var browseMode by remember(scopeId) { mutableStateOf(UsageViewMode.LIST) }
    var search by remember(scopeId, current.id) { mutableStateOf("") }
    var filter by remember(scopeId, current.id) { mutableStateOf(if (startPhotos) FileFilter.PHOTOS else FileFilter.ALL) }
    LaunchedEffect(Unit) { if (startPhotos) onPhotosStarted() }
    var selecting by remember { mutableStateOf(false) }
    var selected by remember(scan, safeFolder) { mutableStateOf<Map<String, Entry>>(emptyMap()) }
    var confirmBatch by remember { mutableStateOf(false) }
    val documentMode = scan.entries.first().path == null
    fun toggle(entry: Entry) {
        if (entry.isProtected || deleting) return
        selected = if (entry.id in selected) selected - entry.id else selected + (entry.id to entry)
    }
    fun select(entry: Entry) {
        if (entry.isProtected || deleting) return
        selecting = true
        selected = selected + (entry.id to entry)
    }
    val latestSelect = rememberUpdatedState<(Entry) -> Unit>(::select)
    val latestToggle = rememberUpdatedState<(Entry) -> Unit>(::toggle)
    var selectedExtension by remember(scopeId, current.id) { mutableStateOf<String?>(null) }
    val inTypeView = filter == FileFilter.PHOTOS || selectedExtension != null || viewMode == UsageViewMode.TYPES
    fun returnToFolder(mode: UsageViewMode = browseMode) {
        selectedExtension = null
        search = ""
        filter = FileFilter.ALL
        viewMode = mode
        if (mode != UsageViewMode.TYPES) browseMode = mode
    }
    fun goToFolder(index: Int) {
        returnToFolder()
        if (index != safeFolder) onNavigateFolder(index)
    }
    fun goBack() {
        if (inTypeView) returnToFolder()
        else if (canGoBack) onBackStep()
    }
    BackHandler(enabled = inTypeView && !reviewOpen && !confirmBatch) { returnToFolder() }
    var focusedIndex by remember(safeFolder) { mutableStateOf<Int?>(null) }

    archive?.let { entry ->
        if (!entry.folder && fileExtension(entry.name) == ".zip") {
            ZipBrowser(entry.name, { entry.previewFile(context) }, entry.documentUri(tree)) { archive = null }
        } else {
            CreateZipAction(entry, fromMenu = true) { archive = null }
        }
    }
    tileMenu?.let { entry ->
        AlertDialog(
            onDismissRequest = { tileMenu = null },
            title = { Text(entry.name) },
            text = {
                UsageItemActions(entry, entry.id in selected, deleting,
                    onSelect = { selecting = true; toggle(entry); tileMenu = null },
                    onArchive = { archive = entry; tileMenu = null },
                    onPreview = { tileMenu = null; review(entry) })
            },
            confirmButton = { TextButton(onClick = { tileMenu = null }) { Text("Close") } }
        )
    }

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

    val inFolder = remember(scan, safeFolder) {
        val included = BooleanArray(scan.entries.size)
        included[safeFolder] = true
        for (i in safeFolder + 1 until scan.entries.size) {
            included[i] = included.getOrElse(scan.entries[i].parent) { false }
        }
        included
    }

    val candidates = remember(scan, safeFolder, search, filter, selectedExtension) {
        val q = search.trim().lowercase()
        val matches = scan.entries.withIndex()
            .filter { (index, e) ->
                val ext = selectedExtension
                (if (ext == null && (filter == FileFilter.PHOTOS || filter == FileFilter.MODELS || filter == FileFilter.SIMILAR)) inFolder[index] else if (ext == null) e.parent == safeFolder else inFolder[index] && !e.folder && fileExtension(e.name) == ext) &&
                    matchesFilter(e, filter) &&
                    (q.isEmpty() || e.name.lowercase().contains(q))
            }
            .sortedByDescending { it.value.total }
        if (filter != FileFilter.SIMILAR) matches else {
            fun key(e: Entry) = e.total to fileExtension(e.name).lowercase()
            val counts = matches.groupingBy { key(it.value) }.eachCount()
            matches.filter { counts.getValue(key(it.value)) > 1 }
        }
    }
    var compared by remember(candidates, filter) { mutableIntStateOf(0) }
    val children = if (filter != FileFilter.PHOTOS) candidates else key(candidates, tree) {
        produceState<List<IndexedValue<Entry>>>(emptyList()) {
            value = withContext(Dispatchers.Default) {
                similarPhotos(context, tree, candidates) { compared = it }
            }
        }.value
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
            if (canGoBack || inTypeView) {
                PillChip("← Back", selected = false, onClick = ::goBack)
            }
            if (current.parent >= 0) {
                PillChip("↑ Up", selected = false, onClick = { goToFolder(current.parent) })
            }
            PillChip("Root", selected = safeFolder == 0 && !inTypeView, onClick = { goToFolder(0) })
        }
        Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(c.elevated).padding(3.dp)) {
                UsageViewMode.entries.forEach { m ->
                    val active = viewMode == m
                    Box(
                        modifier = Modifier
                            .weight(1f).clip(RoundedCornerShape(8.dp))
                            .background(if (active) c.primary else Color.Transparent)
                            .clickable {
                                if (selectedExtension != null || viewMode == UsageViewMode.TYPES || m == UsageViewMode.TYPES) returnToFolder(m)
                                else {
                                    viewMode = m
                                    browseMode = m
                                }
                            }
                            .padding(vertical = 11.dp),
                        contentAlignment = Alignment.Center
                    ) {
                        Text(
                            m.label,
                            color = if (active) Color(0xFF06120A) else c.muted,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Bold
                        )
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
                        .clickable { goToFolder(nodeIdx) }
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
                PillChip(f.label, selected = filter == f, onClick = { filter = f; selectedExtension = null })
            }
        }

        if (inTypeView) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                PillChip("← Back to folder", selected = false, onClick = { returnToFolder() })
                selectedExtension?.let { ext ->
                    Text("$ext · ${children.size} files", color = c.muted, modifier = Modifier.padding(top = 5.dp))
                }
            }
        }

        if (focusedEntry != null && (focusBarEnabled || viewMode == UsageViewMode.TREEMAP)) {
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
                        if (viewMode == UsageViewMode.TREEMAP) tileMenu = focusedEntry else review(focusedEntry)
                    })
                }
            }
        }

        if (filter == FileFilter.PHOTOS) {
            Text(if (compared < candidates.size) "Comparing photos · $compared / ${candidates.size}" else
                "${children.size} visual matches · Review before deleting. Unreadable photos skipped.",
                color = c.primary, fontSize = 12.sp)
        }
        if (filter == FileFilter.SIMILAR) Text("Size and extension match only. Verify in Duplicates.", color = c.muted, fontSize = 12.sp)
        if (viewMode != UsageViewMode.TYPES) {
                val scope = rememberCoroutineScope()
                var reviewSend by remember { mutableStateOf(false) }
                var sending by remember { mutableStateOf(false) }
                var result by remember { mutableStateOf("") }
                if (reviewSend || sending) AlertDialog(
                    containerColor = c.surface,
                    onDismissRequest = { if (!sending) reviewSend = false },
                    title = { Text(if (sending) "Copying to PC" else "Send ${selected.size} files?") },
                    text = { Text(if (sending) result else "$lanHost · ${fmtBytes(selected.values.sumOf { it.total })}\nUse trusted Wi-Fi only. Traffic is unencrypted. Originals stay on this phone.") },
                    dismissButton = { if (!sending) TextButton(onClick = { reviewSend = false }) { Text("Cancel") } },
                    confirmButton = {
                        if (!sending) Button(onClick = {
                            val queue = selected.values.toList()
                            reviewSend = false
                            sending = true
                            scope.launch {
                                var verified = 0
                                try {
                                    for (entry in queue) {
                                        result = "Checking file ${verified + 1} of ${queue.size}"
                                        val status = withContext(Dispatchers.IO) {
                                            offloadFileToPc(java.io.File(requireNotNull(entry.path)), lanHost, lanPin) { sent, total ->
                                                result = "File ${verified + 1} of ${queue.size} · ${sent * 100 / total}%"
                                            }
                                        }
                                        if (status.isFailure) {
                                            result = "$verified verified. Stopped at ${entry.name} · ${status.exceptionOrNull()?.message}"
                                            return@launch
                                        }
                                        selected = selected - entry.id
                                        verified++
                                    }
                                    result = "$verified verified on PC · Originals kept"
                                } finally { sending = false }
                            }
                        }) { Text("Send copies") }
                    }
                )
                if (!sending && result.isNotBlank()) Text(result, color = c.fg, fontSize = 12.sp)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    TextButton(enabled = !deleting, onClick = {
                        selecting = !selecting
                        if (!selecting) selected = emptyMap()
                    }) { Text(if (selecting) "Done" else "Select items") }
                    if (selecting && !documentMode && selected.isNotEmpty()) {
                        if (lanHost.isBlank() || lanPin.isBlank()) Text("Pair PC in More to send files", color = c.muted)
                        else if (selected.values.any { it.folder || it.isProtected || it.path == null }) Text("Select local files only to send", color = c.muted)
                        else TextButton(enabled = !deleting && !sending, onClick = { reviewSend = true }) { Text("Send to PC") }
                    }
                    if (selecting) TextButton(enabled = selected.isNotEmpty() && !deleting,
                        onClick = { confirmBatch = true }) { Text(if (documentMode) "Delete selected (${selected.size})" else "Trash selected (${selected.size})") }
                }
                if (confirmBatch) AlertDialog(
                    onDismissRequest = { confirmBatch = false },
                    title = { Text(if (documentMode) "Permanently delete ${selected.size} items?" else "Move ${selected.size} items to Trash?") },
                    text = { Text(if (documentMode) {
                        "The document provider will delete these items, including selected folder contents. This action cannot be undone in DiskManagement."
                    } else {
                        "Selected folders include all their contents. Restore items from More → Trash."
                    }) },
                    confirmButton = {
                        TextButton(onClick = {
                            onBatchTrash(selected.values.toList(), documentMode)
                            selected = emptyMap()
                            selecting = false
                            confirmBatch = false
                        }) { Text(if (documentMode) "Delete permanently" else "Move to Trash") }
                    },
                    dismissButton = { TextButton(onClick = { confirmBatch = false }) { Text("Cancel") } }
                )

        }

        when (viewMode) {
            UsageViewMode.GRID -> {
                if (children.isEmpty()) Text("No matching files", color = c.muted)
                androidx.compose.foundation.lazy.grid.LazyVerticalGrid(
                    columns = androidx.compose.foundation.lazy.grid.GridCells.Adaptive(128.dp),
                    modifier = Modifier.weight(1f).fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    items(children.size, key = { children[it].index }) { pos ->
                        val (entryIdx, entry) = children[pos]
                        val checked = entry.id in selected
                        Column(Modifier.clip(RoundedCornerShape(12.dp))
                            .background(if (checked) c.primary.copy(alpha = .15f) else c.surface)
                            .combinedClickable(
                                    onLongClickLabel = "Select item",
                                    onLongClick = if (entry.isProtected || deleting) null else ({ select(entry) }),
                                onClick = {
                                    focusedIndex = entryIdx
                                    if (selecting) toggle(entry)
                                    else if (entry.folder && !entry.isProtected) goToFolder(entryIdx)
                                    else review(entry)
                                }).padding(8.dp)) {
                            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                                MediaThumbnail(entry, Modifier.size(88.dp), 240)
                                if (!entry.isProtected) androidx.compose.material3.Checkbox(checked, { toggle(entry) },
                                    modifier = Modifier.align(Alignment.TopEnd), enabled = !deleting)
                            }
                            Text(entry.name, color = c.fg, maxLines = 2, minLines = 2, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                            Text(fmtBytes(entry.total), color = c.primary, fontSize = 12.sp)
                        }
                    }
                }
            }
            UsageViewMode.LIST -> {
                LazyColumn(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    if (children.isEmpty() && (filter != FileFilter.PHOTOS || compared == candidates.size)) {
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
                                .combinedClickable(
                                    onLongClickLabel = "Select item",
                                    onLongClick = if (entry.isProtected || deleting) null else ({ select(entry) }),
                                    onClick = {
                                    focusedIndex = entryIdx
                                    if (selecting) {
                                        toggle(entry)
                                    } else if (entry.folder && !entry.isProtected) {
                                        goToFolder(entryIdx)
                                    } else {
                                        review(entry)
                                    }
                                })
                                .padding(horizontal = 10.dp, vertical = 9.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            if (selecting) Checkbox(
                                checked = entry.id in selected,
                                enabled = !entry.isProtected && !deleting,
                                onCheckedChange = { toggle(entry) }
                            ) else MediaThumbnail(entry)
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
                            var menu by remember(entry.id) { mutableStateOf(false) }
                            Box {
                                TextButton(onClick = { menu = true }, contentPadding = PaddingValues(horizontal = 8.dp)) {
                                    Text("⋯")
                                }
                                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                    UsageItemActions(entry, entry.id in selected, deleting,
                                        onSelect = { menu = false; selecting = true; toggle(entry) },
                                        onArchive = { menu = false; archive = entry },
                                        onPreview = { menu = false; review(entry) })
                                }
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
                                .pointerInput(visible, rawRects, selecting) {
                                    fun hit(pos: Offset): Pair<Int, Entry>? {
                                        for (i in visible.indices) {
                                            val rx = rawRects[i * 4] * size.width
                                            val ry = rawRects[i * 4 + 1] * size.height
                                            val rw = rawRects[i * 4 + 2] * size.width
                                            val rh = rawRects[i * 4 + 3] * size.height
                                            if (pos.x in rx..(rx + rw) && pos.y in ry..(ry + rh)) {
                                                return visible[i].let { it.index to it.value }
                                            }
                                        }
                                        return null
                                    }
                                    detectTapGestures(
                                        onLongPress = { pos -> hit(pos)?.let { (index, entry) ->
                                            focusedIndex = index
                                            latestSelect.value(entry)
                                        } },
                                        onTap = { pos ->
                                            hit(pos)?.let { (idx, entry) ->
                                                focusedIndex = idx
                                                if (selecting) latestToggle.value(entry)
                                                else if (entry.folder && !entry.isProtected) goToFolder(idx)
                                                else review(entry)
                                            }
                                        }
                                    )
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
                        if (e.folder || !inFolder[i]) continue
                        val sz = e.size ?: e.total
                        totalBytes += sz
                        val ext = fileExtension(e.name)
                        val prev = map[ext]
                        map[ext] = ((prev?.first ?: 0L) + sz) to ((prev?.second ?: 0) + 1)
                    }
                    val denom = totalBytes.coerceAtLeast(1L).toFloat()
                    map.entries
                        .map { (ext, pair) -> Triple(ext, pair.first, pair.second to ((pair.first * 100f) / denom)) }
                        .sortedByDescending { it.second }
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
                                    search = ""
                                    selectedExtension = ext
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

internal fun fileExtension(name: String): String {
    val separator = name.lastIndexOf('.')
    return if (separator <= 0 || separator == name.lastIndex) "(no ext)"
        else name.substring(separator).lowercase()
}


@Composable
private fun UsageItemActions(
    entry: Entry,
    selected: Boolean,
    busy: Boolean,
    onSelect: () -> Unit,
    onArchive: () -> Unit,
    onPreview: () -> Unit
) {
    val zip = !entry.folder && fileExtension(entry.name) == ".zip"
    Column {
        DropdownMenuItem(text = { Text(if (selected) "Deselect" else "Select") },
            enabled = !entry.isProtected && !busy, onClick = onSelect)
        if (zip || entry.path != null) DropdownMenuItem(
            text = { Text(if (zip) "Extract ZIP…" else "Create ZIP…") },
            enabled = !entry.isProtected && !busy, onClick = onArchive)
        DropdownMenuItem(text = { Text(if (entry.folder) "Inspect folder" else "Preview file") },
            onClick = onPreview)
    }
}

internal suspend fun similarPhotos(
    context: android.content.Context, tree: android.net.Uri?, entries: List<IndexedValue<Entry>>,
    progress: (Int) -> Unit
): List<IndexedValue<Entry>> {
    class Group(val grid: IntArray, val items: MutableList<IndexedValue<Entry>>)
    val groups = mutableListOf<Group>()
    val bins = Array(16) { mutableListOf<Group>() }
    entries.forEachIndexed { index, item ->
        val entry = item.value
        val bitmap = if (entry.isProtected) null else
            loadDownsampledBitmap(context, entry, entry.documentUri(tree), 128)
        if (bitmap != null) {
            val grid = IntArray(192)
            val counts = IntArray(64)
            val w = bitmap.width
            val h = bitmap.height
            val pixels = IntArray(w * h)
            bitmap.getPixels(pixels, 0, w, 0, 0, w, h)
            bitmap.recycle()
            if (w >= 8 && h >= 8) {
                pixels.forEachIndexed { i, pixel ->
                    val cell = (i / w * 8 / h) * 8 + i % w * 8 / w
                    counts[cell]++
                    for (c in 0..2) grid[cell * 3 + c] += (pixel ushr (c * 8)) and 255
                }
                for (i in grid.indices) grid[i] /= counts[i / 3]
                val bin = grid.sum() / 192 / 16
                val group = (maxOf(0, bin - 1)..minOf(15, bin + 1)).asSequence()
                    .flatMap { bins[it].asSequence() }.firstOrNull { candidate ->
                        var error = 0
                        grid.indices.all { i ->
                            error += kotlin.math.abs(grid[i] - candidate.grid[i])
                            error <= 16 * 192
                        }
                    }
                if (group != null) group.items.add(item) else {
                    val fresh = Group(grid, mutableListOf(item))
                    groups.add(fresh)
                    bins[bin].add(fresh)
                }
            }
        }
        if (index % 10 == 0 || index == entries.lastIndex) progress(index + 1)
    }
    return groups.filter { it.items.size > 1 }.flatMap { it.items }
}
