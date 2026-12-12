package dev.diskmanagement.mobile

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.ThumbnailUtils
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.util.Size
import android.webkit.MimeTypeMap
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

internal class PreviewProvider : FileProvider()
internal val LocalPreviewTree = staticCompositionLocalOf<Uri?> { null }
internal val LocalFileReview = staticCompositionLocalOf<(Entry) -> Unit> { {} }

private fun Entry.mediaType() = MimeTypeMap.getSingleton()
    .getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())

internal fun Entry.previewFile(context: android.content.Context): File? {
    if (isProtected || folder) return null
    val file = path?.let(::File) ?: return null
    val root = Environment.getExternalStorageDirectory()
    val canonical = file.canonicalFile
    val trash = context.getExternalFilesDir("trash")?.canonicalFile
    if (trash != null && canonical == file.absoluteFile && canonical.name == "item" &&
        canonical.parentFile?.parentFile == trash && canonical.isFile) return canonical
    return canonical.takeIf {
        it.path == file.absolutePath && it.path.startsWith(root.canonicalPath + File.separator) &&
            it.isFile && !LocalStorageScanner(root).isProtectedPath(it)
    }
}

internal fun Entry.documentUri(tree: Uri?) =
    tree?.takeIf { path == null && !isProtected && !folder }
        ?.let { DocumentsContract.buildDocumentUriUsingTree(it, id) }

@Composable
internal fun MediaThumbnail(entry: Entry, modifier: Modifier = Modifier.size(44.dp), pixels: Int = 112) {
    val type = entry.mediaType().orEmpty()
    if (entry.folder || entry.isProtected || (!type.startsWith("image/") && !type.startsWith("video/"))) return
    val context = LocalContext.current
    val tree = LocalPreviewTree.current
    val bitmap by produceState<Bitmap?>(null, entry, tree, pixels) {
        value = null
        value = withContext(Dispatchers.IO) {
            runCatching {
                val file = entry.previewFile(context)
                val uri = entry.documentUri(tree)
                val providerThumbnail = if (Build.VERSION.SDK_INT >= 29 && uri != null) {
                    runCatching { context.contentResolver.loadThumbnail(uri, Size(pixels, pixels), null) }.getOrNull()
                } else null
                if (providerThumbnail != null) {
                    providerThumbnail
                } else if (Build.VERSION.SDK_INT >= 29 && type.startsWith("video/") && file != null) {
                    ThumbnailUtils.createVideoThumbnail(file, Size(pixels, pixels), null)
                } else if (Build.VERSION.SDK_INT >= 27 && type.startsWith("video/") && (file != null || uri != null)) {
                    val retriever = MediaMetadataRetriever()
                    try {
                        if (file != null) retriever.setDataSource(file.path)
                        else retriever.setDataSource(context, requireNotNull(uri))
                        retriever.getScaledFrameAtTime(-1, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, pixels, pixels)
                    } finally {
                        retriever.release()
                    }
                } else if (type.startsWith("image/")) {
                    fun decode(options: BitmapFactory.Options): Bitmap? =
                        if (file != null) BitmapFactory.decodeFile(file.path, options)
                        else uri?.let { context.contentResolver.openInputStream(it)?.use { stream ->
                            BitmapFactory.decodeStream(stream, null, options)
                        } }
                    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    decode(bounds)
                    var sample = 1
                    while (maxOf(bounds.outWidth, bounds.outHeight) / sample > pixels * 2) sample *= 2
                    decode(BitmapFactory.Options().apply { inSampleSize = sample })
                } else null
            }.getOrNull()
        }
    }
    bitmap?.let { Image(it.asImageBitmap(), null, modifier, contentScale = ContentScale.Fit) }
}

@Composable
internal fun PreviewActions(entry: Entry, showOpen: Boolean = true) {
    if (entry.folder || entry.isProtected) return
    val context = LocalContext.current
    val tree = LocalPreviewTree.current
    var error by remember(entry) { mutableStateOf(false) }
    if (showOpen) TextButton(onClick = {
        error = runCatching {
            val uri = entry.documentUri(tree) ?: FileProvider.getUriForFile(
                context, context.packageName + ".preview", requireNotNull(entry.previewFile(context)), entry.name
            )
            context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(
                uri, entry.mediaType() ?: context.contentResolver.getType(uri) ?: "application/octet-stream"
            ).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        }.isFailure
    }) { Text(if (entry.mediaType()?.startsWith("video/") == true) "Play video" else "Open file") }
    if (fileExtension(entry.name) == ".zip") {
        var browse by remember(entry) { mutableStateOf(false) }
        TextButton(onClick = { browse = true }) { Text("Browse ZIP") }
        if (browse) {
            ZipBrowser(
                name = entry.name,
                local = { entry.previewFile(context) },
                document = entry.documentUri(tree),
                onClose = { browse = false }
            )
        }
    }
    if (error) Text("File unavailable or no compatible app installed.", color = MaterialTheme.colorScheme.error)
}
