package com.kuberbassi.controlon

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.util.Log
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

object AppUpdater {
    private const val TAG = "ControlONUpdater"
    private const val WORK_NAME = "controlon-periodic-update-check"
    private const val CHECK_INTERVAL_HOURS = 6L
    private const val DOWNLOAD_PREFIX = "https://github.com/${BuildConfig.GITHUB_REPOSITORY}/releases/download/"
    private const val RELEASE_API = "https://api.github.com/repos/${BuildConfig.GITHUB_REPOSITORY}/releases/latest"

    data class UpdateInfo(
        val currentVersion: String,
        val latestVersion: String,
        val updateAvailable: Boolean,
        val releaseUrl: String,
        val assetName: String?,
        val downloadUrl: String?,
        val sha256Digest: String?,
        val checksumsUrl: String?,
    )

    sealed class InstallResult {
        data object UpToDate : InstallResult()
        data object InstallStarted : InstallResult()
        data class PermissionRequired(val info: UpdateInfo) : InstallResult()
        data class NoApkAsset(val info: UpdateInfo) : InstallResult()
        data class Failed(val message: String) : InstallResult()
    }

    fun parseSemverTuple(raw: String): Triple<Int, Int, Int>? {
        val cleaned = raw.trim().trimStart('v', 'V')
        val core = cleaned.substringBefore('-').substringBefore('+')
        val parts = core.split('.')
        if (parts.isEmpty()) return null
        val major = parts[0].toIntOrNull() ?: return null
        val minor = parts.getOrNull(1)?.toIntOrNull() ?: 0
        val patch = parts.getOrNull(2)?.toIntOrNull() ?: 0
        return Triple(major, minor, patch)
    }

    fun isNewerVersion(current: String, latest: String): Boolean {
        val cur = parseSemverTuple(current) ?: return false
        val lat = parseSemverTuple(latest) ?: return false
        if (lat.first != cur.first) return lat.first > cur.first
        if (lat.second != cur.second) return lat.second > cur.second
        return lat.third > cur.third
    }

    fun isAllowedDownloadUrl(url: String): Boolean {
        val trimmed = url.trim()
        return trimmed.startsWith(DOWNLOAD_PREFIX) ||
            trimmed.startsWith("https://objects.githubusercontent.com/") ||
            trimmed.startsWith("https://release-assets.githubusercontent.com/")
    }

    fun canRequestPackageInstalls(context: Context): Boolean {
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.O ||
            context.packageManager.canRequestPackageInstalls()
    }

    fun cleanupUpdatesDir(context: Context) {
        runCatching {
            val dir = File(context.cacheDir, "updates")
            if (dir.exists()) dir.deleteRecursively()
        }
    }

    fun schedulePeriodicCheck(context: Context) {
        val constraints = Constraints.Builder()
            .setRequiredNetworkType(NetworkType.CONNECTED)
            .build()
        val request = PeriodicWorkRequestBuilder<UpdateCheckWorker>(
            CHECK_INTERVAL_HOURS,
            TimeUnit.HOURS,
        )
            .setConstraints(constraints)
            .build()
        WorkManager.getInstance(context.applicationContext).enqueueUniquePeriodicWork(
            WORK_NAME,
            ExistingPeriodicWorkPolicy.KEEP,
            request,
        )
    }

    fun checkLatestRelease(context: Context): UpdateInfo {
        val currentVersion = context.packageManager
            .getPackageInfo(context.packageName, 0)
            .versionName
            ?.removePrefix("v")
            ?.trim()
            ?: BuildConfig.VERSION_NAME

        val connection = (URL(RELEASE_API).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            setRequestProperty("Accept", "application/vnd.github+json")
            setRequestProperty("User-Agent", "ControlON-Android/$currentVersion")
            connectTimeout = 10_000
            readTimeout = 15_000
        }
        try {
            val code = connection.responseCode
            check(code == 200) { "GitHub release check returned HTTP $code." }
            val body = connection.inputStream.bufferedReader().use { it.readText() }
            val json = JSONObject(body)
            val latestVersion = json.optString("tag_name", currentVersion)
                .trim()
                .trimStart('v', 'V')
            val releaseUrl = json.optString("html_url")
                .ifBlank { "https://github.com/${BuildConfig.GITHUB_REPOSITORY}/releases/latest" }

            val assets = json.optJSONArray("assets")
            var chosenName: String? = null
            var chosenUrl: String? = null
            var chosenDigest: String? = null
            var checksumsUrl: String? = null

            if (assets != null) {
                var fallbackName: String? = null
                var fallbackUrl: String? = null
                var fallbackDigest: String? = null

                for (i in 0 until assets.length()) {
                    val asset = assets.getJSONObject(i)
                    val name = asset.optString("name", "")
                    val lower = name.lowercase()
                    val url = asset.optString("browser_download_url", "")
                    if (lower == "checksums-sha256.txt" && isAllowedDownloadUrl(url)) {
                        checksumsUrl = url
                    }
                    if (!lower.endsWith(".apk") || !isAllowedDownloadUrl(url)) continue
                    val digest = asset.optString("digest", "")
                        .takeIf { it.startsWith("sha256:", ignoreCase = true) }
                        ?.substringAfter(':')
                        ?.lowercase()
                    if (lower.endsWith("-android-universal.apk")) {
                        chosenName = name
                        chosenUrl = url
                        chosenDigest = digest
                    } else if (fallbackUrl == null) {
                        fallbackName = name
                        fallbackUrl = url
                        fallbackDigest = digest
                    }
                }
                if (chosenUrl == null && fallbackUrl != null) {
                    chosenName = fallbackName
                    chosenUrl = fallbackUrl
                    chosenDigest = fallbackDigest
                }
            }

            return UpdateInfo(
                currentVersion = currentVersion,
                latestVersion = latestVersion,
                updateAvailable = isNewerVersion(currentVersion, latestVersion),
                releaseUrl = releaseUrl,
                assetName = chosenName,
                downloadUrl = chosenUrl,
                sha256Digest = chosenDigest,
                checksumsUrl = checksumsUrl,
            )
        } finally {
            connection.disconnect()
        }
    }

    private fun fetchExpectedSha256FromChecksums(checksumsUrl: String, assetName: String): String? {
        if (!isAllowedDownloadUrl(checksumsUrl)) return null
        val connection = (URL(checksumsUrl).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            setRequestProperty("User-Agent", "ControlON-Android/${BuildConfig.VERSION_NAME}")
            connectTimeout = 10_000
            readTimeout = 15_000
        }
        return try {
            if (connection.responseCode != 200) return null
            val text = connection.inputStream.bufferedReader().use { it.readText() }
            text.lineSequence().firstNotNullOfOrNull { line ->
                val parts = line.trim().split(Regex("\\s+"), limit = 2)
                if (parts.size == 2) {
                    val filePart = parts[1].removePrefix("*").substringAfterLast('/')
                    if (filePart == assetName && parts[0].length == 64) {
                        parts[0].lowercase()
                    } else null
                } else null
            }
        } catch (err: Exception) {
            Log.w(TAG, "Could not fetch checksums-sha256.txt", err)
            null
        } finally {
            connection.disconnect()
        }
    }

    private fun downloadAndVerifyApk(context: Context, info: UpdateInfo): File {
        val url = info.downloadUrl ?: error("Release APK download URL is missing.")
        check(isAllowedDownloadUrl(url)) { "APK download URL is outside the official repository." }
        val rawName = info.assetName ?: "ControlON-${info.latestVersion}-android-universal.apk"
        val safeName = rawName.map { c ->
            if (c.isLetterOrDigit() || c == '.' || c == '-' || c == '_') c else '_'
        }.joinToString("")

        val expectedSha256 = info.sha256Digest
            ?: info.checksumsUrl?.let { fetchExpectedSha256FromChecksums(it, rawName) }

        val updatesDir = File(context.cacheDir, "updates").apply { mkdirs() }
        val partFile = File(updatesDir, "$safeName.part")
        val destFile = File(updatesDir, safeName)

        val connection = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            setRequestProperty("User-Agent", "ControlON-Android/${info.currentVersion}")
            instanceFollowRedirects = true
            connectTimeout = 15_000
            readTimeout = 60_000
        }
        try {
            val code = connection.responseCode
            check(code == 200) { "APK download returned HTTP $code." }
            val finalUrl = connection.url.toString()
            check(isAllowedDownloadUrl(finalUrl)) { "APK download redirected to an untrusted host." }

            val digest = MessageDigest.getInstance("SHA-256")
            var totalBytes = 0L
            val header = ByteArray(2)
            var headerRead = 0

            connection.inputStream.use { input ->
                partFile.outputStream().use { output ->
                    val buffer = ByteArray(32 * 1024)
                    while (true) {
                        val read = input.read(buffer)
                        if (read <= 0) break
                        if (headerRead < 2) {
                            val toCopy = minOf(2 - headerRead, read)
                            System.arraycopy(buffer, 0, header, headerRead, toCopy)
                            headerRead += toCopy
                        }
                        output.write(buffer, 0, read)
                        digest.update(buffer, 0, read)
                        totalBytes += read
                    }
                    output.flush()
                }
            }

            if (totalBytes == 0L || header[0] != 0x50.toByte() || header[1] != 0x4B.toByte()) {
                partFile.delete()
                error("Downloaded file is not a valid Android APK.")
            }

            if (expectedSha256 != null) {
                val actualHex = digest.digest().joinToString("") { "%02x".format(it) }
                if (!actualHex.equals(expectedSha256, ignoreCase = true)) {
                    partFile.delete()
                    error("APK SHA-256 verification failed.")
                }
            }

            if (destFile.exists()) destFile.delete()
            check(partFile.renameTo(destFile)) { "Could not finalize downloaded APK." }
            return destFile
        } finally {
            connection.disconnect()
        }
    }

    private fun installViaPackageInstaller(context: Context, apkFile: File) {
        val packageInstaller = context.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(context.packageName)
            setSize(apkFile.length())
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
            }
        }
        val sessionId = packageInstaller.createSession(params)
        val session = packageInstaller.openSession(sessionId)
        try {
            session.openWrite("controlon-update.apk", 0, apkFile.length()).use { out ->
                apkFile.inputStream().use { input -> input.copyTo(out, bufferSize = 32 * 1024) }
                session.fsync(out)
            }
            val intent = Intent(context, UpdateInstallReceiver::class.java).apply {
                action = UpdateInstallReceiver.ACTION_INSTALL_RESULT
            }
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
            val pendingIntent = PendingIntent.getBroadcast(context, sessionId, intent, flags)
            session.commit(pendingIntent.intentSender)
        } catch (err: Exception) {
            runCatching { session.abandon() }
            throw err
        } finally {
            session.close()
        }
    }

    fun checkAndInstallIfNewer(context: Context): InstallResult {
        return try {
            val info = checkLatestRelease(context)
            if (!info.updateAvailable) return InstallResult.UpToDate
            if (info.downloadUrl == null) return InstallResult.NoApkAsset(info)
            if (!canRequestPackageInstalls(context)) return InstallResult.PermissionRequired(info)
            val apk = downloadAndVerifyApk(context, info)
            installViaPackageInstaller(context, apk)
            InstallResult.InstallStarted
        } catch (err: Exception) {
            Log.w(TAG, "Update check/install failed", err)
            InstallResult.Failed(err.localizedMessage ?: "Update failed.")
        }
    }
}

class UpdateCheckWorker(
    appContext: Context,
    params: WorkerParameters,
) : Worker(appContext, params) {
    override fun doWork(): Result {
        return when (val outcome = AppUpdater.checkAndInstallIfNewer(applicationContext)) {
            is AppUpdater.InstallResult.UpToDate,
            is AppUpdater.InstallResult.InstallStarted,
            is AppUpdater.InstallResult.PermissionRequired,
            is AppUpdater.InstallResult.NoApkAsset -> Result.success()
            is AppUpdater.InstallResult.Failed -> {
                Log.w("ControlONUpdater", "Background update failed: ${outcome.message}")
                Result.retry()
            }
        }
    }
}
