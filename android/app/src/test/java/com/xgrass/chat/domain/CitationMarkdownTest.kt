package com.xgrass.chat.domain

import com.xgrass.chat.data.Citation
import com.xgrass.chat.data.TaskReportCard
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CitationMarkdownTest {
    private fun web(index: Int, url: String) = Citation(index = index, kind = "web", url = url, title = "W$index")
    private fun kb(index: Int, doc: String, page: Int) = Citation(index = index, kind = "kb", docId = doc, pageNo = page, filename = "$doc.pdf")

    private fun handoffScope() = buildAnswerCitations(
        listOf(
            TaskReportCard(
                taskId = 17,
                citations = listOf(web(1, "https://a.test/1"), kb(2, "manual", 3), web(3, "https://b.test/3"), kb(4, "manual", 4)),
            ),
        ),
    )

    @Test
    fun handoffExampleAppendsTwoBadgesOnlyToCitedItem() {
        val text = "- **Battery**: 8 hours. [](cite:t17:2,3)\n- Retest in real use."
        val out = projectCitationMarkdown(text, handoffScope())
        assertEquals(listOf(2, 3), out.visibleNumbers)
        assertTrue(out.markdown.contains("8 hours. [2](xgrass-cite:2) [3](xgrass-cite:3)"))
        assertFalse(out.markdown.contains("cite:t17"))
        assertTrue(out.markdown.contains("- Retest in real use."))
    }

    @Test
    fun nestedListsAndLooseParagraphsAggregatePerItem() {
        val scope = buildAnswerCitations(listOf(web(1, "https://a.test/1"), web(2, "https://a.test/2"), web(3, "https://a.test/3")))
        val text = """
            - Parent **bold** [claim](cite:1) and [](cite:3)
              - Child one [1]
              - Child two
            - Sibling [2,1]

            - Loose first [1]

              Loose second [2]
        """.trimIndent()
        val out = projectCitationMarkdown(text, scope)
        assertEquals(listOf(1, 2, 3), out.visibleNumbers)
        assertTrue(out.markdown.contains("- Parent **bold** claim and [1](xgrass-cite:1) [3](xgrass-cite:3)"))
        assertTrue(out.markdown.contains("  - Child one [1](xgrass-cite:1)"))
        assertFalse(out.markdown.contains("Child two [1]"))
        assertTrue(out.markdown.contains("- Sibling [1](xgrass-cite:1) [2](xgrass-cite:2)"))
        assertTrue(out.markdown.contains("Loose second [1](xgrass-cite:1) [2](xgrass-cite:2)"))
    }

    @Test
    fun nonListMarkersAreStrippedWithoutBadgesAndCodeIsProtected() {
        val scope = buildAnswerCitations(
            listOf(TaskReportCard(taskId = 17, citations = listOf(web(1, "https://a.test/1"), web(2, "https://a.test/2")))),
        )
        val text = listOf(
            "# Heading [1]",
            "",
            "Paragraph [2] and [](cite:t17:2) and arr[1] and [link](https://example.com/a).",
            "",
            "| A | B |",
            "| --- | --- |",
            "| cell [1] | cell [](cite:t17:2) |",
            "",
            "```",
            "- code [1] [](cite:t17:2)",
            "```",
            "",
            "- Real [](cite:t17:1)",
        ).joinToString("\n")
        val out = projectCitationMarkdown(text, scope)
        assertEquals(listOf(1), out.visibleNumbers)
        assertFalse(out.markdown.replace("- code [1] [](cite:t17:2)", "").contains("cite:t17"))
        assertTrue(out.markdown.contains("# Heading"))
        assertTrue(out.markdown.contains("arr[1]"))
        assertTrue(out.markdown.contains("[link](https://example.com/a)"))
        assertTrue(out.markdown.contains("- code [1] [](cite:t17:2)"))
        assertTrue(out.markdown.contains("- Real [1](xgrass-cite:1)"))
        assertFalse(out.markdown.substringBefore("- Real").contains("[1](xgrass-cite:1)"))
    }

    @Test
    fun oldFormatsResolveConservativelyAndIncompleteCiteNeverBadges() {
        val scope = buildAnswerCitations(
            listOf(
                TaskReportCard(taskId = 1, citations = listOf(web(1, "https://a.test/1"))),
                TaskReportCard(taskId = 2, citations = listOf(web(1, "https://b.test/1"))),
            ),
        )
        val out = projectCitationMarkdown(
            "- Old [1]\n- Scoped [](cite:t2:1)\n- Streaming [](cite:t1:1",
            scope,
        )
        assertEquals(listOf(2), out.visibleNumbers)
        assertTrue(out.markdown.contains("- Old [1]"))
        assertTrue(out.markdown.contains("- Scoped [2](xgrass-cite:2)"))
        assertTrue(out.markdown.contains("- Streaming "))
        assertFalse(out.markdown.contains("cite:t1"))
    }

    @Test
    fun itemWithOnlyMarkerDoesNotGainBadge() {
        val scope = buildAnswerCitations(listOf(web(1, "https://a.test/1")))
        val out = projectCitationMarkdown("- [](cite:1)\n- Real [1]", scope)
        assertEquals(listOf(1), out.visibleNumbers)
        assertFalse(out.markdown.contains("[1](xgrass-cite:1)\n- Real"))
        assertTrue(out.markdown.endsWith("- Real [1](xgrass-cite:1)"))
    }

    @Test
    fun malformedScopedBodyDoesNotPartiallyResolve() {
        val scope = buildAnswerCitations(listOf(TaskReportCard(taskId = 17, citations = listOf(web(1, "https://a.test/1")))))
        val out = projectCitationMarkdown("- Bad [](cite:t17:1;1)\n- Good [](cite:t17:1)", scope)
        assertEquals(listOf(1), out.visibleNumbers)
        assertTrue(out.markdown.contains("- Bad "))
        assertFalse(out.markdown.contains("Bad [1](xgrass-cite:1)"))
        assertTrue(out.markdown.contains("- Good [1](xgrass-cite:1)"))
    }

    @Test
    fun copyStripRemovesProtocolButPreservesCodeAndLinks() {
        val text = listOf(
            "- Fact [1] and [](cite:t17:1,3) and [claim](cite:2).",
            "- Code `arr[1]` and arr[1] and [link](https://example.com/a).",
            "```",
            "let a = arr[1]; // [](cite:t17:1)",
            "```",
        ).joinToString("\n")
        val stripped = stripCitationsForCopy(text)
        assertTrue(stripped.contains("- Fact  and  and claim."))
        assertTrue(stripped.contains("`arr[1]` and arr[1] and [link](https://example.com/a)."))
        assertTrue(stripped.contains("let a = arr[1]; // [](cite:t17:1)"))
        assertFalse(stripped.lines().filterNot { it.contains("let a =") }.joinToString("\n").contains("cite:t17"))
    }
}
