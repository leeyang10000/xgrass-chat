package com.xgrass.chat.ui.components

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Storage
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.data.AssistantMetrics
import com.xgrass.chat.domain.TurnFooterTarget
import com.xgrass.chat.domain.TurnMetrics
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.XType
import kotlinx.coroutines.delay

/**
 * Turn-end row: copy reply on the left; on the right the database usage chip
 * showing this turn's compact token count. Tapping it opens the per-turn usage
 * dialog. Process expansion is controlled only by the process header.
 */
@Composable
fun ReplyActionRow(
    target: TurnFooterTarget,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    val clipboard = LocalClipboardManager.current
    var copied by remember(target.entryId) { mutableStateOf(false) }
    var usageOpen by remember(target.entryId) { mutableStateOf(false) }
    val metrics = target.metrics ?: AssistantMetrics()

    LaunchedEffect(copied) {
        if (copied) {
            delay(1400)
            copied = false
        }
    }

    Row(
        modifier
            .fillMaxWidth()
            .padding(top = 4.dp)
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        XInlineIconButton(
            icon = if (copied) Icons.Outlined.Check else Icons.Outlined.ContentCopy,
            contentDescription = if (copied) {
                if (en) "Copied" else "已复制"
            } else {
                if (en) "Copy reply" else "复制回复"
            },
            onClick = {
                if (!copied) {
                    clipboard.setText(AnnotatedString(target.text))
                    copied = true
                }
            },
            visualSize = UiMetrics.actionButtonVisual.dp,
            iconSize = UiMetrics.actionIcon.dp,
            tint = if (copied) c.blue else c.tertiary,
            touchSize = 48.dp,
        )
        Spacer(Modifier.weight(1f))
        val total = TurnMetrics.totalTokens(metrics)
        Row(
            Modifier
                .heightIn(min = UiMetrics.footnoteMinHeight.dp)
                .clickable(role = Role.Button) { usageOpen = true }
                .semantics {
                    contentDescription = if (en) {
                        "Turn usage, ${TurnMetrics.formatExactTokens(total)} tokens"
                    } else {
                        "本轮用量，${TurnMetrics.formatExactTokens(total)} tokens"
                    }
                }
                .padding(start = 8.dp, top = 4.dp, end = 8.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.End,
        ) {
            Icon(
                Icons.Outlined.Storage,
                contentDescription = null,
                tint = c.tertiary,
                modifier = Modifier.size(14.dp),
            )
            Spacer(Modifier.width(4.dp))
            Text(
                if (en) {
                    "Usage ${TurnMetrics.formatCompactTokens(total)} tok"
                } else {
                    "用量 ${TurnMetrics.formatCompactTokens(total)} tok"
                },
                color = c.tertiary,
                fontSize = 12.sp,
                lineHeight = 16.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }

    if (usageOpen) {
        TurnUsageDialog(
            metrics = metrics,
            durationMs = target.durationMs,
            onDismiss = { usageOpen = false },
        )
    }
}

@Composable
private fun TurnUsageDialog(
    metrics: AssistantMetrics,
    durationMs: Long,
    onDismiss: () -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    val total = TurnMetrics.totalTokens(metrics)
    val billedInput = TurnMetrics.billedInputTokens(metrics)
    val cacheRead = metrics.cacheReadTokens.coerceAtLeast(0)
    val output = metrics.outputTokens.coerceAtLeast(0)
    val cacheHit = TurnMetrics.cacheHitPercent(cacheRead, billedInput) ?: "0"
    val route = listOf(metrics.provider.orEmpty(), metrics.model.orEmpty())
        .map { it.trim() }
        .filter { it.isNotEmpty() }
        .joinToString(" / ")
    val decodeMs = metrics.decodeMs
    val totalMs = durationMs.takeIf { it > 0 }
    val tokensPerSecond: Double? = when {
        decodeMs != null -> if (decodeMs > 0) output.toDouble() / (decodeMs / 1000.0) else 0.0
        totalMs != null -> output.toDouble() / (totalMs / 1000.0)
        else -> null
    }
    fun L(zh: String, enText: String) = if (en) enText else zh

    XDialogShell(
        title = L("本轮用量", "Turn usage"),
        onDismiss = onDismiss,
        onClose = onDismiss,
        actions = {
            XDialogActionButton(
                text = L("关闭", "Close"),
                onClick = onDismiss,
                primary = true,
            )
        },
    ) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Outlined.Storage, contentDescription = null, tint = c.secondary, modifier = Modifier.size(14.dp))
            Spacer(Modifier.width(6.dp))
            Text(
                L("总 Token", "Total"),
                style = XType.caption(),
                color = c.secondary,
                modifier = Modifier.weight(1f),
            )
            Text(
                "${TurnMetrics.formatExactTokens(total)} tok",
                style = XType.base(14f, 1.4f, FontWeight.SemiBold),
                color = c.text,
            )
        }
        Box(Modifier.fillMaxWidth().padding(vertical = 2.dp)) {
            XCardRowDivider(insetStart = 0.dp)
        }
        if (route.isNotEmpty()) {
            UsageRow(L("供应商 / 模型", "Provider / model"), route)
        }
        UsageRow(L("缓存命中率", "Cache hit"), "$cacheHit%")
        UsageRow(L("未缓存输入", "Uncached input"), TurnMetrics.formatExactTokens(metrics.inputTokens))
        UsageRow(L("缓存读取", "Cache read"), TurnMetrics.formatExactTokens(cacheRead))
        UsageRow(L("输出", "Output"), TurnMetrics.formatExactTokens(output))
        UsageRow(L("计费输入", "Input"), TurnMetrics.formatExactTokens(billedInput))
        UsageRow(L("总 Token", "Total"), TurnMetrics.formatExactTokens(total))
        UsageRow(
            L("总耗时", "Total time"),
            totalMs?.let { TurnMetrics.formatDuration(it) } ?: "—",
        )
        UsageRow(
            L("首 Token 时间", "First token"),
            metrics.firstTokenMs?.let { TurnMetrics.formatDuration(it) } ?: "—",
        )
        if (decodeMs != null) {
            UsageRow(L("解码耗时", "Decode time"), TurnMetrics.formatDuration(decodeMs))
        }
        UsageRow(
            L("生成速率", "Generation"),
            tokensPerSecond?.let { "${TurnMetrics.formatTokensPerSecond(it)} t/s" } ?: "—",
        )
    }
}

@Composable
private fun UsageRow(label: String, value: String) {
    val c = LocalXColors.current
    Row(
        Modifier.fillMaxWidth().padding(vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = XType.caption(),
            color = c.tertiary,
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.width(12.dp))
        Text(
            value,
            style = XType.body(),
            color = c.text,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
