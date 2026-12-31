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
