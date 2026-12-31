package com.xgrass.chat.ui.components

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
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
    fun rowsScrollBehindBothBarsAndFollowTheGrowingComposer() {
        val entries = rows(1..40)
        val dock = mutableStateOf(72.dp)
        val follow = mutableStateOf(false)
        lateinit var list: LazyListState
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "en")) {
                val state = rememberLazyListState()
                list = state
                if (follow.value) rememberChatFollowController(state, entries, generation = 1L)
                ChatViewport(Modifier.fillMaxWidth().height(400.dp), hasMessages = true) {
                    ChatTimeline(
                        entries = entries, todos = emptyList(), listState = state,
                        onOpenTask = {}, onOpenPreview = {}, topReserve = 56.dp, bottomReserve = dock.value,
                    )
                    Box(Modifier.fillMaxWidth().height(56.dp).chatSurface(ChatSurface.Header))
                    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(dock.value).chatSurface(ChatSurface.Footer))
                    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(60.dp).chatSurface(ChatSurface.Composer))
                }
            }
        }
        compose.runOnIdle {
            assertEquals(with(compose.density) { 74.dp.roundToPx() }, list.layoutInfo.beforeContentPadding)
            assertEquals(0, list.layoutInfo.visibleItemsInfo.first().offset)
            list.requestScrollToItem(15)
        }
        compose.runOnIdle {
            val layout = list.layoutInfo
            assertTrue(layout.visibleItemsInfo.first().offset < -with(compose.density) { 18.dp.roundToPx() })
            val last = layout.visibleItemsInfo.last()
            assertTrue(last.offset + last.size > layout.viewportEndOffset - with(compose.density) { dock.value.roundToPx() })
            follow.value = true
        }
        for (height in listOf(72.dp, 140.dp)) {
            compose.runOnIdle { dock.value = height }
            val expected = with(compose.density) { (height + 16.dp).roundToPx() }
            compose.waitUntil(timeoutMillis = 5000) {
                val layout = list.layoutInfo
                val last = layout.visibleItemsInfo.lastOrNull()
                last != null && last.index == entries.lastIndex && layout.afterContentPadding == expected &&
                    abs(layout.viewportEndOffset - last.offset - last.size - expected) <= 1
            }
        }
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
