@file:OptIn(ExperimentalLayoutApi::class)

package dev.diskmanagement.mobile

import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.widget.Toast
import android.net.Uri
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.graphics.drawable.toBitmap
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.roundToInt

@Composable
internal fun CleanupScreen(
    scan: Scan?,
    categories: List<CleanupCategory>,
    onCleanSelected: (List<Entry>, Boolean) -> Unit,
    onNeedScan: () -> Unit
) {
    val c = LocalDmColors.current
    var checkedIds by remember(categories) {
        mutableStateOf(categories.filter { it.risk == CleanupRisk.SAFE }.map { it.id }.toSet())
    }
    var expandedId by remember { mutableStateOf<String?>(null) }
    var confirmDialog by remember { mutableStateOf(false) }

    var permanent by remember(confirmDialog) { mutableStateOf(false) }
    val selectedItems = remember(categories, checkedIds) {
        categories.filter { it.id in checkedIds }.flatMap { it.items }
    }
    val selectedTotal = selectedItems.sumOf { it.total }

    if (scan == null) {
        Box(Modifier.fillMaxSize().padding(20.dp), contentAlignment = Alignment.Center) {
            BentoCard(Modifier.fillMaxWidth()) {
                Text("Cleanup & Cache", color = c.fg, fontSize = 16.sp, fontWeight = FontWeight.Bold)
                Spacer(Modifier.height(6.dp))
                Text(
                    "Run 'Scan Full Storage' on Overview to detect .thumbnails, APK packages, temp files, and empty directories.",
                    color = c.muted,
                    fontSize = 12.sp
                )
                Spacer(Modifier.height(12.dp))
                Button(
                    onClick = onNeedScan,
                    colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                    shape = RoundedCornerShape(999.dp)
                ) { Text("Go to Overview", fontWeight = FontWeight.Bold) }
            }
        }
        return
    }

    Column(modifier = Modifier.fillMaxSize().padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        BentoCard(modifier = Modifier.fillMaxWidth()) {
            FlowRow(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Column {
                    Text("Selected to Reclaim", color = c.muted, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
                    Text(fmtBytes(selectedTotal), color = c.primary, fontSize = 22.sp, fontWeight = FontWeight.ExtraBold)
                    Text("${selectedItems.size} items checked", color = c.dim, fontSize = 11.sp)
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    TextButton(onClick = {
                        checkedIds = categories.filter { it.risk == CleanupRisk.SAFE && it.totalBytes >= 100L * 1024 * 1024 }.map { it.id }.toSet()
                    }) { Text("Safe categories ≥100 MiB", color = c.primary, fontSize = 11.sp) }
                    TextButton(onClick = { checkedIds = emptySet() }) { Text("Clear", color = c.muted) }
                    OutlinedButton(
                        onClick = { checkedIds = categories.filter { it.risk == CleanupRisk.SAFE }.map { it.id }.toSet() },
                        border = BorderStroke(1.dp, c.border),
                        shape = RoundedCornerShape(999.dp)
                    ) { Text("Safe Only", color = c.fg, fontSize = 11.sp) }
                    Button(
                        onClick = { confirmDialog = true },
                        enabled = selectedItems.isNotEmpty(),
                        colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                        shape = RoundedCornerShape(999.dp)
                    ) { Text("Clean", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
                }
            }
        }

        if (categories.isEmpty()) {
            BentoCard(modifier = Modifier.fillMaxWidth()) {
                Text("No cache or junk targets detected.", color = c.fg, fontWeight = FontWeight.SemiBold)
                Text("Protected Android/data folders are untouched.", color = c.dim, fontSize = 12.sp)
            }
        } else {
            LazyColumn(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                items(categories, key = { it.id }) { cat ->
                    val checked = cat.id in checkedIds
                    val expanded = expandedId == cat.id
                    BentoCard(modifier = Modifier.fillMaxWidth()) {
                        Row(
                            modifier = Modifier.fillMaxWidth().clickable {
                                checkedIds = if (checked) checkedIds - cat.id else checkedIds + cat.id
                            },
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Checkbox(
                                checked = checked,
                                onCheckedChange = { isChecked ->
                                    checkedIds = if (isChecked) checkedIds + cat.id else checkedIds - cat.id
                                },
                                colors = CheckboxDefaults.colors(checkedColor = c.primary)
                            )
                            Column(modifier = Modifier.weight(1f)) {
                                FlowRow(
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    verticalArrangement = Arrangement.spacedBy(4.dp)
                                ) {
                                    Text(cat.title, color = c.fg, fontSize = 13.sp, fontWeight = FontWeight.Bold)
                                    StatusPill(
                                        text = if (cat.risk == CleanupRisk.SAFE) "Safe" else "Review",
                                        bg = if (cat.risk == CleanupRisk.SAFE) c.primarySubtle else c.warn.copy(alpha = 0.16f),
                                        fg = if (cat.risk == CleanupRisk.SAFE) c.primary else c.warn
                                    )
                                }
                                Text(cat.description, color = c.muted, fontSize = 11.sp)
                            }
                            Spacer(Modifier.width(8.dp))
                            Column(horizontalAlignment = Alignment.End) {
                                Text(fmtBytes(cat.totalBytes), color = c.fg, fontSize = 13.sp, fontWeight = FontWeight.Bold)
                                Text(
                                    if (expanded) "Hide ▲" else "${cat.items.size} items ▼",
                                    color = c.primary,
                                    fontSize = 11.sp,
                                    modifier = Modifier.clickable { expandedId = if (expanded) null else cat.id }
                                )
                            }
                        }
                        if (expanded) {
                            Spacer(Modifier.height(8.dp))
                            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                val review = LocalFileReview.current
                                cat.items.take(15).forEach { item ->
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .clip(RoundedCornerShape(6.dp))
                                            .background(c.elevated)
                                            .clickable { review(item) }
                                            .padding(horizontal = 8.dp, vertical = 5.dp),
                                        horizontalArrangement = Arrangement.SpaceBetween
                                    ) {
                                        MediaThumbnail(item)
                                        Text(
                                            item.path ?: item.name,
                                            color = c.muted,
                                            fontSize = 10.sp,
                                            modifier = Modifier.weight(1f),
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis
                                        )
                                        Spacer(Modifier.width(8.dp))
                                        Text(fmtBytes(item.total), color = c.fg, fontSize = 10.sp, fontWeight = FontWeight.SemiBold)
                                    }
                                }
                                if (cat.items.size > 15) {
                                    Text("+ ${cat.items.size - 15} more items", color = c.dim, fontSize = 10.sp)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if (confirmDialog) {
        AlertDialog(
            onDismissRequest = { confirmDialog = false },
            containerColor = c.surface,
            titleContentColor = c.fg,
            textContentColor = c.muted,
            title = { Text("Clean ${selectedItems.size} items?") },
            text = {
                Column {
                    Text(if (permanent) "Permanently remove ${fmtBytes(selectedTotal)}? This cannot be undone."
                        else "Move ${fmtBytes(selectedTotal)} to App Trash. Restore from More → Trash. Space is reclaimed only after emptying Trash.")
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(checked = permanent, onCheckedChange = { permanent = it })
                        Text("Delete permanently", color = c.destructive)
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        confirmDialog = false
                        onCleanSelected(selectedItems, permanent)
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A))
                ) { Text(if (permanent) "Delete permanently" else "Move to Trash", fontWeight = FontWeight.Bold) }
            },
            dismissButton = {
                TextButton(onClick = { confirmDialog = false }) { Text("Cancel", color = c.fg) }
            }
        )
    }
}

internal enum class MoreSection(val label: String) {
    HEAVY("Heavy Files"),
    TRASH("Trash"),
    GROWTH("Growth & Alerts"),
    GOAL("Space Goal"),
    APPS("Installed Apps"),
    HISTORY("Action History"),
    SETTINGS("Settings")
}

@Composable
internal fun MoreScreen(
    section: MoreSection,
    onSelectSection: (MoreSection) -> Unit,
    scan: Scan?,
    telemetry: DeviceTelemetry,
    snapshots: List<SnapshotRecord>,
    spikes: List<BloatSpike>,
    history: List<ActionHistoryRecord>,
    installedApps: List<InstalledAppInfo>,
    appsLoading: Boolean,
    goalFreeGb: Int,
    hasAllFilesAccess: Boolean,
    lightMode: Boolean,
    focusBarEnabled: Boolean,
    updateStatus: String,
    updateUrl: String?,
    duplicateGroups: List<List<Entry>>? = null,
    releaseInfo: AndroidReleaseInfo? = null,
    updateChecking: Boolean = false,
    updateDownloading: Boolean = false,
    updateDownloaded: Long = 0L,
    updateTotal: Long = 0L,
    stagedApk: File? = null,
    canInstallApks: Boolean = true,
    watchdogEnabled: Boolean = false,
    lanHost: String = "",
    lanPin: String = "",
    onChangeGoalGb: (Int) -> Unit,
    onLoadApps: () -> Unit,
    onBatchDelete: (List<Entry>, String) -> Unit,
    onOpenCleanup: () -> Unit,
    onOpenDuplicates: () -> Unit,
    onRequestAllFilesAccess: () -> Unit,
    onToggleTheme: (Boolean) -> Unit,
    onToggleFocusBar: (Boolean) -> Unit,
    onToggleWatchdog: (Boolean) -> Unit = {},
    onRunWatchdogNow: () -> Unit = {},
    onSaveLanPairing: (String, String) -> Unit = { _, _ -> },
    onCheckUpdates: () -> Unit,
    onDownloadUpdate: () -> Unit = {},
    onCancelUpdateDownload: () -> Unit = {},
    onInstallUpdate: () -> Unit = {}
) {
    val c = LocalDmColors.current
    val context = LocalContext.current
    val installedVersion = remember(context) { "v" + currentAppVersion(context).removePrefix("v") }
    val scope = rememberCoroutineScope()
    var showChangelog by remember { mutableStateOf(false) }

    LaunchedEffect(section) {
        if (section == MoreSection.APPS && installedApps.isEmpty() && !appsLoading) {
            onLoadApps()
        }
    }

    Column(
        modifier = Modifier.fillMaxSize().padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            MoreSection.entries.forEach { s ->
                PillChip(text = s.label, selected = section == s, onClick = { onSelectSection(s) })
            }
        }

        when (section) {
            MoreSection.TRASH -> TrashScreen()
            MoreSection.HEAVY -> HeavyFilesScreen(scan = scan, onBatchDelete = onBatchDelete)

            MoreSection.GROWTH -> {
                var range by remember { mutableStateOf(GrowthRange.MONTH) }
                val points = remember(snapshots, range, telemetry.usedBytes) {
                    val slice = snapshots.inGrowthRange(range.days)
                    slice.map { it.dateIso.takeLast(5) to it.usedBytes }
                }
                LazyColumn(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    item {
                        BentoCard(Modifier.fillMaxWidth()) {
                            FlowRow(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                Text("Storage Growth Trend", color = c.fg, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                    GrowthRange.entries.forEach { r ->
                                        PillChip(r.label, selected = range == r, onClick = { range = r })
                                    }
                                }
                            }
                            Spacer(Modifier.height(10.dp))
                            val window = snapshots.inGrowthRange(range.days)
                            if (window.size < 2) Text(if (window.isEmpty()) "No saved scans in this period" else "One saved scan · no comparison yet")
                            else {
                                val delta = window.last().usedBytes - window.first().usedBytes
                                Text("${window.first().dateIso} to ${window.last().dateIso} · ${if (delta >= 0) "+" else "−"}${fmtBytes(kotlin.math.abs(delta))}")
                                val baseline = window.first().topFolders
                                val increases = window.last().topFolders.mapNotNull { (name, size) ->
                                    baseline[name]?.let { previous -> (name to (size - previous)).takeIf { it.second > 0 } }
                                }.sortedByDescending { it.second }.take(5)
                                if (increases.isNotEmpty()) {
                                    Text("Tracked folders that grew", fontWeight = FontWeight.Bold)
                                    increases.forEach { (name, bytes) -> Text("$name · +${fmtBytes(bytes)}") }
                                }
                            }
                            GrowthAreaChart(points = points, lineColor = c.primary)
                        }
                    }
                    item {
                        BentoCard(Modifier.fillMaxWidth()) {
                            Text("Bloat Spike Alerts", color = c.fg, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                            Spacer(Modifier.height(6.dp))
                            if (spikes.isEmpty()) {
                                Text("No unusual folder growth spikes detected between snapshots.", color = c.muted, fontSize = 12.sp)
                            } else {
                                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                    spikes.forEach { sp ->
                                        Row(
                                            modifier = Modifier
                                                .fillMaxWidth()
                                                .clip(RoundedCornerShape(8.dp))
                                                .background(c.elevated)
                                                .padding(10.dp),
                                            horizontalArrangement = Arrangement.SpaceBetween
                                        ) {
                                            Text(sp.folderName, color = c.fg, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                                            Text("+${fmtBytes(sp.deltaBytes)}", color = c.destructive, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                                        }
                                    }
                                }
                            }
                        }
                    }
                    items(snapshots.reversed().take(20)) { snap ->
                        BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(10.dp)) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text(snap.dateIso, color = c.fg, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                                Text("${fmtBytes(snap.usedBytes)} used", color = c.muted, fontSize = 12.sp)
                            }
                        }
                    }
                }
            }

            MoreSection.GOAL -> {
                val goalBytes = goalFreeGb.toLong() * 1024L * 1024L * 1024L
                val shortfall = (goalBytes - telemetry.freeBytes).coerceAtLeast(0L)
                val progress = if (goalBytes > 0L) (telemetry.freeBytes.toFloat() / goalBytes.toFloat()).coerceIn(0f, 1f) else 1f
                LazyColumn(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    item {
                        BentoCard(Modifier.fillMaxWidth()) {
                            Text("Free Space Goal", color = c.fg, fontSize = 15.sp, fontWeight = FontWeight.Bold)
                            Spacer(Modifier.height(4.dp))
                            Text(
                                "Target at least $goalFreeGb GB free on ${telemetry.rootPath}.",
                                color = c.muted,
                                fontSize = 12.sp
                            )
                            Spacer(Modifier.height(10.dp))
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                listOf(10, 20, 50, 100).forEach { gb ->
                                    PillChip("$gb GB", selected = goalFreeGb == gb, onClick = { onChangeGoalGb(gb) })
                                }
                            }
                            Spacer(Modifier.height(12.dp))
                            Text(
                                if (shortfall == 0L) "Goal reached: ${fmtGb(telemetry.freeBytes)} available"
                                else "Need ${fmtBytes(shortfall)} more free space",
                                color = if (shortfall == 0L) c.primary else c.warn,
                                fontSize = 16.sp,
                                fontWeight = FontWeight.Bold
                            )
                            Spacer(Modifier.height(6.dp))
                            ShareBar(fraction = progress, color = if (shortfall == 0L) c.primary else c.warn, height = 8.dp)
                            Spacer(Modifier.height(12.dp))
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Button(
                                    onClick = onOpenCleanup,
                                    colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text("Open Cleanup", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
                                OutlinedButton(
                                    onClick = onOpenDuplicates,
                                    border = BorderStroke(1.dp, c.border),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text("Find Duplicates", color = c.fg, fontSize = 12.sp) }
                            }
                        }
                    }
                }
            }

            MoreSection.APPS -> {
                var appQuery by remember { mutableStateOf("") }
                val visibleApps = remember(installedApps, appQuery) {
                    val q = appQuery.trim().lowercase()
                    if (q.isEmpty()) installedApps
                    else installedApps.filter { it.name.lowercase().contains(q) || it.packageName.lowercase().contains(q) }
                }
                OutlinedTextField(
                    value = appQuery,
                    onValueChange = { appQuery = it },
                    singleLine = true,
                    placeholder = { Text("Search installed apps...", fontSize = 12.sp, color = c.dim) },
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(10.dp),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = c.primary,
                        unfocusedBorderColor = c.border,
                        focusedContainerColor = c.surface,
                        unfocusedContainerColor = c.surface
                    )
                )
                if (appsLoading) {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth(), color = c.primary, trackColor = c.elevated)
                }
                LazyColumn(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    items(visibleApps, key = { it.packageName }) { app ->
                        BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(10.dp)) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                val icon by produceState<androidx.compose.ui.graphics.ImageBitmap?>(null, app.packageName) {
                                    value = withContext(Dispatchers.IO) {
                                        runCatching {
                                            context.packageManager.getApplicationIcon(app.packageName)
                                                .toBitmap(64, 64).asImageBitmap()
                                        }.getOrNull()
                                    }
                                }
                                Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) {
                                    icon?.let { Image(it, contentDescription = null, modifier = Modifier.size(30.dp)) }
                                        ?: Text(app.name.take(1), color = c.muted, fontWeight = FontWeight.SemiBold)
                                }
                                Spacer(Modifier.width(8.dp))
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(app.name, color = c.fg, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text("${app.packageName} · APK ${fmtBytes(app.apkBytes)}", color = c.dim, fontSize = 10.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                Spacer(Modifier.width(8.dp))
                                StatusPill(
                                    text = "App Info",
                                    bg = c.elevated,
                                    fg = c.primary,
                                    border = c.border,
                                    modifier = Modifier.clickable { openAppInfoSettings(context, app.packageName) }
                                )
                            }
                        }
                    }
                }
            }

            MoreSection.HISTORY -> {
                LazyColumn(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (history.isEmpty()) {
                        item {
                            BentoCard(Modifier.fillMaxWidth()) {
                                Text("No cleanup or delete actions logged yet.", color = c.muted, fontSize = 12.sp)
                            }
                        }
                    }
                    items(history) { rec ->
                        BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(10.dp)) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(rec.action, color = c.fg, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                                    Text("${fmtDate(rec.timestampMillis)} · ${rec.itemCount} items", color = c.dim, fontSize = 11.sp)
                                }
                                Text(fmtBytes(rec.freedBytes), color = c.primary, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                            }
                        }
                    }
                }
            }

            MoreSection.SETTINGS -> {
                LazyColumn(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    item {
                        BentoCard(Modifier.fillMaxWidth()) {
                            Text("Storage Access & Protection", color = c.fg, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                            Spacer(Modifier.height(6.dp))
                            FlowRow(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalArrangement = Arrangement.spacedBy(6.dp)
                            ) {
                                Column(modifier = Modifier.weight(1f, fill = false)) {
                                    Text("All Files Access (Android 11+)", color = c.fg, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                                    Text(
                                        if (hasAllFilesAccess) "Granted — full /storage/emulated/0 scan active"
                                        else "Denied — full internal scan blocked by OS",
                                        color = if (hasAllFilesAccess) c.primary else c.warn,
                                        fontSize = 11.sp
                                    )
                                }
                                OutlinedButton(
                                    onClick = onRequestAllFilesAccess,
                                    border = BorderStroke(1.dp, c.border),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text("Settings", color = c.fg, fontSize = 11.sp) }
                            }
                            Spacer(Modifier.height(6.dp))
                            Text(
                                "Note: Without root, Android locks Android/data and Android/obb at OS level; both are marked [Protected].",
                                color = c.dim,
                                fontSize = 11.sp
                            )
                        }
                    }

                    item {
                        BentoCard(Modifier.fillMaxWidth()) {
                            Text("Appearance & Explorer", color = c.fg, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                            Spacer(Modifier.height(6.dp))
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Text("Light Theme", color = c.fg, fontSize = 13.sp)
                                Switch(
                                    checked = lightMode,
                                    onCheckedChange = onToggleTheme,
                                    colors = SwitchDefaults.colors(checkedThumbColor = Color.White, checkedTrackColor = c.primary)
                                )
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Text("Focus Bar Highlight", color = c.fg, fontSize = 13.sp)
                                Switch(
                                    checked = focusBarEnabled,
                                    onCheckedChange = onToggleFocusBar,
                                    colors = SwitchDefaults.colors(checkedThumbColor = Color.White, checkedTrackColor = c.primary)
                                )
                            }
                            Spacer(Modifier.height(6.dp))
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Text("Daily Storage Watchdog", color = c.fg, fontSize = 13.sp)
                                    Text(
                                        "Check storage daily in background (<15% free or bloat spikes >500 MB) and refresh Home Widget.",
                                        color = c.dim,
                                        fontSize = 11.sp
                                    )
                                }
                                Switch(
                                    checked = watchdogEnabled,
                                    onCheckedChange = onToggleWatchdog,
                                    colors = SwitchDefaults.colors(checkedThumbColor = Color.White, checkedTrackColor = c.primary)
                                )
                            }
                            if (watchdogEnabled) {
                                Spacer(Modifier.height(6.dp))
                                OutlinedButton(
                                    onClick = onRunWatchdogNow,
                                    border = BorderStroke(1.dp, c.border),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text("Run Watchdog Check Now", color = c.fg, fontSize = 11.sp) }
                            }
                        }
                    }

                    item {
                        var hostDraft by remember(lanHost) { mutableStateOf(lanHost) }
                        var pinDraft by remember(lanPin) { mutableStateOf(lanPin) }
                        var lanStatus by remember { mutableStateOf("") }
                        var lanBusy by remember { mutableStateOf(false) }
                        val qr = androidx.activity.compose.rememberLauncherForActivityResult(com.journeyapps.barcodescanner.ScanContract()) { result ->
                            val parts = result.contents?.split(" ") ?: return@rememberLauncherForActivityResult
                            if (parts.size == 3 && parts[0] == "DM1" && parts[1].matches(Regex("http://[0-9.]+:[0-9]+")) && parts[2].matches(Regex("[0-9]{6}"))) {
                                hostDraft = parts[1]
                                pinDraft = parts[2]
                                lanStatus = "Verify the PC address before connecting."
                            } else lanStatus = "Invalid DiskManagement QR code."
                        }
                        BentoCard(Modifier.fillMaxWidth()) {
                            Text("Wi-Fi transfer", color = c.fg, fontWeight = FontWeight.Bold)
                            Text("Unencrypted · Use trusted networks only", color = c.muted)
                            TextButton(enabled = !lanBusy, onClick = {
                                qr.launch(com.journeyapps.barcodescanner.ScanOptions().setDesiredBarcodeFormats("QR_CODE").setBeepEnabled(false))
                            }) { Text("Scan PC QR code") }
                            TextButton(enabled = !lanBusy && pinDraft.length == 6 && hostDraft.isNotBlank(), onClick = {
                                lanBusy = true
                                lanStatus = "Receiving 0%"
                                scope.launch {
                                    val result = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                                        receivePcFile(context, hostDraft, pinDraft) { lanStatus = "Receiving " + it + "%" }
                                    }
                                    lanStatus = result.fold({ "Verified and saved in Downloads" }, { it.message ?: "Download failed" })
                                    lanBusy = false
                                }
                            }) { Text("Receive offered file") }
                            Text(
                                "Start the LAN Offload Receiver inside DiskManagement Windows (System Tools) and enter its URL & 6-digit PIN here.",
                                color = c.dim,
                                fontSize = 11.sp
                            )
                            Spacer(Modifier.height(6.dp))
                            OutlinedTextField(
                                value = hostDraft,
                                onValueChange = { hostDraft = it },
                                singleLine = true,
                                label = { Text("PC URL (e.g. http://192.168.1.10:48721)", fontSize = 11.sp) },
                                modifier = Modifier.fillMaxWidth(),
                                shape = RoundedCornerShape(10.dp)
                            )
                            Spacer(Modifier.height(6.dp))
                            OutlinedTextField(
                                value = pinDraft,
                                onValueChange = { pinDraft = it },
                                singleLine = true,
                                label = { Text("6-Digit Pairing PIN", fontSize = 11.sp) },
                                modifier = Modifier.fillMaxWidth(),
                                shape = RoundedCornerShape(10.dp)
                            )
                            Spacer(Modifier.height(8.dp))
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Button(
                                    onClick = {
                                        onSaveLanPairing(hostDraft.trim(), pinDraft.trim())
                                        lanBusy = true
                                        lanStatus = "Testing connection..."
                                        scope.launch {
                                            val res = withContext(Dispatchers.IO) {
                                                testLanReceiver(hostDraft.trim(), pinDraft.trim())
                                            }
                                            lanBusy = false
                                            lanStatus = res.getOrElse { it.message ?: "Connection failed." }
                                        }
                                    },
                                    enabled = !lanBusy,
                                    colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text(if (lanBusy) "Testing..." else "Save & Test PC Link", fontSize = 11.sp, fontWeight = FontWeight.Bold) }
                            }
                            if (lanStatus.isNotBlank()) {
                                Spacer(Modifier.height(4.dp))
                                Text(lanStatus, color = c.primary, fontSize = 11.sp)
                            }
                        }
                    }

                    item {
                        BentoCard(Modifier.fillMaxWidth()) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                DmLogo(36.dp)
                                Column {
                                    Text("DiskManagement Android", color = c.fg, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                                    Text("$installedVersion · by vanszas · MIT Open Source", color = c.muted, fontSize = 12.sp)
                                }
                            }
                            Spacer(Modifier.height(10.dp))
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                OutlinedButton(
                                    onClick = {
                                        val manager = context.getSystemService(ShortcutManager::class.java)
                                        val requested = runCatching {
                                            manager != null && manager.isRequestPinShortcutSupported &&
                                                manager.requestPinShortcut(
                                                    ShortcutInfo.Builder(context, "diskmanagement-home")
                                                        .setShortLabel("DiskManagement")
                                                        .setIcon(Icon.createWithResource(context, R.mipmap.ic_launcher))
                                                        .setIntent(Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN))
                                                        .build(),
                                                    null
                                                )
                                        }.getOrDefault(false)
                                        if (!requested) Toast.makeText(context, "Home screen shortcuts are unavailable.", Toast.LENGTH_SHORT).show()
                                    }
                                ) { Text("Add home screen shortcut") }
                                OutlinedButton(
                                    onClick = { showChangelog = true },
                                    border = BorderStroke(1.dp, c.border),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text("View Changelog", color = c.fg, fontSize = 11.sp) }
                                Button(
                                    onClick = onCheckUpdates,
                                    enabled = !updateChecking && !updateDownloading,
                                    colors = ButtonDefaults.buttonColors(containerColor = c.primarySubtle, contentColor = c.primary),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text(if (updateChecking) "Checking..." else "Check Updates", fontSize = 11.sp, fontWeight = FontWeight.Bold) }
                                if (stagedApk != null) {
                                    Button(
                                        onClick = onInstallUpdate,
                                        colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                                        shape = RoundedCornerShape(999.dp)
                                    ) {
                                        Text(
                                            if (canInstallApks) "Install APK" else "Allow Installs",
                                            fontSize = 11.sp,
                                            fontWeight = FontWeight.Bold
                                        )
                                    }
                                } else if (releaseInfo?.isNewer == true && releaseInfo.apkUrl != null && !updateDownloading) {
                                    Button(
                                        onClick = onDownloadUpdate,
                                        colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                                        shape = RoundedCornerShape(999.dp)
                                    ) { Text("Download ${releaseInfo.tag}", fontSize = 11.sp, fontWeight = FontWeight.Bold) }
                                }
                                OutlinedButton(
                                    onClick = {
                                        val saved = exportAuditReport(context, scan, duplicateGroups)
                                        if (saved != null) {
                                            openWithSystemApp(context, Entry(saved.absolutePath, -1, saved.name, false, saved.length(), saved.length(), saved.absolutePath), null)
                                        }
                                    },
                                    enabled = scan != null,
                                    border = BorderStroke(1.dp, c.border),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text("Export Report (CSV/JSON)", color = c.fg, fontSize = 11.sp) }
                            }
                            if (updateDownloading) {
                                Spacer(Modifier.height(8.dp))
                                val frac = if (updateTotal > 0L) (updateDownloaded.toFloat() / updateTotal.toFloat()).coerceIn(0f, 1f) else 0f
                                val pct = (frac * 100f).roundToInt().coerceIn(0, 100)
                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                    Text("Downloading APK · $pct%", color = c.fg, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                                    Text("${fmtBytes(updateDownloaded)} / ${fmtBytes(updateTotal)}", color = c.muted, fontSize = 11.sp)
                                }
                                Spacer(Modifier.height(4.dp))
                                LinearProgressIndicator(
                                    progress = { frac },
                                    modifier = Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(3.dp)),
                                    color = c.primary,
                                    trackColor = c.elevated
                                )
                                Spacer(Modifier.height(6.dp))
                                OutlinedButton(
                                    onClick = onCancelUpdateDownload,
                                    border = BorderStroke(1.dp, c.destructive),
                                    shape = RoundedCornerShape(999.dp)
                                ) { Text("Cancel Download", color = c.destructive, fontSize = 11.sp) }
                            }
                            if (updateStatus.isNotBlank()) {
                                Spacer(Modifier.height(6.dp))
                                Text(
                                    updateStatus,
                                    color = c.muted,
                                    fontSize = 11.sp,
                                    modifier = if (updateUrl != null) Modifier.clickable {
                                        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(updateUrl)))
                                    } else Modifier
                                )
                            }
                            Spacer(Modifier.height(8.dp))
                            TextButton(onClick = {
                                try {
                                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://vanszas.github.io/disk-management/#tour")))
                                } catch (_: android.content.ActivityNotFoundException) {
                                    android.widget.Toast.makeText(context, "No browser available", android.widget.Toast.LENGTH_SHORT).show()
                                }
                            }) { Text("Watch product tour (42s)", color = c.primary) }
                            Text(
                                "github.com/vanszas/disk-management ↗",
                                color = c.primary,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                                modifier = Modifier.clickable {
                                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/vanszas/disk-management")))
                                }
                            )
                        }
                    }
                }
            }
        }
    }

    if (showChangelog) {
        val notes by produceState<Map<String, String>>(emptyMap(), context) {
            value = withContext(Dispatchers.IO) {
                runCatching {
                    context.assets.open("CHANGELOG.md").bufferedReader().use { parseReleaseNotes(it.readText()) }
                }.getOrDefault(emptyMap())
            }
        }
        var ver by remember(installedVersion) { mutableStateOf(installedVersion) }
        var chooseVersion by remember { mutableStateOf(false) }
        AlertDialog(
            onDismissRequest = { showChangelog = false },
            containerColor = c.surface,
            titleContentColor = c.fg,
            textContentColor = c.muted,
            title = { Text("Release Changelog") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box {
                        OutlinedButton(onClick = { chooseVersion = true }) { Text(ver) }
                        DropdownMenu(expanded = chooseVersion, onDismissRequest = { chooseVersion = false }) {
                            (listOf(installedVersion) + notes.keys).distinct().forEach { version ->
                                DropdownMenuItem(
                                    text = { Text(version) },
                                    onClick = { ver = version; chooseVersion = false }
                                )
                            }
                        }
                    }
                    key(ver) {
                        Text(
                            notes[ver] ?: "Release notes are unavailable for $ver.",
                            modifier = Modifier.heightIn(max = 300.dp).verticalScroll(rememberScrollState()),
                            fontSize = 13.sp
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { showChangelog = false }) { Text("Close", color = c.primary, fontWeight = FontWeight.Bold) }
            }
        )
    }
}


internal fun parseReleaseNotes(markdown: String): Map<String, String> {
    val headings = Regex("""(?m)^## \[([0-9][^\]]*)\].*""").findAll(markdown).toList()
    return headings.mapIndexed { index, heading ->
        val end = headings.getOrNull(index + 1)?.range?.first ?: markdown.length
        val notes = markdown.substring(heading.range.last + 1, end).trim()
            .lineSequence().joinToString("\n") { it.removePrefix("### ").replaceFirst(Regex("^[-*] "), "• ") }
        "v${heading.groupValues[1]}" to notes
    }.toMap()
}
