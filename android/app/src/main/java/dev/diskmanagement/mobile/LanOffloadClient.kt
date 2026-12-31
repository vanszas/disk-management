package dev.diskmanagement.mobile

import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

internal fun normalizeLanBaseUrl(raw: String): String {
    val trimmed = raw.trim().trimEnd('/')
    if (trimmed.isEmpty()) return ""
    return if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) trimmed else "http://$trimmed"
}

internal fun testLanReceiver(baseUrl: String, pin: String): Result<String> = runCatching {
    val cleanUrl = normalizeLanBaseUrl(baseUrl)
    require(cleanUrl.isNotEmpty() && pin.trim().length >= 4) { "Enter PC URL and 6-digit Pairing PIN." }
    val conn = (URL("$cleanUrl/ping").openConnection() as HttpURLConnection).apply {
        instanceFollowRedirects = false
        requestMethod = "GET"
        connectTimeout = 4000
        readTimeout = 4000
        setRequestProperty("X-DM-Token", pin.trim())
    }
    try {
        val code = conn.responseCode
        if (code == 401) error("Invalid Pairing PIN (HTTP 401)")
        if (code !in 200..299) error("Receiver returned HTTP $code")
        val body = conn.inputStream.bufferedReader().use { it.readText() }
        val json = JSONObject(body)
        "Connected to ${json.optString("app", "DiskManagement")} v${json.optString("version", "unknown")}"
    } finally {
        conn.disconnect()
    }
}

internal fun receivePcFile(context: android.content.Context, host: String, pin: String, progress: (Int) -> Unit = {}) = runCatching {
    require(android.os.Build.VERSION.SDK_INT >= 29) { "Receiving requires Android 10 or later." }
    val conn = URL(normalizeLanBaseUrl(host) + "/download").openConnection() as HttpURLConnection
    val resolver = context.contentResolver
    try {
        conn.instanceFollowRedirects = false
        conn.connectTimeout = 5000
        conn.readTimeout = 30000
        conn.setRequestProperty("X-DM-Token", pin.trim())
        check(conn.responseCode == 200) { "Check PIN and offer a file on Windows." }
        val name = requireNotNull(conn.getHeaderField("X-DM-Filename"))
        require(name.isNotBlank() && name !in listOf(".", "..") && name.none { it == '/' || it.code == 92 || it.isISOControl() })
        val size = conn.contentLengthLong - 32
        require(size >= 0)
        val values = android.content.ContentValues().apply {
            put("_display_name", name)
            put("is_pending", 1)
        }
        val uri = requireNotNull(resolver.insert(android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI, values))
        try {
            val hash = MessageDigest.getInstance("SHA-256")
            java.io.DataInputStream(conn.inputStream.buffered()).use { input ->
                requireNotNull(resolver.openOutputStream(uri)).use { out ->
                    val buffer = ByteArray(131072)
                    var left = size
                    while (left > 0) {
                        val n = minOf(left, buffer.size.toLong()).toInt()
                        input.readFully(buffer, 0, n)
                        hash.update(buffer, 0, n)
                        out.write(buffer, 0, n)
                        left -= n
                        progress(((size - left) * 100 / size).toInt())
                    }
                }
                check(hash.digest().contentEquals(ByteArray(32).also { input.readFully(it) })) { "Checksum mismatch" }
            }
            values.clear()
            values.put("is_pending", 0)
            check(resolver.update(uri, values, null, null) == 1)
            uri
        } catch (e: Throwable) {
            resolver.delete(uri, null, null)
            throw e
        }
    } finally { conn.disconnect() }
}

private fun fileSha256Hex(file: File): String {
    NativeCore.sha256Hex(file.absolutePath)?.let { return it }
    val digest = MessageDigest.getInstance("SHA-256")
    val buf = ByteArray(128 * 1024)
    file.inputStream().use { input ->
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            digest.update(buf, 0, n)
        }
    }
    return digest.digest().joinToString("") { "%02x".format(it) }
}

internal fun offloadFileToPc(
    file: File,
    baseUrl: String,
    pin: String,
    onProgress: (sent: Long, total: Long) -> Unit
): Result<String> = runCatching {
    require(file.isFile && file.canRead()) { "File is unreadable." }
    val cleanUrl = normalizeLanBaseUrl(baseUrl)
    require(cleanUrl.isNotEmpty() && pin.trim().length >= 4) { "Pair PC Wi-Fi receiver in Settings first." }

    val total = file.length().coerceAtLeast(1L)
    val sha256 = fileSha256Hex(file)
    val conn = (URL("$cleanUrl/upload").openConnection() as HttpURLConnection).apply {
        instanceFollowRedirects = false
        requestMethod = "POST"
        doOutput = true
        connectTimeout = 6000
        readTimeout = 60000
        setFixedLengthStreamingMode(file.length())
        setRequestProperty("X-DM-Token", pin.trim())
        setRequestProperty("X-DM-Filename", file.name)
        setRequestProperty("X-DM-Sha256", sha256)
        setRequestProperty("Content-Type", "application/octet-stream")
    }

    try {
        val buf = ByteArray(64 * 1024)
        var sent = 0L
        var lastEmit = 0L
        onProgress(0L, total)
        file.inputStream().use { input ->
            conn.outputStream.use { out ->
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                    sent += n
                    val now = System.currentTimeMillis()
                    if (now - lastEmit >= 70L || sent == total) {
                        lastEmit = now
                        onProgress(sent, total)
                    }
                }
                out.flush()
            }
        }
        val code = conn.responseCode
        val body = runCatching {
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            stream?.bufferedReader()?.use { it.readText() }.orEmpty()
        }.getOrDefault("")
        if (code == 401) error("Invalid Pairing PIN (HTTP 401)")
        if (code !in 200..299) error("Offload failed (HTTP $code): $body")
        val json = JSONObject(body)
        val serverSha = json.optString("sha256")
        if (json.optLong("bytes", -1L) != sent || !serverSha.equals(sha256, ignoreCase = true)) {
            error("SHA-256 verification mismatch after transfer.")
        }
        val savedName = json.optString("name", file.name)
        "Verified on PC (${fmtBytes(sent)}) as $savedName · Original kept."
    } finally {
        conn.disconnect()
    }
}
