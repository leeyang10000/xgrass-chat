package com.xgrass.chat.domain

import com.xgrass.chat.data.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DanmakuBoxTest {
    @Test
    fun rejectsPathEscapingDanmakuDownloadTargets() {
        assertTrue(DanmakuBox.validTarget("repo001", "01/aabbccddeeff00112233445566778899"))
        assertFalse(DanmakuBox.validTarget("repo1", "01/aabbccddeeff00112233445566778899"))
        assertFalse(DanmakuBox.validTarget("repo001", "../secret"))
        assertFalse(DanmakuBox.validTarget("repo001", "01/not-a-hash"))
    }

    @Test
    fun parseSearchKeepsSuggestedAndDropsInvalidRows() {
        val parsed = DanmakuBox.parseSearch(
            Json.parseObject(
                """
                {
                  "query": "进击的巨人",
                  "suggested": {
                    "id": "dmrepository/repo001/01/aabbccddeeff00112233445566778899",
                    "name": "进击的巨人 第01话",
                    "from": "bilibili",
                    "size": 205982,
                    "score": 1280,
                    "package": false,
                    "repo": "repo001",
                    "file": "01/aabbccddeeff00112233445566778899"
                  },
                  "results": [
                    {
                      "name": "进击的巨人 第01话",
                      "from": "bilibili",
                      "size": 205982,
                      "score": 1280,
                      "repo": "repo001",
                      "file": "01/aabbccddeeff00112233445566778899"
                    },
                    { "name": "evil", "repo": "repo001", "file": "../nope" },
                    { "name": "missing-file", "repo": "repo001" }
                  ]
                }
                """.trimIndent(),
            ),
        )
        assertEquals("进击的巨人", parsed.query)
        assertEquals(1, parsed.results.size)
        assertEquals("进击的巨人 第01话", parsed.results[0].name)
        assertEquals(1280, parsed.suggested?.score)
        assertEquals("201.2 KB", DanmakuBox.formatSize(205982))
        assertNull(DanmakuBox.parseSearch(null).suggested)
    }
}
