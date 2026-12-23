package com.xgrass.chat.ui.components

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.TextFields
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
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.domain.TurnFooterTarget
import com.xgrass.chat.domain.turnFootnoteLabel
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.XType
import kotlinx.coroutines.delay

internal fun sharePlainText(context: Context, text: String): Result<Unit> = runCatching {
    val send = Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_TEXT, text)
    }
    val chooser = Intent.createChooser(send, "分享").apply {
        if (context !is android.app.Activity) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
    context.startActivity(chooser)
}

/**
 * Turn-end row: copy, system share, select text on the left; theFootnote on
 * the right (only real duration / real tool count / real process toggle).
 */
@Composable
fun ReplyActionRow(
    target: TurnFooterTarget,
    processExpanded: Boolean,
    onToggleProcess: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    var copied by remember(target.entryId) { mutableStateOf(false) }
    var selecting by remember(target.entryId) { mutableStateOf(false) }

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
            .padding(horizontal = 4.dp), // 8 visual padding via 4 + touch/visual margin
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
        XInlineIconButton(
            icon = Icons.Outlined.Share,
            contentDescription = if (en) "Share reply" else "分享回复",
            onClick = {
                sharePlainText(context, target.text).onFailure {
                    showAppToast(
                        context,
                        if (it is ActivityNotFoundException) {
                            if (en) "No app can share text" else "没有可用于分享的应用"
                        } else {
                            if (en) "Unable to share" else "无法分享"
                        },
                    )
                }
            },
            visualSize = UiMetrics.actionButtonVisual.dp,
            iconSize = UiMetrics.actionIcon.dp,
            tint = c.tertiary,
            touchSize = 48.dp,
        )
        XInlineIconButton(
            icon = Icons.Outlined.TextFields,
            contentDescription = if (en) "Select text" else "选择文字",
            onClick = { selecting = true },
            visualSize = UiMetrics.actionButtonVisual.dp,
            iconSize = UiMetrics.actionIcon.dp,
            tint = c.tertiary,
            touchSize = 48.dp,
        )
        Spacer(Modifier.width(4.dp))
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            TurnFootnote(
                target = target,
                processExpanded = processExpanded,
                onToggleProcess = onToggleProcess,
                locale = locale,
            )
        }
    }

    if (selecting) {
        SelectionPanel(
            text = target.text,
            onDismiss = { selecting = false },
        )
    }
}

@Composable
private fun TurnFootnote(
    target: TurnFooterTarget,
    processExpanded: Boolean,
    onToggleProcess: () -> Unit,
    locale: String,
) {
    val c = LocalXColors.current
    val en = locale == "en"
    val label = turnFootnoteLabel(target.durationMs, target.toolSteps, locale)
    if (!target.hasProcess && label.isBlank()) return
    val clickable = target.hasProcess
    Row(
        Modifier
            .heightIn(min = UiMetrics.footnoteMinHeight.dp)
            .then(
                if (clickable) {
                    Modifier
                        .clickable(role = Role.Button, onClick = onToggleProcess)
                        .semantics {
                            contentDescription = if (en) {
                                "${label.ifBlank { "Process" }}, ${if (processExpanded) "collapse" else "expand"} process"
                            } else {
                                "${label.ifBlank { "过程" }}，${if (processExpanded) "折叠" else "展开"}过程"
                            }
                        }
                } else Modifier.semantics {
                    contentDescription = label
                }
            )
            .padding(start = 8.dp, top = 4.dp, end = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.End,
    ) {
        if (label.isNotBlank()) {
            Text(
                label,
                color = c.tertiary,
                fontSize = 12.sp,
                lineHeight = 16.sp,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
        }
        if (target.hasProcess) {
            if (label.isNotBlank()) Spacer(Modifier.width(2.dp))
            Icon(
                Icons.Outlined.ChevronRight,
                contentDescription = null,
                tint = c.tertiary,
                modifier = Modifier
                    .size(16.dp)
                    .rotate(if (processExpanded) 90f else 0f),
            )
        }
    }
}

@Composable
private fun SelectionPanel(text: String, onDismiss: () -> Unit) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    XDialogShell(
        title = if (en) "Select text" else "选择文字",
        onDismiss = onDismiss,
        actions = {
            XDialogActionButton(
                text = if (en) "Close" else "关闭",
                onClick = onDismiss,
                primary = true,
            )
        },
    ) {
        Box(
            Modifier
                .fillMaxWidth()
                .heightIn(max = 420.dp)
                .verticalScroll(rememberScrollState()),
        ) {
            SelectionContainer {
                Text(
                    text,
                    color = c.text,
                    style = XType.chatBody(),
                    fontWeight = FontWeight.Normal,
                )
            }
        }
    }
}
