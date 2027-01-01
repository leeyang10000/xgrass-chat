package com.xgrass.chat.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ProviderCatalogTest {
    @Test
    fun listsPresetProvidersAndFiltersTakenIds() {
        assertTrue(ProviderCatalog.all.any { it.id == "opencode" && it.displayName == "opencode" })
        assertTrue(ProviderCatalog.all.any { it.id == "openai" })
        assertTrue(ProviderCatalog.all.any { it.id == "anthropic" })
        assertEquals("opencode-go", ProviderCatalog.byId("opencode-go")?.id)
        assertTrue(ProviderCatalog.byId("opencode-go")!!.fetchesRemote)
        assertFalse(ProviderCatalog.byId("opencode")!!.fetchesRemote)
        val remaining = ProviderCatalog.available(setOf("opencode", "openai"))
        assertTrue(remaining.none { it.id == "opencode" || it.id == "openai" })
        assertTrue(remaining.any { it.id == "anthropic" })
    }
}
