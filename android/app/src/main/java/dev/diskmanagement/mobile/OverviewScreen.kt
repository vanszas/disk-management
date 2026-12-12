@file:OptIn(ExperimentalLayoutApi::class)

package dev.diskmanagement.mobile

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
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
import java.io.File
import java.util.Locale
import kotlin.math.roundToInt

internal enum class GrowthRange(val label: String, val days: Int) {
    WEEK("Week", 7),
    MONTH("Month", 30),
    YEAR("Year", 365)
}

@Composable
internal fun OverviewScreen(
    telemetry: DeviceTelemetry,
    volumes: List<StorageVolumeItem>,
    selectedVolumeId: String,
    hasAllFilesAccess: Boolean,
    scan: Scan?,
    cleanupCategories: List<CleanupCategory>,
    snapshots: List<SnapshotRecord>,
    spikes: List<BloatSpike>,
    busy: Boolean,
    scanProgress: ScanProgress,
    scanStatus: String,
    focusBarEnabled: Boolean,
    onSelectVolume: (StorageVolumeItem) -> Unit,
    onRequestAllFilesAccess: () -> Unit,
    onChooseSafFolder: () -> Unit,
    onScanFullStorage: () -> Unit,
    onCancelScan: () -> Unit,
    onToggleFocusBar: () -> Unit,
    onOpenCleanup: () -> Unit,
    onOpenGrowth: () -> Unit,
    onDrillFolder: (Int) -> Unit,
    releaseInfo: AndroidReleaseInfo? = null,
    updateDownloading: Boolean = false,
    updateDownloaded: Long = 0L,
    updateTotal: Long = 0L,
    stagedApk: File? = null,
    canInstallApks: Boolean = true,
    updateMessage: String = "",
    onDownloadUpdate: () -> Unit = {},
    onCancelUpdateDownload: () -> Unit = {},
    onInstallUpdate: () -> Unit = {}
) {
    val c = LocalDmColors.current
    val context = LocalContext.current
    val usedPct = if (telemetry.totalBytes > 0) {
        (telemetry.usedBytes.toFloat() / telemetry.totalBytes.toFloat()).coerceIn(0f, 1f)
    } else 0f
    val ramPct = (telemetry.ramUsedBytes.toFloat() / telemetry.ramTotalBytes.toFloat()).coerceIn(0f, 1f)
    val thermalColor = when {
        telemetry.tempCelsius >= 44f -> c.destructive
        telemetry.tempCelsius >= 38f -> c.warn
        else -> c.primary
    }
    val ramColor = when {
        ramPct >= 0.85f -> c.destructive
        ramPct >= 0.70f -> c.warn
        else -> c.primary
    }

    var growthRange by remember { mutableStateOf(GrowthRange.MONTH) }
    val growthPoints = remember(snapshots, growthRange, telemetry.usedBytes) {
        val slice = snapshots.inGrowthRange(growthRange.days)
        slice.map { it.dateIso.takeLast(5) to it.usedBytes }
    }
    val growthDelta = remember(growthPoints) {
        if (growthPoints.size >= 2) growthPoints.last().second - growthPoints.first().second else 0L
    }

    val topFolders = remember(scan) {
        scan?.entries?.withIndex()
            ?.filter { it.value.parent == 0 }
            ?.sortedByDescending { it.value.total }
            ?.take(8)
            ?: emptyList()
    }
    val maxTopBytes = topFolders.firstOrNull()?.value?.total?.coerceAtLeast(1L) ?: 1L
    val reclaimableBytes = cleanupCategories.sumOf { it.totalBytes }
    val reclaimableSafeBytes = cleanupCategories.filter { it.risk == CleanupRisk.SAFE }.sumOf { it.totalBytes }

    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
        val compact = maxWidth < 390.dp

        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            if (releaseInfo?.isNewer == true || updateDownloading || stagedApk != null) {
                item {
                    BentoCard(modifier = Modifier.fillMaxWidth()) {
                        FlowRow(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            StatusPill(
                                text = if (stagedApk != null) "Update Ready (${releaseInfo?.tag ?: "New"})"
                                else "Update Available · ${releaseInfo?.tag ?: ""}",
                                bg = c.primarySubtle,
                                fg = c.primary
                            )
                            if (releaseInfo != null && releaseInfo.apkSize > 0L) {
                                Text(fmtBytes(releaseInfo.apkSize), color = c.muted, fontSize = 11.sp)
                            }
                        }
                        if (updateMessage.isNotBlank()) {
                            Spacer(Modifier.height(6.dp))
                            Text(updateMessage, color = c.muted, fontSize = 11.sp)
                        }
                        if (updateDownloading) {
                            Spacer(Modifier.height(8.dp))
                            val frac = if (updateTotal > 0L) (updateDownloaded.toFloat() / updateTotal.toFloat()).coerceIn(0f, 1f) else 0f
                            val pct = (frac * 100f).roundToInt().coerceIn(0, 100)
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text("Downloading APK · $pct%", color = c.fg, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                                Text("${fmtBytes(updateDownloaded)} / ${fmtBytes(updateTotal)}", color = c.muted, fontSize = 11.sp)
                            }
                            Spacer(Modifier.height(4.dp))
                            LinearProgressIndicator(
                                progress = { frac },
                                modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)),
                                color = c.primary,
                                trackColor = c.elevated
                            )
                            Spacer(Modifier.height(8.dp))
                            OutlinedButton(
                                onClick = onCancelUpdateDownload,
                                border = BorderStroke(1.dp, c.destructive),
                                shape = RoundedCornerShape(999.dp)
                            ) { Text("Cancel Download", color = c.destructive, fontSize = 11.sp, fontWeight = FontWeight.Bold) }
                        } else {
                            Spacer(Modifier.height(10.dp))
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                when {
                                    stagedApk != null -> Button(
                                        onClick = onInstallUpdate,
                                        colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                                        shape = RoundedCornerShape(999.dp)
                                    ) {
                                        Text(
                                            if (canInstallApks) "Install APK Update" else "Allow App Installs",
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.Bold
                                        )
                                    }
                                    releaseInfo?.apkUrl != null -> Button(
                                        onClick = onDownloadUpdate,
                                        colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                                        shape = RoundedCornerShape(999.dp)
                                    ) { Text("Download & Install", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
                                    releaseInfo != null -> OutlinedButton(
                                        onClick = { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(releaseInfo.htmlUrl))) },
                                        border = BorderStroke(1.dp, c.primary),
                                        shape = RoundedCornerShape(999.dp)
                                    ) { Text("Open GitHub Release ↗", color = c.primary, fontSize = 12.sp) }
                                }
                            }
                        }
                    }
                }
            }

            if (!hasAllFilesAccess) {
                item {
                    BentoCard(modifier = Modifier.fillMaxWidth()) {
                        FlowRow(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalArrangement = Arrangement.spacedBy(4.dp)
                        ) {
                            StatusPill(
                                text = "All Files Access Needed",
                                bg = c.warn.copy(alpha = 0.16f),
                                fg = c.warn
                            )
                            Text("Android 11+ Permission", color = c.dim, fontSize = 11.sp)
                        }
                        Spacer(Modifier.height(8.dp))
                        Text(
                            "Android blocks full internal storage scans without All Files Access. Enable it once in Settings, or use Choose Folder (SAF).",
                            color = c.muted,
                            fontSize = 12.sp,
                            lineHeight = 17.sp
                        )
                        Spacer(Modifier.height(10.dp))
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            Button(
                                onClick = onRequestAllFilesAccess,
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = c.primary,
                                    contentColor = Color(0xFF06120A)
                                ),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Text("Grant All Files Access", fontSize = 12.sp, fontWeight = FontWeight.Bold)
                            }
                            OutlinedButton(
                                onClick = onChooseSafFolder,
                                border = BorderStroke(1.dp, c.border),
                                shape = RoundedCornerShape(10.dp)
                            ) {
                                Text("Choose Folder", color = c.fg, fontSize = 12.sp)
                            }
                        }
                    }
                }
            }

            if (spikes.isNotEmpty()) {
                item {
                    val topSpike = spikes.first()
                    BentoCard(modifier = Modifier.fillMaxWidth()) {
                        FlowRow(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            StatusPill(
                                text = "Bloat Spike Alert",
                                bg = c.destructive.copy(alpha = 0.15f),
                                fg = c.destructive
                            )
                            Text(
                                "View Growth & Alerts →",
                                color = c.primary,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                                modifier = Modifier.clickable(onClick = onOpenGrowth)
                            )
                        }
                        Spacer(Modifier.height(6.dp))
                        Text(
                            "${topSpike.folderName} grew by +${fmtBytes(topSpike.deltaBytes)} (now ${fmtBytes(topSpike.currentBytes)}).",
                            color = c.fg,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Medium
                        )
                    }
                }
            }

            // Storage Capacity Hero Card (inverted white card in dark mode matching Windows overview)
            item {
                val heroInverted = !c.isLight
                val heroFg = if (heroInverted) Color(0xFF0F171A) else c.fg
                val heroMuted = if (heroInverted) Color(0xFF526068) else c.muted
                val heroTrack = if (heroInverted) Color(0xFFE2E8E5) else c.elevated

                BentoCard(modifier = Modifier.fillMaxWidth(), inverted = heroInverted) {
                    if (volumes.size > 1) {
                        FlowRow(
                            modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            volumes.forEach { vol ->
                                PillChip(
                                    text = "${vol.label} (${fmtGb(vol.freeBytes)} free)",
                                    selected = vol.id == selectedVolumeId,
                                    onClick = { if (!busy) onSelectVolume(vol) }
                                )
                            }
                        }
                    }
                    FlowRow(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalArrangement = Arrangement.spacedBy(4.dp)
                    ) {
                        Text("Storage Capacity", color = heroMuted, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                        StatusPill(
                            text = telemetry.rootPath,
                            bg = if (heroInverted) Color(0xFFEDF2F0) else c.elevated,
                            fg = heroMuted
                        )
                    }
                    Spacer(Modifier.height(6.dp))
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.Center
                    ) {
                        Text(
                            fmtGb(telemetry.usedBytes),
                            color = heroFg,
                            fontSize = 26.sp,
                            fontWeight = FontWeight.ExtraBold
                        )
                        Text(
                            "${(usedPct * 100f).roundToInt()}% USED",
                            color = heroMuted,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(top = 10.dp)
                        )
                    }
                    Text(
                        "${fmtGb(telemetry.freeBytes)} free of ${fmtGb(telemetry.totalBytes)}",
                        color = heroMuted,
                        fontSize = 12.sp
                    )
                    Spacer(Modifier.height(10.dp))
                    ShareBar(fraction = usedPct, color = c.primary, trackColor = heroTrack, height = 8.dp)
                    Spacer(Modifier.height(12.dp))

                    if (busy) {
                        val pctInt = (scanProgress.percent * 100f).roundToInt().coerceIn(0, 100)
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(
                                "$pctInt% · ${scanProgress.filesPerSec} files/s",
                                color = heroFg,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Bold
                            )
                            Text(
                                buildString {
                                    append(fmtBytes(scanProgress.measuredBytes))
                                    if (scanProgress.targetBytes > 0L) append(" / ${fmtBytes(scanProgress.targetBytes)}")
                                    scanProgress.etaSeconds?.let { append(" · ETA ~${it}s") }
                                },
                                color = heroMuted,
                                fontSize = 11.sp
                            )
                        }
                        Spacer(Modifier.height(6.dp))
                        LinearProgressIndicator(
                            progress = { scanProgress.percent.coerceIn(0f, 1f) },
                            modifier = Modifier.fillMaxWidth().height(7.dp).clip(RoundedCornerShape(4.dp)),
                            color = c.primary,
                            trackColor = heroTrack
                        )
                        Spacer(Modifier.height(6.dp))
                        Text(
                            "${scanProgress.items} items · ${scanProgress.currentName}",
                            color = heroMuted,
                            fontSize = 11.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        Spacer(Modifier.height(8.dp))
                        OutlinedButton(
                            onClick = onCancelScan,
                            border = BorderStroke(1.dp, c.destructive),
                            shape = RoundedCornerShape(999.dp)
                        ) {
                            Text("Cancel Scan", color = c.destructive, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                        }
                    } else {
                        FlowRow(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            OutlinedButton(
                                onClick = onChooseSafFolder,
                                border = BorderStroke(1.dp, if (heroInverted) Color(0xFFCFD8D3) else c.border),
                                shape = RoundedCornerShape(999.dp)
                            ) {
                                Text("Browse Folder", color = heroFg, fontSize = 12.sp, maxLines = 1)
                            }
                            Button(
                                onClick = {
                                    if (hasAllFilesAccess) onScanFullStorage() else onRequestAllFilesAccess()
                                },
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = c.primary,
                                    contentColor = Color(0xFF06120A)
                                ),
                                shape = RoundedCornerShape(999.dp)
                            ) {
                                Text(
                                    if (hasAllFilesAccess) "Scan Full Storage" else "Enable Full Scan",
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Bold,
                                    maxLines = 1
                                )
                            }
                        }
                        if (scanStatus.isNotBlank()) {
                            Spacer(Modifier.height(6.dp))
                            Text(scanStatus, color = heroMuted, fontSize = 11.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }

            item {
                OverviewFileTypes(scan)
            }

            // Responsive Telemetry Cards (2 columns >= 390dp, stacked vertically < 390dp)
            item {
                val ramCard: @Composable (Modifier) -> Unit = { mod ->
                    BentoCard(modifier = mod) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text("RAM Memory", color = c.muted, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
                                Spacer(Modifier.height(4.dp))
                                Text(fmtGb(telemetry.ramUsedBytes), color = c.fg, fontSize = 17.sp, fontWeight = FontWeight.Bold)
                                Text("of ${fmtGb(telemetry.ramTotalBytes)}", color = c.dim, fontSize = 11.sp)
                                Text("${fmtGb(telemetry.ramAvailBytes)} available", color = c.primary, fontSize = 11.sp)
                            }
                            Spacer(Modifier.width(8.dp))
                            DonutGauge(
                                fraction = ramPct,
                                centerText = "${(ramPct * 100f).roundToInt()}%",
                                color = ramColor,
                                size = 56.dp,
                                strokeWidth = 6.dp
                            )
                        }
                    }
                }
                val thermalCard: @Composable (Modifier) -> Unit = { mod ->
                    BentoCard(modifier = mod) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text("Device & Thermal", color = c.muted, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
                                Spacer(Modifier.height(4.dp))
                                Text(
                                    "${String.format(Locale.US, "%.1f", telemetry.tempCelsius)}°C",
                                    color = c.fg,
                                    fontSize = 17.sp,
                                    fontWeight = FontWeight.Bold
                                )
                                Text("${telemetry.cpuCores} CPU cores", color = c.dim, fontSize = 11.sp)
                                Text("Android ${telemetry.androidVersion}", color = c.muted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            Spacer(Modifier.width(8.dp))
                            DonutGauge(
                                fraction = telemetry.batteryPercent / 100f,
                                centerText = "${telemetry.batteryPercent}%",
                                color = thermalColor,
                                size = 56.dp,
                                strokeWidth = 6.dp
                            )
                        }
                    }
                }
                if (compact) {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        ramCard(Modifier.fillMaxWidth())
                        thermalCard(Modifier.fillMaxWidth())
                    }
                } else {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        ramCard(Modifier.weight(1f))
                        thermalCard(Modifier.weight(1f))
                    }
                }
            }

            // Usage Growth Card
            item {
                BentoCard(modifier = Modifier.fillMaxWidth()) {
                    FlowRow(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        Column {
                            Text("Usage Growth", color = c.fg, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                            val deltaText = when {
                                growthPoints.isEmpty() -> "No saved scans in this period"
                                growthPoints.size < 2 -> "One saved scan · no comparison yet"
                                growthDelta >= 0L -> "+${fmtBytes(growthDelta)} between saved scans"
                                else -> "-${fmtBytes(-growthDelta)} less used between saved scans"
                            }
                            Text(
                                deltaText,
                                color = if (growthDelta > 0L) c.warn else c.primary,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            GrowthRange.entries.forEach { range ->
                                PillChip(
                                    text = range.label,
                                    selected = growthRange == range,
                                    onClick = { growthRange = range }
                                )
                            }
                        }
                    }
                    Spacer(Modifier.height(10.dp))
                    GrowthAreaChart(points = growthPoints, lineColor = c.primary)
                }
            }

            // Reclaimable Space Card
            item {
                BentoCard(modifier = Modifier.fillMaxWidth()) {
                    FlowRow(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Column {
                            Text("Reclaimable Cache & Junk", color = c.muted, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                            Spacer(Modifier.height(2.dp))
                            Text(
                                if (scan == null) "Run scan to detect safe caches" else fmtBytes(reclaimableBytes),
                                color = if (scan == null) c.dim else c.primary,
                                fontSize = 19.sp,
                                fontWeight = FontWeight.Bold
                            )
                        }
                        Button(
                            onClick = onOpenCleanup,
                            enabled = cleanupCategories.isNotEmpty(),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = c.primarySubtle,
                                contentColor = c.primary,
                                disabledContainerColor = c.elevated,
                                disabledContentColor = c.dim
                            ),
                            shape = RoundedCornerShape(999.dp)
                        ) {
                            Text("Open Cleanup", fontSize = 12.sp, fontWeight = FontWeight.Bold)
                        }
                    }
                    if (cleanupCategories.isNotEmpty()) {
                        Spacer(Modifier.height(8.dp))
                        Text(
                            "${fmtBytes(reclaimableSafeBytes)} safe caches across ${cleanupCategories.size} categories (.thumbnails, APKs, temp, empty dirs).",
                            color = c.muted,
                            fontSize = 11.sp
                        )
                    }
                }
            }

            // Top Folders Card
            item {
                BentoCard(modifier = Modifier.fillMaxWidth()) {
                    FlowRow(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        Text("Top Folders", color = c.fg, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(if (focusBarEnabled) c.primarySubtle else c.elevated)
                                .clickable(onClick = onToggleFocusBar)
                                .padding(horizontal = 10.dp, vertical = 4.dp)
                        ) {
                            Text(
                                if (focusBarEnabled) "Focus Bar: On" else "Focus Bar: Off",
                                color = if (focusBarEnabled) c.primary else c.muted,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                        }
                    }
                    Spacer(Modifier.height(10.dp))

                    if (topFolders.isEmpty()) {
                        Text(
                            "No scan data yet. Tap 'Scan Full Storage' to map all Android folders.",
                            color = c.dim,
                            fontSize = 12.sp
                        )
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            val review = LocalFileReview.current
                            topFolders.forEachIndexed { idx, (entryIndex, entry) ->
                                val frac = (entry.total.toFloat() / maxTopBytes.toFloat()).coerceIn(0f, 1f)
                                val rowBg = if (idx % 2 == 0) c.rowEven else c.rowOdd
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clip(RoundedCornerShape(10.dp))
                                        .background(rowBg)
                                        .clickable { if (entry.folder && !entry.isProtected) onDrillFolder(entryIndex) }
                                        .padding(horizontal = 10.dp, vertical = 8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                                ) {
                                    Column(modifier = Modifier.weight(1f)) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                                        ) {
                                            if (entry.isProtected) LockBadgeIcon(c.warn, size = 12.dp)
                                            Text(
                                                entry.name,
                                                color = c.fg,
                                                fontSize = 13.sp,
                                                fontWeight = FontWeight.SemiBold,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis
                                            )
                                        }
                                        Spacer(Modifier.height(4.dp))
                                        ShareBar(
                                            fraction = frac,
                                            color = if (entry.isProtected) c.warn else c.primary,
                                            height = 5.dp
                                        )
                                    }
                                    Column(horizontalAlignment = Alignment.End) {
                                        Text(
                                            if (entry.isProtected) "Protected" else fmtBytes(entry.total),
                                            color = if (entry.isProtected) c.warn else c.fg,
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.Bold
                                        )
                                        if (entry.folder && !entry.isProtected) {
                                            Text("Drill →", color = c.primary, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
                                        }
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
                }
            }
        }
    }
}
