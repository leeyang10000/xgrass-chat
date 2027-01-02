package com.xgrass.chat.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material.icons.outlined.Storage
import androidx.compose.material.icons.outlined.VolumeUp
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.xgrass.chat.data.AssistantMetrics
import com.xgrass.chat.data.TtsPlayer
import com.xgrass.chat.domain.SessionStats
import com.xgrass.chat.domain.TtsSpeak
import com.xgrass.chat.domain.TurnFooterTarget
import com.xgrass.chat.domain.TurnMetrics
import com.xgrass.chat.domain.replyTimestamp
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.LocalXChatFontScale
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType
import kotlinx.coroutines.delay

@Composable
fun ReplyActionRow(
    target: TurnFooterTarget,
    modifier: Modifier = Modifier,
    onSpeak: (String, String) -> Unit = { _, _ -> },
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    val clipboard = LocalClipboardManager.current
    val playback by TtsPlayer.playback.collectAsState()
    val speakKey = TtsSpeak.key(target.entryId, target.text)
    val speaking = playback.activeKey == speakKey
    var usageOpen by rememberSaveable(target.entryId) { mutableStateOf(false) }
    var exact by rememberSaveable(target.entryId) { mutableStateOf(false) }
    var copied by remember(target.entryId) { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(1400)
            copied = false
        }
    }
    Row(
        modifier.fillMaxWidth().padding(top = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (target.text.isNotBlank()) {
            XInlineIconButton(
                icon = if (copied) Icons.Outlined.Check else Icons.Outlined.ContentCopy,
                contentDescription = if (copied) (if (en) "Copied" else "已复制") else (if (en) "Copy" else "复制"),
                onClick = {
                    clipboard.setText(AnnotatedString(target.text))
                    copied = true
                },
                visualSize = 28.dp,
                iconSize = 16.dp,
                touchSize = 28.dp,
                tint = c.tertiary,
            )
            XInlineIconButton(
                icon = if (speaking) Icons.Outlined.Stop else Icons.Outlined.VolumeUp,
                contentDescription = when {
                    speaking && playback.busy -> if (en) "Speaking" else "正在朗读"
                    speaking -> if (en) "Stop speaking" else "停止朗读"
                    else -> if (en) "Speak" else "朗读"
                },
                onClick = {
                    if (speaking) TtsPlayer.stop()
                    else onSpeak(target.text, target.entryId)
                },
                visualSize = 28.dp,
                iconSize = 16.dp,
                touchSize = 28.dp,
                tint = if (speaking) c.red else c.tertiary,
            )
        }
        Box(Modifier.weight(1f)) {
            if (target.timestamp > 0) {
                val text = remember(target.timestamp, locale, exact) { replyTimestamp(target.timestamp, locale, exact) }
                Box(Modifier.heightIn(min = 48.dp).clickable(role = Role.Button) { exact = !exact }.padding(horizontal = 4.dp),
                    contentAlignment = Alignment.CenterStart) {
                    Text(text, color = c.tertiary, style = XType.micro(LocalXChatFontScale.current))
                }
            }
        }
        val metrics = target.metrics
        if (metrics != null && TurnMetrics.hasMetrics(metrics)) {
            val total = TurnMetrics.totalTokens(metrics)
            Row(Modifier.heightIn(min = 48.dp).clickable(role = Role.Button) { usageOpen = true }
                .clearAndSetSemantics { contentDescription = (if (en) "Turn usage" else "本轮用量") + ", $total tokens" }
                .padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.Storage, null, tint = c.tertiary, modifier = Modifier.size(14.dp))
                Spacer(Modifier.width(4.dp))
                Text(TurnMetrics.formatCompactTokens(total), color = c.tertiary, style = XType.micro(LocalXChatFontScale.current), fontWeight = FontWeight.Medium)
            }
            if (usageOpen) UsageSheet(metrics, durationMs = target.durationMs) { usageOpen = false }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun UsageSheet(
    metrics: AssistantMetrics,
    session: SessionStats? = null,
    durationMs: Long = 0L,
    onDismiss: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    fun L(zh: String, english: String) = if (en) english else zh
    val total = TurnMetrics.totalTokens(metrics)
    val billed = TurnMetrics.billedInputTokens(metrics)
    val hit = TurnMetrics.cacheHitPercent(metrics.cacheReadTokens, billed)
    val subtitle = when {
        session == null -> listOfNotNull(metrics.model, metrics.provider).filter { it.isNotBlank() }
        session.steps > 0 -> listOfNotNull(
            L("${session.turns} 轮 ${session.steps} 步", "${session.turns} turns, ${session.steps} steps"),
            session.tokensPerSecond?.let { "${TurnMetrics.formatTokensPerSecond(it)} tok/s" },
        )
        else -> emptyList()
    }
    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = c.bg, contentColor = c.text,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 22.dp, end = 22.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                    Text(if (session == null) L("本轮性能", "Turn performance") else L("会话用量", "Session usage"),
                        style = MaterialTheme.typography.headlineSmall, modifier = Modifier.semantics { heading() })
                    if (subtitle.isNotEmpty()) Text(subtitle.joinToString(" · "), color = c.secondary, style = XType.base(13 * LocalXChatFontScale.current, 1.4f))
                }
                XInlineIconButton(Icons.Outlined.Close, L("关闭", "Close"), onDismiss, fill = c.surfaceStrong,
                    visualSize = 30.dp, iconSize = 16.dp, tint = c.secondary)
            }
            val panel = Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(16.dp)).padding(16.dp)
            val percent = session?.contextPercent
            if (session != null && percent != null) {
                Column(panel, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(L("上下文已用", "Context used"), style = MaterialTheme.typography.labelLarge)
                        Text("$percent%", style = MaterialTheme.typography.titleLarge)
                        Spacer(Modifier.weight(1f))
                        Text("~${TurnMetrics.formatCompactTokens(session.pressureTokens ?: 0)} / ${TurnMetrics.formatCompactTokens(session.contextWindow)}",
                            style = MaterialTheme.typography.bodySmall, color = c.secondary)
                    }
                    UsageSegmentBar(session, percent)
                    val rows = session.contextRows()
                    if (rows.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        rows.forEach { row ->
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Box(Modifier.size(8.dp).background(contextSegmentColor(row.key), CircleShape))
                                Text(contextRowLabel(row.key, en), style = MaterialTheme.typography.bodyMedium, color = c.secondary)
                                Spacer(Modifier.weight(1f))
                                Text("~${TurnMetrics.formatCompactTokens(row.tokens)}", style = MaterialTheme.typography.bodyMedium, color = c.text)
                            }
                        }
                    }
                }
            } else if (session == null) {
                val timings = buildList {
                    metrics.firstTokenMs?.let { add(L("首字延迟", "First token") to TurnMetrics.formatDuration(it)) }
                    metrics.decodeMs?.takeIf { it > 0 }?.let {
                        add(L("解码耗时", "Decode time") to TurnMetrics.formatDuration(it))
                        add(L("生成速度", "Speed") to "${TurnMetrics.formatTokensPerSecond(metrics.outputTokens * 1000.0 / it)} tok/s")
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    if (timings.isNotEmpty()) Row(panel, verticalAlignment = Alignment.CenterVertically) {
                        timings.forEachIndexed { index, (label, value) ->
                            if (index > 0) Box(Modifier.width(UiRadius.hairline).height(38.dp).background(c.border))
                            Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}, horizontalAlignment = Alignment.CenterHorizontally) {
                                Text(label, style = MaterialTheme.typography.bodySmall, color = c.secondary)
                                Text(value, style = MaterialTheme.typography.titleMedium)
                            }
                        }
                    }
                    Column(panel, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        metrics.provider?.takeIf { it.isNotBlank() }?.let { UsageDetailRow(L("提供方", "Provider"), it) }
                        metrics.model?.takeIf { it.isNotBlank() }?.let { UsageDetailRow(L("模型", "Model"), it) }
                        UsageDetailRow(L("总耗时", "Total time"), if (durationMs > 0) TurnMetrics.formatWallDuration(durationMs) else "—")
                        UsageDetailRow(L("首字延迟", "First token"), metrics.firstTokenMs?.let { TurnMetrics.formatDuration(it) } ?: "—")
                        UsageDetailRow(L("解码耗时", "Decode time"), metrics.decodeMs?.takeIf { it > 0 }?.let { TurnMetrics.formatDuration(it) } ?: "—")
                        val rate = when {
                            (metrics.decodeMs ?: 0) > 0 -> metrics.outputTokens * 1000.0 / metrics.decodeMs!!
                            durationMs > 0 -> metrics.outputTokens * 1000.0 / durationMs
                            else -> null
                        }
                        UsageDetailRow(L("生成速度", "Speed"), rate?.let { "${TurnMetrics.formatTokensPerSecond(it)} tok/s" } ?: "—")
                    }
                }
            } else {
                val firstToken = session.firstTokenMs
                val rate = session.tokensPerSecond
                Column(panel, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    UsageDetailRow(L("轮 / 步", "Turns / steps"), "${session.turns} / ${session.steps}")
                    if (session.llmMs > 0) UsageDetailRow(L("LLM 耗时", "LLM time"), TurnMetrics.formatWallDuration(session.llmMs))
                    firstToken?.let { UsageDetailRow(L("首字延迟", "First token"), TurnMetrics.formatDuration(it.toLong())) }
                    rate?.let { UsageDetailRow(L("生成速度", "Speed"), "${TurnMetrics.formatTokensPerSecond(it)} tok/s") }
                    UsageDetailRow(L("缓存命中", "Cache hit"), hit?.let { "$it%" } ?: "—")
                    UsageDetailRow(L("未命中缓存", "Uncached input"), TurnMetrics.formatExactTokens(metrics.inputTokens))
                    UsageDetailRow(L("缓存读取", "Cache read"), TurnMetrics.formatExactTokens(metrics.cacheReadTokens))
                    if (metrics.cacheWriteTokens > 0) UsageDetailRow(L("缓存写入", "Cache write"), TurnMetrics.formatExactTokens(metrics.cacheWriteTokens))
                    UsageDetailRow(L("输出", "Output"), TurnMetrics.formatExactTokens(metrics.outputTokens))
                }
            }
            if (total > 0) Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(L("Token 用量", "Token usage"), style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                    Text(if (session == null) TurnMetrics.formatExactTokens(total) else "${TurnMetrics.formatCompactTokens(total)} tok",
                        style = MaterialTheme.typography.headlineSmall, modifier = Modifier.clearAndSetSemantics { contentDescription = "$total tokens" })
                }
                val split = billed + metrics.outputTokens == total
                if (split) UsageBar(billed.toFloat() / total, c.blue, c.green)
                if (billed > 0 || metrics.outputTokens > 0) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    TokenLabel(L("输入", "Input"), billed, if (split) c.blue else null, detail = false)
                    TokenLabel(L("输出", "Output"), metrics.outputTokens, if (split) c.green else null, detail = false)
                }
            }
            if (hit != null) {
                XCardRowDivider(insetStart = 0.dp)
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(L("输入明细", "Input details"), style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        Text(L("缓存命中 $hit%", "Cache hit $hit%"), style = MaterialTheme.typography.labelMedium, color = c.blueStrong,
                            modifier = Modifier.background(c.blueSoft, CircleShape).padding(horizontal = 10.dp, vertical = 5.dp))
                    }
                    TokenLabel(L("缓存读取", "Cache read"), metrics.cacheReadTokens)
                    TokenLabel(L("缓存写入", "Cache write"), metrics.cacheWriteTokens)
                    TokenLabel(L("未命中缓存", "Uncached input"), metrics.inputTokens)
                }
            }
        }
    }
}

@Composable
private fun UsageBar(fraction: Float, color: Color, track: Color) {
    Box(Modifier.fillMaxWidth().height(7.dp).clip(CircleShape).background(track)) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(fraction.coerceIn(0f, 1f)).background(color))
    }
}

@Composable
private fun contextSegmentColor(key: String): Color {
    val c = LocalXColors.current
    return when (key) {
        "system" -> c.tertiary
        "tools" -> c.blue
        "skills" -> c.amber
        "mcp" -> c.green
        "subagent" -> c.blueStrong
        "messages" -> c.red
        else -> c.caption
    }
}

private fun contextRowLabel(key: String, en: Boolean): String = when (key) {
    "system" -> if (en) "System" else "系统"
    "tools" -> if (en) "Tools" else "工具"
    "skills" -> if (en) "Skills" else "技能"
    "mcp" -> "MCP"
    "subagent" -> if (en) "Subagents" else "子智能体"
    "messages" -> if (en) "Messages" else "消息"
    else -> key
}

@Composable
private fun UsageSegmentBar(session: SessionStats, occupancy: Int) {
    val c = LocalXColors.current
    val segments = session.contextSegments(occupancy)
    Box(
        Modifier.fillMaxWidth().height(7.dp).clip(CircleShape).background(c.caption.copy(alpha = 0.18f)),
    ) {
        Row(Modifier.fillMaxSize()) {
            segments.filter { it.width > 0f }.forEach { segment ->
                Box(Modifier.weight(segment.width).fillMaxHeight().background(contextSegmentColor(segment.key)))
            }
        }
    }
}

@Composable
private fun UsageDetailRow(label: String, value: String) {
    val c = LocalXColors.current
    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(label, style = MaterialTheme.typography.bodyMedium, color = c.secondary, modifier = Modifier.weight(1f))
        Text(value, style = MaterialTheme.typography.labelLarge, color = c.text)
    }
}

@Composable
private fun TokenLabel(label: String, count: Long, dot: Color? = null, detail: Boolean = true) {
    val c = LocalXColors.current
    Row(Modifier.semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        if (dot != null) Box(Modifier.size(8.dp).background(dot, CircleShape))
        Text(label, style = MaterialTheme.typography.bodyMedium, color = c.secondary)
        if (dot == null && detail) Spacer(Modifier.weight(1f))
        Text(TurnMetrics.formatExactTokens(count), style = MaterialTheme.typography.labelLarge)
    }
}
