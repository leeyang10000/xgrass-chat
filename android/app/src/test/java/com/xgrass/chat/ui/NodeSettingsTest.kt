package com.xgrass.chat.ui

import com.google.gson.JsonObject
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.str
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NodeSettingsTest {
    @Test
    fun onlyLocalPagesCanOpenWithoutANode() {
        assertEquals(
            listOf("外观", "模型", "搜索", "通用", "语音助手", "鉴权", "浏览器", "桌面", "代理", "技能", "MCP", "后台提醒", "关于", "开源"),
            SettingsPage.entries.map { it.title },
        )
        assertEquals(listOf("外观", "鉴权", "后台提醒", "关于", "开源"), SettingsPage.entries.filterNot { it.requiresNode }.map { it.title })
    }

    @Test
    fun switchingSearchServicesDoesNotSubmitDraftKeys() {
        assertEquals(setOf("webSearchProvider", "webSearchMode"), searchSettingsPatch("brave", "speed").keySet())
        for (provider in listOf("off", "duckduckgo")) {
            assertFalse(searchSettingsPatch(provider, "speed", "draft").has("webSearchApiKey"))
        }
        val patch = searchSettingsPatch("bocha", "quality", " draft ")
        assertEquals("draft", patch.str("webSearchApiKey"))
        val saved = mergeNodeSettings(JsonObject(), patch, JsonObject())
        assertFalse(saved.has("webSearchApiKey"))
        assertTrue(saved.bool("webSearchHasKey"))
        val cleared = mergeNodeSettings(saved, Json.obj("webSearchClearKey" to true), JsonObject())
        assertFalse(cleared.bool("webSearchHasKey"))
        assertFalse(cleared.has("webSearchClearKey"))
    }

    @Test
    fun partialResponsesPreserveOtherFieldsAndServerValuesWin() {
        val previous = Json.obj("permission" to "read-only", "codeBlockCollapsed" to false, "busySend" to "queue")
        val next = mergeNodeSettings(previous, Json.obj("busySend" to "now"), Json.obj("permission" to "workspace-write"))
        assertEquals("now", next.str("busySend"))
        assertFalse(next.bool("codeBlockCollapsed"))
        assertEquals("workspace-write", next.str("permission"))
        assertEquals("queue", previous.str("busySend"))
    }
}
