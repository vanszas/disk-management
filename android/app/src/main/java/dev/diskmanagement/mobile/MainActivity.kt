package dev.diskmanagement.mobile

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.provider.DocumentsContract
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import kotlinx.coroutines.*

internal object Treemap {
    init { System.loadLibrary("disk_mobile_core") }
    @JvmStatic external fun layout(weights: LongArray): FloatArray?
}

class MainActivity : ComponentActivity() {
    private val settings by lazy { getSharedPreferences("storage", MODE_PRIVATE) }
    private val snapshotStore by lazy { StorageSnapshotStore(filesDir) }
    private val historyStore by lazy { ActionHistoryStore(filesDir) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (settings.getBoolean(StorageWatchdogWorker.KEY_WATCHDOG_ENABLED, false)) {
            StorageWatchdogWorker.scheduleDailyWatchdog(this, true)
        }
        setContent {
            var lightMode by remember { mutableStateOf(settings.getBoolean("light_mode", false)) }
            DiskManagementTheme(lightMode = lightMode) {
                DiskManagementApp(
                    lightMode = lightMode,
                    onToggleTheme = { next ->
                        lightMode = next
                        settings.edit().putBoolean("light_mode", next).apply()
                    }
                )
            }
        }
    }

    @Composable
    private fun DiskManagementApp(
        lightMode: Boolean,
        onToggleTheme: (Boolean) -> Unit
    ) {
        val installedVersion = remember { "v" + currentAppVersion(this).removePrefix("v") }
        val c = LocalDmColors.current
        val scope = rememberCoroutineScope()

        var photosRequested by remember { mutableStateOf(false) }
        var tab by remember { mutableStateOf(NavTab.OVERVIEW) }
        var moreSection by remember { mutableStateOf(MoreSection.HEAVY) }
        var hasAllFilesAccess by remember { mutableStateOf(StorageAccess.hasAllFilesAccess(this@MainActivity)) }
        var volumes by remember { mutableStateOf(listStorageVolumes(this@MainActivity)) }
        var selectedVolumeId by remember {
            mutableStateOf(volumes.firstOrNull()?.id ?: Environment.getExternalStorageDirectory().absolutePath)
        }
        fun activeRootDir(): java.io.File =
            volumes.find { it.id == selectedVolumeId }?.rootDir ?: Environment.getExternalStorageDirectory()

        var telemetry by remember { mutableStateOf(readDeviceTelemetry(this@MainActivity, activeRootDir())) }
        var focusBarEnabled by remember { mutableStateOf(settings.getBoolean("focus_bar", true)) }
        var watchdogEnabled by remember {
            mutableStateOf(settings.getBoolean(StorageWatchdogWorker.KEY_WATCHDOG_ENABLED, false))
        }
        var lanHost by remember { mutableStateOf(settings.getString("lan_host", "") ?: "") }
        var lanPin by remember { mutableStateOf(settings.getString("lan_pin", "") ?: "") }
        var pendingTrashEntry by remember { mutableStateOf<Entry?>(null) }
        var goalFreeGb by remember { mutableIntStateOf(settings.getInt("goal_free_gb", 20)) }

        var safRoot by remember { mutableStateOf(settings.getString("tree", null)?.let(Uri::parse)) }
        var activeSourceIsFull by remember { mutableStateOf(hasAllFilesAccess) }
        var scan by remember { mutableStateOf<Scan?>(null) }
        var cleanupCategories by remember { mutableStateOf<List<CleanupCategory>>(emptyList()) }
        var snapshots by remember { mutableStateOf(snapshotStore.loadAll()) }
        var spikes by remember { mutableStateOf(snapshotStore.detectBloatSpikes(snapshots)) }
        var history by remember { mutableStateOf(historyStore.loadAll()) }

        var folder by remember { mutableIntStateOf(0) }
        val backStack = remember { mutableStateListOf<Int>() }

        var busy by remember { mutableStateOf(false) }
        var scanJob by remember { mutableStateOf<Job?>(null) }
        var scanProgress by remember { mutableStateOf(ScanProgress()) }
        var scanStatus by remember { mutableStateOf("") }

        var duplicateGroups by remember { mutableStateOf<List<List<Entry>>?>(null) }
        var duplicateBusy by remember { mutableStateOf(false) }
        var duplicateJob by remember { mutableStateOf<Job?>(null) }
        var duplicateProgress by remember { mutableStateOf(DuplicateProgress()) }
        var duplicateStatus by remember { mutableStateOf("") }
        var dupMinSizeMb by remember { mutableLongStateOf(5L) }

        var similarGroups by remember { mutableStateOf<List<SimilarPhotoGroup>?>(null) }
        var similarBusy by remember { mutableStateOf(false) }
        var similarJob by remember { mutableStateOf<Job?>(null) }
        var similarProgress by remember { mutableStateOf(SimilarProgress()) }
        var similarStatus by remember { mutableStateOf("") }

        var installedApps by remember { mutableStateOf<List<InstalledAppInfo>>(emptyList()) }
        var appsLoading by remember { mutableStateOf(false) }

        var releaseInfo by remember { mutableStateOf<AndroidReleaseInfo?>(null) }
        var updateChecking by remember { mutableStateOf(false) }
        var updateDownloading by remember { mutableStateOf(false) }
        var updateJob by remember { mutableStateOf<Job?>(null) }
        var updateDownloaded by remember { mutableLongStateOf(0L) }
        var updateTotal by remember { mutableLongStateOf(0L) }
        var stagedApk by remember { mutableStateOf<java.io.File?>(null) }
        var canInstallApks by remember { mutableStateOf(canInstallPackages(this@MainActivity)) }
        var updateStatus by remember { mutableStateOf("") }
        var updateUrl by remember { mutableStateOf<String?>(null) }

        fun refreshDeviceState() {
            hasAllFilesAccess = StorageAccess.hasAllFilesAccess(this@MainActivity)
            canInstallApks = canInstallPackages(this@MainActivity)
            volumes = listStorageVolumes(this@MainActivity)
            if (volumes.none { it.id == selectedVolumeId } && volumes.isNotEmpty()) {
                selectedVolumeId = volumes.first().id
            }
            telemetry = readDeviceTelemetry(this@MainActivity, activeRootDir())
        }

        DisposableEffect(lifecycle) {
            val observer = LifecycleEventObserver { _, event ->
                if (event == Lifecycle.Event.ON_RESUME) {
                    refreshDeviceState()
                }
            }
            lifecycle.addObserver(observer)
            onDispose { lifecycle.removeObserver(observer) }
        }

        fun openAllFilesSettings() {
            val primary = StorageAccess.allFilesAccessIntent(packageName)
            runCatching { startActivity(primary) }.onFailure {
                runCatching { startActivity(StorageAccess.fallbackAllFilesIntent()) }
            }
        }

        fun startFullScan() {
            if (scanJob != null) return
            val rootDir = activeRootDir()
            val freshTelemetry = readDeviceTelemetry(this@MainActivity, rootDir)
            telemetry = freshTelemetry
            activeSourceIsFull = true
            busy = true
            scan = null
            cleanupCategories = emptyList()
            duplicateGroups = null
            similarGroups = null
            folder = 0
            backStack.clear()
            scanProgress = ScanProgress(percent = 0.02f, targetBytes = freshTelemetry.usedBytes, currentName = rootDir.name)
            scanStatus = "Scanning ${rootDir.absolutePath}..."

            scanJob = scope.launch {
                try {
                    val scanner = LocalStorageScanner(rootDir)
                    val result = withContext(Dispatchers.IO) {
                        scanner.scan(targetUsedBytes = freshTelemetry.usedBytes) { prog ->
                            scanProgress = prog
                        }
                    }
                    val cleanups = withContext(Dispatchers.Default) {
                        val base = scanner.scanCleanupTargets(result)
                        val corpses = findOrphanAppFolders(this@MainActivity, result)
                        if (corpses.isEmpty()) base else base + CleanupCategory(
                            id = "corpses",
                            title = "Uninstalled App Leftovers (CorpseFinder)",
                            description = "Android/media or OBB folders whose package is no longer installed. Review before removing.",
                            risk = CleanupRisk.REVIEW,
                            items = corpses
                        )
                    }
                    val latestTelemetry = readDeviceTelemetry(this@MainActivity, rootDir)
                    val nextSnaps = withContext(Dispatchers.IO) {
                        snapshotStore.recordToday(latestTelemetry, result)
                    }
                    telemetry = latestTelemetry
                    scan = result
                    cleanupCategories = cleanups
                    snapshots = nextSnaps
                    spikes = snapshotStore.detectBloatSpikes(nextSnaps)
                    scanStatus = buildString {
                        append("${fmtBytes(result.entries.first().total)} scanned · ${result.entries.size - 1} items")
                        if (result.partial) append(" · protected Android/data skipped")
                    }
                } catch (_: CancellationException) {
                    scanStatus = "Scan cancelled."
                } catch (err: Exception) {
                    scanStatus = err.message ?: "Failed to read storage."
                } finally {
                    busy = false
                    scanJob = null
                }
            }
        }

        fun startSafScan(uri: Uri) {
            if (scanJob != null) return
            activeSourceIsFull = false
            busy = true
            scan = null
            cleanupCategories = emptyList()
            duplicateGroups = null
            folder = 0
            backStack.clear()
            scanProgress = ScanProgress(percent = 0.05f, currentName = "SAF Folder")
            scanStatus = "Reading selected SAF folder..."

            scanJob = scope.launch {
                try {
                    val scanner = DocumentScanner(contentResolver, uri)
                    val result = withContext(Dispatchers.IO) {
                        scanner.scan { count ->
                            scanProgress = scanProgress.copy(
                                percent = ((count % 5000) / 5000f).coerceIn(0.05f, 0.95f),
                                items = count
                            )
                        }
                    }
                    scan = result
                    scanProgress = scanProgress.copy(percent = 1f, items = result.entries.size - 1, measuredBytes = result.entries.first().total)
                    scanStatus = buildString {
                        append("${fmtBytes(result.entries.first().total)} measured · ${result.entries.size - 1} items")
                        if (result.partial) append(" · partial")
                    }
                } catch (_: CancellationException) {
                    scanStatus = "Scan cancelled."
                } catch (_: Exception) {
                    scanStatus = "Cannot read this folder. Choose it again to grant access."
                } finally {
                    busy = false
                    scanJob = null
                }
            }
        }

        val safPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
            if (uri != null) {
                val previous = safRoot
                val saved = runCatching {
                    contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }.isSuccess
                if (saved) {
                    settings.edit().putString("tree", uri.toString()).apply()
                    if (previous != null && previous != uri) {
                        runCatching {
                            contentResolver.releasePersistableUriPermission(previous, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        }
                    }
                }
                safRoot = uri
                startSafScan(uri)
            }
        }

        fun navigateToFolder(nextFolder: Int) {
            if (nextFolder != folder) {
                backStack.add(folder)
                folder = nextFolder
            }
            tab = NavTab.USAGE
        }

        fun goBackFolder(): Boolean {
            if (backStack.isNotEmpty()) {
                folder = backStack.removeAt(backStack.lastIndex)
                return true
            }
            val parent = scan?.entries?.getOrNull(folder)?.parent ?: -1
            if (parent >= 0) {
                folder = parent
                return true
            }
            return false
        }

        var deleting by remember { mutableStateOf(false) }

        fun applyInMemoryDeletion(deletedIds: Set<String>) {
            if (deletedIds.isEmpty()) return
            val currentScan = scan ?: return
            val pruned = pruneDeletedFromScan(currentScan, deletedIds)

            var cur = folder.coerceIn(0, currentScan.entries.lastIndex)
            var nextFolder = pruned.indexMap[cur]
            while (nextFolder < 0 && cur > 0) {
                cur = currentScan.entries[cur].parent
                nextFolder = if (cur in pruned.indexMap.indices) pruned.indexMap[cur] else 0
            }
            folder = nextFolder.coerceAtLeast(0)

            val mappedStack = backStack.mapNotNull { oldIdx ->
                pruned.indexMap.getOrNull(oldIdx)?.takeIf { it >= 0 && it != folder }
            }.distinct()
            backStack.clear()
            backStack.addAll(mappedStack)

            scan = pruned.scan
            cleanupCategories = if (activeSourceIsFull) {
                LocalStorageScanner(activeRootDir()).scanCleanupTargets(pruned.scan)
            } else {
                cleanupCategories.mapNotNull { cat ->
                    val kept = cat.items.filterNot { it.id in deletedIds }
                    if (kept.isEmpty()) null else cat.copy(items = kept)
                }
            }
            duplicateGroups = duplicateGroups?.mapNotNull { grp ->
                val kept = grp.filterNot { it.id in deletedIds }
                if (kept.size >= 2) kept else null
            }
            similarGroups = similarGroups?.mapNotNull { grp ->
                val kept = grp.files.filterNot { it.id in deletedIds }
                if (kept.size >= 2) {
                    val sorted = kept.sortedByDescending { it.total }
                    SimilarPhotoGroup(sorted, sorted.drop(1).sumOf { it.total })
                } else null
            }
        }

        fun deleteEntryAndRefresh(entry: Entry): Boolean {
            if (deleting || busy || duplicateBusy || duplicateGroups.orEmpty().any { group -> group.any { it.id == entry.id } }) {
                scanStatus = "Review this file in Duplicates or wait for the current operation."
                return false
            }
            val scanner = LocalStorageScanner(activeRootDir())
            val ok = scanner.deleteEntry(entry, MobileTrash(this@MainActivity))
            if (ok) {
                history = historyStore.append("Moved ${entry.name} to Trash", 1, 0L)
                applyInMemoryDeletion(setOf(entry.id))
                refreshDeviceState()
                scanStatus = "Moved ${entry.name} to Trash"
            }
            return ok
        }

        fun batchDeleteItems(
            items: List<Entry>,
            actionLabel: String,
            permanent: Boolean = false,
            deleteDocuments: Boolean = false,
            showResult: Boolean = false
        ) {
            if (items.isEmpty() || deleting || busy || duplicateBusy) return
            val requested = items.distinctBy { it.id }
            val groups = duplicateGroups.orEmpty()
            val selectedIds = requested.map { it.id }.toSet()
            val documentTree = safRoot.takeIf { deleteDocuments }
            deleting = true
            scope.launch {
                val scanner = LocalStorageScanner(activeRootDir())
                val (deletedIds, freedBytes) = withContext(Dispatchers.IO) {
                    val trash = if (permanent) null else MobileTrash(this@MainActivity)
                    val removedIds = hashSetOf<String>()
                    var bytes = 0L
                    requested.forEach { item ->
                        val group = groups.find { group -> group.any { it.id == item.id } }
                        val canDelete = group == null || group.any { keeper ->
                            keeper.id !in selectedIds && scanner.stillMatches(item, keeper)
                        }
                        if (!canDelete || item.isProtected) return@forEach
                        val removed = if (item.path == null && documentTree != null) {
                            runCatching {
                                DocumentsContract.deleteDocument(contentResolver,
                                    DocumentsContract.buildDocumentUriUsingTree(documentTree, item.id))
                            }.getOrDefault(false)
                        } else {
                            scanner.deleteEntry(item, trash)
                        }
                        if (removed) {
                            removedIds += item.id
                            bytes += item.total
                        }
                    }
                    removedIds.toSet() to bytes
                }
                if (deletedIds.isNotEmpty()) {
                    history = historyStore.append(if (permanent) actionLabel else "Moved to Trash", deletedIds.size, if (permanent) freedBytes else 0L)
                    applyInMemoryDeletion(deletedIds)
                }
                deleting = false
                refreshDeviceState()
                val action = if (permanent) "Removed" else "Moved to Trash:"
                val removalStatus = "$action ${deletedIds.size} items (${fmtBytes(freedBytes)}). Skipped ${requested.size - deletedIds.size}."
                scanStatus = removalStatus
                duplicateStatus = removalStatus
                if (showResult) Toast.makeText(this@MainActivity, removalStatus, Toast.LENGTH_LONG).show()
            }
        }

        fun runDuplicatesCheck() {
            val currentScan = scan ?: return
            if (duplicateBusy || deleting || busy) return
            duplicateBusy = true
            duplicateProgress = DuplicateProgress(0.02f, 0, 1, "Starting...")
            duplicateStatus = "Computing SHA-256 checksums..."
            duplicateJob = scope.launch {
                try {
                    val (groups, skipped) = withContext(Dispatchers.IO) {
                        val hasPaths = currentScan.entries.any { it.path != null }
                        if (hasPaths) {
                            LocalStorageScanner(activeRootDir())
                                .duplicates(currentScan, minSizeBytes = dupMinSizeMb * 1024L * 1024L) { prog ->
                                    duplicateProgress = prog
                                }
                        } else if (safRoot != null) {
                            DocumentScanner(contentResolver, safRoot!!).duplicates(currentScan) { count ->
                                duplicateProgress = duplicateProgress.copy(checked = count, currentName = "$count files")
                            }
                        } else {
                            emptyList<List<Entry>>() to 0
                        }
                    }
                    duplicateGroups = groups
                    duplicateStatus = "${groups.size} duplicate groups · $skipped skipped"
                } catch (_: CancellationException) {
                    duplicateStatus = "Duplicate check cancelled."
                } catch (_: Exception) {
                    duplicateStatus = "Failed to scan duplicates."
                } finally {
                    duplicateBusy = false
                    duplicateJob = null
                }
            }
        }

        fun runSimilarPhotosCheck() {
            val currentScan = scan ?: return
            if (similarBusy || deleting || busy) return
            similarBusy = true
            similarProgress = SimilarProgress(0.02f, 0, 1, "Collecting images...")
            similarStatus = "Computing perceptual dHash..."
            similarJob = scope.launch {
                try {
                    val groups = withContext(Dispatchers.IO) {
                        scanSimilarPhotos(currentScan, maxHamming = 6) { prog ->
                            similarProgress = prog
                        }
                    }
                    similarGroups = groups
                    similarStatus = "${groups.size} similar photo clusters found"
                } catch (_: CancellationException) {
                    similarStatus = "Similar photo scan cancelled."
                } catch (_: Exception) {
                    similarStatus = "Failed to scan similar photos."
                } finally {
                    similarBusy = false
                    similarJob = null
                }
            }
        }

        fun loadApps() {
            if (appsLoading) return
            appsLoading = true
            scope.launch {
                val list = withContext(Dispatchers.IO) { loadInstalledApps(this@MainActivity) }
                installedApps = list
                appsLoading = false
            }
        }

        fun installStagedApk() {
            val apk = stagedApk ?: return
            if (!canInstallPackages(this@MainActivity)) {
                canInstallApks = false
                openInstallUnknownAppsSettings(this@MainActivity)
                updateStatus = "Allow 'Install unknown apps' in Settings, then return and tap Install APK."
                return
            }
            canInstallApks = true
            launchApkInstaller(this@MainActivity, apk).onFailure { err ->
                updateStatus = err.message ?: "Could not launch Android package installer."
            }
        }

        fun startApkDownload() {
            val info = releaseInfo ?: return
            if (updateDownloading) return
            updateDownloading = true
            stagedApk = null
            updateDownloaded = 0L
            updateTotal = info.apkSize
            updateStatus = "Downloading ${info.tag} APK..."
            updateJob = scope.launch {
                val res = withContext(Dispatchers.IO) {
                    downloadAndVerifyApk(this@MainActivity, info) { dl, tot ->
                        updateDownloaded = dl
                        if (tot > 0L) updateTotal = tot
                    }
                }
                updateDownloading = false
                updateJob = null
                res.onSuccess { file ->
                    stagedApk = file
                    canInstallApks = canInstallPackages(this@MainActivity)
                    updateStatus = "Verified APK (${fmtBytes(file.length())}) ready to install."
                    if (canInstallApks) {
                        installStagedApk()
                    }
                }.onFailure { err ->
                    if (err !is CancellationException) {
                        updateStatus = err.message ?: "APK download failed."
                    } else {
                        updateStatus = "Update download cancelled."
                    }
                }
            }
        }

        fun checkUpdates(silent: Boolean = false) {
            if (updateChecking || updateDownloading) return
            updateChecking = true
            if (!silent) {
                updateStatus = "Checking GitHub releases..."
            }
            val currentVer = currentAppVersion(this@MainActivity)
            scope.launch {
                val res = withContext(Dispatchers.IO) { fetchLatestAndroidRelease(currentVer) }
                updateChecking = false
                res.onSuccess { info ->
                    releaseInfo = info
                    updateUrl = info.htmlUrl
                    updateStatus = when {
                        info.isNewer && info.apkUrl != null ->
                            "New ${info.tag} available (${fmtBytes(info.apkSize)}). Tap Download & Install."
                        info.isNewer ->
                            "New ${info.tag} available (no APK attached yet; tap to view GitHub ↗)."
                        else ->
                            "Installed v$currentVer · Latest public release ${info.tag}."
                    }
                }.onFailure { err ->
                    if (!silent) {
                        updateStatus = err.message ?: "Unable to reach GitHub releases."
                    }
                }
            }
        }

        LaunchedEffect(Unit) {
            checkUpdates(silent = true)
        }

        val notifPermissionLauncher = rememberLauncherForActivityResult(
            ActivityResultContracts.RequestPermission()
        ) { _ ->
            StorageWatchdogWorker.scheduleDailyWatchdog(this@MainActivity, watchdogEnabled)
        }

        val trashLauncher = rememberLauncherForActivityResult(
            ActivityResultContracts.StartIntentSenderForResult()
        ) { res ->
            val trashed = pendingTrashEntry
            pendingTrashEntry = null
            if (res.resultCode == Activity.RESULT_OK && trashed != null) {
                history = historyStore.append("Moved ${trashed.name} to System Trash", 1, 0L)
                applyInMemoryDeletion(setOf(trashed.id))
                refreshDeviceState()
                scanStatus = "Moved ${trashed.name} to 30-day Trash."
            }
        }

        fun trashMediaEntry(entry: Entry): Boolean {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return false
            val path = entry.path ?: return false
            val uri = resolveMediaStoreUri(this@MainActivity, java.io.File(path)) ?: return false
            return runCatching {
                pendingTrashEntry = entry
                val sender = MediaStore.createTrashRequest(contentResolver, listOf(uri), true).intentSender
                trashLauncher.launch(IntentSenderRequest.Builder(sender).build())
                true
            }.getOrElse {
                pendingTrashEntry = null
                false
            }
        }

        fun shredEntryNow(entry: Entry): Boolean {
            if (deleting || busy || duplicateBusy || entry.isProtected) return false
            val p = entry.path ?: return false
            val f = java.io.File(p)
            if (LocalStorageScanner(activeRootDir()).isProtectedPath(f)) return false
            val ok = shredFileSecure(f)
            if (ok) {
                history = historyStore.append("Shredded ${entry.name}", 1, entry.total)
                applyInMemoryDeletion(setOf(entry.id))
                refreshDeviceState()
                scanStatus = "Securely shredded ${entry.name} (${fmtBytes(entry.total)})."
            }
            return ok
        }

        var review by remember { mutableStateOf<Entry?>(null) }

        BackHandler(enabled = review != null || (tab == NavTab.USAGE && (backStack.isNotEmpty() || folder > 0)) || tab != NavTab.OVERVIEW) {
            if (review != null) {
                review = null
                return@BackHandler
            }
            if (tab == NavTab.USAGE && goBackFolder()) return@BackHandler
            tab = NavTab.OVERVIEW
        }

        CompositionLocalProvider(LocalPreviewTree provides safRoot, LocalFileReview provides { review = it }) {
        Box(modifier = Modifier.fillMaxSize()) {
        Scaffold(
            modifier = Modifier
                .fillMaxSize()
                .background(c.bg)
                .blur(if (review != null) 14.dp else 0.dp),
            containerColor = c.bg,
            topBar = {
                Surface(color = c.surface, shadowElevation = 0.dp) {
                    Column {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .statusBarsPadding()
                                .padding(horizontal = 14.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Row(
                                modifier = Modifier.weight(1f),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp)
                            ) {
                                DmLogo(30.dp)
                                Column(modifier = Modifier.weight(1f)) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                                    ) {
                                        Text(
                                            if (tab == NavTab.OVERVIEW) "DiskManagement" else tab.label,
                                            modifier = Modifier.weight(1f, fill = false),
                                            color = c.fg,
                                            fontSize = 15.sp,
                                            fontWeight = FontWeight.Bold,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis
                                        )
                                        StatusPill(installedVersion, c.primarySubtle, c.primary)
                                    }
                                    Text(
                                        telemetry.deviceModel,
                                        color = c.dim,
                                        fontSize = 11.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                            }
                            Spacer(Modifier.width(8.dp))
                            Box(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(999.dp))
                                    .background(c.elevated)
                                    .clickable { onToggleTheme(!lightMode) }
                                    .padding(horizontal = 10.dp, vertical = 6.dp)
                            ) {
                                Text(
                                    if (lightMode) "Light" else "Dark",
                                    color = c.fg,
                                    fontSize = 11.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1
                                )
                            }
                        }
                        HorizontalDivider(color = c.border, thickness = 1.dp)
                    }
                }
            },
            bottomBar = {
                Surface(color = c.surface) {
                    Column {
                        HorizontalDivider(color = c.border, thickness = 1.dp)
                        NavigationBar(
                            containerColor = c.surface,
                            tonalElevation = 0.dp
                        ) {
                            NavTab.entries.forEach { item ->
                                val selected = tab == item
                                val tint = if (selected) c.primary else c.muted
                                NavigationBarItem(
                                    selected = selected,
                                    onClick = { tab = item },
                                    icon = { NavTabIcon(item, tint, size = 22.dp) },
                                    label = {
                                        Text(
                                            item.label,
                                            color = tint,
                                            fontSize = 11.sp,
                                            fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis
                                        )
                                    },
                                    colors = NavigationBarItemDefaults.colors(
                                        indicatorColor = c.primarySubtle,
                                        selectedIconColor = c.primary,
                                        selectedTextColor = c.primary,
                                        unselectedIconColor = c.muted,
                                        unselectedTextColor = c.muted
                                    )
                                )
                            }
                        }
                    }
                }
            }
        ) { innerPadding ->
            Box(modifier = Modifier.fillMaxSize().padding(innerPadding).background(c.bg)) {
                when (tab) {
                    NavTab.OVERVIEW -> OverviewScreen(
                        onRefreshHardware = { telemetry = readDeviceTelemetry(this@MainActivity, activeRootDir()) },
                        telemetry = telemetry,
                        volumes = volumes,
                        selectedVolumeId = selectedVolumeId,
                        hasAllFilesAccess = hasAllFilesAccess,
                        scan = scan,
                        cleanupCategories = cleanupCategories,
                        snapshots = snapshots,
                        spikes = spikes,
                        busy = busy,
                        scanProgress = scanProgress,
                        scanStatus = scanStatus,
                        focusBarEnabled = focusBarEnabled,
                        onSelectVolume = { vol ->
                            selectedVolumeId = vol.id
                            telemetry = readDeviceTelemetry(this@MainActivity, vol.rootDir)
                            scan = null
                            cleanupCategories = emptyList()
                            duplicateGroups = null
                            similarGroups = null
                            scanStatus = "Selected ${vol.label} (${vol.rootDir.absolutePath})"
                        },
                        onRequestAllFilesAccess = ::openAllFilesSettings,
                        onChooseSafFolder = { safPicker.launch(safRoot) },
                        onScanFullStorage = ::startFullScan,
                        onCancelScan = { scanJob?.cancel() },
                        onToggleFocusBar = {
                            val next = !focusBarEnabled
                            focusBarEnabled = next
                            settings.edit().putBoolean("focus_bar", next).apply()
                        },
                        onOpenCleanup = { tab = NavTab.CLEANUP },
                        onPhotos = { photosRequested = true; navigateToFolder(0) },
                        onOpenDuplicates = { tab = NavTab.DUPLICATES },
                        onOpenGrowth = {
                            moreSection = MoreSection.GROWTH
                            tab = NavTab.MORE
                        },
                        onDrillFolder = ::navigateToFolder,
                        reviewOpen = review != null,
                        releaseInfo = releaseInfo,
                        updateDownloading = updateDownloading,
                        updateDownloaded = updateDownloaded,
                        updateTotal = updateTotal,
                        stagedApk = stagedApk,
                        canInstallApks = canInstallApks,
                        updateMessage = updateStatus,
                        onDownloadUpdate = ::startApkDownload,
                        onCancelUpdateDownload = { updateJob?.cancel() },
                        onInstallUpdate = ::installStagedApk
                    )

                    NavTab.USAGE -> UsageScreen(
                        startPhotos = photosRequested, onPhotosStarted = { photosRequested = false },
                        lanHost = lanHost, lanPin = lanPin,
                        scan = scan,
                        currentFolder = folder,
                        focusBarEnabled = focusBarEnabled,
                        onNavigateFolder = ::navigateToFolder,
                        onBackStep = { goBackFolder() },
                        canGoBack = backStack.isNotEmpty() || folder > 0,
                        onToggleFocusBar = {
                            val next = !focusBarEnabled
                            focusBarEnabled = next
                            settings.edit().putBoolean("focus_bar", next).apply()
                        },
                        onDeleteEntry = ::deleteEntryAndRefresh,
                        onBatchTrash = { entries, documentMode ->
                            batchDeleteItems(entries, if (documentMode) "Deleted documents" else "Moved to Trash",
                                permanent = documentMode, deleteDocuments = documentMode, showResult = true)
                        },
                        deleting = deleting || busy || duplicateBusy,
                        reviewOpen = review != null,
                        onNeedScan = { tab = NavTab.OVERVIEW }
                    )

                    NavTab.CLEANUP -> CleanupScreen(
                        scan = scan,
                        categories = cleanupCategories,
                        onCleanSelected = { items, permanent -> batchDeleteItems(items, "Cleanup cache", permanent = permanent, showResult = true) },
                        onNeedScan = { tab = NavTab.OVERVIEW }
                    )

                    NavTab.DUPLICATES -> DuplicatesScreen(
                        scan = scan,
                        duplicateGroups = duplicateGroups,
                        duplicateBusy = duplicateBusy,
                        duplicateProgress = duplicateProgress,
                        duplicateStatus = duplicateStatus,
                        minSizeMb = dupMinSizeMb,
                        similarGroups = similarGroups,
                        similarBusy = similarBusy,
                        similarProgress = similarProgress,
                        similarStatus = similarStatus,
                        onChangeMinSizeMb = { dupMinSizeMb = it },
                        onRunDuplicates = ::runDuplicatesCheck,
                        onCancelDuplicates = { duplicateJob?.cancel() },
                        onRunSimilarPhotos = ::runSimilarPhotosCheck,
                        onCancelSimilarPhotos = { similarJob?.cancel() },
                        onBatchDelete = { items, label -> batchDeleteItems(items, label) },
                        onNeedScan = { tab = NavTab.OVERVIEW }
                    )

                    NavTab.MORE -> MoreScreen(
                        section = moreSection,
                        onSelectSection = { moreSection = it },
                        scan = scan,
                        telemetry = telemetry,
                        snapshots = snapshots,
                        spikes = spikes,
                        history = history,
                        installedApps = installedApps,
                        appsLoading = appsLoading,
                        goalFreeGb = goalFreeGb,
                        hasAllFilesAccess = hasAllFilesAccess,
                        lightMode = lightMode,
                        focusBarEnabled = focusBarEnabled,
                        updateStatus = updateStatus,
                        updateUrl = updateUrl,
                        duplicateGroups = duplicateGroups,
                        releaseInfo = releaseInfo,
                        updateChecking = updateChecking,
                        updateDownloading = updateDownloading,
                        updateDownloaded = updateDownloaded,
                        updateTotal = updateTotal,
                        stagedApk = stagedApk,
                        canInstallApks = canInstallApks,
                        watchdogEnabled = watchdogEnabled,
                        lanHost = lanHost,
                        lanPin = lanPin,
                        onChangeGoalGb = { gb ->
                            goalFreeGb = gb
                            settings.edit().putInt("goal_free_gb", gb).apply()
                        },
                        onLoadApps = ::loadApps,
                        onBatchDelete = { items, label -> batchDeleteItems(items, label) },
                        onOpenCleanup = { tab = NavTab.CLEANUP },
                        onOpenDuplicates = { tab = NavTab.DUPLICATES },
                        onRequestAllFilesAccess = ::openAllFilesSettings,
                        onToggleTheme = onToggleTheme,
                        onToggleFocusBar = { enabled ->
                            focusBarEnabled = enabled
                            settings.edit().putBoolean("focus_bar", enabled).apply()
                        },
                        onToggleWatchdog = { enabled ->
                            watchdogEnabled = enabled
                            settings.edit().putBoolean(StorageWatchdogWorker.KEY_WATCHDOG_ENABLED, enabled).apply()
                            StorageWatchdogWorker.scheduleDailyWatchdog(this@MainActivity, enabled)
                            if (enabled && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                                ContextCompat.checkSelfPermission(this@MainActivity, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                            ) {
                                notifPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                            }
                        },
                        onRunWatchdogNow = {
                            StorageWatchdogWorker.runWatchdogCheckNow(this@MainActivity)
                            scanStatus = "Triggered background watchdog check & widget refresh."
                        },
                        onSaveLanPairing = { nextHost, nextPin ->
                            lanHost = nextHost
                            lanPin = nextPin
                            settings.edit().putString("lan_host", nextHost).putString("lan_pin", nextPin).apply()
                        },
                        onCheckUpdates = { checkUpdates(silent = false) },
                        onDownloadUpdate = ::startApkDownload,
                        onCancelUpdateDownload = { updateJob?.cancel() },
                        onInstallUpdate = ::installStagedApk
                    )
                }
            }
        }
        review?.let { entry ->
            val entryIndex = remember(scan, entry) {
                scan?.entries?.indexOfFirst { it.id == entry.id }?.takeIf { it >= 0 }
            }
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = if (lightMode) 0.45f else 0.68f))
                    .pointerInput(Unit) {
                        detectTapGestures { review = null }
                    },
                contentAlignment = Alignment.Center
            ) {
                Box(
                    modifier = Modifier.pointerInput(Unit) {
                        detectTapGestures { /* Consume taps inside the Spotlight card */ }
                    },
                    contentAlignment = Alignment.Center
                ) {
                    MediaPreviewSpotlight(
                        entry = entry,
                        entryIndex = entryIndex,
                        scan = scan,
                        safTreeUri = safRoot,
                        onDismiss = { review = null },
                        onDrillFolder = { idx ->
                            navigateToFolder(idx)
                            tab = NavTab.USAGE
                        },
                        onDeleteEntry = { target ->
                            if (!busy && !duplicateBusy && !deleting) {
                                batchDeleteItems(listOf(target), "Deleted ${target.name}")
                            }
                        },
                        onTrashMedia = ::trashMediaEntry,
                        onShredEntry = ::shredEntryNow,
                        lanHost = lanHost,
                        lanPin = lanPin
                    )
                }
            }
        }
        }
        }
    }
}
