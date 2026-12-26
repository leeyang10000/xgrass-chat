package top.xgrass.chat

import android.app.ActivityManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import kotlin.math.roundToInt
import kotlin.math.sqrt

/** Android PdfRenderer bridge: page dimensions and on-demand page PNGs. */
class NativePdf(private val context: Context) {
    private val lock = Any()

    private fun resolveFile(path: String): File {
        val raw = if (path.startsWith("file://")) {
            android.net.Uri.parse(path).path ?: throw IOException("invalid_file_uri")
        } else {
            path
        }
        val file = File(raw)
        if (!file.isFile) throw IOException("file_unavailable")
        return file
    }

    private inline fun <T> withRenderer(path: String, block: (PdfRenderer) -> T): T {
        val file = resolveFile(path)
        val pfd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        try {
            val renderer = try {
                PdfRenderer(pfd)
            } catch (error: SecurityException) {
                throw IOException("encrypted", error)
            } catch (error: Throwable) {
                throw IOException("corrupt", error)
            }
            try {
                return block(renderer)
            } finally {
                runCatching { renderer.close() }
            }
        } finally {
            runCatching { pfd.close() }
        }
    }

    fun pageCount(path: String): Int = synchronized(lock) {
        withRenderer(path) { renderer ->
            if (renderer.pageCount <= 0) throw IOException("empty_pdf")
            renderer.pageCount
        }
    }

    fun pageInfo(path: String): JSONObject = synchronized(lock) {
        withRenderer(path) { renderer ->
            val count = renderer.pageCount
            if (count <= 0) throw IOException("empty_pdf")
            val pages = JSONArray()
            val max = minOf(count, MAX_PAGES)
            for (index in 0 until max) {
                val page = try {
                    renderer.openPage(index)
                } catch (error: SecurityException) {
                    throw IOException("encrypted", error)
                } catch (error: Throwable) {
                    throw IOException("corrupt", error)
                }
                try {
                    val item = JSONObject()
                    item.put("width", page.width.coerceAtLeast(1))
                    item.put("height", page.height.coerceAtLeast(1))
                    pages.put(item)
                } finally {
                    runCatching { page.close() }
                }
            }
            JSONObject().apply {
                put("pageCount", count)
                put("pages", pages)
                put("truncated", count > max)
            }
        }
    }

    fun renderPage(path: String, pageIndex: Int, targetWidth: Int): String = synchronized(lock) {
        if (pageIndex < 0) throw IOException("invalid_page")
        withRenderer(path) { renderer ->
            if (renderer.pageCount <= 0) throw IOException("empty_pdf")
            if (pageIndex >= renderer.pageCount) throw IOException("invalid_page")
            val page = try {
                renderer.openPage(pageIndex)
            } catch (error: SecurityException) {
                throw IOException("encrypted", error)
            } catch (error: Throwable) {
                throw IOException("corrupt", error)
            }
            try {
                val pageW = page.width.coerceAtLeast(1)
                val pageH = page.height.coerceAtLeast(1)
                val density = context.resources.displayMetrics.density.coerceIn(1f, 3f)
                val desired = if (targetWidth <= 0) pageW else (targetWidth * density).roundToInt()
                val requested = desired.coerceIn(64, 2048)
                val lowRam = (context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager)?.isLowRamDevice == true
                val maxPixels = if (lowRam) 5_000_000L else 12_000_000L
                var outW = requested
                var outH = kotlin.math.max(1, (pageH.toDouble() * outW.toDouble() / pageW.toDouble()).roundToInt())
                val pixels = outW.toLong() * outH.toLong()
                if (pixels > maxPixels) {
                    val shrink = sqrt(maxPixels.toDouble() / pixels.toDouble())
                    outW = kotlin.math.max(1, (outW * shrink).roundToInt())
                    outH = kotlin.math.max(1, (outH * shrink).roundToInt())
                }
                val bitmap = Bitmap.createBitmap(outW, outH, Bitmap.Config.ARGB_8888)
                try {
                    Canvas(bitmap).drawColor(Color.WHITE)
                    try {
                        page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                    } catch (error: SecurityException) {
                        throw IOException("encrypted", error)
                    } catch (error: Throwable) {
                        throw IOException("corrupt", error)
                    }
                    val out = ByteArrayOutputStream()
                    if (!bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)) {
                        throw IOException("render_failed")
                    }
                    Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
                } finally {
                    runCatching { bitmap.recycle() }
                }
            } finally {
                runCatching { page.close() }
            }
        }
    }

    companion object {
        const val MAX_PAGES = 300
    }
}
