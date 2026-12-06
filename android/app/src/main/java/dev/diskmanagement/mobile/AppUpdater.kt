package dev.diskmanagement.mobile

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.Locale

internal data class AndroidReleaseInfo(
    val tag: String,
    val name: String,
    val htmlUrl: String,
    val body: String,
    val publishedAt: String,
    val apkName: String?,
    val apkUrl: String?,
    val apkSize: Long,
    val sumsUrl: String?,
    val isNewer: Boolean
)

internal fun currentAppVersion(context: Context): String = runCatching {
    val pkg = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        context.packageManager.getPackageInfo(
            context.packageName,
            android.content.pm.PackageManager.PackageInfoFlags.of(0)
        )
    } else {
        @Suppress("DEPRECATION")
        context.packageManager.getPackageInfo(context.packageName, 0)
    }
    pkg.versionName?.takeIf { it.isNotBlank() } ?: "0.3.1"
}.getOrDefault("0.3.1")

private data class SemVer(val major: Long, val minor: Long, val patch: Long, val isPre: Boolean)

private fun parseSemVer(raw: String): SemVer? {
    val trimmed = raw.trim().trimStart('v', 'V')
    if (trimmed.isEmpty()) return null
    val idx = trimmed.indexOf('-')
    val core = if (idx >= 0) trimmed.substring(0, idx) else trimmed
    val isPre = idx >= 0
    val parts = core.split('.')
    val major = parts.getOrNull(0)?.toLongOrNull() ?: return null
    val minor = parts.getOrNull(1)?.toLongOrNull() ?: 0L
    val patch = parts.getOrNull(2)?.toLongOrNull() ?: 0L
    return SemVer(major, minor, patch, isPre)
}

internal fun isNewerVersion(current: String, candidate: String): Boolean {
    val cur = parseSemVer(current) ?: return false
    val cand = parseSemVer(candidate) ?: return false
    if (cand.major != cur.major) return cand.major > cur.major
    if (cand.minor != cur.minor) return cand.minor > cur.minor
    if (cand.patch != cur.patch) return cand.patch > cur.patch
    return cur.isPre && !cand.isPre
}

internal fun isTrustedDownloadUrl(url: String): Boolean =
    url.startsWith("https://github.com/vanszas/disk-management/") ||
        url.startsWith("https://objects.githubusercontent.com/") ||
        url.startsWith("https://release-assets.githubusercontent.com/")

internal fun parseSha256Sums(text: String, assetName: String): String? {
    val target = assetName.trim().lowercase(Locale.US)
    for (line in text.lineSequence()) {
        val parts = line.trim().split(Regex("\\s+"))
        if (parts.size < 2) continue
        val hash = parts[0]
        val file = parts[1].trimStart('*').lowercase(Locale.US)
        if (file == target && hash.length == 64 && hash.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) {
            return hash.lowercase(Locale.US)
        }
    }
    return null
}

private fun openHttpConnection(urlStr: String, userAgent: String): HttpURLConnection =
    (URL(urlStr).openConnection() as HttpURLConnection).apply {
        requestMethod = "GET"
        instanceFollowRedirects = true
        connectTimeout = 10_000
        readTimeout = 20_000
        setRequestProperty("User-Agent", userAgent)
    }

internal fun extractTagFromReleaseUrl(url: String): String? {
    val idx = url.indexOf("/releases/tag/")
    if (idx < 0) return null
    val raw = url.substring(idx + "/releases/tag/".length)
    val end = raw.indexOfAny(charArrayOf('?', '#', '/'))
    val tag = (if (end >= 0) raw.substring(0, end) else raw).trim()
    return tag.takeIf { it.isNotEmpty() }
}

private fun probeRedirectUrl(startUrl: String, userAgent: String): Pair<String, Long> {
    var current = startUrl
    for (hop in 0 until 6) {
        val conn = openHttpConnection(current, userAgent).apply {
            requestMethod = "HEAD"
            instanceFollowRedirects = false
        }
        val (code, location, len) = try {
            Triple(conn.responseCode, conn.getHeaderField("Location"), conn.contentLengthLong)
        } finally {
            conn.disconnect()
        }
        if (code in listOf(301, 302, 303, 307, 308) && !location.isNullOrBlank()) {
            current = URL(URL(current), location).toString()
            continue
        }
        return if (code in 200..299) current to len.coerceAtLeast(0L) else "" to -1L
    }
    return "" to -1L
}

private fun fetchLatestViaWebRedirect(currentVersion: String): AndroidReleaseInfo {
    val ua = "DiskManagement-Android/$currentVersion"
    val (resolvedUrl, _) = probeRedirectUrl("https://github.com/vanszas/disk-management/releases/latest", ua)
    val tag = extractTagFromReleaseUrl(resolvedUrl)
        ?: error("Unable to resolve latest release tag from GitHub.")
    val apkName = "disk-management-$tag-android.apk"
    val candidateApkUrl = "https://github.com/vanszas/disk-management/releases/download/$tag/$apkName"
    val candidateSumsUrl = "https://github.com/vanszas/disk-management/releases/download/$tag/SHA256SUMS-android.txt"

    val (finalUrl, assetSize) = probeRedirectUrl(candidateApkUrl, ua)
    val hasAsset = finalUrl.isNotEmpty() && isTrustedDownloadUrl(candidateApkUrl)

    return AndroidReleaseInfo(
        tag = tag,
        name = "DiskManagement $tag",
        htmlUrl = resolvedUrl,
        body = "",
        publishedAt = "",
        apkName = if (hasAsset) apkName else null,
        apkUrl = if (hasAsset) candidateApkUrl else null,
        apkSize = if (hasAsset && assetSize > 0L) assetSize else 0L,
        sumsUrl = if (isTrustedDownloadUrl(candidateSumsUrl)) candidateSumsUrl else null,
        isNewer = isNewerVersion(currentVersion, tag)
    )
}

internal fun fetchLatestAndroidRelease(currentVersion: String): Result<AndroidReleaseInfo> = runCatching {
    val apiAttempt = runCatching {
        val conn = openHttpConnection(
            "https://api.github.com/repos/vanszas/disk-management/releases/latest",
            "DiskManagement-Android/$currentVersion"
        ).apply {
            setRequestProperty("Accept", "application/vnd.github+json")
        }
        val body = try {
            val code = conn.responseCode
            if (code !in 200..299) error("GitHub API returned HTTP $code")
            conn.inputStream.bufferedReader().use { it.readText() }
        } finally {
            conn.disconnect()
        }

        val json = JSONObject(body)
        val tag = json.optString("tag_name").ifBlank { error("Release missing tag_name") }
        val name = json.optString("name").ifBlank { tag }
        val htmlUrl = json.optString("html_url").ifBlank { "https://github.com/vanszas/disk-management/releases/latest" }
        val notes = json.optString("body")
        val publishedAt = json.optString("published_at").take(10)

        var apkName: String? = null
        var apkUrl: String? = null
        var apkSize = 0L
        var androidSumsUrl: String? = null
        var genericSumsUrl: String? = null

        val assets = json.optJSONArray("assets")
        if (assets != null) {
            for (i in 0 until assets.length()) {
                val a = assets.getJSONObject(i)
                val aName = a.optString("name")
                val aUrl = a.optString("browser_download_url")
                val lower = aName.lowercase(Locale.US)
                if (lower.endsWith(".apk")) {
                    if (apkName == null || lower.contains("android")) {
                        apkName = aName
                        apkUrl = aUrl
                        apkSize = a.optLong("size", 0L)
                    }
                } else if (lower == "sha256sums-android.txt") {
                    androidSumsUrl = aUrl
                } else if (lower == "sha256sums.txt") {
                    genericSumsUrl = aUrl
                }
            }
        }

        AndroidReleaseInfo(
            tag = tag,
            name = name,
            htmlUrl = htmlUrl,
            body = notes,
            publishedAt = publishedAt,
            apkName = apkName,
            apkUrl = apkUrl,
            apkSize = apkSize,
            sumsUrl = androidSumsUrl ?: genericSumsUrl,
            isNewer = isNewerVersion(currentVersion, tag)
        )
    }

    apiAttempt.getOrElse { fetchLatestViaWebRedirect(currentVersion) }
}

internal suspend fun downloadAndVerifyApk(
    context: Context,
    release: AndroidReleaseInfo,
    onProgress: (downloaded: Long, total: Long) -> Unit
): Result<File> = runCatching {
    val apkUrl = release.apkUrl ?: error("No Android APK attached to ${release.tag}.")
    val apkName = release.apkName ?: "disk-management-${release.tag}-android.apk"
    require(isTrustedDownloadUrl(apkUrl)) { "Untrusted APK download URL blocked." }

    var expectedSha: String? = null
    val sumsUrl = release.sumsUrl
    if (sumsUrl != null && isTrustedDownloadUrl(sumsUrl)) {
        val sumsText = runCatching {
            val conn = openHttpConnection(sumsUrl, "DiskManagement-Android")
            try {
                if (conn.responseCode in 200..299) conn.inputStream.bufferedReader().use { it.readText() } else null
            } finally {
                conn.disconnect()
            }
        }.getOrNull()
        if (sumsText != null) {
            expectedSha = parseSha256Sums(sumsText, apkName)
        }
    }

    val updatesDir = File(context.cacheDir, "updates").apply { mkdirs() }
    val safeFileName = apkName.replace(Regex("[^A-Za-z0-9._-]"), "_")
    val destFile = File(updatesDir, safeFileName)
    val partFile = File(updatesDir, "$safeFileName.part")
    if (partFile.exists()) partFile.delete()

    val conn = openHttpConnection(apkUrl, "DiskManagement-Android")
    val actualSha = try {
        val code = conn.responseCode
        if (code !in 200..299) error("Download failed (HTTP $code)")
        val total = conn.contentLengthLong.takeIf { it > 0 } ?: release.apkSize
        val digest = MessageDigest.getInstance("SHA-256")
        val buf = ByteArray(32 * 1024)
        var downloaded = 0L
        var lastEmit = 0L

        onProgress(0L, total)
        conn.inputStream.use { input ->
            FileOutputStream(partFile).use { output ->
                while (true) {
                    currentCoroutineContext().ensureActive()
                    val count = input.read(buf)
                    if (count < 0) break
                    digest.update(buf, 0, count)
                    output.write(buf, 0, count)
                    downloaded += count
                    val now = System.currentTimeMillis()
                    if (now - lastEmit >= 80L || (total > 0L && downloaded >= total)) {
                        lastEmit = now
                        onProgress(downloaded, total)
                    }
                }
            }
        }
        onProgress(downloaded, total)
        digest.digest().joinToString("") { "%02x".format(it) }
    } finally {
        conn.disconnect()
    }

    // Check APK ZIP magic header ("PK\x03\x04")
    val header = ByteArray(4)
    val headerRead = partFile.inputStream().use { it.read(header) }
    if (headerRead < 4 || header[0] != 0x50.toByte() || header[1] != 0x4B.toByte() ||
        header[2] != 0x03.toByte() || header[3] != 0x04.toByte()
    ) {
        partFile.delete()
        error("Downloaded file is not a valid Android APK archive.")
    }

    if (expectedSha != null && !actualSha.equals(expectedSha, ignoreCase = true)) {
        partFile.delete()
        error("SHA-256 verification failed for $safeFileName.")
    }

    if (destFile.exists()) destFile.delete()
    if (!partFile.renameTo(destFile)) {
        partFile.copyTo(destFile, overwrite = true)
        partFile.delete()
    }
    destFile
}

internal fun canInstallPackages(context: Context): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        context.packageManager.canRequestPackageInstalls()
    } else true

internal fun openInstallUnknownAppsSettings(context: Context) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        val intent = Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:${context.packageName}")
        )
        runCatching { context.startActivity(intent) }
    }
}

internal fun launchApkInstaller(context: Context, apkFile: File): Result<Unit> = runCatching {
    require(apkFile.exists()) { "Downloaded APK file no longer exists." }
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.preview", apkFile)
    val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, "application/vnd.android.package-archive")
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
    context.startActivity(intent)
}
