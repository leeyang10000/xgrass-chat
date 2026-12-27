package com.xgrass.chat.ui.apps

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.xgrass.chat.data.AppLogoDecode
import com.xgrass.chat.data.AppLogoLoader
import com.xgrass.chat.data.NodeAppLogoSource
import com.xgrass.chat.data.NodeSessionManager

/** PNG bytes -> [ImageBitmap], downsampled with `inSampleSize` so large images stay small in memory. */
object AndroidLogoDecoder {
    fun decode(bytes: ByteArray): ImageBitmap? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val width = bounds.outWidth
        val height = bounds.outHeight
        if (width <= 0 || height <= 0) return null
        if (width > AppLogoDecode.MAX_SOURCE_PX || height > AppLogoDecode.MAX_SOURCE_PX) return null
        val options = BitmapFactory.Options().apply {
            inSampleSize = AppLogoDecode.sampleSize(width, height, AppLogoDecode.TARGET_PX)
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return null
        return bitmap.asImageBitmap()
    }

    fun byteCount(image: ImageBitmap): Int = image.width * image.height * 4
}

fun createAppLogoLoader(nodeManager: NodeSessionManager): AppLogoLoader<ImageBitmap> =
    AppLogoLoader(
        source = NodeAppLogoSource(nodeManager),
        decode = AndroidLogoDecoder::decode,
        sizeOf = AndroidLogoDecoder::byteCount,
    )
