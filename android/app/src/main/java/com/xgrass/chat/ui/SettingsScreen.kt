package com.xgrass.chat.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material.icons.outlined.Extension
import androidx.compose.material.icons.outlined.GraphicEq
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Memory
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.HarnessApi
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.PaletteId
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.XDialogActionButton
import com.xgrass.chat.ui.components.XDialogShell
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.XStatusPane
import com.xgrass.chat.ui.components.showAppToast

internal enum class SettingsPage(val title: String, val icon: ImageVector, val requiresNode: Boolean = true) {
    Appearance("外观", Icons.Outlined.Palette, false),
    Models("模型", Icons.Outlined.Memory),
    Search("搜索", Icons.Outlined.Search),
    General("通用", Icons.Outlined.Settings),
    Voice("语音助手", Icons.Outlined.GraphicEq, false),
    Auth("鉴权", Icons.Outlined.Key, false),
    Browser("浏览器", Icons.Outlined.Language),
    Desktop("桌面", Icons.Outlined.Computer),
    Proxy("代理", Icons.Outlined.Link),
    Skills("技能", Icons.Outlined.Extension),
    Mcp("MCP", Icons.Outlined.Build),
    Notifications("后台提醒", Icons.Outlined.Notifications, false),
    About("关于", Icons.Outlined.Info, false),
    Opensource("开源", Icons.Outlined.Description, false),
}

@Composable
fun SettingsScreen(container: AppContainer, onClose: () -> Unit) {
    val session by container.nodeManager.info.collectAsState()
    key(session?.generation) {
        var page by remember { mutableStateOf<SettingsPage?>(null) }
        val scroll = rememberScrollState()
        val back: () -> Unit = { page = null }
        val current = page
        if (current == null) {
            BackHandler(onBack = onClose)
            val c = LocalXColors.current
            Column(Modifier.fillMaxSize().background(c.bg).navigationBarsPadding()) {
                TopBar(title = "设置", subtitle = session?.let { "正在配置：${it.label}" }, onBack = onClose) {
                    XInlineIconButton(Icons.Outlined.Close, "关闭设置", onClose, tint = c.secondary)
                }
                Column(
                    Modifier.fillMaxSize().verticalScroll(scroll).padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(18.dp),
                ) {
                    session?.let { node ->
                        Row(
                            Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(UiRadius.md)).padding(12.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(Icons.Outlined.Dns, null, tint = c.blue)
                            Column(Modifier.weight(1f)) {
                                Text(node.label, color = c.text, style = MaterialTheme.typography.titleSmall)
                                val relay = container.nodeManager.current()?.takeIf { it.generation == node.generation }?.relayAccess != null
                                Text(if (relay) "账号节点 · 中继可用" else node.source, color = c.tertiary, style = MaterialTheme.typography.labelSmall)
                            }
                        }
                    }
                    SettingsGroup(radius = UiRadius.lg) {
                        SettingsPage.entries.forEachIndexed { index, item ->
                            if (index > 0) XCardRowDivider(14.dp)
                            val enabled = !item.requiresNode || session != null
                            Row(
                                Modifier.fillMaxWidth().heightIn(min = 52.dp).alpha(if (enabled) 1f else 0.55f)
                                    .clickable(enabled = enabled, role = Role.Button) { page = item }
                                    .padding(horizontal = 14.dp, vertical = 10.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Box(Modifier.size(32.dp).background(c.blueSoft, RoundedCornerShape(9.dp)), contentAlignment = Alignment.Center) {
                                    Icon(item.icon, null, Modifier.size(18.dp), tint = c.blue)
                                }
                                Text(item.title, Modifier.weight(1f), color = c.text, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                                if (!enabled) Text("需连接节点", color = c.tertiary, style = MaterialTheme.typography.labelSmall)
                                Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, Modifier.size(18.dp), tint = c.caption)
                            }
                        }
                    }
                    Text(
                        session?.let { "节点设置保存在「${it.label}」上，会影响使用同一节点的其他客户端。语音助手只保存在本机，不会同步。" }
                            ?: "鉴权、外观、语音助手、后台提醒与关于可离线查看；语音助手只保存在本机。其余设置需要连接节点。",
                        color = c.tertiary, style = MaterialTheme.typography.labelSmall,
                    )
                }
            }
        } else when (current) {
            SettingsPage.Auth -> SettingsSubScaffold(current.title, null, back) { AuthContent(container) }
            SettingsPage.Appearance -> AppearancePage(container, back)
            SettingsPage.Models -> ModelsPage(container, session, back)
            SettingsPage.Search -> SearchPage(container, session, back)
            SettingsPage.General -> GeneralPage(container, session, back)
            SettingsPage.Voice -> VoicePage(container, session, back)
            SettingsPage.Browser -> BrowserPage(container, session, back)
            SettingsPage.Desktop -> DesktopPage(container, session, back)
            SettingsPage.Proxy -> ProxyPage(container, session, back)
            SettingsPage.Skills -> SkillsPage(container, session, back)
            SettingsPage.Mcp -> McpPage(container, session, back)
            SettingsPage.Notifications -> NotificationsPage(container, back)
            SettingsPage.About -> AboutPage(container, session, back)
            SettingsPage.Opensource -> OpensourcePage(back)
        }
    }
}

@Composable
private fun OpensourcePage(onBack: () -> Unit) {
    val context = LocalContext.current
    val text = remember {
        runCatching {
            context.assets.open("THIRD_PARTY_NOTICES.md").bufferedReader().use { it.readText() }
        }.getOrDefault("Third-party notices unavailable.")
    }
    SettingsSubScaffold("开源许可", null, onBack) {
        SettingsPageScroll {
            SettingsGroup {
                Text(
                    text,
                    color = LocalXColors.current.text,
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(14.dp),
                )
            }
            Text(
                "Geist 字体按 SIL OFL 1.1 分发；许可证全文与第三方声明随安装包打包。",
                color = LocalXColors.current.tertiary,
                style = MaterialTheme.typography.labelSmall,
            )
        }
    }
}

@Composable
internal fun SettingsSubScaffold(
    title: String,
    session: SessionInfo?,
    onBack: () -> Unit,
    content: @Composable () -> Unit,
) {
    val c = LocalXColors.current
    BackHandler(onBack = onBack)
    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        TopBar(title = title, subtitle = session?.let { "正在配置：${it.label}" }, onBack = onBack)
        Box(Modifier.fillMaxSize()) { content() }
    }
}

@Composable
internal fun SettingsPageScroll(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier
            .fillMaxSize()
            .dismissKeyboardOnTap()
            .verticalScroll(rememberScrollState())
            .padding(16.dp)
            .padding(bottom = 30.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp), content = content,
    )
}

@Composable
internal fun SettingsGroup(
    modifier: Modifier = Modifier,
    radius: Dp = UiRadius.group,
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(radius)
    Column(modifier.fillMaxWidth().clip(shape).background(c.surface).border(UiRadius.hairline, c.border, shape), content = content)
}

@Composable
internal fun SettingsInfoLine(label: String, value: String, onClick: (() -> Unit)? = null) {
    val c = LocalXColors.current
    val action = if (onClick == null) Modifier else Modifier.heightIn(min = 48.dp).clickable(role = Role.Button, onClick = onClick)
    Row(Modifier.fillMaxWidth().then(action).padding(horizontal = 14.dp, vertical = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, color = c.secondary, style = MaterialTheme.typography.bodyMedium)
        Text(value, Modifier.weight(1f), color = c.text, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.End)
        if (onClick != null) Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, Modifier.size(16.dp), tint = c.caption)
    }
}

@Composable
internal fun SettingsAction(label: String, enabled: Boolean, danger: Boolean = false, onClick: () -> Unit) {
    val c = LocalXColors.current
    Box(Modifier.widthIn(min = 48.dp).heightIn(min = 48.dp).clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center) {
        Text(label, style = MaterialTheme.typography.bodySmall, color = if (!enabled) c.caption else if (danger) c.red else c.blue)
    }
}

@Composable
internal fun SettingsActionRow(
    title: String,
    hint: String,
    action: String,
    enabled: Boolean = true,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(title, color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
            Text(hint, color = c.tertiary, style = MaterialTheme.typography.bodySmall)
        }
        SettingsAction(action, enabled = enabled, danger = danger, onClick = onClick)
    }
}

@Composable
internal fun SettingsSectionHeader(
    title: String,
    action: String? = null,
    enabled: Boolean = true,
    onAction: (() -> Unit)? = null,
) {
    val c = LocalXColors.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f), color = c.text)
        if (action != null && onAction != null) {
            Text(
                action,
                color = if (enabled) c.blue else c.caption,
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.Medium,
                modifier = Modifier
                    .heightIn(min = 48.dp)
                    .clickable(enabled = enabled, role = Role.Button, onClick = onAction)
                    .padding(horizontal = 4.dp, vertical = 12.dp),
            )
        }
    }
}

@Composable
internal fun SettingsEmptyState(title: String, hint: String) {
    val c = LocalXColors.current
    Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(title, color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
        Text(hint, color = c.tertiary, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
internal fun LoadingPane(error: String?, onRetry: () -> Unit) {
    val c = LocalXColors.current
    if (error == null) {
        Row(Modifier.fillMaxWidth().padding(vertical = 36.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally)) {
            CircularProgressIndicator(Modifier.size(18.dp), color = c.blue, strokeWidth = 2.dp)
            Text("正在加载…", color = c.tertiary, style = MaterialTheme.typography.bodyMedium)
        }
    } else {
        XStatusPane(text = error.ifBlank { "请检查节点连接后重试。" }, title = "加载失败", actionText = "重试",
            onAction = onRetry, modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()))
    }
}

private fun LayoutCoordinates?.windowCenter(): Offset? {
    val coords = this ?: return null
    if (!coords.isAttached) return null
    return coords.localToWindow(Offset(coords.size.width / 2f, coords.size.height / 2f))
}

@Composable
internal fun SettingsSelectRow(
    title: String,
    options: List<Pair<String, String>>,
    value: String,
    enabled: Boolean = true,
    hint: String? = null,
    onSelect: (String) -> Unit,
    onSelectAt: ((String, Offset?) -> Unit)? = null,
) {
    val c = LocalXColors.current
    var picking by remember { mutableStateOf(false) }
    var coordinates by remember { mutableStateOf<LayoutCoordinates?>(null) }
    val label = options.firstOrNull { it.first == value }?.second ?: value
    Row(
        Modifier
            .fillMaxWidth()
            .onGloballyPositioned { coordinates = it }
            .clickable(enabled = enabled, role = Role.Button) { picking = true }
            .padding(horizontal = 14.dp, vertical = 12.dp)
            .heightIn(min = 44.dp)
            .alpha(if (enabled) 1f else 0.55f),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
            if (hint != null) {
                Text(hint, color = c.tertiary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(top = 3.dp))
            }
        }
        Text(
            label,
            color = c.secondary,
            style = MaterialTheme.typography.bodyMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.widthIn(max = 148.dp),
        )
        Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, contentDescription = null, Modifier.size(18.dp), tint = c.caption)
    }
    if (picking && enabled) {
        SettingsWheelPickerSheet(
            options = options,
            value = value,
            onDismiss = { picking = false },
            onConfirm = { next ->
                picking = false
                if (next != value) {
                    if (onSelectAt != null) onSelectAt(next, coordinates.windowCenter())
                    else onSelect(next)
                }
            },
        )
    }
}

@Composable
internal fun FieldLabel(text: String, hint: String? = null) {
    val c = LocalXColors.current
    Column(Modifier.padding(bottom = 6.dp)) {
        Text(text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, color = c.text)
        if (hint != null) Text(hint, color = c.tertiary, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
internal fun ConfirmDialog(
    title: String,
    text: String,
    confirmLabel: String,
    danger: Boolean = false,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    val c = LocalXColors.current
    XDialogShell(
        title = title,
        onDismiss = onDismiss,
        actions = {
            XDialogActionButton(text = "取消", onClick = onDismiss)
            XDialogActionButton(text = confirmLabel, onClick = onConfirm, primary = !danger, danger = danger)
        },
    ) {
        Text(text, color = c.secondary, style = MaterialTheme.typography.bodyMedium)
    }
}

internal suspend fun refreshMeta(container: AppContainer) {
    try {
        val raw = container.settingsRepository.getMeta()
        container.nodeManager.updateMeta(HarnessApi.validateMeta(raw))
    } catch (_: Throwable) {
    }
}

internal fun themeLabel(theme: String): String = when (theme) {
    "light" -> "亮色"
    "dark" -> "暗色"
    else -> "跟随系统"
}

@Composable
private fun AppearancePage(container: AppContainer, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val appearance by container.appearance.state.collectAsState()
    val reveal = LocalThemeRevealController.current
    val systemDark = isSystemInDarkTheme()
    var busy by remember { mutableStateOf(false) }

    DisposableEffect(reveal) { onDispose { reveal.onAppearancePageLeft() } }

    fun set(field: String, value: Any, origin: Offset? = null) {
        reveal.select(
            field = field, value = value, originWindow = origin?.let { RevealPoint(it.x, it.y) }, systemDark = systemDark,
            write = {
                busy = true
                try {
                    container.appearance.setAppearance(field, value)
                } finally {
                    busy = false
                }
                // Mirror visual appearance to the connected node so built-in apps follow the host snapshot.
                if (field == "theme" || field == "palette" || field == "locale" || field == "fontSize") {
                    val wire: Any = if (value is PaletteId) value.wire else value
                    runCatching {
                        container.settingsRepository.applyAppearance(Json.obj(field to wire))
                    }
                }
                null
            },
            reportError = { message -> showAppToast(context, message) },
        )
    }

    SettingsSubScaffold("外观", null, onBack) {
        SettingsPageScroll {
            Text("外观保存在本机，并同步到当前节点，内置应用会跟随主题、配色与字号。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            SettingsGroup {
                SettingsSelectRow(
                    title = "主题",
                    options = listOf("system" to "跟随系统", "light" to "亮色", "dark" to "暗色"),
                    value = appearance.theme,
                    enabled = !busy,
                    onSelect = { set("theme", it) },
                    onSelectAt = { value, center -> set("theme", value, center) },
                )
                XCardRowDivider(14.dp)
                SettingsSelectRow(
                    title = "语言",
                    options = listOf("zh" to "中文", "en" to "English"),
                    value = appearance.locale,
                    enabled = !busy,
                    onSelect = { set("locale", it) },
                )
                XCardRowDivider(14.dp)
                Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("界面字号", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, color = c.text)
                    XInlineIconButton(Icons.Outlined.Remove, "减小界面字号", { set("fontSize", appearance.fontSize - 1) },
                        enabled = !busy && appearance.fontSize > 12, visualSize = 44.dp, tint = c.text, fill = c.bgSoft)
                    Text("${appearance.fontSize}", Modifier.widthIn(min = 28.dp), textAlign = TextAlign.Center, style = MaterialTheme.typography.titleMedium, color = c.text)
                    XInlineIconButton(Icons.Outlined.Add, "增大界面字号", { set("fontSize", appearance.fontSize + 1) },
                        enabled = !busy && appearance.fontSize < 20, visualSize = 44.dp, tint = c.text, fill = c.bgSoft)
                }
                XCardRowDivider(14.dp)
                SettingsSelectRow(
                    title = "聊天字号",
                    hint = "调整对话正文与内置应用的文字大小。",
                    options = com.xgrass.chat.data.AppearanceDefaults.CHAT_FONT_SIZES.map { it.toString() to "$it px" },
                    value = appearance.chatFontSize.toString(),
                    enabled = !busy,
                    onSelect = { set("chatFontSize", it.toInt()) },
                )
            }
            SettingsGroup {
                Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text("配色", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                    PaletteGrid(appearance.palette, !busy) { palette, center -> set("palette", palette.wire, center) }
                }
            }
            SettingsGroup {
                Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("预览", color = c.tertiary, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
                    Text("示例消息随设置实时预览", style = XType.chatBody(appearance.chatFontSize / UiMetrics.chatTextSize), color = c.userBubbleForeground,
                        modifier = Modifier.align(Alignment.End).background(c.userBubble, RoundedCornerShape(UiMetrics.userBubbleRadius.dp)).padding(horizontal = 16.dp, vertical = 9.dp))
                    Text(
                        "Xgrass 节点回复使用正文样式，支持 Markdown 流式输出。",
                        style = XType.chatBody(appearance.chatFontSize / UiMetrics.chatTextSize),
                        color = c.text,
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(c.surfaceStrong, RoundedCornerShape(UiRadius.bubble))
                            .padding(
                                horizontal = UiMetrics.userBubblePaddingH.dp,
                                vertical = UiMetrics.userBubblePaddingV.dp,
                            ),
                    )
                }
            }
            Text("界面字号控制顶部栏、设置与内置应用（12–20）。聊天字号只影响对话正文（12–18，默认 15）。",
                style = MaterialTheme.typography.bodySmall, color = c.tertiary)
        }
    }
}

@Composable
private fun PaletteGrid(selected: PaletteId, enabled: Boolean, onSelect: (PaletteId, Offset?) -> Unit) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.group)
    val swatch = RoundedCornerShape(UiRadius.xs)
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val columns = ((maxWidth + 10.dp) / 98.dp).toInt().coerceIn(1, PaletteId.entries.size)
        Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            for (row in PaletteId.entries.chunked(columns)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    for (palette in row) {
                        var coordinates by remember(palette) { mutableStateOf<LayoutCoordinates?>(null) }
                        val active = selected == palette
                        Column(
                            Modifier.weight(1f).onGloballyPositioned { coordinates = it }.clip(shape)
                                .background(if (active) c.blueSoft else c.bgSoft)
                                .border(UiRadius.hairline, if (active) c.blueBorder else c.border, shape)
                                .selectable(active, enabled, Role.RadioButton) { if (!active) onSelect(palette, coordinates.windowCenter()) }
                                .padding(vertical = 8.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp), horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                for (dark in listOf(false, true)) {
                                    val colors = remember(palette, dark) { buildColors(dark, palette) }
                                    Box(Modifier.size(26.dp).background(colors.bg, swatch).border(UiRadius.hairline, c.border, swatch)
                                        .padding(6.dp).background(colors.blue.copy(alpha = 0.85f), swatch))
                                }
                            }
                            Text(palette.labelZh, color = if (active) c.blue else c.secondary, style = MaterialTheme.typography.bodySmall,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                    repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
}
