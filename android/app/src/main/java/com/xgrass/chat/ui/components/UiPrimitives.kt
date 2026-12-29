@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package com.xgrass.chat.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.activity.compose.BackHandler
import android.view.WindowManager
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType

/** Low-contrast glass-like surface: solid fill + hairline + soft shadow. */
@Composable
fun XGlassSurface(
    modifier: Modifier = Modifier,
    shape: Shape = RoundedCornerShape(UiRadius.md),
    fill: Color? = null,
    border: Color? = null,
    shadowElevation: Dp = 2.dp,
    content: @Composable () -> Unit,
) {
    val c = LocalXColors.current
    val bg = fill ?: c.surface
    val edge = border ?: c.border
    Box(
        modifier
            .shadow(shadowElevation, shape, clip = false)
            .background(bg, shape)
            .border(UiRadius.hairline, edge, shape),
    ) { content() }
}

/**
 * Round icon key: 48dp touch target with a 44dp visual circle. The visual and
 * the touch area are kept separate so dense chrome never shrinks accessibility.
 */
@Composable
fun XRoundIconButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    visualSize: Dp = 44.dp,
    iconSize: Dp = 22.dp,
    fill: Color? = null,
    tint: Color? = null,
    border: Color? = null,
    touchSize: Dp = 48.dp,
) {
    val c = LocalXColors.current
    val bg = fill ?: c.surface
    val fg = tint ?: c.text
    Box(
        modifier
            .size(touchSize)
            .clip(CircleShape)
            .clickable(
                enabled = enabled,
                role = Role.Button,
                onClick = onClick,
            )
            .semantics { this.contentDescription = contentDescription },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .size(visualSize)
                .alpha(if (enabled) 1f else 0.45f)
                .shadow(1.dp, CircleShape, clip = false)
                .background(bg, CircleShape)
                .border(UiRadius.hairline, border ?: c.border, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = fg, modifier = Modifier.size(iconSize))
        }
    }
}

/** Round icon key without a glass fill, used inside cards and process rows. */
@Composable
fun XInlineIconButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    visualSize: Dp = 36.dp,
    iconSize: Dp = 20.dp,
    tint: Color? = null,
    fill: Color? = null,
    touchSize: Dp = 48.dp,
) {
    val c = LocalXColors.current
    Box(
        modifier
            .size(touchSize)
            .clip(CircleShape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { this.contentDescription = contentDescription },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .size(visualSize)
                .alpha(if (enabled) 1f else 0.4f)
                .background(fill ?: Color.Transparent, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = tint ?: c.tertiary, modifier = Modifier.size(iconSize))
        }
    }
}

/** Grouped settings card: radius 20, 16 page gutter, hairline border. */
@Composable
fun XGroupCard(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = LocalXColors.current
    Column(
        modifier
            .fillMaxWidth()
            .shadow(1.dp, RoundedCornerShape(UiRadius.lg), clip = false)
            .background(c.surface, RoundedCornerShape(UiRadius.lg))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.lg)),
        content = content,
    )
}

@Composable
fun XGroupTitle(text: String, modifier: Modifier = Modifier) {
    val c = LocalXColors.current
    Text(
        text,
        color = c.tertiary,
        style = XType.caption(),
        fontWeight = FontWeight.Medium,
        modifier = modifier.padding(start = 8.dp, bottom = 8.dp, top = 2.dp),
    )
}

/** Small metadata/status tag (radius 10). */
@Composable
fun XStatusTag(
    text: String,
    color: Color,
    background: Color,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier
            .background(background, RoundedCornerShape(UiRadius.sm))
            .padding(horizontal = 8.dp, vertical = 3.dp),
    ) {
        Text(text, color = color, fontSize = 11.sp, lineHeight = 15.sp, maxLines = 1, fontWeight = FontWeight.Medium)
    }
}

/** 32dp tinted round icon disc used by settings rows and sections. */
@Composable
fun SettingsIcon(
    icon: ImageVector,
    tint: Int = 0,
    danger: Boolean = false,
    tinted: Boolean = true,
) {
    val c = LocalXColors.current
    if (!tinted) {
        Box(Modifier.size(UiMetrics.settingsIcon.dp), contentAlignment = Alignment.Center) {
            Icon(
                icon,
                contentDescription = null,
                tint = if (danger) c.red else c.secondary,
                modifier = Modifier.size(UiMetrics.settingsLineGlyph.dp),
            )
        }
        return
    }
    val bg = if (danger) c.red.copy(alpha = 0.12f) else when ((tint % 6 + 6) % 6) {
        0 -> c.blueSoft
        1 -> c.green.copy(alpha = if (c.dark) 0.16f else 0.14f)
        2 -> c.amber.copy(alpha = if (c.dark) 0.16f else 0.14f)
        3 -> c.blue.copy(alpha = if (c.dark) 0.18f else 0.12f)
        4 -> c.red.copy(alpha = if (c.dark) 0.16f else 0.10f)
        else -> c.surfaceStrong
    }
    val fg = if (danger) c.red else when ((tint % 6 + 6) % 6) {
        0, 3 -> c.blue
        1 -> c.green
        2 -> c.amber
        4 -> c.red
        else -> c.secondary
    }
    Box(
        Modifier.size(UiMetrics.settingsIcon.dp).background(bg, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = null, tint = fg, modifier = Modifier.size(UiMetrics.settingsIconGlyph.dp))
    }
}

@Composable
fun XCardRowDivider(insetStart: Dp = UiMetrics.settingsInset.dp) {
    val c = LocalXColors.current
    Box(
        Modifier
            .fillMaxWidth()
            .padding(start = insetStart)
            .height(UiRadius.hairline)
            .background(c.border),
    )
}

/** Section hint / banner used across settings and connection pages. */
@Composable
fun XNoticeBanner(
    text: String,
    modifier: Modifier = Modifier,
    tone: NoticeTone = NoticeTone.Info,
) {
    val c = LocalXColors.current
    val (fg, bg, edge) = when (tone) {
        NoticeTone.Info -> Triple(c.blue, c.blueSoft, c.blueBorder)
        NoticeTone.Warn -> Triple(c.amber, c.amber.copy(alpha = 0.12f), c.amber.copy(alpha = 0.35f))
        NoticeTone.Danger -> Triple(c.red, c.red.copy(alpha = 0.10f), c.red.copy(alpha = 0.32f))
    }
    Box(
        modifier
            .fillMaxWidth()
            .background(bg, RoundedCornerShape(UiRadius.sm))
            .border(UiRadius.hairline, edge, RoundedCornerShape(UiRadius.sm))
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        Text(text, color = fg, style = XType.caption())
    }
}

enum class NoticeTone { Info, Warn, Danger }

/**
 * Unified dialog shell: radius 28, title 18/1.4, scrollable body, wrapped
 * actions. Keeps the outside-click / back cancel policy controlled by callers.
 */
@Composable
fun XDialogShell(
    title: String,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    onClose: (() -> Unit)? = null,
    dismissOnBackPress: Boolean = true,
    dismissOnClickOutside: Boolean = true,
    actions: @Composable (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = LocalXColors.current
    val density = LocalDensity.current
    val imeVisible = WindowInsets.ime.getBottom(density) > 0
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(
            // Handle back ourselves so the first press hides the IME.
            dismissOnBackPress = false,
            dismissOnClickOutside = dismissOnClickOutside,
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = true,
        ),
    ) {
        val dialogView = LocalView.current
        SideEffect {
            val window = (dialogView.parent as? DialogWindowProvider)?.window ?: return@SideEffect
            window.clearFlags(WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE)
            window.clearFlags(WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM)
            window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        }
        BackHandler(enabled = imeVisible || dismissOnBackPress) {
            if (imeVisible) {
                focusManager.clearFocus()
                keyboard?.hide()
            } else {
                onDismiss()
            }
        }
        Box(
            Modifier
                .fillMaxWidth()
                .imePadding()
                .padding(horizontal = 20.dp, vertical = 24.dp),
            contentAlignment = Alignment.Center,
        ) {
            Column(
                modifier
                    .widthIn(max = 420.dp)
                    .fillMaxWidth()
                    .shadow(12.dp, RoundedCornerShape(UiRadius.xl), clip = false)
                    .background(c.surface, RoundedCornerShape(UiRadius.xl))
                    .border(UiRadius.hairline, c.borderStrong, RoundedCornerShape(UiRadius.xl))
                    .padding(horizontal = 20.dp, vertical = 20.dp),
            ) {
                Row(
                    Modifier.fillMaxWidth().padding(bottom = if (onClose != null) 2.dp else 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        title,
                        style = XType.title18(),
                        color = c.text,
                        modifier = Modifier.weight(1f).padding(end = 8.dp),
                    )
                    if (onClose != null) {
                        XInlineIconButton(
                            icon = androidx.compose.material.icons.Icons.Outlined.Close,
                            contentDescription = "关闭",
                            onClick = onClose,
                            visualSize = 36.dp,
                            iconSize = 18.dp,
                            tint = c.secondary,
                        )
                    }
                }
                if (onClose != null) Spacer(Modifier.size(4.dp))
                val screenHeight = androidx.compose.ui.platform.LocalConfiguration.current.screenHeightDp
                Column(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(max = (screenHeight * 0.48f).dp)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                    content = content,
                )
                if (actions != null) {
                    Spacer(Modifier.size(16.dp))
                    FlowRow(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) { actions() }
                }
            }
        }
    }
}

@Composable
fun XDialogActionButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    danger: Boolean = false,
    enabled: Boolean = true,
) {
    val c = LocalXColors.current
    val bg = when {
        !enabled -> c.surfaceStrong
        danger -> c.red.copy(alpha = 0.12f)
        primary -> c.primary
        else -> Color.Transparent
    }
    val fg = when {
        !enabled -> c.caption
        danger -> c.red
        primary -> c.primaryForeground
        else -> c.secondary
    }
    val shape = RoundedCornerShape(UiRadius.sm)
    Box(
        modifier
            .heightIn(min = UiMetrics.touchTarget.dp)
            .clip(shape)
            .background(bg, shape)
            .then(if (!primary && !danger) Modifier.border(UiRadius.hairline, c.borderStrong, shape) else Modifier)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(text, color = fg, style = XType.base(14f, 1.4f, FontWeight.SemiBold), maxLines = 1)
    }
}

/** Empty / error / loading state with consistent hierarchy. */
@Composable
fun XStatusPane(
    text: String,
    modifier: Modifier = Modifier,
    title: String? = null,
    actionText: String? = null,
    onAction: (() -> Unit)? = null,
) {
    val c = LocalXColors.current
    Column(
        modifier
            .fillMaxWidth()
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        if (title != null) {
            Text(title, style = XType.title16(), color = c.text)
            Spacer(Modifier.size(8.dp))
        }
        Text(text, style = XType.body(), color = c.tertiary, textAlign = TextAlign.Center)
        if (actionText != null && onAction != null) {
            Spacer(Modifier.size(12.dp))
            XDialogActionButton(actionText, onAction, primary = true)
        }
    }
}


