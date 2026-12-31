package com.xgrass.chat.domain

import com.google.gson.JsonObject
import com.xgrass.chat.data.arr
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.int
import com.xgrass.chat.data.long
import com.xgrass.chat.data.obj
import com.xgrass.chat.data.objects
import com.xgrass.chat.data.str
import com.xgrass.chat.data.strOrNull
import kotlin.math.roundToInt

data class DanmakuHit(
    val id: String,
    val name: String,
    val from: String,
    val size: Long,
    val score: Int,
    val packaged: Boolean,
    val repo: String,
    val file: String,
)

data class DanmakuSearchResponse(
    val query: String,
    val results: List<DanmakuHit>,
    val suggested: DanmakuHit? = null,
)

object DanmakuBox {
    private val repoPattern = Regex("^repo\\d{3}$")
    private val filePattern = Regex("^\\d{2}/[a-fA-F0-9]{32}$")

    fun validTarget(repo: String, file: String): Boolean =
        repoPattern.matches(repo) && filePattern.matches(file)

    fun parseSearch(payload: JsonObject?): DanmakuSearchResponse {
        val body = payload ?: return DanmakuSearchResponse("", emptyList())
        val results = body.arr("results").objects().mapNotNull { asHit(it) }
        return DanmakuSearchResponse(
            query = body.str("query"),
            results = results,
            suggested = body.obj("suggested")?.let { asHit(it) },
        )
    }

    fun formatSize(bytes: Long): String {
        if (bytes <= 0L) return ""
        if (bytes >= 1024L * 1024L) return "${((bytes / (1024.0 * 1024.0) * 10).roundToInt() / 10.0)} MB"
        if (bytes >= 1024L) return "${((bytes / 1024.0 * 10).roundToInt() / 10.0)} KB"
        return "$bytes B"
    }

    private fun asHit(row: JsonObject): DanmakuHit? {
        val name = row.str("name").trim()
        val repo = row.str("repo")
        val file = row.str("file")
        if (name.isEmpty() || !validTarget(repo, file)) return null
        return DanmakuHit(
            id = row.strOrNull("id")?.takeIf { it.isNotBlank() } ?: "$repo/$file",
            name = name,
            from = row.strOrNull("from")?.takeIf { it.isNotBlank() } ?: "未知",
            size = row.long("size").coerceAtLeast(0L),
            score = row.int("score").coerceAtLeast(0),
            packaged = row.bool("package"),
            repo = repo,
            file = file,
        )
    }
}
