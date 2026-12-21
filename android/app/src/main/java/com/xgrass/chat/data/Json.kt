package com.xgrass.chat.data

import com.google.gson.JsonArray
import com.google.gson.JsonElement
import com.google.gson.JsonNull
import com.google.gson.JsonObject
import com.google.gson.JsonParser

/** Small Gson helpers shared by API clients and reducers. */
object Json {
    fun parse(text: String?): JsonElement? = try {
        if (text.isNullOrBlank()) null else JsonParser.parseString(text)
    } catch (_: Throwable) {
        null
    }

    fun parseObject(text: String?): JsonObject? = parse(text)?.takeIf { it.isJsonObject }?.asJsonObject

    fun obj(vararg pairs: Pair<String, Any?>): JsonObject {
        val out = JsonObject()
        for ((key, value) in pairs) out.add(key, valueOf(value))
        return out
    }

    fun valueOf(value: Any?): JsonElement = when (value) {
        null -> JsonNull.INSTANCE
        is JsonElement -> value
        is String -> com.google.gson.JsonPrimitive(value)
        is Number -> com.google.gson.JsonPrimitive(value)
        is Boolean -> com.google.gson.JsonPrimitive(value)
        is Map<*, *> -> {
            val o = JsonObject()
            for ((k, v) in value) if (k != null) o.add(k.toString(), valueOf(v))
            o
        }
        is Iterable<*> -> {
            val a = JsonArray()
            for (item in value) a.add(valueOf(item))
            a
        }
        else -> com.google.gson.JsonPrimitive(value.toString())
    }
}

fun JsonObject.str(name: String, fallback: String = ""): String {
    val v = get(name) ?: return fallback
    return if (v.isJsonPrimitive) v.asString else fallback
}

fun JsonObject.strOrNull(name: String): String? {
    val v = get(name) ?: return null
    if (v.isJsonNull || !v.isJsonPrimitive) return null
    return v.asString
}

fun JsonObject.int(name: String, fallback: Int = 0): Int {
    val v = get(name) ?: return fallback
    return try {
        if (v.isJsonPrimitive && v.asJsonPrimitive.isNumber) v.asInt
        else if (v.isJsonPrimitive) v.asString.toIntOrNull() ?: fallback
        else fallback
    } catch (_: Throwable) {
        fallback
    }
}

fun JsonObject.intOrNull(name: String): Int? {
    val v = get(name) ?: return null
    if (v.isJsonNull) return null
    return try {
        v.asInt
    } catch (_: Throwable) {
        null
    }
}

fun JsonObject.long(name: String, fallback: Long = 0L): Long {
    val v = get(name) ?: return fallback
    return try {
        v.asLong
    } catch (_: Throwable) {
        fallback
    }
}

fun JsonObject.longOrNull(name: String): Long? {
    val v = get(name) ?: return null
    if (v.isJsonNull) return null
    return try {
        if (v.isJsonPrimitive && v.asJsonPrimitive.isNumber) v.asLong
        else if (v.isJsonPrimitive) v.asString.toLongOrNull()
        else null
    } catch (_: Throwable) {
        null
    }
}

fun JsonObject.bool(name: String, fallback: Boolean = false): Boolean {
    val v = get(name) ?: return fallback
    return try {
        if (v.isJsonPrimitive && v.asJsonPrimitive.isBoolean) v.asBoolean
        else if (v.isJsonPrimitive) v.asString.equals("true", ignoreCase = true)
        else fallback
    } catch (_: Throwable) {
        fallback
    }
}

fun JsonObject.obj(name: String): JsonObject? = get(name)?.takeIf { it.isJsonObject }?.asJsonObject

fun JsonObject.arr(name: String): JsonArray = get(name)?.takeIf { it.isJsonArray }?.asJsonArray ?: JsonArray()

fun JsonObject.strList(name: String): List<String> = arr(name).mapNotNull { el ->
    if (el.isJsonPrimitive) el.asString else null
}

fun JsonArray.objects(): List<JsonObject> = filter { it.isJsonObject }.map { it.asJsonObject }

fun JsonArray.strings(): List<String> = mapNotNull { if (it.isJsonPrimitive) it.asString else null }
