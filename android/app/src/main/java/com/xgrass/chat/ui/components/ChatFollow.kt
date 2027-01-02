package com.xgrass.chat.ui.components

import androidx.compose.foundation.MutatePriority
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** Follow intent shared by the main chat and task-detail timelines (pure, unit tested). */
data class ChatFollowState(
    val following: Boolean = true,
    val showBackToBottom: Boolean = false,
    val userDragging: Boolean = false,
    val userFlinging: Boolean = false,
) {
    val userActive: Boolean get() = userDragging || userFlinging
}

object ChatFollowPolicy {
    const val showBackViewportFraction = 0.5f

    fun shouldShowBack(distancePx: Float, viewportHeightPx: Float): Boolean {
        if (viewportHeightPx <= 1f) return false
        return distancePx >= viewportHeightPx * showBackViewportFraction
    }

    /** Once shown, keep the jump control until the latest row — not only while idle. */
    fun nextShowBack(
        following: Boolean,
        atBottom: Boolean,
        farFromBottom: Boolean,
        currentlyShown: Boolean,
    ): Boolean {
        if (following || atBottom) return false
        return farFromBottom || currentlyShown
    }

    fun onDragStarted(state: ChatFollowState): ChatFollowState = state.copy(
        following = false,
        userDragging = true,
        userFlinging = false,
    )

    fun onDragEnded(state: ChatFollowState, scrollInProgress: Boolean): ChatFollowState = state.copy(
        userDragging = false,
        userFlinging = scrollInProgress,
    )

    fun onScrollIdle(state: ChatFollowState): ChatFollowState =
        if (state.userFlinging) state.copy(userFlinging = false) else state

    fun onViewport(
        state: ChatFollowState,
        atBottom: Boolean,
        farFromBottom: Boolean,
        drawerActive: Boolean,
    ): ChatFollowState {
        if (drawerActive) return state
        val show = nextShowBack(
            following = state.following && !state.userActive,
            atBottom = atBottom,
            farFromBottom = farFromBottom,
            currentlyShown = state.showBackToBottom,
        )
        if (state.userActive) {
            return state.copy(showBackToBottom = show)
        }
        return when {
            atBottom -> state.copy(following = true, showBackToBottom = false)
            !state.following -> state.copy(showBackToBottom = show)
            else -> state
        }
    }

    fun onExplicitBackToBottom(state: ChatFollowState): ChatFollowState = state.copy(
        following = true,
        showBackToBottom = false,
        userFlinging = false,
    )

    fun canAutoAlign(state: ChatFollowState, generationMatches: Boolean, drawerActive: Boolean): Boolean =
        generationMatches && !drawerActive &&
            state.following && !state.userDragging && !state.userFlinging
}

internal data class ChatTailVersion(
    val id: String?,
    val textLength: Int = 0,
    val thinkingLength: Int = 0,
    val toolCount: Int = 0,
    val toolContentLength: Int = 0,
    val taskCardCount: Int = 0,
    val processPending: Boolean = false,
)

internal fun chatTailVersion(entries: List<ChatEntry>): ChatTailVersion {
    val last = entries.lastOrNull() ?: return ChatTailVersion(id = null)
    return when (last) {
        is AssistantEntry -> ChatTailVersion(
            id = last.id,
            textLength = last.text.length,
            thinkingLength = last.thinking.length,
            toolCount = last.tools.size,
            toolContentLength = last.tools.sumOf { it.content.length },
            taskCardCount = last.taskCards.size,
            processPending = last.processPending,
        )
        else -> ChatTailVersion(id = last.id)
    }
}

/** Signed pixels to shift the last row so its padded end matches the fold. Negative pulls a short last row down from `scrollToItem`. */
fun chatAlignOvershoot(
    lastOffset: Int,
    lastSize: Int,
    afterContentPadding: Int,
    viewportEndOffset: Int,
): Int = lastOffset + lastSize + afterContentPadding - viewportEndOffset

/**
 * Aligns the last transcript row only when it is actually out of position.
 * Every suspension point re-checks intent, generation, tail identity and layout.
 */
internal suspend fun alignChatLastEnd(
    listState: LazyListState,
    entriesProvider: () -> List<ChatEntry>,
    canAlign: () -> Boolean,
    pinToEnd: Boolean = false,
): Boolean {
    if (!canAlign()) return false
    val entries = entriesProvider()
    if (entries.isEmpty()) return false
    val lastId = entries.last().id
    val lastIndex = entries.lastIndex
    val before = listState.layoutInfo
    // Wait for layout to reflect the newest entries instead of scrolling stale indices.
    if (before.totalItemsCount <= lastIndex) return false
    val lastNotVisible = before.visibleItemsInfo.lastOrNull()?.index != lastIndex
    if (lastNotVisible || pinToEnd) {
        if (!canAlign()) return false
        // A huge item offset clamps to the padded list end. `scrollToItem(index)`
        // alone parks a short last row at the top and leaves a composer-sized gap.
        listState.scrollToItem(lastIndex, scrollOffset = 100_000)
        withFrameNanos { }
    }
    if (!canAlign()) return false
    val latest = entriesProvider()
    if (latest.isEmpty() || latest.last().id != lastId || latest.lastIndex != lastIndex) return false
    val info = listState.layoutInfo
    if (info.totalItemsCount <= lastIndex) return false
    val lastVisible = info.visibleItemsInfo.lastOrNull { it.index == lastIndex } ?: return false
    val overshoot = chatAlignOvershoot(
        lastOffset = lastVisible.offset,
        lastSize = lastVisible.size,
        afterContentPadding = info.afterContentPadding,
        viewportEndOffset = info.viewportEndOffset,
    )
    if (overshoot == 0) return false
    if (!canAlign()) return false
    listState.scrollBy(overshoot.toFloat())
    return true
}

@Stable
class ChatFollowController internal constructor(
    private val listState: LazyListState,
    private val scope: CoroutineScope,
    private val entriesProvider: () -> List<ChatEntry>,
    private val drawerActiveProvider: () -> Boolean,
    private val generationMatches: () -> Boolean,
) {
    var state by mutableStateOf(ChatFollowState())
        private set

    val following: Boolean get() = state.following
    val showBackToBottom: Boolean get() = state.showBackToBottom

    private val alignMutex = Mutex()
    private var jumpJob: Job? = null
    private var reconcileJob: Job? = null
    private var lastAtBottom = true
    private var farFromBottom = false

    internal fun onDragStarted() {
        jumpJob?.cancel()
        reconcileJob?.cancel()
        state = ChatFollowPolicy.onDragStarted(state)
    }

    internal fun onDragEnded(scrollInProgress: Boolean) {
        reconcileJob?.cancel()
        state = ChatFollowPolicy.onDragEnded(state, scrollInProgress)
        if (!scrollInProgress) {
            // Defer one frame so a fling that starts right after release is not mistaken for idle.
            reconcileJob = scope.launch {
                withFrameNanos { }
                if (!state.userActive) reconcileViewport()
            }
        }
    }

    internal fun onUserFling() {
        // Programmatic alignment only runs while following, so a non-drag scroll while
        // not following is the user's own fling.
        if (state.following || state.userFlinging) return
        reconcileJob?.cancel()
        state = state.copy(userDragging = false, userFlinging = true)
    }

    internal fun onScrollIdle() {
        val wasFlinging = state.userFlinging
        state = ChatFollowPolicy.onScrollIdle(state)
        if (wasFlinging) {
            reconcileJob?.cancel()
            reconcileViewport()
        }
    }

    internal fun onViewport(atBottom: Boolean, farFromBottom: Boolean) {
        lastAtBottom = atBottom
        this.farFromBottom = farFromBottom
        state = ChatFollowPolicy.onViewport(state, atBottom, farFromBottom, drawerActiveProvider())
    }

    private fun reconcileViewport() {
        state = ChatFollowPolicy.onViewport(state, lastAtBottom, farFromBottom, drawerActiveProvider())
    }

    /** Cold start / restored history: pin to the last row after overlay padding lands. */
    fun requestInitialPin() {
        if (!state.following || state.userActive) return
        jumpJob?.cancel()
        reconcileJob?.cancel()
        jumpJob = scope.launch {
            withFrameNanos { }
            alignIfNeeded(pinToEnd = true)
            withFrameNanos { }
            alignIfNeeded(pinToEnd = true)
            withFrameNanos { }
            alignIfNeeded(pinToEnd = true)
        }
    }

    /** Explicit user request: cancels inertia, restores follow and aligns once. */
    fun requestBackToBottom() {
        jumpJob?.cancel()
        reconcileJob?.cancel()
        state = ChatFollowPolicy.onExplicitBackToBottom(state)
        jumpJob = scope.launch {
            // A user-priority no-op cancels any ongoing fling before the alignment pass.
            runCatching { listState.scroll(MutatePriority.UserInput) { } }
            withFrameNanos { }
            alignIfNeeded(pinToEnd = true)
            withFrameNanos { }
            alignIfNeeded(pinToEnd = true)
        }
    }

    internal suspend fun alignIfNeeded(pinToEnd: Boolean = false): Boolean = alignMutex.withLock {
        val canAlign = { ChatFollowPolicy.canAutoAlign(state, generationMatches(), drawerActiveProvider()) }
        alignChatLastEnd(listState, entriesProvider, canAlign, pinToEnd)
    }
}

@Composable
fun rememberChatFollowController(
    listState: LazyListState,
    entries: List<ChatEntry>,
    generation: Long,
    drawerActive: Boolean = false,
): ChatFollowController {
    val scope = rememberCoroutineScope()
    val entriesState = rememberUpdatedState(entries)
    val drawerState = rememberUpdatedState(drawerActive)
    val generationState = rememberUpdatedState(generation)
    val controller = remember(listState, generation) {
        ChatFollowController(
            listState = listState,
            scope = scope,
            entriesProvider = { entriesState.value },
            drawerActiveProvider = { drawerState.value },
            generationMatches = { generationState.value == generation },
        )
    }
    val density = LocalDensity.current
    val thresholdPx = with(density) { 80.dp.toPx() }

    // Viewport observation emits compact booleans (near bottom / half a viewport away),
    // never continuous distances, and ignores drawer motion or the user's own gesture.
    LaunchedEffect(controller, listState, generation, thresholdPx) {
        snapshotFlow {
            val info = listState.layoutInfo
            val lastIndex = info.totalItemsCount - 1
            val last = info.visibleItemsInfo.lastOrNull()
            val viewportHeight = (
                info.viewportEndOffset - info.viewportStartOffset -
                    info.beforeContentPadding - info.afterContentPadding
                ).coerceAtLeast(1)
            val distance = if (lastIndex < 0) {
                0
            } else if (last == null || last.index != lastIndex) {
                Int.MAX_VALUE
            } else {
                (last.offset + last.size + info.afterContentPadding - info.viewportEndOffset)
                    .coerceAtLeast(0)
            }
            val atBottom = lastIndex < 0 || distance.toFloat() <= thresholdPx
            val farFromBottom = ChatFollowPolicy.shouldShowBack(distance.toFloat(), viewportHeight.toFloat())
            atBottom to farFromBottom
        }.distinctUntilChanged().collect { (atBottom, farFromBottom) ->
            controller.onViewport(atBottom, farFromBottom)
        }
    }

    // Drag and the fling that follows it are user intent; programmatic scrolls never
    // start while following/userActive, so they cannot be mistaken for a user fling.
    val dragging by listState.interactionSource.collectIsDraggedAsState()
    val draggingState = rememberUpdatedState(dragging)
    LaunchedEffect(controller, listState, generation) {
        var wasDragging = false
        snapshotFlow { draggingState.value to listState.isScrollInProgress }
            .collect { (drag, scrolling) ->
                if (drag && !wasDragging) {
                    controller.onDragStarted()
                } else if (!drag && wasDragging) {
                    controller.onDragEnded(scrolling)
                } else if (!drag && scrolling) {
                    controller.onUserFling()
                } else if (!drag && !scrolling) {
                    controller.onScrollIdle()
                }
                wasDragging = drag
            }
    }

    // Frame-coalesced follow: content and layout changes are conflated and aligned once per frame.
    LaunchedEffect(controller, listState, generation) {
        snapshotFlow {
            val layout = listState.layoutInfo
            val lastVisible = layout.visibleItemsInfo.lastOrNull()
            val state = controller.state
            ChatFollowTrigger(
                entriesSize = entriesState.value.size,
                tail = chatTailVersion(entriesState.value),
                lastVisibleIndex = lastVisible?.index,
                lastVisibleBottom = lastVisible?.let { it.offset + it.size },
                readableEnd = layout.viewportEndOffset - layout.afterContentPadding,
                totalItems = layout.totalItemsCount,
                following = state.following,
                userActive = state.userActive,
                drawerActive = drawerState.value,
            )
        }.conflate().collect {
            val state = controller.state
            if (!ChatFollowPolicy.canAutoAlign(state, generationState.value == generation, drawerState.value)) {
                return@collect
            }
            withFrameNanos { }
            val latest = controller.state
            if (!ChatFollowPolicy.canAutoAlign(latest, generationState.value == generation, drawerState.value)) {
                return@collect
            }
            controller.alignIfNeeded()
        }
    }
    return controller
}

private data class ChatFollowTrigger(
    val entriesSize: Int,
    val tail: ChatTailVersion,
    val lastVisibleIndex: Int?,
    val lastVisibleBottom: Int?,
    val readableEnd: Int,
    val totalItems: Int,
    val following: Boolean,
    val userActive: Boolean,
    val drawerActive: Boolean,
)
