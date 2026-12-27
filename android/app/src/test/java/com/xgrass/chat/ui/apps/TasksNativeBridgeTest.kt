package com.xgrass.chat.ui.apps

import com.xgrass.chat.data.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TasksNativeBridgeTest {
    @Test
    fun positiveIntegerRejectsStringsFloatsNegativesAndOverflow() {
        assertEquals(7L, TasksNativeBridge.positiveInteger(Json.obj("taskId" to 7), "taskId", Int.MAX_VALUE.toLong()))
        assertEquals(Int.MAX_VALUE.toLong(), TasksNativeBridge.positiveInteger(Json.obj("taskId" to Int.MAX_VALUE), "taskId", Int.MAX_VALUE.toLong()))
        assertNull(TasksNativeBridge.positiveInteger(Json.obj("taskId" to (Int.MAX_VALUE.toLong() + 1)), "taskId", Int.MAX_VALUE.toLong()))
        for (bad in listOf<Any?>("7", 0, -1, 1.5, true, null, 9_007_199_254_740_992L)) {
            assertNull("expected reject: $bad", TasksNativeBridge.positiveInteger(Json.obj("taskId" to bad), "taskId", 9_007_199_254_740_991L))
        }
        val raw = Json.parseObject("""{"taskId":1.0}""")!!
        assertNull(TasksNativeBridge.positiveInteger(raw, "taskId", Int.MAX_VALUE.toLong()))
        val rawString = Json.parseObject("""{"taskId":"7"}""")!!
        assertNull(TasksNativeBridge.positiveInteger(rawString, "taskId", Int.MAX_VALUE.toLong()))
    }

    @Test
    fun documentUrlValidationIsScopedToTrustedTasksAndLibraryPrefixes() {
        val origin = "https://node.example:8443"
        assertTrue(
            TasksNativeBridge.isAllowedDocumentUrl(
                "$origin/apps/release/tasks/ui/ui/index.html#tasksAccess=t",
                origin,
                TasksNativeBridge.TASKS_PATH_PREFIX,
            ),
        )
        assertTrue(
            TasksNativeBridge.isAllowedDocumentUrl(
                "$origin/apps/release/library/ui/ui/index.html#libraryAccess=t",
                origin,
                "/apps/release/library",
            ),
        )
        assertTrue(
            TasksNativeBridge.isAllowedDocumentUrl(
                "$origin/apps/release/knowledge/ui/ui/index.html#knowledgeAccess=t",
                origin,
                TasksNativeBridge.KNOWLEDGE_PATH_PREFIX,
            ),
        )
        assertFalse(
            TasksNativeBridge.isAllowedDocumentUrl(
                "$origin/apps/release/knowledge/ui/ui/index.html#knowledgeAccess=t",
                origin,
                "/apps/release/library",
            ),
        )
        assertFalse(
            TasksNativeBridge.isAllowedDocumentUrl(
                "https://evil.example/apps/release/library/ui/ui/index.html",
                origin,
                "/apps/release/library",
            ),
        )
        assertFalse(
            TasksNativeBridge.isAllowedDocumentUrl(
                "$origin/apps/release/library/knowledge/documents",
                origin,
                "/apps/release/library",
            ),
        )
    }

    @Test
    fun prefixedNodesUseAnExactListenerOriginAndKeepTheDocumentPrefix() {
        val base = "https://node.example:8443/relay/node-1/"
        val prefix = TasksNativeBridge.LIBRARY_PATH_PREFIX
        assertEquals("https://node.example:8443", TasksNativeBridge.listenerOrigin(base))
        assertNull(TasksNativeBridge.listenerOrigin("https://name@node.example/relay"))
        assertTrue(TasksNativeBridge.isAllowedDocumentUrl("${base}apps/release/library/ui/index.html", base, prefix))
        assertFalse(TasksNativeBridge.isAllowedDocumentUrl("https://node.example:8443/apps/release/library/ui/index.html", base, prefix))
        assertFalse(TasksNativeBridge.isAllowedDocumentUrl("https://node.example:8443/relay/node-2/apps/release/library/ui/index.html", base, prefix))
        assertFalse(TasksNativeBridge.isAllowedDocumentUrl("${base}apps/release/tasks/ui/index.html", base, prefix))
        assertFalse(TasksNativeBridge.isAllowedDocumentUrl("${base}apps/release/library/data/index.html", base, prefix))
    }

    @Test
    fun artifactIdRejectsPathsAndOversizedValues() {
        assertTrue(TasksNativeBridge.validArtifactId("art-abc_1.2"))
        assertTrue(TasksNativeBridge.validArtifactId("kb:doc-1"))
        assertFalse(TasksNativeBridge.validArtifactId(""))
        assertFalse(TasksNativeBridge.validArtifactId("../x"))
        assertFalse(TasksNativeBridge.validArtifactId("a/b"))
        assertFalse(TasksNativeBridge.validArtifactId("x".repeat(161)))
        assertFalse(TasksNativeBridge.validArtifactId("has space"))
    }
}
