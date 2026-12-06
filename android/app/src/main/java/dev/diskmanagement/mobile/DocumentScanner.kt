package dev.diskmanagement.mobile

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract as Documents
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.security.MessageDigest

internal data class Entry(
    val id: String, val parent: Int, val name: String, val folder: Boolean,
    val size: Long?, var total: Long = size ?: 0,
    val path: String? = null, val isProtected: Boolean = false,
    val modifiedMillis: Long = 0L
)
internal data class Scan(val entries: List<Entry>, val partial: Boolean, val unknownSizes: Int)

internal class DocumentScanner(private val resolver: ContentResolver, private val tree: Uri) {
    fun uri(id: String): Uri = Documents.buildDocumentUriUsingTree(tree, id)

    suspend fun scan(progress: (Int) -> Unit): Scan {
        val root = Documents.getTreeDocumentId(tree)
        val entries = arrayListOf(Entry(root, -1, root.substringAfterLast('/'), true, null))
        val visited = hashSetOf(root)
        var partial = false
        var unknown = 0
        var index = 0
        val columns = arrayOf(
            Documents.Document.COLUMN_DOCUMENT_ID, Documents.Document.COLUMN_DISPLAY_NAME,
            Documents.Document.COLUMN_MIME_TYPE, Documents.Document.COLUMN_SIZE
        )
        while (index < entries.size) {
            currentCoroutineContext().ensureActive()
            val parent = entries[index]
            if (parent.folder) {
                try {
                    val children = Documents.buildChildDocumentsUriUsingTree(tree, parent.id)
                    val cursor = resolver.query(children, columns, null, null, null)
                        ?: error("Provider returned no directory listing")
                    cursor.use {
                        while (it.moveToNext()) {
                            currentCoroutineContext().ensureActive()
                            if (entries.size >= ENTRY_LIMIT) {
                                partial = true
                                break
                            }
                            val id = it.getString(0) ?: continue
                            if (!visited.add(id)) continue
                            val folder = it.getString(2) == Documents.Document.MIME_TYPE_DIR
                            val size = if (folder || it.isNull(3)) null else it.getLong(3).takeIf { n -> n >= 0 }
                            if (!folder && size == null) unknown++
                            entries += Entry(id, index, it.getString(1) ?: id, folder, size)
                            if (entries.size % 200 == 0) progress(entries.size - 1)
                        }
                    }
                } catch (error: Exception) {
                    currentCoroutineContext().ensureActive()
                    if (index == 0) throw error
                    partial = true
                }
            }
            index++
            if (entries.size >= ENTRY_LIMIT) {
                partial = true
                break
            }
        }
        for (i in entries.lastIndex downTo 1) {
            val child = entries[i]
            val parent = entries[child.parent]
            parent.total += minOf(Long.MAX_VALUE - parent.total, child.total)
        }
        return Scan(entries, partial, unknown)
    }

    suspend fun duplicates(scan: Scan, progress: (Int) -> Unit): Pair<List<List<Entry>>, Int> {
        val groups = scan.entries.filter { !it.folder && it.size != null && it.size > 0 }
            .groupBy { it.size }.values.filter { it.size > 1 }
        val result = arrayListOf<List<Entry>>()
        val buffer = ByteArray(64 * 1024)
        var checked = 0
        var skipped = 0
        for (group in groups) {
            val matching = linkedMapOf<String, MutableList<Entry>>()
            for (entry in group) {
                currentCoroutineContext().ensureActive()
                try {
                    val digest = MessageDigest.getInstance("SHA-256")
                    var bytes = 0L
                    (resolver.openInputStream(uri(entry.id)) ?: error("Cannot open document")).use { input ->
                        while (true) {
                            currentCoroutineContext().ensureActive()
                            val count = input.read(buffer)
                            if (count < 0) break
                            digest.update(buffer, 0, count)
                            bytes += count
                        }
                    }
                    if (bytes == entry.size) {
                        val hash = android.util.Base64.encodeToString(digest.digest(), android.util.Base64.NO_WRAP)
                        matching.getOrPut(hash) { arrayListOf() }.add(entry)
                    } else skipped++
                } catch (error: Exception) {
                    currentCoroutineContext().ensureActive()
                    skipped++
                }
                progress(++checked)
            }
            result += matching.values.filter { it.size > 1 }
        }
        return result.sortedByDescending { it.first().total } to skipped
    }

    companion object { private const val ENTRY_LIMIT = 100_000 }
}
