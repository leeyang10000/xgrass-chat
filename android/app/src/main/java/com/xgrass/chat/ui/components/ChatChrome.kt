package com.xgrass.chat.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Apps
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.Menu
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.ui.BrandMark
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType

enum class StatusTone { Ok, Progress, Warn, Danger, Idle }

data class StatusUi(val label: String, val tone: StatusTone)

fun connectionStatus(session: SessionInfo?, chat: ChatState, locale: String): StatusUi {
    val en = locale == "en"
    if (session == null) return StatusUi(if (en) "Not connected" else "未连接", StatusTone.Idle)
    return when (chat.streamStatus) {
        "open" -> StatusUi(if (en) "Connected" else "已连接", StatusTone.Ok)
        "connecting" -> StatusUi(if (en) "Connecting…" else "正在连接…", StatusTone.Progress)
        "reconnecting" -> StatusUi(if (en) "Reconnecting…" else "重连中…", StatusTone.Progress)
        "unauthorized" -> StatusUi(if (en) "Credential expired" else "凭据已失效", StatusTone.Danger)
        "forbidden" -> StatusUi(if (en) "Permission denied" else "权限不足", StatusTone.Danger)
        "idle" -> StatusUi(if (en) "Idle" else "等待连接", StatusTone.Warn)
        else -> StatusUi(chat.streamStatus, StatusTone.Warn)
    }
}

@Composable
fun StatusDot(tone: StatusTone, size: Int = 6) {
    val c = LocalXColors.current
    val color = when (tone) {
        StatusTone.Ok -> c.green
        StatusTone.Progress -> c.blue
        StatusTone.Warn -> c.amber
        StatusTone.Danger -> c.red
        StatusTone.Idle -> c.tertiary
    }
    Box(Modifier.size(size.dp).background(color, CircleShape))
}

/**
 * Floating chat chrome: 44dp round menu key + flexible title pill that opens
 * the connection panel. Space-tight layouts ellipsize the node name first;
 * the menu key never shrinks.
 */
@Composable
fun ChatTopBar(
    session: SessionInfo?,
    chat: ChatState,
    scrolledUnder: Boolean = false,
    onOpenDrawer: () -> Unit,
    onOpenConnection: () -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val status = connectionStatus(session, chat, locale)
    val nodeLabel = session?.label?.ifBlank { null } ?: status.label
    Column(Modifier.fillMaxWidth().background(c.bg)) {
        Row(
            Modifier
                .fillMaxWidth()
                .statusBarsPadding()
                .heightIn(min = UiMetrics.headerHeight.dp)
                .padding(start = 10.dp, end = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            XRoundIconButton(
                icon = Icons.Outlined.Menu,
                contentDescription = if (locale == "en") "Open navigation" else "打开导航",
                onClick = onOpenDrawer,
                visualSize = UiMetrics.headerKey.dp,
                iconSize = UiMetrics.headerIcon.dp,
            )
            Spacer(Modifier.width(6.dp))
            Box(
                Modifier
                    .weight(1f, fill = false)
                    .heightIn(min = 48.dp)
                    .clip(RoundedCornerShape(24.dp))
                    .clickable(role = Role.Button, onClick = onOpenConnection)
                    .semantics {
                        contentDescription = if (locale == "en") {
                            "Xgrass, $nodeLabel, ${status.label}. Open connection panel"
                        } else {
                            "Xgrass，$nodeLabel，${status.label}。打开连接面板"
                        }
                    },
                contentAlignment = Alignment.CenterStart,
            ) {
                Row(
                    Modifier
                        .heightIn(min = UiMetrics.titlePillMinHeight.dp)
                        .fillMaxWidth()
                        .background(c.surface, RoundedCornerShape(24.dp))
                        .border(UiRadius.hairline, c.border, RoundedCornerShape(24.dp))
                        .padding(horizontal = UiMetrics.titlePillPaddingHorizontal.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f, fill = false)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            BrandMark(16.dp)
                            Spacer(Modifier.width(5.dp))
                            Text(
                                "Xgrass",
                                color = c.text,
                                fontSize = 15.sp,
                                lineHeight = 20.sp,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            StatusDot(status.tone, size = 6)
                            Spacer(Modifier.width(5.dp))
                            Text(
                                nodeLabel,
                                color = if (status.tone == StatusTone.Danger) c.red else c.tertiary,
                                fontSize = 11.sp,
                                lineHeight = 14.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
        if (scrolledUnder) {
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(10.dp)
                    .background(Brush.verticalGradient(listOf(c.bg, c.bg.copy(alpha = 0f)))),
            )
        }
    }
}

/**
 * Modal lightweight left drawer for a connected chat: real current node,
 * account/session entries and the bottom identity bar. No fabricated history.
 */
@Composable
fun ChatDrawer(
    open: Boolean,
    container: AppContainer,
    session: SessionInfo?,
    chat: ChatState,
    onDismiss: () -> Unit,
    onOpenConnection: () -> Unit,
    onOpenApps: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val status = connectionStatus(session, chat, locale)
    val account by container.connections.account.collectAsState()
    val focusRequester = remember { FocusRequester() }

    BackHandler(enabled = open) { onDismiss() }
    LaunchedEffect(open) {
        if (open) runCatching { focusRequester.requestFocus() }
    }

    Box(Modifier.fillMaxSize()) {
        AnimatedVisibility(
            visible = open,
            enter = fadeIn(),
            exit = fadeOut(),
        ) {
            Box(
                Modifier
                    .fillMaxSize()
                    .background(c.overlay)
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = onDismiss,
                    ),
            )
        }
        AnimatedVisibility(
            visible = open,
            enter = slideInHorizontally { -it },
            exit = slideOutHorizontally { -it },
        ) {
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val windowWidth = maxWidth.value
                val leftInset = WindowInsets.safeDrawing
                    .asPaddingValues()
                    .calculateLeftPadding(LocalLayoutDirection.current)
                    .value
                val width = maxOf(0f, UiMetrics.drawerWidth(windowWidth, leftInset)).dp
                Column(
                    Modifier
                        .fillMaxHeight()
                        .width(width)
                        .focusRequester(focusRequester)
                        .focusable()
                        .background(c.surface, RoundedCornerShape(topEnd = UiRadius.xl, bottomEnd = UiRadius.xl))
                        .border(
                            UiRadius.hairline,
                            c.border,
                            RoundedCornerShape(topEnd = UiRadius.xl, bottomEnd = UiRadius.xl),
                        )
                        .padding(start = leftInset.dp)
                        .semantics { paneTitle = if (locale == "en") "Navigation drawer" else "导航抽屉" },
                ) {
                    Column(
                        Modifier
                            .weight(1f)
                            .fillMaxWidth()
                            .statusBarsPadding()
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp, vertical = 14.dp),
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            BrandMark(32.dp)
                            Spacer(Modifier.width(10.dp))
                            Column(Modifier.weight(1f)) {
                                Text(
                                    "Xgrass Chat",
                                    style = XType.title16(),
                                    color = c.text,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(
                                    if (locale == "en") "Connected node" else "当前节点",
                                    style = XType.caption(),
                                    color = c.tertiary,
                                )
                            }
                        }
                        Spacer(Modifier.height(16.dp))
                        // Current node summary (real node name + live stream status).
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .background(c.bgSoft, RoundedCornerShape(UiRadius.md))
                                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                                .padding(12.dp),
                        ) {
                            Text(
                                session?.label?.ifBlank { session.harnessId?.takeLast(8) ?: "" } ?: "—",
                                color = c.text,
                                style = XType.base(14f, 1.45f, FontWeight.SemiBold),
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Spacer(Modifier.height(4.dp))
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                StatusDot(status.tone, size = 6)
                                Spacer(Modifier.width(6.dp))
                                Text(status.label, style = XType.caption(), color = c.tertiary)
                            }
                            if (!session?.model.isNullOrBlank()) {
                                Spacer(Modifier.height(4.dp))
                                Text(
                                    session?.model.orEmpty(),
                                    style = XType.caption(),
                                    color = c.secondary,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                        Spacer(Modifier.height(12.dp))
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .background(c.bgSoft, RoundedCornerShape(UiRadius.lg))
                                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.lg)),
                        ) {
                            DrawerEntry(
                                icon = Icons.Outlined.Person,
                                title = if (locale == "en") "Account & devices" else "账号与设备",
                                subtitle = account.user?.email?.takeIf { it.isNotBlank() }
                                    ?: if (locale == "en") "Not signed in" else "未登录账号",
                                onClick = onOpenConnection,
                            )
                            XCardRowDivider()
                            DrawerEntry(
                                icon = Icons.Outlined.Computer,
                                title = if (locale == "en") "Connection & node" else "连接与节点管理",
                                subtitle = if (locale == "en") "LAN, relay, manual key" else "局域网、中继、手填 Key",
                                onClick = onOpenConnection,
                            )
                        }
                    }
                    DrawerIdentityBar(
                        session = session,
                        status = status,
                        locale = locale,
                        onOpenConnection = onOpenConnection,
                        onOpenApps = onOpenApps,
                        onOpenSettings = onOpenSettings,
                    )
                }
            }
        }
    }
}

@Composable
private fun DrawerEntry(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    title: String,
    subtitle: String,
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 64.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(32.dp).background(c.blueSoft, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = c.blue, modifier = Modifier.size(18.dp))
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(title, style = XType.base(15f, 1.4f), color = c.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(1.dp))
            Text(subtitle, style = XType.caption(), color = c.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Spacer(Modifier.width(4.dp))
        Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(20.dp))
    }
}

/**
 * Bottom identity bar from the reference `IdentityBar`: flexible node pill,
 * then apps, then rightmost settings. Visual geometry 44 tall with 8 gaps;
 * touch targets remain 48x48 (2dp visual margin folded into outer padding).
 */
@Composable
fun DrawerIdentityBar(
    session: SessionInfo?,
    status: StatusUi,
    locale: String,
    onOpenConnection: () -> Unit,
    onOpenApps: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .navigationBarsPadding()
            .background(c.surface),
    ) {
        Box(Modifier.fillMaxWidth().height(UiRadius.hairline).background(c.border))
        Row(
            Modifier
                .fillMaxWidth()
                .padding(
                    start = (UiMetrics.identityBarStart - 2f).dp,
                    end = (UiMetrics.identityBarEnd - 2f).dp,
                    top = (UiMetrics.identityBarTop - 2f).dp,
                    bottom = (UiMetrics.identityBarBottom - 2f).dp,
                ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Touch 48, visual 44 (44x48 centered; width fill). Visual left
            // starts at outer 8 + 2 = 10.
            Box(
                Modifier
                    .weight(1f)
                    .height(48.dp)
                    .clip(RoundedCornerShape(24.dp))
                    .clickable(role = Role.Button, onClick = onOpenConnection),
                contentAlignment = Alignment.Center,
            ) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .height(44.dp)
                        .padding(horizontal = 2.dp)
                        .background(c.bgSoft, RoundedCornerShape(22.dp))
                        .border(UiRadius.hairline, c.border, RoundedCornerShape(22.dp))
                        .padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        Modifier.size(36.dp).background(c.blueSoft, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(Icons.Outlined.Computer, contentDescription = null, tint = c.blue, modifier = Modifier.size(19.dp))
                    }
                    Spacer(Modifier.width(8.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            session?.label?.ifBlank { null } ?: if (locale == "en") "Node" else "节点",
                            color = c.text,
                            style = XType.base(13f, 1.3f, FontWeight.SemiBold),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            StatusDot(status.tone, size = 5)
                            Spacer(Modifier.width(4.dp))
                            Text(
                                status.label,
                                color = c.tertiary,
                                style = XType.micro(),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                    Spacer(Modifier.width(4.dp))
                    Icon(Icons.Outlined.ExpandMore, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
                }
            }
            Spacer(Modifier.width(4.dp))
            XRoundIconButton(
                icon = Icons.Outlined.Apps,
                contentDescription = if (locale == "en") "Apps" else "应用",
                onClick = onOpenApps,
                visualSize = UiMetrics.identityBarKey.dp,
                iconSize = 22.dp,
            )
            Spacer(Modifier.width(4.dp))
            XRoundIconButton(
                icon = Icons.Outlined.Settings,
                contentDescription = if (locale == "en") "Settings" else "设置",
                onClick = onOpenSettings,
                visualSize = UiMetrics.identityBarKey.dp,
                iconSize = 22.dp,
            )
        }
    }
}
