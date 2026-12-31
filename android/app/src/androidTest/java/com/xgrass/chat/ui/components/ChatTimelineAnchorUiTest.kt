package com.xgrass.chat.ui.components

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.ui.LocalOpenPreview
import com.xgrass.chat.ui.LocalOpenTask
import com.xgrass.chat.ui.XgrassTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import kotlin.math.abs

@RunWith(AndroidJUnit4::class)
class ChatTimelineAnchorUiTest {
    @get:Rule val compose = createComposeRule()

    private fun rows(range: IntRange) = range.map { index ->
        UserEntry(id = "u-$index", text = "message $index", timestamp = index.toLong())
    }

    @Test
    fun prependingOlderRowsPreservesVisibleKeyAndOffsetWithoutManualScroll() {
        val initial = rows(200..239)
        val entries = mutableStateOf<List<ChatEntry>>(initial)
        var listState: LazyListState? = null
        var anchorKey: Any? = null
        var anchorOffset = 0
        var afterKey: Any? = null
        var afterOffset = 0

        compose.setContent {
            XgrassTheme(AppearanceState(locale = "en")) {
                CompositionLocalProvider(
                    LocalOpenPreview provides {},
                    LocalOpenTask provides {},
                ) {
                    val state = rememberLazyListState()
                    listState = state
                    LaunchedEffect(Unit) { state.scrollToItem(20) }
                    ChatTimeline(
                        entries = entries.value,
                        todos = emptyList(),
                        listState = state,
                        onOpenTask = {},
                        onOpenPreview = {},
                    )
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle {
            val first = requireNotNull(listState).layoutInfo.visibleItemsInfo.first()
            anchorKey = first.key
            anchorOffset = first.offset
            entries.value = rows(190..199) + initial
        }
        compose.waitForIdle()
        compose.runOnIdle {
            val first = requireNotNull(listState).layoutInfo.visibleItemsInfo.first()
            afterKey = first.key
            afterOffset = first.offset
            assertEquals(anchorKey, afterKey)
            assertTrue("offset drift ${abs(afterOffset - anchorOffset)}px", abs(afterOffset - anchorOffset) <= 2)
        }
    }
}
