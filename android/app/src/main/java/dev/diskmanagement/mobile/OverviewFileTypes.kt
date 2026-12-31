package dev.diskmanagement.mobile

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal data class FileTypeSummary(val extension: String, val bytes: Long, val count: Int, val category: FileFilter? = null) {
    val name: String get() = if (extension == "(no ext)") "No extension" else extension
}

@Composable
internal fun rememberFileTypes(scan: Scan?): List<FileTypeSummary>? {
    val types by produceState<List<FileTypeSummary>?>(null, scan) {
        value = null
        value = withContext(Dispatchers.Default) {
            scan?.entries.orEmpty().asSequence().filterNot { it.folder }
                .groupingBy { fileExtension(it.name) }
                .fold(0L to 0) { sum, entry -> sum.first + entry.total to sum.second + 1 }
                .map { (extension, total) -> FileTypeSummary(extension, total.first, total.second) }
                .sortedByDescending { it.bytes }
        }
    }
    return types
}

@Composable
internal fun OverviewFileTypes(
    hasScan: Boolean, types: List<FileTypeSummary>?, query: String, onQuery: (String) -> Unit,
    onBrowse: () -> Unit, onType: (FileTypeSummary) -> Unit
) {
    val c = LocalDmColors.current
    BentoCard(Modifier.fillMaxWidth()) {
        Text("File types", color = c.fg, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.height(8.dp))
        when {
            !hasScan -> Text("Scan storage to see which file types use the most space.", color = c.muted)
            types == null -> LinearProgressIndicator(Modifier.fillMaxWidth(), color = c.primary)
            else -> {
                val groups = remember(types) {
                    listOf(FileFilter.VIDEO, FileFilter.IMAGE, FileFilter.AUDIO, FileFilter.DOCS, FileFilter.APK, FileFilter.MODELS).mapNotNull { category ->
                        val included = types.filter { matchesFilter(Entry("", 0, "x" + it.extension, false, 0L), category) }
                        if (included.isEmpty()) null else FileTypeSummary(category.label, included.sumOf { it.bytes }, included.sumOf { it.count }, category)
                    }.sortedByDescending { it.bytes }
                }
                if (query.isBlank()) groups.forEach { group ->
                    FileTypeRow(group.name, group.count.toString() + " files", group.bytes) { onType(group) }
                }
                TypeSearch(query, onQuery)
                val matches = remember(types, query) { types.filter { it.name.contains(query.trim(), true) } }
                if (matches.isEmpty()) Text("No matching file types.", color = c.muted, modifier = Modifier.padding(vertical = 12.dp))
                matches.take(3).forEach { type ->
                    FileTypeRow(type.name, "${type.count} files", type.bytes) { onType(type) }
                    HorizontalDivider(color = c.border)
                }
                if (matches.size > 3) TextButton(onClick = onBrowse) { Text("View all ${matches.size} types", color = c.primary) }
            }
        }
    }
}

@Composable
internal fun FileTypeBrowser(
    scan: Scan?, types: List<FileTypeSummary>, query: String, onQuery: (String) -> Unit,
    selected: FileTypeSummary?, onType: (FileTypeSummary) -> Unit, back: () -> Unit, reviewOpen: Boolean
) {
    val c = LocalDmColors.current
    val review = LocalFileReview.current
    var fileQuery by remember(selected?.extension) { mutableStateOf("") }
    val files by produceState<List<Entry>?>(null, scan, selected?.extension, fileQuery) {
        value = null
        value = withContext(Dispatchers.Default) {
            val extension = selected?.extension ?: return@withContext emptyList()
            scan?.entries.orEmpty()
                .filter { !it.folder && (selected.category?.let { category -> matchesFilter(it, category) } ?: (fileExtension(it.name) == extension)) && it.name.contains(fileQuery.trim(), true) }
                .sortedByDescending { it.total }
        }
    }
    BackHandler(enabled = !reviewOpen, onBack = back)
    Column(Modifier.fillMaxSize()) {
        BentoCard(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp)) {
            TextButton(onClick = back, contentPadding = PaddingValues(horizontal = 0.dp)) {
                Text(if (selected == null) "← Overview" else "← File types", color = c.primary)
            }
            Text(selected?.name ?: "File types", fontSize = 20.sp, fontWeight = FontWeight.SemiBold, color = c.fg)
            if (selected != null) Text("${selected.count} files · ${fmtBytes(selected.bytes)}", color = c.muted, fontSize = 13.sp)
            Spacer(Modifier.height(8.dp))
            if (selected == null) TypeSearch(query, onQuery) else TypeSearch(fileQuery, { fileQuery = it }, "Find files")
        }
        if (selected != null && files == null) LinearProgressIndicator(Modifier.fillMaxWidth(), color = c.primary)
        key(selected?.extension) {
            LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(horizontal = 14.dp)) {
                if (selected == null) {
                    val matches = types.filter { it.name.contains(query.trim(), true) }
                    if (matches.isEmpty()) item { Text("No matching file types.", color = c.muted) }
                    items(matches, key = { it.extension }) { type ->
                        FileTypeRow(type.name, "${type.count} files", type.bytes) { onType(type) }
                        HorizontalDivider(color = c.border)
                    }
                } else {
                    if (files?.isEmpty() == true) item { Text("No files match your search.", color = c.muted) }
                    items(files.orEmpty(), key = { it.id }) { entry ->
                        FileTypeRow(entry.name, entry.path?.substringBeforeLast('/') ?: entry.id, entry.total) { review(entry) }
                        HorizontalDivider(color = c.border)
                    }
                }
            }
        }
    }
}

@Composable
private fun TypeSearch(value: String, change: (String) -> Unit, label: String = "Filter by extension") {
    val c = LocalDmColors.current
    OutlinedTextField(value, change, label = { Text(label) }, singleLine = true,
        trailingIcon = if (value.isEmpty()) null else ({ TextButton(onClick = { change("") }) { Text("Clear") } }),
        shape = RoundedCornerShape(10.dp),
        colors = OutlinedTextFieldDefaults.colors(focusedBorderColor = c.primary, unfocusedBorderColor = c.border),
        modifier = Modifier.fillMaxWidth())
}

@Composable
private fun FileTypeRow(title: String, detail: String, bytes: Long, open: () -> Unit) {
    val c = LocalDmColors.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(onClick = open).padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = c.fg, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(detail, color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Text(fmtBytes(bytes), color = c.fg, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
        Text("›", color = c.primary, fontSize = 20.sp)
    }
}
