package com.xgrass.chat.cua

/**
 * One compressed window frame captured from Android 14+ `takeScreenshotOfWindow`.
 * The bytes are used once for the observation (optional on-device OCR and/or an
 * explicitly requested model screenshot). They are never persisted or logged.
 */
data class WindowFrame(
    val bytes: ByteArray,
    val width: Int,
    val height: Int,
    /** Captured window bounds in screen pixels, when known. */
    val windowBounds: List<Int> = emptyList(),
)

data class OcrText(
    val text: String,
    val bounds: List<Int>,
    val confidence: Float = 0f,
)

sealed interface WindowRecognition {
    data class Text(val items: List<OcrText>) : WindowRecognition
    data class Unavailable(val reason: String) : WindowRecognition
}

/**
 * On-device text recognition seam. Implementations must run offline, must not
 * upload the frame, and must return within the supplied timeout. A cancelled
 * or late result is discarded by the executor; recognized text is never turned
 * into an actionable element token.
 */
fun interface WindowTextRecognizer {
    fun recognize(frame: WindowFrame, timeoutMs: Long, isCancelled: () -> Boolean): WindowRecognition
}

object UnavailableWindowTextRecognizer : WindowTextRecognizer {
    override fun recognize(frame: WindowFrame, timeoutMs: Long, isCancelled: () -> Boolean): WindowRecognition =
        WindowRecognition.Unavailable("unavailable")
}

/** Pure merge/redaction helpers shared by the executor, UI self-test and JVM tests. */
object WindowOcr {
    const val MAX_ITEMS = 80
    const val MAX_TEXT_CHARS = 300
    private const val MAX_TOTAL_CHARS = 8_000

    private val sensitivePage = Regex(
        "(验证码|校验码|动态码|支付密码|付款码|银行卡号|支付方式|短信验证|verification code|one[- ]time code|payment|card number)",
        RegexOption.IGNORE_CASE,
    )
    private val otpCode = Regex(
        "((?:验证码|校验码|动态码|短信验证码|otp|verification code|one[- ]time code)[：:\\s]*)(\\d{4,8})",
        RegexOption.IGNORE_CASE,
    )
    private val phone = Regex("(?<!\\d)(?:\\+?86[- ]?)?1[3-9]\\d{9}(?!\\d)")
    private val email = Regex("[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\\.[A-Za-z]{2,}")
    private val idCard = Regex("(?<!\\d)\\d{17}[\\dXx](?![\\dXx])")
    private val bankCard = Regex("(?<!\\d)(?:\\d[ -]?){15,18}\\d(?!\\d)")

    fun isSensitivePage(texts: Sequence<String>): Boolean =
        texts.any { text -> text.isNotBlank() && sensitivePage.containsMatchIn(text) }

    /** Remove common personal/payment identifiers before recognized text reaches a model. */
    fun redact(text: String): String {
        var out = text.trim()
        if (out.isEmpty()) return out
        out = otpCode.replace(out) { match ->
            "${match.groupValues[1]}******"
        }
        out = email.replace(out, "[已脱敏邮箱]")
        out = idCard.replace(out, "[已脱敏证件号]")
        out = bankCard.replace(out, "[已脱敏卡号]")
        out = phone.replace(out, "[已脱敏手机号]")
        return out.take(MAX_TEXT_CHARS)
    }

    private fun normalize(text: String): String =
        text.trim().lowercase().replace(Regex("\\s+"), "")

    private fun overlapRatio(a: List<Int>, b: List<Int>): Float {
        if (a.size < 4 || b.size < 4) return 0f
        val left = maxOf(a[0], b[0])
        val top = maxOf(a[1], b[1])
        val right = minOf(a[2], b[2])
        val bottom = minOf(a[3], b[3])
        if (right <= left || bottom <= top) return 0f
        val intersection = (right - left).toFloat() * (bottom - top).toFloat()
        val areaA = ((a[2] - a[0]).coerceAtLeast(0)).toFloat() * ((a[3] - a[1]).coerceAtLeast(0)).toFloat()
        val areaB = ((b[2] - b[0]).coerceAtLeast(0)).toFloat() * ((b[3] - b[1]).coerceAtLeast(0)).toFloat()
        val minArea = minOf(areaA, areaB)
        return if (minArea <= 0f) 0f else intersection / minArea
    }

    /**
     * Keep only text not already present in the accessibility tree, drop
     * duplicate/overlapping OCR boxes, redact sensitive patterns and bound the
     * number/length of entries. Bounds are mapped to screen pixels first.
     */
    fun merge(
        accessible: List<Pair<String, List<Int>>>,
        items: List<OcrText>,
        frame: WindowFrame,
        windowBounds: List<Int>,
    ): List<OcrText> {
        val accessibleNormalized = accessible.map { normalize(it.first) }.filter { it.isNotEmpty() }.toSet()
        val result = ArrayList<OcrText>()
        var totalChars = 0
        for (item in items) {
            if (result.size >= MAX_ITEMS) break
            val mapped = mapBounds(item.bounds, frame, windowBounds)
            val redacted = redact(item.text)
            if (redacted.isBlank()) continue
            val key = normalize(redacted)
            if (key.isNotEmpty() && key in accessibleNormalized) continue
            val duplicate = result.any { existing ->
                val sameText = normalize(existing.text) == key
                val overlap = overlapRatio(existing.bounds, mapped)
                (sameText && overlap > 0.25f) ||
                    // A smaller OCR box fully inside a larger one is the same visible
                    // line split by ML Kit; keep the larger/earlier reading.
                    (overlap > 0.75f && (existing.text.length >= redacted.length) &&
                        (normalize(existing.text).contains(key) || key.contains(normalize(existing.text))))
            }
            if (duplicate) continue
            // Drop text boxes that sit inside an accessible element with the same text.
            val occluded = accessible.any { (text, bounds) ->
                val norm = normalize(text)
                norm.isNotEmpty() &&
                    (norm == key || norm.contains(key) || key.contains(norm)) &&
                    overlapRatio(bounds, mapped) > 0.5f
            }
            if (occluded) continue
            if (totalChars + redacted.length > MAX_TOTAL_CHARS) break
            totalChars += redacted.length
            result.add(OcrText(redacted, mapped, item.confidence))
        }
        return result
    }

    /**
     * Map OCR bounds from captured frame pixels to screen pixels. When the
     * frame orientation disagrees with the window orientation (rotation),
     * rotate the box 90 degrees counter-clockwise before scaling.
     */
    fun mapBounds(bounds: List<Int>, frame: WindowFrame, windowBounds: List<Int>): List<Int> {
        val b = bounds.take(4)
        if (b.size < 4) return bounds
        val target = windowBounds.takeIf { it.size >= 4 && it[2] > it[0] && it[3] > it[1] }
        if (frame.width <= 0 || frame.height <= 0) return b
        if (target == null) {
            // Frame coordinates already correspond to screen pixels.
            return b
        }
        val left = target[0]
        val top = target[1]
        val targetW = target[2] - target[0]
        val targetH = target[3] - target[1]
        val frameW = frame.width
        val frameH = frame.height
        val rotated = (frameW >= frameH) != (targetW >= targetH)
        val x1: Float
        val y1: Float
        if (rotated) {
            // 90deg counter-clockwise: frame (x, y) -> (y, frameW - x).
            x1 = targetW * (b[1].toFloat() / frameH)
            y1 = targetH * ((frameW - b[0]).toFloat() / frameW)
            val x2 = targetW * (b[3].toFloat() / frameH)
            val y2 = targetH * ((frameW - b[2]).toFloat() / frameW)
            return listOf(
                (left + minOf(x1, x2)).toInt().coerceIn(left, target[2]),
                (top + minOf(y1, y2)).toInt().coerceIn(top, target[3]),
                (left + maxOf(x1, x2)).toInt().coerceIn(left, target[2]),
                (top + maxOf(y1, y2)).toInt().coerceIn(top, target[3]),
            )
        }
        val sx = targetW.toFloat() / frameW
        val sy = targetH.toFloat() / frameH
        return listOf(
            (left + b[0] * sx).toInt().coerceIn(left, target[2]),
            (top + b[1] * sy).toInt().coerceIn(top, target[3]),
            (left + b[2] * sx).toInt().coerceIn(left, target[2]),
            (top + b[3] * sy).toInt().coerceIn(top, target[3]),
        )
    }
}
