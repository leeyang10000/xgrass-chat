package com.xgrass.chat.domain

import com.xgrass.chat.data.Citation
import com.xgrass.chat.data.TaskReportCard
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CitationsTest {
    private fun web(index: Int, url: String, title: String = "W$index") =
        Citation(index = index, kind = "web", title = title, url = url, host = "example")

    private fun kb(index: Int, doc: String, page: Int) =
        Citation(index = index, kind = "kb", title = "Manual", docId = doc, pageNo = page, filename = "$doc.pdf")

    @Test
    fun handoffExampleSharesNumberingAndListsBothTypes() {
        val scope = buildAnswerCitations(
            listOf(
                TaskReportCard(
                    taskId = 17,
                    citations = listOf(web(1, "https://a.test/1"), kb(2, "manual", 3), web(3, "https://b.test/3"), kb(4, "manual", 4)),
                ),
            ),
        )
        assertEquals(listOf(1, 3), scope.web.map { it.index })
        assertEquals(listOf(2, 4), scope.kb.map { it.index })
        assertEquals(3, scope.resolveTask(17, 3))
        assertEquals(4, scope.resolveTask(17, 4))
    }

    @Test
    fun multiTaskConflictRenumbersAfterMaxOriginalAndIgnoresArrivalOrder() {
        val task17 = TaskReportCard(taskId = 17, citations = listOf(web(1, "https://a.test/1"), web(2, "https://a.test/2")))
        val task24 = TaskReportCard(taskId = 24, citations = listOf(web(1, "https://b.test/1"), web(3, "https://b.test/3")))
        for (reports in listOf(listOf(task17, task24), listOf(task24, task17))) {
            val scope = buildAnswerCitations(reports)
            assertEquals(listOf(1, 2, 3, 4), scope.citations.map { it.index })
            assertEquals(1, scope.resolveTask(17, 1))
            assertEquals(2, scope.resolveTask(17, 2))
            assertEquals(4, scope.resolveTask(24, 1))
            assertEquals(3, scope.resolveTask(24, 3))
            assertEquals("https://b.test/1", scope.byNumber[4]?.url)
            assertNull(scope.resolveLegacy(1))
            assertEquals(2, scope.resolveLegacy(2))
        }
    }

    @Test
    fun duplicateWebFragmentAndKbPageKeepAliases() {
        val scope = buildAnswerCitations(
            listOf(
                TaskReportCard(
                    taskId = 7,
                    citations = listOf(
                        web(1, "https://a.test/x#one"),
                        web(2, "https://a.test/x#two"),
                        kb(3, "doc-1", 2),
                        kb(4, "doc-1", 3),
                    ),
                ),
                TaskReportCard(
                    taskId = 8,
                    citations = listOf(kb(1, "doc-1", 2), web(2, "https://b.test")),
                ),
            ),
        )
        assertEquals(4, scope.citations.size)
        assertEquals(1, scope.resolveTask(7, 2))
        assertEquals(3, scope.resolveTask(8, 1))
        assertNull(scope.resolveLegacy(1))
        assertEquals(listOf(1, 2), scope.web.map { it.index })
        assertEquals(listOf(3, 4), scope.kb.map { it.index })
    }

    @Test
    fun directCitationsOnlyResolveWhenUnique() {
        val direct = buildAnswerCitations(listOf(web(1, "https://a.test")))
        assertEquals(1, direct.resolveLegacy(1))
        val ambiguous = buildAnswerCitations(
            listOf(
                TaskReportCard(taskId = 1, citations = listOf(web(1, "https://a.test"))),
                TaskReportCard(taskId = 2, citations = listOf(web(1, "https://b.test"))),
            ),
        )
        assertNull(ambiguous.resolveLegacy(1))
        assertEquals(1, ambiguous.resolveTask(1, 1))
        assertEquals(2, ambiguous.resolveTask(2, 1))
    }
}
