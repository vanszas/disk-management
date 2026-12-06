@file:OptIn(ExperimentalLayoutApi::class)

package dev.diskmanagement.mobile

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaPlayer
import android.net.Uri
import android.webkit.MimeTypeMap
import android.widget.VideoView
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.util.Locale

internal enum class MediaKind(val badge: String) {
    VIDEO("VIDEO"),
    AUDIO("AUDIO"),
    IMAGE("IMAGE"),
    TEXT("TEXT"),
    FOLDER("FOLDER"),
    OTHER("FILE")
}

internal fun classifyMediaKind(entry: Entry): MediaKind {
    if (entry.folder) return MediaKind.FOLDER
    val ext = entry.name.substringAfterLast('.', "").lowercase(Locale.US)
    return when (ext) {
        "mp4", "mkv", "mov", "avi", "webm", "3gp", "m4v", "ts" -> MediaKind.VIDEO
        "mp3", "wav", "flac", "ogg", "m4a", "aac", "opus", "wma" -> MediaKind.AUDIO
        "png", "jpg", "jpeg", "webp", "gif", "bmp", "heic", "dng" -> MediaKind.IMAGE
        "txt", "md", "json", "xml", "log", "csv", "ini", "yaml", "yml",
        "toml", "html", "css", "js", "ts", "kt", "java", "rs", "py", "sh", "cfg" -> MediaKind.TEXT
        else -> MediaKind.OTHER
    }
}

internal fun resolveEntryUri(context: Context, entry: Entry, safTreeUri: Uri?): Uri? {
    val rawPath = entry.path
    if (rawPath != null) {
        val file = File(rawPath)
        if (file.exists()) {
            val provided = runCatching {
                FileProvider.getUriForFile(context, "${context.packageName}.preview", file)
            }.getOrNull()
            return provided ?: Uri.fromFile(file)
        }
    }
    if (safTreeUri != null) {
        return runCatching { DocumentScanner(context.contentResolver, safTreeUri).uri(entry.id) }.getOrNull()
    }
    return null
}

internal fun openWithSystemApp(context: Context, entry: Entry, safTreeUri: Uri?): Boolean {
    val uri = resolveEntryUri(context, entry, safTreeUri) ?: return false
    val ext = entry.name.substringAfterLast('.', "").lowercase(Locale.US)
    val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
        ?: context.contentResolver.getType(uri)
        ?: "*/*"
    val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, mime)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    return runCatching {
        context.startActivity(Intent.createChooser(intent, "Open with"))
        true
    }.getOrDefault(false)
}

private fun fmtMediaClock(ms: Int): String {
    val totalSec = (ms / 1000).coerceAtLeast(0)
    val mins = totalSec / 60
    val secs = totalSec % 60
    return String.format(Locale.US, "%02d:%02d", mins, secs)
}

private suspend fun loadDownsampledBitmap(context: Context, entry: Entry, uri: Uri?): Bitmap? = withContext(Dispatchers.IO) {
    runCatching {
        val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        val rawPath = entry.path
        if (rawPath != null && File(rawPath).canRead()) {
            BitmapFactory.decodeFile(rawPath, opts)
        } else if (uri != null) {
            context.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, opts) }
        }
        val maxDim = maxOf(opts.outWidth, opts.outHeight).coerceAtLeast(1)
        var sample = 1
        while (maxDim / sample > 1080) sample *= 2
        val decodeOpts = BitmapFactory.Options().apply { inSampleSize = sample }
        if (rawPath != null && File(rawPath).canRead()) {
            BitmapFactory.decodeFile(rawPath, decodeOpts)
        } else if (uri != null) {
            context.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, decodeOpts) }
        } else null
    }.getOrNull()
}

private suspend fun loadTextSnippet(context: Context, entry: Entry, uri: Uri?): String? = withContext(Dispatchers.IO) {
    runCatching {
        val buf = ByteArray(8192)
        val count = if (entry.path != null && File(entry.path).canRead()) {
            File(entry.path).inputStream().use { it.read(buf) }
        } else if (uri != null) {
            context.contentResolver.openInputStream(uri)?.use { it.read(buf) } ?: -1
        } else -1
        if (count <= 0) "" else String(buf, 0, count, Charsets.UTF_8)
    }.getOrNull()
}

@Composable
internal fun MediaPreviewSpotlight(
    entry: Entry,
    entryIndex: Int?,
    scan: Scan?,
    safTreeUri: Uri?,
    onDismiss: () -> Unit,
    onDrillFolder: (Int) -> Unit,
    onDeleteEntry: (Entry) -> Unit
) {
    val c = LocalDmColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val kind = remember(entry) { classifyMediaKind(entry) }
    val mediaUri = remember(entry, safTreeUri) { resolveEntryUri(context, entry, safTreeUri) }
    var confirmDelete by remember(entry) { mutableStateOf(false) }
    var shrinkBusy by remember(entry) { mutableStateOf(false) }
    var statusNotice by remember(entry) { mutableStateOf<String?>(null) }

    BentoCard(
        modifier = Modifier
            .fillMaxWidth(0.94f)
            .widthIn(max = 520.dp)
            .heightIn(max = 640.dp)
            .border(1.5.dp, c.primary, RoundedCornerShape(14.dp)),
        contentPadding = PaddingValues(16.dp)
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            // Header
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                StatusPill(
                    text = kind.badge,
                    bg = if (kind == MediaKind.VIDEO || kind == MediaKind.AUDIO) c.primarySubtle else c.elevated,
                    fg = if (kind == MediaKind.VIDEO || kind == MediaKind.AUDIO) c.primary else c.info
                )
                Text(
                    entry.name,
                    color = c.fg,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                StatusPill(
                    text = "Close",
                    bg = c.elevated,
                    fg = c.fg,
                    border = c.border,
                    modifier = Modifier.clickable(onClick = onDismiss)
                )
            }

            // Metadata pills
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                StatusPill(
                    text = if (entry.isProtected) "Protected" else fmtBytes(entry.total),
                    bg = c.elevated,
                    fg = if (entry.isProtected) c.warn else c.fg
                )
                StatusPill(
                    text = "Modified: ${fmtDate(entry.modifiedMillis)}",
                    bg = c.elevated,
                    fg = c.muted
                )
                if (!entry.isProtected && entry.path != null) {
                    StatusPill(text = "Safe to inspect", bg = c.primarySubtle, fg = c.primary)
                }
            }

            // Path box
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(8.dp))
                    .background(c.elevated)
                    .padding(10.dp)
            ) {
                Text(
                    entry.path ?: entry.id,
                    color = c.dim,
                    fontSize = 11.sp,
                    fontFamily = FontFamily.Monospace
                )
            }

            // Media / Folder Preview Area
            when (kind) {
                MediaKind.VIDEO -> {
                    val fileUri = remember(entry) {
                        entry.path?.let { Uri.fromFile(File(it)) } ?: mediaUri
                    }
                    var videoViewRef by remember { mutableStateOf<VideoView?>(null) }
                    var playing by remember { mutableStateOf(false) }
                    var durationMs by remember { mutableIntStateOf(0) }
                    var positionMs by remember { mutableIntStateOf(0) }
                    var playError by remember { mutableStateOf<String?>(null) }

                    LaunchedEffect(playing, videoViewRef) {
                        while (playing && videoViewRef != null) {
                            runCatching {
                                val v = videoViewRef!!
                                if (v.duration > 0) durationMs = v.duration
                                positionMs = v.currentPosition.coerceAtLeast(0)
                                playing = v.isPlaying
                            }
                            delay(250L)
                        }
                    }

                    DisposableEffect(fileUri) {
                        onDispose {
                            runCatching { videoViewRef?.stopPlayback() }
                        }
                    }

                    if (fileUri == null || playError != null) {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(10.dp))
                                .background(c.elevated)
                                .padding(14.dp)
                        ) {
                            Text(
                                playError ?: "Cannot stream this video inline. Use 'Open with App' below.",
                                color = c.warn,
                                fontSize = 12.sp
                            )
                        }
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(210.dp)
                                    .clip(RoundedCornerShape(10.dp))
                                    .background(Color.Black),
                                contentAlignment = Alignment.Center
                            ) {
                                AndroidView(
                                    factory = { ctx ->
                                        VideoView(ctx).apply {
                                            setVideoURI(fileUri)
                                            setOnPreparedListener { mp ->
                                                durationMs = mp.duration.coerceAtLeast(0)
                                                mp.start()
                                                playing = true
                                            }
                                            setOnCompletionListener { playing = false }
                                            setOnErrorListener { _, _, _ ->
                                                playError = "Codec not supported inline. Tap 'Open with App' below."
                                                playing = false
                                                true
                                            }
                                            videoViewRef = this
                                        }
                                    },
                                    modifier = Modifier.fillMaxSize()
                                )
                            }
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp)
                            ) {
                                Button(
                                    onClick = {
                                        val vv = videoViewRef ?: return@Button
                                        if (vv.isPlaying) {
                                            vv.pause()
                                            playing = false
                                        } else {
                                            vv.start()
                                            playing = true
                                        }
                                    },
                                    colors = ButtonDefaults.buttonColors(
                                        containerColor = c.primary,
                                        contentColor = Color(0xFF06120A)
                                    ),
                                    shape = RoundedCornerShape(999.dp),
                                    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 4.dp)
                                ) {
                                    Text(if (playing) "Pause" else "▶ Play", fontSize = 12.sp, fontWeight = FontWeight.Bold)
                                }
                                if (durationMs > 0) {
                                    Slider(
                                        value = (positionMs.toFloat() / durationMs.toFloat()).coerceIn(0f, 1f),
                                        onValueChange = { frac ->
                                            val targetMs = (frac * durationMs).toInt()
                                            videoViewRef?.seekTo(targetMs)
                                            positionMs = targetMs
                                        },
                                        modifier = Modifier.weight(1f),
                                        colors = SliderDefaults.colors(
                                            thumbColor = c.primary,
                                            activeTrackColor = c.primary
                                        )
                                    )
                                    Text(
                                        "${fmtMediaClock(positionMs)} / ${fmtMediaClock(durationMs)}",
                                        color = c.muted,
                                        fontSize = 11.sp
                                    )
                                }
                            }
                        }
                    }
                }

                MediaKind.AUDIO -> {
                    val fileUri = remember(entry) {
                        entry.path?.let { Uri.fromFile(File(it)) } ?: mediaUri
                    }
                    var player by remember { mutableStateOf<MediaPlayer?>(null) }
                    var prepared by remember { mutableStateOf(false) }
                    var playing by remember { mutableStateOf(false) }
                    var durationMs by remember { mutableIntStateOf(0) }
                    var positionMs by remember { mutableIntStateOf(0) }
                    var audioErr by remember { mutableStateOf<String?>(null) }

                    DisposableEffect(fileUri) {
                        if (fileUri != null) {
                            val mp = MediaPlayer()
                            runCatching {
                                mp.setDataSource(context, fileUri)
                                mp.setOnPreparedListener { ready ->
                                    prepared = true
                                    durationMs = ready.duration.coerceAtLeast(0)
                                    ready.start()
                                    playing = true
                                }
                                mp.setOnCompletionListener { playing = false }
                                mp.setOnErrorListener { _, _, _ ->
                                    audioErr = "Unable to decode audio inline. Use 'Open with App'."
                                    playing = false
                                    true
                                }
                                mp.prepareAsync()
                                player = mp
                            }.onFailure {
                                audioErr = "Cannot open audio stream. Use 'Open with App'."
                                runCatching { mp.release() }
                            }
                        }
                        onDispose {
                            runCatching { player?.release() }
                            player = null
                        }
                    }

                    LaunchedEffect(playing, prepared) {
                        while (playing && prepared && player != null) {
                            runCatching {
                                val mp = player!!
                                positionMs = mp.currentPosition.coerceAtLeast(0)
                                playing = mp.isPlaying
                            }
                            delay(200L)
                        }
                    }

                    BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(12.dp)) {
                        if (audioErr != null) {
                            Text(audioErr!!, color = c.warn, fontSize = 12.sp)
                        } else {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp)
                            ) {
                                Button(
                                    onClick = {
                                        val mp = player ?: return@Button
                                        if (!prepared) return@Button
                                        if (mp.isPlaying) {
                                            mp.pause()
                                            playing = false
                                        } else {
                                            mp.start()
                                            playing = true
                                        }
                                    },
                                    enabled = prepared,
                                    colors = ButtonDefaults.buttonColors(
                                        containerColor = c.primary,
                                        contentColor = Color(0xFF06120A)
                                    ),
                                    shape = RoundedCornerShape(999.dp)
                                ) {
                                    Text(
                                        when {
                                            !prepared -> "Loading..."
                                            playing -> "Pause"
                                            else -> "▶ Play Audio"
                                        },
                                        fontSize = 12.sp,
                                        fontWeight = FontWeight.Bold
                                    )
                                }
                                if (durationMs > 0) {
                                    Slider(
                                        value = (positionMs.toFloat() / durationMs.toFloat()).coerceIn(0f, 1f),
                                        onValueChange = { frac ->
                                            val ms = (frac * durationMs).toInt()
                                            runCatching { player?.seekTo(ms) }
                                            positionMs = ms
                                        },
                                        modifier = Modifier.weight(1f),
                                        colors = SliderDefaults.colors(
                                            thumbColor = c.primary,
                                            activeTrackColor = c.primary
                                        )
                                    )
                                    Text(
                                        "${fmtMediaClock(positionMs)} / ${fmtMediaClock(durationMs)}",
                                        color = c.muted,
                                        fontSize = 11.sp
                                    )
                                }
                            }
                        }
                    }
                }

                MediaKind.IMAGE -> {
                    var bmp by remember(entry) { mutableStateOf<Bitmap?>(null) }
                    var loading by remember(entry) { mutableStateOf(true) }
                    LaunchedEffect(entry, mediaUri) {
                        loading = true
                        bmp = loadDownsampledBitmap(context, entry, mediaUri)
                        loading = false
                    }
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(220.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .background(c.elevated),
                        contentAlignment = Alignment.Center
                    ) {
                        when {
                            loading -> CircularProgressIndicator(color = c.primary)
                            bmp != null -> Image(
                                bitmap = bmp!!.asImageBitmap(),
                                contentDescription = entry.name,
                                contentScale = ContentScale.Fit,
                                modifier = Modifier.fillMaxSize().padding(4.dp)
                            )
                            else -> Text("Preview unavailable. Tap 'Open with App'.", color = c.muted, fontSize = 12.sp)
                        }
                    }
                }

                MediaKind.TEXT -> {
                    var textContent by remember(entry) { mutableStateOf<String?>(null) }
                    LaunchedEffect(entry, mediaUri) {
                        textContent = loadTextSnippet(context, entry, mediaUri)
                    }
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 80.dp, max = 200.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .background(c.elevated)
                            .verticalScroll(rememberScrollState())
                            .padding(10.dp)
                    ) {
                        Text(
                            textContent ?: "Loading preview...",
                            color = c.fg,
                            fontSize = 11.sp,
                            fontFamily = FontFamily.Monospace
                        )
                    }
                }

                MediaKind.FOLDER -> {
                    val childrenPreview = remember(scan, entryIndex) {
                        if (scan == null || entryIndex == null) emptyList()
                        else scan.entries.filter { it.parent == entryIndex }
                            .sortedByDescending { it.total }
                            .take(6)
                    }
                    BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(10.dp)) {
                        Text("Folder Contents", color = c.muted, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                        Spacer(Modifier.height(6.dp))
                        if (childrenPreview.isEmpty()) {
                            Text("Tap 'Drill into Folder' to explore.", color = c.dim, fontSize = 12.sp)
                        } else {
                            childrenPreview.forEach { child ->
                                Row(
                                    modifier = Modifier.fillMaxWidth().padding(vertical = 2.dp),
                                    horizontalArrangement = Arrangement.SpaceBetween
                                ) {
                                    Text(
                                        "${if (child.folder) "[DIR]" else "[FILE]"} ${child.name}",
                                        color = c.fg,
                                        fontSize = 11.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f)
                                    )
                                    Spacer(Modifier.width(8.dp))
                                    Text(
                                        if (child.isProtected) "Protected" else fmtBytes(child.total),
                                        color = c.muted,
                                        fontSize = 11.sp
                                    )
                                }
                            }
                        }
                    }
                }

                MediaKind.OTHER -> {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .background(c.elevated)
                            .padding(12.dp)
                    ) {
                        Text(
                            "Tap 'Open with App' to inspect this file with an installed Android viewer before deleting.",
                            color = c.muted,
                            fontSize = 12.sp
                        )
                    }
                }
            }

            if (statusNotice != null) {
                Text(statusNotice!!, color = c.warn, fontSize = 11.sp)
            }

            HorizontalDivider(color = c.border, thickness = 1.dp)

            FlowRow(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                if (entry.folder) {
                    if (!entry.isProtected && entryIndex != null) {
                        Button(
                            onClick = {
                                onDrillFolder(entryIndex)
                                onDismiss()
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = c.primary, contentColor = Color(0xFF06120A)),
                            shape = RoundedCornerShape(999.dp)
                        ) { Text("Drill into Folder", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
                    }
                } else {
                    OutlinedButton(
                        onClick = {
                            if (!openWithSystemApp(context, entry, safTreeUri)) {
                                statusNotice = "No Android app found to open this file type."
                            }
                        },
                        border = BorderStroke(1.dp, c.primary),
                        shape = RoundedCornerShape(999.dp)
                    ) { Text("Open with App", color = c.primary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold) }

                    if (kind == MediaKind.IMAGE && !entry.isProtected && entry.path != null) {
                        OutlinedButton(
                            onClick = {
                                if (!shrinkBusy) {
                                    shrinkBusy = true
                                    statusNotice = "Compressing image copy..."
                                    scope.launch {
                                        val res = withContext(Dispatchers.IO) { shrinkImageFile(File(entry.path)) }
                                        shrinkBusy = false
                                        statusNotice = if (res != null) {
                                            val saved = (res.originalBytes - res.newBytes).coerceAtLeast(0L)
                                            "Saved shrunk copy (${fmtBytes(res.originalBytes)} -> ${fmtBytes(res.newBytes)}, saved ${fmtBytes(saved)}): ${res.outputFile.name}"
                                        } else {
                                            "Could not compress this image."
                                        }
                                    }
                                }
                            },
                            enabled = !shrinkBusy,
                            border = BorderStroke(1.dp, c.border),
                            shape = RoundedCornerShape(999.dp)
                        ) { Text(if (shrinkBusy) "Shrinking..." else "Shrink Image", color = c.fg, fontSize = 12.sp) }
                    }
                }

                if (!entry.isProtected && entry.path != null) {
                    if (confirmDelete) {
                        Button(
                            onClick = {
                                onDeleteEntry(entry)
                                onDismiss()
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = c.destructive, contentColor = Color.White),
                            shape = RoundedCornerShape(999.dp)
                        ) { Text("Confirm Delete", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
                        OutlinedButton(
                            onClick = { confirmDelete = false },
                            border = BorderStroke(1.dp, c.border),
                            shape = RoundedCornerShape(999.dp)
                        ) { Text("Cancel", color = c.fg, fontSize = 12.sp) }
                    } else {
                        Button(
                            onClick = { confirmDelete = true },
                            colors = ButtonDefaults.buttonColors(containerColor = c.destructive.copy(alpha = 0.16f), contentColor = c.destructive),
                            shape = RoundedCornerShape(999.dp)
                        ) { Text("Delete", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
                    }
                }
            }
        }
    }
}
