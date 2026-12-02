package org.dishus.app.data

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.StatFs
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import java.io.File
import java.io.IOException
import java.io.OutputStream

/**
 * Where files from the PC go: Downloads/DiShus (Android 10+, through MediaStore: no storage
 * permission, visible in the Files app). The entry stays "pending" (hidden) until the file is
 * complete, and MediaStore picks "name (1).ext" itself when the name is taken, so nothing is
 * overwritten. Android 9: the app's own Downloads/DiShus folder, numbered the same way.
 */
object PhoneDownloads {
    /** Largest file the phone takes from the PC. */
    const val MAX_BYTES = 4096L shl 20
    /** Space left over after a file, so the phone never fills up. */
    const val SPARE_BYTES = 1024L shl 20

    class Target(val uri: Uri?, val file: File?, val out: OutputStream, val mime: String)

    fun freeBytes(): Long = StatFs(Environment.getExternalStorageDirectory().path).availableBytes

    /** Last path part only, no control or path characters, no leading dots, at most 200 bytes. */
    fun cleanName(raw: String): String {
        var n = raw.substringAfterLast('/').substringAfterLast('\\')
            .filter { it >= ' ' && it != '\u007f' && it !in "<>:\"|?*" && it !in '‪'..'‮' && it !in '⁦'..'⁩' }
            .trim().trimStart('.')
        while (n.toByteArray().size > 200) n = n.dropLast(1)
        return n.ifBlank { "file" }
    }

    private fun mimeOf(name: String): String =
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
            ?: "application/octet-stream"

    fun create(ctx: Context, name: String): Target {
        val mime = mimeOf(name)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
                put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/DiShus")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val uri = ctx.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                ?: throw IOException("Downloads can't be written")
            val out = try {
                ctx.contentResolver.openOutputStream(uri, "w") ?: throw IOException("Downloads can't be written")
            } catch (e: Exception) {
                ctx.contentResolver.delete(uri, null, null)
                throw e
            }
            return Target(uri, null, out, mime)
        }
        val dir = File(ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), "DiShus").apply { mkdirs() }
        val dot = name.lastIndexOf('.').takeIf { it > 0 } ?: name.length
        for (i in 0..9999) {
            val f = File(dir, if (i == 0) name else "${name.substring(0, dot)} ($i)${name.substring(dot)}")
            if (f.createNewFile()) return Target(null, f, f.outputStream(), mime)
        }
        throw IOException("no free name for $name")
    }

    /** The file is complete: make it visible. Returns the name it really got. */
    fun publish(ctx: Context, t: Target): String {
        t.uri?.let { uri ->
            ctx.contentResolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
            ctx.contentResolver.query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) return c.getString(0)
            }
        }
        return t.file?.name ?: "file"
    }

    /** Cancelled or failed: nothing is kept. */
    fun discard(ctx: Context, t: Target) {
        runCatching { t.out.close() }
        t.uri?.let { runCatching { ctx.contentResolver.delete(it, null, null) } }
        t.file?.delete()
    }
}
