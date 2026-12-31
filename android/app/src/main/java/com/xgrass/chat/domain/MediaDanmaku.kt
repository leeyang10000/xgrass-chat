package com.xgrass.chat.domain

import com.google.gson.JsonArray
import com.google.gson.JsonElement
import com.google.gson.JsonObject
import com.google.gson.JsonParser

data class DanmakuItem(
    val time: Double,
    val mode: String,
    val color: Int,
    val text: String,
)

object MediaDanmaku {
    private val xmlComment = Regex("""<d p="([^"]*)"[^>]*>([\s\S]*?)</d>""")
    private const val maxItems = 5000

    fun modeFromBilibili(mode: Int): String = when (mode) {
        4 -> "bottom"
        5 -> "top"
        else -> "scroll"
    }

    fun modeFromDplayer(type: Int): String = when (type) {
        1 -> "top"
        2 -> "bottom"
        else -> "scroll"
    }

    fun decodeText(raw: String): String {
        var text = raw
            .replace(Regex("""&#x([0-9a-fA-F]+);""")) { match ->
                match.groupValues[1].toIntOrNull(16)?.toChar()?.toString().orEmpty()
            }
            .replace(Regex("""&#(\d+);""")) { match ->
                match.groupValues[1].toIntOrNull()?.toChar()?.toString().orEmpty()
            }
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&")
        text = text.replace(Regex("""<[^>]+>"""), "")
        return text.replace(Regex("""\s+"""), " ").trim()
    }

    fun parseBilibiliXml(source: String): List<DanmakuItem> {
        val items = ArrayList<DanmakuItem>()
        xmlComment.findAll(source).forEach { match ->
            if (items.size >= maxItems) return@forEach
            val fields = match.groupValues[1].split(',')
            val time = fields.getOrNull(0)?.toDoubleOrNull() ?: return@forEach
            val mode = modeFromBilibili(fields.getOrNull(1)?.toIntOrNull() ?: 1)
            val color = fields.getOrNull(3)?.toIntOrNull() ?: 0xFFFFFF
            push(items, time, mode, color, match.groupValues[2])
        }
        return items.sortedBy { it.time }
    }

    fun parseDanmakuJson(source: String): List<DanmakuItem> {
        val parsed: JsonElement = try {
            JsonParser.parseString(source.trim())
        } catch (_: Exception) {
            return emptyList()
        }
        val rows: JsonArray = when {
            parsed.isJsonArray -> parsed.asJsonArray
            parsed.isJsonObject -> {
                val obj = parsed.asJsonObject
                obj.getAsJsonArray("data")
                    ?: obj.getAsJsonArray("comments")
                    ?: obj.getAsJsonArray("danmaku")
                    ?: return emptyList()
            }
            else -> return emptyList()
        }
        val items = ArrayList<DanmakuItem>()
        for (element in rows) {
            if (items.size >= maxItems) break
            parseRow(element)?.let(items::add)
        }
        return items.sortedBy { it.time }
    }

    fun parseDanmakuSource(source: String, hint: String = ""): List<DanmakuItem> {
        val trimmed = source.trimStart()
        val lower = hint.lowercase()
        if (lower.contains("json") || trimmed.startsWith("[") || trimmed.startsWith("{")) {
            val json = parseDanmakuJson(source)
            if (json.isNotEmpty() || trimmed.startsWith("[") || trimmed.startsWith("{")) return json
        }
        return parseBilibiliXml(source)
    }

    private fun parseRow(row: JsonElement?): DanmakuItem? {
        if (row == null || row.isJsonNull) return null
        if (row.isJsonArray) {
            val array = row.asJsonArray
            if (array.size() < 5) return null
            val time = jsonNumber(array.get(0)) ?: return null
            val text = jsonString(array.get(4))
            if (!time.isFinite() || text.isBlank()) return null
            return DanmakuItem(
                time = time,
                mode = modeFromDplayer(jsonNumber(array.get(1))?.toInt() ?: 0),
                color = (jsonNumber(array.get(2))?.toInt() ?: 0xFFFFFF).and(0xFFFFFF),
                text = decodeText(text),
            )
        }
        if (!row.isJsonObject) return null
        val obj = row.asJsonObject
        val time = jsonNumber(obj, "time") ?: jsonNumber(obj, "t") ?: jsonNumber(obj, "stime") ?: return null
        val text = jsonString(obj, "text").ifBlank { jsonString(obj, "m") }.ifBlank { jsonString(obj, "msg") }
        if (!time.isFinite() || text.isBlank()) return null
        val colorRaw = obj.get("color") ?: obj.get("c")
        val color = when {
            colorRaw == null || colorRaw.isJsonNull -> 0xFFFFFF
            colorRaw.isJsonPrimitive && colorRaw.asJsonPrimitive.isString -> {
                val raw = colorRaw.asString
                if (raw.startsWith("#")) raw.drop(1).toIntOrNull(16) ?: 0xFFFFFF
                else raw.toIntOrNull() ?: 0xFFFFFF
            }
            else -> jsonNumber(colorRaw)?.toInt() ?: 0xFFFFFF
        }
        val modeRaw = obj.get("mode") ?: obj.get("type") ?: obj.get("position")
        val mode = when {
            modeRaw == null || modeRaw.isJsonNull -> "scroll"
            modeRaw.isJsonPrimitive && modeRaw.asJsonPrimitive.isString -> when (modeRaw.asString) {
                "top" -> "top"
                "bottom" -> "bottom"
                else -> "scroll"
            }
            else -> {
                val code = jsonNumber(modeRaw)?.toInt() ?: 1
                when (code) {
                    1, 5 -> "top"
                    2, 4 -> "bottom"
                    else -> modeFromBilibili(code)
                }
            }
        }
        return DanmakuItem(time, mode, color.and(0xFFFFFF), decodeText(text))
    }

    private fun jsonNumber(element: JsonElement?): Double? {
        if (element == null || !element.isJsonPrimitive) return null
        val primitive = element.asJsonPrimitive
        return when {
            primitive.isNumber -> primitive.asDouble
            primitive.isString -> primitive.asString.toDoubleOrNull()
            else -> null
        }
    }

    private fun jsonNumber(obj: JsonObject, key: String): Double? = jsonNumber(obj.get(key))

    private fun jsonString(element: JsonElement?): String =
        if (element != null && element.isJsonPrimitive) element.asJsonPrimitive.asString else ""

    private fun jsonString(obj: JsonObject, key: String): String = jsonString(obj.get(key))

    private fun push(items: MutableList<DanmakuItem>, time: Double, mode: String, color: Int, text: String) {
        val cleaned = decodeText(text)
        if (cleaned.isEmpty() || !time.isFinite() || time < 0) return
        items.add(DanmakuItem(time, mode, if (color > 0) color.and(0xFFFFFF) else 0xFFFFFF, cleaned))
    }
}
