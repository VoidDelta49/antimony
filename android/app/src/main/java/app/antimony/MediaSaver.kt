package app.antimony

import android.content.ContentValues
import android.content.Context
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** A finished file in shared storage. [skipped]: it was already there, so it was left alone. */
data class SavedFile(val name: String, val folder: String, val uri: Uri?, val mime: String, val skipped: Boolean)

/** Thrown inside [MediaSaver] when the file already exists and overwriting is off. */
private object AlreadyThere : Exception()

/**
 * Moves finished downloads from the app's private staging folder into shared storage
 * (Music, Movies, ...), where music and gallery apps find them. Uses MediaStore on
 * Android 10+, which needs no storage permission.
 */
object MediaSaver {
    fun mimeOf(file: File): String =
        when (val ext = file.extension.lowercase()) {
            "opus" -> "audio/ogg"
            "m4a" -> "audio/mp4"
            "mkv" -> "video/x-matroska"
            else -> MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
        }

    /**
     * Save [file] (somewhere inside [staging]) to [dest] in shared storage, keeping the
     * subfolders the file name pattern made. Never replaces an existing file unless
     * [overwrite]; the staged file is deleted either way.
     */
    fun save(context: Context, file: File, staging: File, dest: String, overwrite: Boolean): SavedFile {
        val sub = file.parentFile?.relativeToOrNull(staging)?.invariantSeparatorsPath.orEmpty()
        val folder = listOf(dest, sub).filter { it.isNotEmpty() && it != "." }.joinToString("/")
        val mime = mimeOf(file)
        try {
            val uri = if (Build.VERSION.SDK_INT >= 29) {
                saveMediaStore(context, file, folder, mime, overwrite)
            } else {
                saveLegacy(context, file, folder, overwrite)
            }
            return SavedFile(file.name, folder, uri, mime, skipped = false)
        } catch (e: AlreadyThere) {
            return SavedFile(file.name, folder, null, mime, skipped = true)
        } finally {
            file.delete()
        }
    }

    private fun collections(folder: String, mime: String): List<Uri> {
        val vol = MediaStore.VOLUME_EXTERNAL_PRIMARY
        val top = folder.substringBefore('/')
        val media = when {
            top == "Download" -> MediaStore.Downloads.getContentUri(vol)
            mime.startsWith("audio/") -> MediaStore.Audio.Media.getContentUri(vol)
            mime.startsWith("video/") -> MediaStore.Video.Media.getContentUri(vol)
            else -> MediaStore.Files.getContentUri(vol)
        }
        // Each collection only accepts some top-level folders; fall back if it refuses.
        return listOf(media, MediaStore.Files.getContentUri(vol)).distinct()
    }

    private fun saveMediaStore(context: Context, file: File, folder: String, mime: String, overwrite: Boolean): Uri {
        val resolver = context.contentResolver
        val relative = "$folder/"
        var lastError: Exception? = null
        for (collection in collections(folder, mime)) {
            existing(context, collection, file.name, relative)?.let { old ->
                if (!overwrite) throw AlreadyThere
                runCatching { resolver.delete(old, null, null) }
            }
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, file.name)
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
                put(MediaStore.MediaColumns.RELATIVE_PATH, relative)
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val uri = try {
                resolver.insert(collection, values)
            } catch (e: IllegalArgumentException) {
                lastError = e
                null
            } ?: continue
            try {
                resolver.openOutputStream(uri)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
                resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
                return uri
            } catch (e: Exception) {
                resolver.delete(uri, null, null)
                throw e
            }
        }
        throw AntimonyError(
            "Couldn't save ${file.name} to $folder: ${lastError?.message ?: "storage refused it"}",
            "Choose a different folder in Settings, such as ~/Music, ~/Movies or ~/Download.",
        )
    }

    private fun existing(context: Context, collection: Uri, name: String, relative: String): Uri? =
        context.contentResolver.query(
            collection,
            arrayOf(MediaStore.MediaColumns._ID),
            "${MediaStore.MediaColumns.DISPLAY_NAME} = ? AND ${MediaStore.MediaColumns.RELATIVE_PATH} = ?",
            arrayOf(name, relative),
            null,
        )?.use { c ->
            if (c.moveToFirst()) Uri.withAppendedPath(collection, c.getLong(0).toString()) else null
        }

    @Suppress("DEPRECATION")
    private fun saveLegacy(context: Context, file: File, folder: String, overwrite: Boolean): Uri? {
        val dir = File(Environment.getExternalStorageDirectory(), folder)
        dir.mkdirs()
        val target = File(dir, file.name)
        if (target.exists() && !overwrite) throw AlreadyThere
        file.copyTo(target, overwrite = true)
        // The scanner adds it to the media library and gives a content:// link to open it.
        val scanned = CountDownLatch(1)
        var uri: Uri? = null
        MediaScannerConnection.scanFile(context, arrayOf(target.path), null) { _, u ->
            uri = u
            scanned.countDown()
        }
        scanned.await(10, TimeUnit.SECONDS)
        return uri
    }
}
