package com.xgrass.chat.data

import org.json.JSONObject
import java.nio.charset.StandardCharsets

/**
 * Incremental SSE parser aligned with contracts/v1/sse.json and ui/src/harnessClient.ts.
 * Handles UTF-8 byte chunks split inside code points, CRLF/LF/CR split across
 * chunks, multi-line data, comments/heartbeats and multiline `data:` fields.
 */
data class SseFrame(val event: String, val data: String, val id: String)

class SseParser {
    private val decoder = StandardCharsets.UTF_8.newDecoder()
    private var byteBuffer = ByteArray(0)
    private val lineBuffer = StringBuilder()
    private var eventName = ""
    private val dataLines = ArrayList<String>()
    private var lastId = ""
    private var pendingCr = false

    /** Feed raw bytes as read from the socket. */
    fun push(bytes: ByteArray, offset: Int = 0, length: Int = bytes.size): List<SseFrame> {
        if (length <= 0) return emptyList()
        val frames = ArrayList<SseFrame>()
        val merged = ByteArray(byteBuffer.size + length)
        System.arraycopy(byteBuffer, 0, merged, 0, byteBuffer.size)
        System.arraycopy(bytes, offset, merged, byteBuffer.size, length)
        byteBuffer = ByteArray(0)

        // Decode complete UTF-8 sequences, keeping an incomplete trailing sequence for the next chunk.
        val decoded = StringBuilder()
        var index = 0
        while (index < merged.size) {
            val b = merged[index].toInt() and 0xff
            val need = when {
                b < 0x80 -> 1
                b and 0xE0 == 0xC0 -> 2
                b and 0xF0 == 0xE0 -> 3
                b and 0xF8 == 0xF0 -> 4
                else -> 1
            }
            if (index + need > merged.size) break
            if (need == 1) {
                decoded.append(b.toChar())
            } else {
                var ok = true
                for (j in 1 until need) {
                    val cont = merged[index + j].toInt() and 0xff
                    if (cont and 0xC0 != 0x80) {
                        ok = false
                        break
                    }
                }
                if (!ok) {
                    decoded.append('\uFFFD')
                    index += 1
                    continue
                }
                val chars = String(merged, index, need, StandardCharsets.UTF_8)
                decoded.append(chars)
            }
            index += need
        }
        if (index < merged.size) {
            byteBuffer = merged.copyOfRange(index, merged.size)
        }
        processText(decoded.toString(), frames)
        return frames
    }

    /** Flush any pending bytes/line at stream end. */
    fun finish(): List<SseFrame> {
        val frames = ArrayList<SseFrame>()
        if (byteBuffer.isNotEmpty()) {
            processText(String(byteBuffer, StandardCharsets.UTF_8), frames)
            byteBuffer = ByteArray(0)
        }
        if (lineBuffer.isNotEmpty()) {
            handleLine(lineBuffer.toString(), frames)
            lineBuffer.setLength(0)
        }
        dispatch(frames)
        return frames
    }

    private fun processText(text: String, frames: MutableList<SseFrame>) {
        var i = 0
        while (i < text.length) {
            val ch = text[i]
            if (pendingCr) {
                pendingCr = false
                if (ch == '\n') {
                    i += 1
                    continue
                }
            }
            when (ch) {
                '\n' -> {
                    handleLine(lineBuffer.toString(), frames)
                    lineBuffer.setLength(0)
                }
                '\r' -> {
                    handleLine(lineBuffer.toString(), frames)
                    lineBuffer.setLength(0)
                    pendingCr = true
                }
                else -> lineBuffer.append(ch)
            }
            i += 1
        }
    }

    private fun handleLine(line: String, frames: MutableList<SseFrame>) {
        if (line.isEmpty()) {
            dispatch(frames)
            return
        }
        if (line.startsWith(":")) return // heartbeat / comment
        val colon = line.indexOf(':')
        val field: String
        var value: String
        if (colon == -1) {
            field = line
            value = ""
        } else {
            field = line.substring(0, colon)
            value = line.substring(colon + 1)
            if (value.startsWith(" ")) value = value.substring(1)
        }
        when (field) {
            "data" -> dataLines.add(value)
            "event" -> eventName = value
            "id" -> if (!value.contains('\u0000')) lastId = value
            else -> Unit
        }
    }

    private fun dispatch(frames: MutableList<SseFrame>) {
        if (dataLines.isNotEmpty()) {
            frames.add(SseFrame(eventName.ifEmpty { "message" }, dataLines.joinToString("\n"), lastId))
        }
        eventName = ""
        dataLines.clear()
    }
}

fun parseSseChatEvent(frame: SseFrame): ChatEvent? {
    if (frame.event != "message" && frame.event != "" && frame.event != "chat-event") return null
    if (frame.data.isEmpty()) return null
    val obj = Json.parseObject(frame.data) ?: return null
    return ChatEvent.parse(obj)
}
