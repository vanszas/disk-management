@file:OptIn(ExperimentalLayoutApi::class)

package dev.diskmanagement.mobile

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

private enum class DupMode(val label: String) {
    EXACT("Exact (SHA-256)"),
    SIMILAR("Similar Photos (dHash)")
}

@Composable
internal fun DuplicatesScreen(
    scan: Scan?,
    duplicateGroups: List<List<Entry>>?,
    duplicateBusy: Boolean,
    duplicateProgress: DuplicateProgress,
    duplicateStatus: String,
    minSizeMb: Long,
    similarGroups: List<SimilarPhotoGroup>?,
    similarBusy: Boolean,
    similarProgress: SimilarProgress,
    similarStatus: String,
    onChangeMinSizeMb: (Long) -> Unit,
    onRunDuplicates: () -> Unit,
    onCancelDuplicates: () -> Unit,
    onRunSimilarPhotos: () -> Unit,
    onCancelSimilarPhotos: () -> Unit,
    onBatchDelete: (List<Entry>, String) -> Unit,
    onNeedScan: () -> Unit
) {
    val c = LocalDmColors.current
    val context = LocalContext.current
    val review = LocalFileReview.current
    var mode by remember { mutableStateOf(DupMode.EXACT) }
    var search by remember { mutableStateOf("") }
    val selectedIds = remember(duplicateGroups) { mutableStateMapOf<String, Boolean>() }
    val selectedSimilarIds = remember(similarGroups) { mutableStateMapOf<String, Boolean>() }
    var confirmBatch by remember { mutableStateOf(false) }
    var confirmSimilarBatch by remember { mutableStateOf(false) }
    var exportNote by remember { mutableStateOf("") }

    LaunchedEffect(duplicateGroups) {
        duplicateGroups.orEmpty().forEach { group ->
            group.drop(1).filter { it.path != null && !it.isProtected }.forEach { selectedIds[it.id] = true }
        }
    }
    LaunchedEffect(similarGroups) {
        similarGroups.orEmpty().forEach { group ->
            group.files.drop(1).filter { it.path != null && !it.isProtected }.forEach { selectedSimilarIds[it.id] = true }
        }
    }

    val filteredGroups = remember(duplicateGroups, search) {
        val groups = duplicateGroups ?: return@remember emptyList()
        val q = search.trim().lowercase()
        if (q.isEmpty()) groups
        else groups.filter { grp -> grp.any { it.name.lowercase().contains(q) || (it.path ?: "").lowercase().contains(q) } }
    }

    val selectedEntries = remember(filteredGroups, selectedIds.toMap()) {
        filteredGroups.flatten().filter { selectedIds[it.id] == true && it.path != null && !it.isProtected }
    }
    val selectedBytes = selectedEntries.sumOf { it.total }
    val totalWastedBytes = filteredGroups.sumOf { grp -> (grp.firstOrNull()?.total ?: 0L) * (grp.size - 1).coerceAtLeast(0) }

    Column(
        modifier = Modifier.fillMaxSize().padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            DupMode.entries.forEach { m ->
                PillChip(m.label, selected = mode == m, onClick = { mode = m })
            }
            if (mode == DupMode.EXACT && duplicateGroups != null) {
                PillChip("Export CSV", selected = false, onClick = {
                    val saved = exportAuditReport(context, scan, duplicateGroups)
                    exportNote = if (saved != null) "Saved to ${saved.absolutePath}" else "Could not write report."
                })
            }
        }
        if (exportNote.isNotBlank()) {
            Text(exportNote, color = c.primary, fontSize = 11.sp)
        }

        if (mode == DupMode.SIMILAR) {
            val simList = similarGroups.orEmpty()
            val simSel = simList.flatMap { it.files }.filter { selectedSimilarIds[it.id] == true && it.path != null && !it.isProtected }
            val simSelBytes = simSel.sumOf { it.total }
            val simWasted = simList.sumOf { it.reclaimableBytes }

            BentoCard(modifier = Modifier.fillMaxWidth()) {
                FlowRow(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    Column(modifier = Modifier.weight(1f, fill = false)) {
                        Text("Similar Photos & Screenshots (dHash)", color = c.fg, fontSize = 15.sp, fontWeight = FontWeight.Bold)
                        Text(
                            similarStatus.ifBlank { "Detects burst shots & recompressed photos via perceptual dHash." },
                            color = c.muted,
                            fontSize = 11.sp
                        )
                    }
                    if (similarBusy) {
                        OutlinedButton(
                            onClick = onCancelSimilarPhotos,
                            border = BorderStroke(1.dp, c.destructive),
                            shape = RoundedCornerShape(999.dp)
                        ) { Text("Cancel", color = c.destructive, fontSize = 11.sp, fontWeight = FontWeight.Bold) }
                    } else {
                        Button(
                            onClick = onRunSimilarPhotos,
                            enabled = scan != null,
                            colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                            shape = RoundedCornerShape(999.dp)
                        ) { Text("Find Similar", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
                    }
                }
                if (similarBusy) {
                    Spacer(Modifier.height(10.dp))
                    val pct = (similarProgress.percent * 100f).roundToInt().coerceIn(0, 100)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text("$pct% · ${similarProgress.checked} / ${similarProgress.total}", color = c.fg, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                        Text(similarProgress.currentName, color = c.muted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Spacer(Modifier.height(4.dp))
                    LinearProgressIndicator(
                        progress = { similarProgress.percent.coerceIn(0f, 1f) },
                        modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)),
                        color = c.primary,
                        trackColor = c.elevated
                    )
                }
            }

            if (simList.isNotEmpty()) {
                BentoCard(modifier = Modifier.fillMaxWidth(), contentPadding = PaddingValues(10.dp)) {
                    Text("${simList.size} similar clusters · ${fmtBytes(simWasted)} reclaimable", color = c.primary, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                    Spacer(Modifier.height(6.dp))
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        PillChip("Keep Best (Largest)", selected = false, onClick = {
                            selectedSimilarIds.clear()
                            simList.forEach { g ->
                                g.files.drop(1).forEach { if (it.path != null && !it.isProtected) selectedSimilarIds[it.id] = true }
                            }
                        })
                        PillChip("Clear", selected = false, onClick = { selectedSimilarIds.clear() })
                        if (simSel.isNotEmpty()) {
                            Button(
                                onClick = { confirmSimilarBatch = true },
                                colors = ButtonDefaults.buttonColors(containerColor = c.destructive, contentColor = Color.White),
                                shape = RoundedCornerShape(999.dp),
                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp)
                            ) { Text("Delete (${simSel.size} · ${fmtBytes(simSelBytes)})", fontSize = 11.sp, fontWeight = FontWeight.Bold) }
                        }
                    }
                }
            }

            LazyColumn(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(simList, key = { it.files.first().id }) { group ->
                    BentoCard(Modifier.fillMaxWidth()) {
                        Text("${group.files.size} similar photos · Save ${fmtBytes(group.reclaimableBytes)}", color = c.primary, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                        Spacer(Modifier.height(6.dp))
                        group.files.forEachIndexed { idx, entry ->
                            val checked = selectedSimilarIds[entry.id] == true
                            Row(
                                modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { review(entry) }.padding(vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Checkbox(
                                    checked = checked,
                                    enabled = entry.path != null && !entry.isProtected,
                                    onCheckedChange = { selectedSimilarIds[entry.id] = it },
                                    colors = CheckboxDefaults.colors(checkedColor = c.destructive)
                                )
                                MediaThumbnail(entry)
                                Spacer(Modifier.width(6.dp))
                                Column(Modifier.weight(1f)) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                        Text(entry.name, color = c.fg, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        if (idx == 0) StatusPill("BEST", c.primarySubtle, c.primary)
                                    }
                                    Text("${fmtBytes(entry.total)} · ${entry.path ?: entry.id}", color = c.dim, fontSize = 10.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                StatusPill("Preview", c.primarySubtle, c.primary, modifier = Modifier.clickable { review(entry) })
                            }
                        }
                    }
                }
            }

            if (confirmSimilarBatch) {
                AlertDialog(
                    onDismissRequest = { confirmSimilarBatch = false },
                    containerColor = c.surface,
                    titleContentColor = c.destructive,
                    textContentColor = c.fg,
                    title = { Text("Delete ${simSel.size} Similar Photos?") },
                    text = { Text("Permanently remove ${simSel.size} selected similar photos totaling ${fmtBytes(simSelBytes)}?") },
                    confirmButton = {
                        Button(
                            onClick = {
                                confirmSimilarBatch = false
                                onBatchDelete(simSel, "Deleted similar photos")
                                selectedSimilarIds.clear()
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = c.destructive, contentColor = Color.White)
                        ) { Text("Delete Selected", fontWeight = FontWeight.Bold) }
                    },
                    dismissButton = { TextButton(onClick = { confirmSimilarBatch = false }) { Text("Cancel", color = c.fg) } }
                )
            }
            return@Column
        }
        BentoCard(modifier = Modifier.fillMaxWidth()) {
            FlowRow(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Column(modifier = Modifier.weight(1f, fill = false)) {
                    Text("Duplicate Finder (SHA-256)", color = c.fg, fontSize = 15.sp, fontWeight = FontWeight.Bold)
                    Text(
                        duplicateStatus.ifBlank { "Finds identical files by content hash with Keep Newest batch selection." },
                        color = c.muted,
                        fontSize = 11.sp
                    )
                }
                if (duplicateBusy) {
                    OutlinedButton(
                        onClick = onCancelDuplicates,
                        border = BorderStroke(1.dp, c.destructive),
                        shape = RoundedCornerShape(999.dp)
                    ) { Text("Cancel", color = c.destructive, fontSize = 11.sp, fontWeight = FontWeight.Bold) }
                } else {
                    Button(
                        onClick = onRunDuplicates,
                        enabled = scan != null,
                        colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                        shape = RoundedCornerShape(999.dp)
                    ) { Text("Check SHA-256", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
                }
            }

            Spacer(Modifier.height(8.dp))
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                listOf(1L, 5L, 20L, 50L).forEach { mb ->
                    PillChip("≥ ${mb} MB", selected = minSizeMb == mb, onClick = { if (!duplicateBusy) onChangeMinSizeMb(mb) })
                }
            }

            if (duplicateBusy) {
                Spacer(Modifier.height(10.dp))
                val pct = (duplicateProgress.percent * 100f).roundToInt().coerceIn(0, 100)
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text("$pct% · ${duplicateProgress.checked} / ${duplicateProgress.total}", color = c.fg, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                    Text(duplicateProgress.currentName, color = c.muted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Spacer(Modifier.height(4.dp))
                LinearProgressIndicator(
                    progress = { duplicateProgress.percent.coerceIn(0f, 1f) },
                    modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)),
                    color = c.primary,
                    trackColor = c.elevated
                )
            }
        }

        if (scan == null) {
            BentoCard(Modifier.fillMaxWidth()) {
                Text("No scan data yet", color = c.fg, fontWeight = FontWeight.Bold)
                Spacer(Modifier.height(4.dp))
                Text("Scan internal storage on Overview first to inspect duplicates.", color = c.muted, fontSize = 12.sp)
                Spacer(Modifier.height(10.dp))
                Button(
                    onClick = onNeedScan,
                    colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                    shape = RoundedCornerShape(999.dp)
                ) { Text("Go to Overview", fontWeight = FontWeight.Bold) }
            }
            return@Column
        }

        if (duplicateGroups != null && filteredGroups.isNotEmpty()) {
            OutlinedTextField(
                value = search,
                onValueChange = { search = it },
                singleLine = true,
                placeholder = { Text("Filter duplicate files...", fontSize = 12.sp, color = c.dim) },
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(10.dp),
                colors = OutlinedTextFieldDefaults.colors(
                    focusedBorderColor = c.primary,
                    unfocusedBorderColor = c.border,
                    focusedContainerColor = c.surface,
                    unfocusedContainerColor = c.surface
                )
            )

            BentoCard(modifier = Modifier.fillMaxWidth(), contentPadding = PaddingValues(10.dp)) {
                Text(
                    "${filteredGroups.size} duplicate groups · ${fmtBytes(totalWastedBytes)} reclaimable",
                    color = c.primary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Bold
                )
                Spacer(Modifier.height(6.dp))
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    PillChip("Keep Newest", selected = false, onClick = {
                        selectedIds.clear()
                        filteredGroups.forEach { grp ->
                            grp.drop(1).forEach { entry ->
                                if (entry.path != null && !entry.isProtected) selectedIds[entry.id] = true
                            }
                        }
                    })
                    PillChip("Keep Oldest", selected = false, onClick = {
                        selectedIds.clear()
                        filteredGroups.forEach { grp ->
                            grp.sortedWith(compareBy<Entry> { it.modifiedMillis <= 0 }.thenBy { it.modifiedMillis }.thenBy { it.id }).drop(1).forEach { entry ->
                                if (entry.path != null && !entry.isProtected) selectedIds[entry.id] = true
                            }
                        }
                    })
                    PillChip("Clear", selected = false, onClick = { selectedIds.clear() })
                    if (selectedEntries.isNotEmpty()) {
                        Button(
                            onClick = { confirmBatch = true },
                            colors = ButtonDefaults.buttonColors(containerColor = c.destructive, contentColor = Color.White),
                            shape = RoundedCornerShape(999.dp),
                            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp)
                        ) {
                            Text("Review delete (${selectedEntries.size} · ${fmtBytes(selectedBytes)})", fontSize = 11.sp, fontWeight = FontWeight.Bold)
                        }
                    }
                }
            }
        }

        val groups = duplicateGroups
        if (groups != null) {
            LazyColumn(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                if (filteredGroups.isEmpty()) {
                    item {
                        BentoCard(Modifier.fillMaxWidth()) {
                            Text("No duplicate files matched the current filter.", color = c.muted, fontSize = 12.sp)
                        }
                    }
                }
                items(filteredGroups, key = { it.first().id }) { group ->
                    BentoCard(Modifier.fillMaxWidth()) {
                        Text(
                            "${group.size} identical copies · ${fmtBytes(group.first().total)} each",
                            color = c.primary,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Bold
                        )
                        Spacer(Modifier.height(6.dp))
                        group.forEachIndexed { idx, entry ->
                            val checked = selectedIds[entry.id] == true
                            val canCheck = entry.path != null && !entry.isProtected && (checked || group.count { selectedIds[it.id] != true } > 1)
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(8.dp))
                                    .clickable { review(entry) }
                                    .padding(vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Checkbox(
                                    checked = checked,
                                    enabled = canCheck,
                                    onCheckedChange = { selectedIds[entry.id] = it },
                                    colors = CheckboxDefaults.colors(checkedColor = c.destructive)
                                )
                                MediaThumbnail(entry)
                                Column(modifier = Modifier.weight(1f)) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                                    ) {
                                        Text(
                                            entry.name,
                                            color = c.fg,
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.SemiBold,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis
                                        )
                                        if (!checked) {
                                            StatusPill("KEEP", c.primarySubtle, c.primary)
                                        }
                                    }
                                    Text(
                                        entry.path ?: entry.id,
                                        color = c.dim,
                                        fontSize = 10.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                    Text("Modified: ${fmtDate(entry.modifiedMillis)}", color = c.muted, fontSize = 10.sp)
                                }
                                Spacer(Modifier.width(6.dp))
                                val kind = classifyMediaKind(entry)
                                StatusPill(
                                    text = if (kind == MediaKind.VIDEO || kind == MediaKind.AUDIO) "▶ Play" else "Preview",
                                    bg = c.primarySubtle,
                                    fg = c.primary,
                                    modifier = Modifier.clickable { review(entry) }
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    if (confirmBatch) {
        AlertDialog(
            onDismissRequest = { confirmBatch = false },
            containerColor = c.surface,
            titleContentColor = c.destructive,
            textContentColor = c.fg,
            title = { Text("Delete ${selectedEntries.size} Duplicate Files?") },
            text = {
                Text("This permanently removes ${selectedEntries.size} selected copies and reclaims ${fmtBytes(selectedBytes)}. At least one copy in each group stays untouched unless all were checked.")
            },
            confirmButton = {
                Button(
                    onClick = {
                        confirmBatch = false
                        onBatchDelete(selectedEntries, "Deleted duplicate files")
                        selectedIds.clear()
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = c.destructive, contentColor = Color.White)
                ) { Text("Delete Selected", fontWeight = FontWeight.Bold) }
            },
            dismissButton = {
                TextButton(onClick = { confirmBatch = false }) { Text("Cancel", color = c.fg) }
            }
        )
    }
}

internal enum class HeavySort(val label: String) {
    SIZE("Size"),
    NAME("Name"),
    DATE("Date")
}

@Composable
internal fun HeavyFilesScreen(
    scan: Scan?,
    onBatchDelete: (List<Entry>, String) -> Unit
) {
    val c = LocalDmColors.current
    val context = LocalContext.current
    val review = LocalFileReview.current
    var search by remember { mutableStateOf("") }
    var sortBy by remember { mutableStateOf(HeavySort.SIZE) }
    var sortDesc by remember { mutableStateOf(true) }
    var coldDays by remember { mutableIntStateOf(0) }
    var exportMsg by remember { mutableStateOf("") }
    val selectedIds = remember(scan) { mutableStateMapOf<String, Boolean>() }
    var confirmBatch by remember { mutableStateOf(false) }

    val cutoffMs = remember(coldDays) {
        if (coldDays <= 0) 0L else System.currentTimeMillis() - (coldDays.toLong() * 86_400_000L)
    }

    val files = remember(scan, search, sortBy, sortDesc, cutoffMs) {
        val q = search.trim().lowercase()
        val base = scan?.entries
            ?.filter { !it.folder && !it.isProtected && (it.size ?: 0L) > 0L }
            ?.filter { cutoffMs == 0L || (it.modifiedMillis in 1L..cutoffMs) }
            ?.filter { q.isEmpty() || it.name.lowercase().contains(q) || (it.path ?: "").lowercase().contains(q) }
            ?: emptyList()
        val sorted = when (sortBy) {
            HeavySort.SIZE -> if (sortDesc) base.sortedByDescending { it.total } else base.sortedBy { it.total }
            HeavySort.NAME -> if (sortDesc) base.sortedByDescending { it.name.lowercase() } else base.sortedBy { it.name.lowercase() }
            HeavySort.DATE -> if (sortDesc) base.sortedByDescending { it.modifiedMillis } else base.sortedBy { it.modifiedMillis }
        }
        sorted.take(80)
    }
    val topMax = files.maxOfOrNull { it.total }?.coerceAtLeast(1L) ?: 1L
    val selectedEntries = remember(files, selectedIds.toMap()) {
        files.filter { selectedIds[it.id] == true && it.path != null }
    }
    val selectedBytes = selectedEntries.sumOf { it.total }

    if (files.isEmpty()) {
        BentoCard(Modifier.fillMaxWidth()) {
            Text("No Heavy Files Found", color = c.fg, fontWeight = FontWeight.Bold)
            Spacer(Modifier.height(4.dp))
            Text("Run a storage scan from Overview or adjust your filter.", color = c.muted, fontSize = 12.sp)
        }
        return
    }

    Column(modifier = Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(
            value = search,
            onValueChange = { search = it },
            singleLine = true,
            placeholder = { Text("Filter name, path, or .ext...", fontSize = 12.sp, color = c.dim) },
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(10.dp),
            colors = OutlinedTextFieldDefaults.colors(
                focusedBorderColor = c.primary,
                unfocusedBorderColor = c.border,
                focusedContainerColor = c.surface,
                unfocusedContainerColor = c.surface
            )
        )

        FlowRow(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            HeavySort.entries.forEach { s ->
                val active = sortBy == s
                val arrow = if (active) (if (sortDesc) " ↓" else " ↑") else ""
                PillChip("${s.label}$arrow", selected = active, onClick = {
                    if (sortBy == s) sortDesc = !sortDesc
                    else {
                        sortBy = s
                        sortDesc = s != HeavySort.NAME
                    }
                })
            }
            PillChip("Select All", selected = false, onClick = {
                files.forEach { if (it.path != null) selectedIds[it.id] = true }
            })
            listOf(0 to "All Ages", 90 to ">90d", 180 to ">180d", 365 to ">365d").forEach { (d, lbl) ->
                PillChip(lbl, selected = coldDays == d, onClick = { coldDays = d })
            }
            PillChip("Export CSV", selected = false, onClick = {
                val out = exportAuditReport(context, scan, null)
                exportMsg = if (out != null) "Saved to ${out.absolutePath}" else "Export failed."
            })
            if (selectedEntries.isNotEmpty()) {
                PillChip("Clear", selected = false, onClick = { selectedIds.clear() })
                Button(
                    onClick = { confirmBatch = true },
                    colors = ButtonDefaults.buttonColors(containerColor = c.destructive, contentColor = Color.White),
                    shape = RoundedCornerShape(999.dp),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp)
                ) {
                    Text("Review delete (${selectedEntries.size} · ${fmtBytes(selectedBytes)})", fontSize = 11.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
        if (exportMsg.isNotBlank()) {
            Text(exportMsg, color = c.primary, fontSize = 11.sp)
        }

        LazyColumn(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            items(files, key = { it.id }) { file ->
                val checked = selectedIds[file.id] == true
                BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(10.dp)) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { review(file) },
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Checkbox(
                            checked = checked,
                            enabled = file.path != null,
                            onCheckedChange = { selectedIds[file.id] = it },
                            colors = CheckboxDefaults.colors(checkedColor = c.destructive)
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            MediaThumbnail(file)
                            Text(file.name, color = c.fg, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(file.path ?: file.id, color = c.dim, fontSize = 10.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text("Modified: ${fmtDate(file.modifiedMillis)}", color = c.muted, fontSize = 10.sp)
                            Spacer(Modifier.height(4.dp))
                            ShareBar(fraction = (file.total.toFloat() / topMax.toFloat()), color = c.warn, height = 4.dp)
                        }
                        Spacer(Modifier.width(8.dp))
                        Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(fmtBytes(file.total), color = c.fg, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                            val kind = classifyMediaKind(file)
                            StatusPill(
                                text = if (kind == MediaKind.VIDEO || kind == MediaKind.AUDIO) "▶ Play" else "Preview",
                                bg = c.primarySubtle,
                                fg = c.primary,
                                modifier = Modifier.clickable { review(file) }
                            )
                        }
                    }
                }
            }
        }
    }

    if (confirmBatch) {
        AlertDialog(
            onDismissRequest = { confirmBatch = false },
            containerColor = c.surface,
            titleContentColor = c.destructive,
            textContentColor = c.fg,
            title = { Text("Delete ${selectedEntries.size} Heavy Files?") },
            text = { Text("Permanently remove ${selectedEntries.size} selected files totaling ${fmtBytes(selectedBytes)}?") },
            confirmButton = {
                Button(
                    onClick = {
                        confirmBatch = false
                        onBatchDelete(selectedEntries, "Deleted heavy files")
                        selectedIds.clear()
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = c.destructive, contentColor = Color.White)
                ) { Text("Delete Selected", fontWeight = FontWeight.Bold) }
            },
            dismissButton = {
                TextButton(onClick = { confirmBatch = false }) { Text("Cancel", color = c.fg) }
            }
        )
    }
}
