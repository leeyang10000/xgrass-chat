package com.xgrass.chat.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.data.PreviewRepository
import com.xgrass.chat.domain.DanmakuBox
import com.xgrass.chat.domain.DanmakuHit
import com.xgrass.chat.ui.components.XDialogActionButton
import com.xgrass.chat.ui.components.XDialogShell
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

internal enum class DanmakuBoxStatus { Idle, Searching, Syncing, Empty, Error, Ready }

internal class DanmakuSearchState(
    val open: Boolean,
    val query: String,
    val results: List<DanmakuHit>,
    val suggestedId: String?,
    val status: DanmakuBoxStatus,
    val syncingId: String?,
    val openSearch: () -> Unit,
    val close: () -> Unit,
    val setQuery: (String) -> Unit,
    val search: () -> Unit,
    val pick: (DanmakuHit) -> Unit,
)

@Composable
internal fun rememberDanmakuSearch(
    path: String?,
    hasSidecar: Boolean,
    tracksReady: Boolean,
    enabled: Boolean,
    repository: PreviewRepository,
    onSynced: () -> Unit,
): DanmakuSearchState {
    var open by remember(path) { mutableStateOf(false) }
    var query by remember(path) { mutableStateOf("") }
    var results by remember(path) { mutableStateOf<List<DanmakuHit>>(emptyList()) }
    var suggestedId by remember(path) { mutableStateOf<String?>(null) }
    var status by remember(path) { mutableStateOf(DanmakuBoxStatus.Idle) }
    var syncingId by remember(path) { mutableStateOf<String?>(null) }
    var autoKey by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    var job by remember { mutableStateOf<Job?>(null) }

    fun runSearch(nextQuery: String, auto: Boolean) {
        val target = path ?: return
        if (!enabled) return
        job?.cancel()
        job = scope.launch {
            status = DanmakuBoxStatus.Searching
            try {
                val body = repository.searchDanmaku(target, nextQuery)
                query = body.query
                results = body.results
                suggestedId = body.suggested?.id
                if (body.results.isEmpty()) {
                    status = DanmakuBoxStatus.Empty
                    return@launch
                }
                status = DanmakuBoxStatus.Ready
                val suggested = body.suggested
                if (auto && suggested != null && !hasSidecar) {
                    syncingId = suggested.id
                    status = DanmakuBoxStatus.Syncing
                    try {
                        repository.syncDanmaku(target, suggested.repo, suggested.file)
                        onSynced()
                        status = DanmakuBoxStatus.Ready
                    } catch (_: Throwable) {
                        status = DanmakuBoxStatus.Error
                    } finally {
                        syncingId = null
                    }
                }
            } catch (_: Throwable) {
                status = DanmakuBoxStatus.Error
            }
        }
    }

    LaunchedEffect(path) {
        autoKey = null
        job?.cancel()
        open = false
        query = ""
        results = emptyList()
        suggestedId = null
        status = DanmakuBoxStatus.Idle
        syncingId = null
    }

    LaunchedEffect(path, tracksReady, hasSidecar, enabled) {
        val target = path ?: return@LaunchedEffect
        if (!enabled || !tracksReady || hasSidecar) return@LaunchedEffect
        if (autoKey == target) return@LaunchedEffect
        autoKey = target
        runSearch("", true)
    }

    return DanmakuSearchState(
        open = open,
        query = query,
        results = results,
        suggestedId = suggestedId,
        status = status,
        syncingId = syncingId,
        openSearch = {
            if (enabled && !path.isNullOrBlank()) open = true
        },
        close = { open = false },
        setQuery = { query = it },
        search = {
            if (enabled && !path.isNullOrBlank()) {
                open = true
                runSearch(query, false)
            }
        },
        pick = { hit ->
            val target = path
            if (target != null) {
                job?.cancel()
                job = scope.launch {
                    syncingId = hit.id
                    status = DanmakuBoxStatus.Syncing
                    try {
                        repository.syncDanmaku(target, hit.repo, hit.file)
                        onSynced()
                        open = false
                        status = DanmakuBoxStatus.Ready
                    } catch (_: Throwable) {
                        status = DanmakuBoxStatus.Error
                    } finally {
                        syncingId = null
                    }
                }
            }
        },
    )
}

@Composable
internal fun DanmakuSearchDialog(
    state: DanmakuSearchState,
    en: Boolean,
) {
    if (!state.open) return
    val c = LocalXColors.current
    val busy = state.status == DanmakuBoxStatus.Searching || state.status == DanmakuBoxStatus.Syncing
    val hint = when (state.status) {
        DanmakuBoxStatus.Searching -> if (en) "Searching danmaku…" else "正在搜索弹幕…"
        DanmakuBoxStatus.Syncing -> if (en) "Downloading danmaku…" else "正在同步弹幕…"
        DanmakuBoxStatus.Error -> if (en) "Danmaku index is unavailable" else "弹幕索引暂时不可用"
        DanmakuBoxStatus.Empty -> if (en) "No matching danmaku. Try another title." else "没有匹配的弹幕，试试改一下关键词"
        else -> if (en) "Fuzzy-search by title" else "按片名模糊搜索"
    }
    XDialogShell(
        title = if (en) "Search danmaku" else "搜索弹幕",
        onDismiss = state.close,
        onClose = state.close,
    ) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            XTextField(
                value = state.query,
                onValueChange = state.setQuery,
                placeholder = if (en) "Fuzzy-search by title" else "按片名模糊搜索",
                modifier = Modifier.weight(1f),
                imeAction = ImeAction.Search,
                onImeAction = state.search,
            )
            XDialogActionButton(
                text = if (en) "Search" else "搜索",
                onClick = state.search,
                primary = true,
                enabled = !busy,
            )
        }
        Text(hint, color = c.secondary, fontSize = 12.sp)
        state.results.forEach { hit ->
            val suggested = hit.id == state.suggestedId
            val meta = listOf(
                hit.from,
                DanmakuBox.formatSize(hit.size),
                if (hit.packaged) (if (en) "Pack" else "弹幕包") else "",
            ).filter { it.isNotBlank() }.joinToString(" · ")
            Column(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (suggested) c.hover else androidx.compose.ui.graphics.Color.Transparent)
                    .then(
                        if (suggested) Modifier.border(0.5.dp, c.blueBorder, RoundedCornerShape(8.dp))
                        else Modifier,
                    )
                    .clickable(enabled = state.syncingId == null, role = Role.Button) { state.pick(hit) }
                    .padding(horizontal = 8.dp, vertical = 8.dp)
                    .heightIn(min = 48.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(hit.name, color = c.text, fontWeight = FontWeight.SemiBold, fontSize = 13.sp)
                    if (suggested) {
                        Text(
                            if (en) "Suggested" else "推荐",
                            color = c.blue,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(c.blueSoft)
                                .padding(horizontal = 6.dp, vertical = 1.dp),
                        )
                    }
                }
                Text(
                    if (state.syncingId == hit.id) (if (en) "Downloading danmaku…" else "正在同步弹幕…") else meta,
                    color = c.secondary,
                    fontSize = 12.sp,
                )
            }
        }
    }
}
