package com.xgrass.chat.ui.apps

import com.xgrass.chat.data.AppSummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class BuiltInAppIconTest {
    private fun app(id: String, builtin: Boolean) =
        AppSummary(key = "release:$id", id = id, name = id, builtin = builtin)

    @Test
    fun onlyTheFiveTrustedBuiltinsReceiveVectorMarks() {
        assertEquals(BuiltInAppKind.Library, BuiltInAppKind.from(app("library", true)))
        assertEquals(BuiltInAppKind.Knowledge, BuiltInAppKind.from(app("knowledge", true)))
        assertEquals(BuiltInAppKind.Tasks, BuiltInAppKind.from(app("tasks", true)))
        assertEquals(BuiltInAppKind.Browser, BuiltInAppKind.from(app("browser", true)))
        assertEquals(BuiltInAppKind.Terminal, BuiltInAppKind.from(app("terminal", true)))
        assertNull(BuiltInAppKind.from(app("custom", true)))
        assertNull(BuiltInAppKind.from(app("library", false)))
        assertNull(BuiltInAppKind.from(AppSummary(key = "dev:1:library", id = "library", name = "x", channel = "dev")))
    }
}
