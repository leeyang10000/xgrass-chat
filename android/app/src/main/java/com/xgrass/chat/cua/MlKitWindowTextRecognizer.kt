package com.xgrass.chat.cua

import android.graphics.BitmapFactory
import com.google.android.gms.tasks.Tasks
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.chinese.ChineseTextRecognizerOptions
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/**
 * Offline on-device OCR using the bundled ML Kit Chinese/Latin model. The
 * frame is decoded in memory and recycled; nothing is uploaded or persisted.
 * The model is only used when the phone holder separately enabled local OCR.
 */
object MlKitWindowTextRecognizer : WindowTextRecognizer {
    private val recognizer by lazy {
        TextRecognition.getClient(ChineseTextRecognizerOptions.Builder().build())
    }

    override fun recognize(
        frame: WindowFrame,
        timeoutMs: Long,
        isCancelled: () -> Boolean,
    ): WindowRecognition {
        if (isCancelled()) return WindowRecognition.Unavailable("cancelled")
        if (frame.width <= 0 || frame.height <= 0) return WindowRecognition.Unavailable("capture_failed")
        val bitmap = runCatching { BitmapFactory.decodeByteArray(frame.bytes, 0, frame.bytes.size) }.getOrNull()
            ?: return WindowRecognition.Unavailable("capture_failed")
        try {
            if (isCancelled()) return WindowRecognition.Unavailable("cancelled")
            val image = InputImage.fromBitmap(bitmap, 0)
            val task = recognizer.process(image)
            val recognized = try {
                Tasks.await(task, timeoutMs.coerceAtLeast(1L), TimeUnit.MILLISECONDS)
            } catch (_: TimeoutException) {
                return WindowRecognition.Unavailable("timeout")
            } catch (_: Throwable) {
                if (isCancelled()) return WindowRecognition.Unavailable("cancelled")
                return WindowRecognition.Unavailable("failed")
            }
            if (isCancelled()) return WindowRecognition.Unavailable("cancelled")
            val items = ArrayList<OcrText>()
            for (block in recognized.textBlocks) {
                for (line in block.lines) {
                    val box = line.boundingBox ?: continue
                    val text = line.text.trim()
                    if (text.isEmpty()) continue
                    items.add(OcrText(text, listOf(box.left, box.top, box.right, box.bottom)))
                }
            }
            return WindowRecognition.Text(items)
        } finally {
            runCatching { bitmap.recycle() }
        }
    }
}
