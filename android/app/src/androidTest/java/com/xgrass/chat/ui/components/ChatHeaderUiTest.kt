package com.xgrass.chat.ui.components

import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.data.AssistantMetrics
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.SessionStats
import com.xgrass.chat.ui.XgrassTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ChatHeaderUiTest {
    @get:Rule val compose = createComposeRule()
    private val node = SessionInfo(1, "test", "Desk", "https://example.org", "lan", 1, emptyMap(), "", "", "", "", "")

    @Test
    fun headerShowsCurrentStatusAndOnlyOffersUsageWhenKnown() {
        val state = mutableStateOf(ChatState(streamStatus = "connecting"))
        var opened = 0
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "en")) { ChatTopBar(node, state.value, onOpenDrawer = { opened++ }) }
        }
        compose.onNodeWithContentDescription("Desk, LAN, Connecting").assertIsDisplayed()
        compose.onNodeWithContentDescription("Session usage", substring = true).assertDoesNotExist()
        compose.onNodeWithContentDescription("Menu").performClick()
        compose.runOnIdle {
            assertEquals(1, opened)
            state.value = ChatState(streamStatus = "open", stats = SessionStats(steps = 1, turns = 1,
                metrics = AssistantMetrics(inputTokens = 80, outputTokens = 10), pressureTokens = 90, contextWindow = 100))
        }
        compose.onNodeWithContentDescription("Desk, LAN, Connected").assertIsDisplayed()
        compose.onNodeWithContentDescription("Session usage, 90%").assertHasClickAction().performClick()
        compose.onNodeWithText("Session usage").assertIsDisplayed()
        compose.onNodeWithText("Context used").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Cache write").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("Close").performScrollTo().performClick()
        compose.onNodeWithText("Session usage").assertDoesNotExist()
    }

    @Test
    fun usageWithoutWindowHasNoMadeUpPercentageAndClosesOnNodeChange() {
        val session = mutableStateOf(node)
        val state = ChatState(streamStatus = "forbidden", stats = SessionStats(metrics = AssistantMetrics(outputTokens = 12)))
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "zh", theme = "dark")) { ChatTopBar(session.value, state, onOpenDrawer = {}) }
        }
        compose.onNodeWithContentDescription("Desk, 局域网, 已断开").assertIsDisplayed()
        compose.onNodeWithContentDescription("会话用量").performClick()
        compose.onNodeWithText("上下文已用").assertDoesNotExist()
        compose.onNodeWithText("Token 用量").assertIsDisplayed()
        compose.runOnIdle { session.value = node.copy(generation = 2, label = "Next") }
        compose.onNodeWithText("Token 用量").assertDoesNotExist()
    }
}
