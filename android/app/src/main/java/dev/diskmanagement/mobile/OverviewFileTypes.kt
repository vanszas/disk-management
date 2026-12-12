package dev.diskmanagement.mobile

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun OverviewFileTypes(scan: Scan?) {
    var query by rememberSaveable { mutableStateOf("") }
    var choice by remember(scan) { mutableStateOf<String?>(null) }
    var allTypes by remember(scan) { mutableStateOf(false) }
    val review = LocalFileReview.current
    val types by produceState<List<Pair<String, Pair<Long, Int>>>?>(null, scan) {
        value = null
        value = withContext(Dispatchers.Default) {
            scan?.entries.orEmpty().asSequence().filterNot { it.folder }
                .groupingBy { fileExtension(it.name) }
                .fold(0L to 0) { sum, e -> (sum.first + e.total) to (sum.second + 1) }
                .toList().sortedByDescending { it.second.first }
        }
    }
    BentoCard(Modifier.fillMaxWidth()) {
        Text("File types", style = MaterialTheme.typography.titleMedium)
        if (scan == null) {
            Text("Scan storage to see which file types use the most space.")
        } else if (types == null) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
        } else {
            OutlinedTextField(query, { query = it }, label = { Text("Filter by type") },
                placeholder = { Text(".jpg, .mp4, .zip") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            val results = remember(types, query) { types.orEmpty().filter { it.first.contains(query.trim(), true) } }
            if (results.isEmpty()) Text("No matching file types.")
            results.take(5).forEach { (type, size) -> FileTypeRow(type, size.first, size.second) { choice = type } }
            if (results.size > 5) TextButton(onClick = { allTypes = true }) { Text("All matching types (${results.size})") }
            if (allTypes) AlertDialog(
                onDismissRequest = { allTypes = false },
                title = { Text("Matching file types") },
                text = { LazyColumn(Modifier.heightIn(max = 340.dp)) {
                    items(results, key = { it.first }) { (type, size) ->
                        FileTypeRow(type, size.first, size.second) { allTypes = false; choice = type }
                    }
                } },
                confirmButton = { TextButton(onClick = { allTypes = false }) { Text("Close") } }
            )
        }
    }
    choice?.let { type ->
        val files by produceState<List<Entry>?>(null, scan, type) {
            value = null
            value = withContext(Dispatchers.Default) {
                scan?.entries.orEmpty().filter { !it.folder && fileExtension(it.name) == type }
                    .sortedByDescending { it.total }
            }
        }
        AlertDialog(
            onDismissRequest = { choice = null },
            title = { Text("$type files") },
            text = {
                if (files == null) LinearProgressIndicator(Modifier.fillMaxWidth())
                else LazyColumn(Modifier.heightIn(max = 380.dp)) {
                    items(files.orEmpty(), key = { it.id }) { entry ->
                        ListItem(
                            headlineContent = { Text(entry.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            supportingContent = { Text(entry.path.orEmpty(), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            trailingContent = { Text(fmtBytes(entry.total)) },
                            modifier = Modifier.clickable { choice = null; review(entry) }
                        )
                    }
                }
            },
            confirmButton = { TextButton(onClick = { choice = null }) { Text("Close") } }
        )
    }
}

@Composable
private fun FileTypeRow(type: String, size: Long, count: Int, open: () -> Unit) {
    ListItem(
        headlineContent = { Text(type, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = { Text("$count files") },
        trailingContent = { Text(fmtBytes(size)) },
        modifier = Modifier.clickable(onClick = open)
    )
}
