package com.xgrass.chat.ui

import android.Manifest
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.Extension
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.google.gson.JsonObject
import com.xgrass.chat.AppContainer
import com.xgrass.chat.BuildConfig
import com.xgrass.chat.data.AppearanceDefaults
import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.data.ChatController
import com.xgrass.chat.data.HarnessApi
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.NodeMeta
import com.xgrass.chat.data.PaletteId
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.int
import com.xgrass.chat.data.intOrNull
import com.xgrass.chat.data.str
import com.xgrass.chat.data.strOrNull
import com.xgrass.chat.notify.LocalNotificationManager
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.XDialogActionButton
import com.xgrass.chat.ui.components.XDialogShell
import com.xgrass.chat.ui.components.XGroupCard
import com.xgrass.chat.ui.components.XGroupTitle
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.XNoticeBanner
import com.xgrass.chat.ui.components.XStatusPane
import com.xgrass.chat.ui.components.showAppToast
import kotlinx.coroutines.launch

private enum class SettingsPage(val title: String) {
    Auth("鉴权"), Appearance("外观"), Models("模型"), Search("搜索"), General("通用"), Browser("浏览器"),
    Desktop("桌面"), Proxy("代理"), Skills("技能"), Mcp("MCP"), Notifications("后台提醒"), About("关于"),
}

@Composable
fun SettingsScreen(container: AppContainer, onClose: () -> Unit) {
    val c = LocalXColors.current
    val session by container.nodeManager.info.collectAsState()
    val appearance by container.appearance.state.collectAsState()
    var page by remember { mutableStateOf<SettingsPage?>(null) }
    val directoryScroll = rememberScrollState()

    // Switching nodes discards stale settings pages and their responses.
    LaunchedEffect(session?.generation) {
        if (page != null) page = null
    }
    BackHandler(enabled = page == null) { onClose() }

    val current = page
    if (current == null) {
        Column(Modifier.fillMaxSize().background(c.bg)) {
            TopBar(
                title = "设置",
                onBack = null,
                actions = {
                    XInlineIconButton(
                        icon = Icons.Outlined.Close,
                        contentDescription = "关闭设置",
                        onClick = onClose,
                        visualSize = 40.dp,
                        iconSize = 20.dp,
                        tint = c.secondary,
                    )
                },
            )
            Column(Modifier.fillMaxSize().verticalScroll(directoryScroll)) {
                val account by container.connections.account.collectAsState()
                Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .background(c.bgSoft, RoundedCornerShape(UiRadius.md))
                            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text("当前节点", color = c.tertiary, style = XType.micro())
                            Text(
                                session?.label ?: "未连接",
                                color = c.text,
                                style = XType.base(15f, 1.4f, FontWeight.SemiBold),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
                val authEntry = SettingsDirectoryEntry(
                    title = "鉴权",
                    value = account.user?.email ?: "未登录",
                    icon = Icons.Outlined.Lock,
                    tint = 0,
                ) { page = SettingsPage.Auth }
                SettingsDirectoryGroup("账号", listOf(authEntry))
                if (session != null) {
                    SettingsDirectoryGroup(
                        "对话与外观",
                        listOf(
                            SettingsDirectoryEntry(
                                "外观",
                                "${themeLabel(appearance.theme)} · ${appearance.palette.labelZh}",
                                Icons.Outlined.Palette,
                                1,
                            ) { page = SettingsPage.Appearance },
                            SettingsDirectoryEntry(
                                "模型",
                                session?.model?.ifBlank { session?.provider.orEmpty() } ?: "",
                                Icons.Outlined.Tune,
                                2,
                            ) { page = SettingsPage.Models },
                            SettingsDirectoryEntry("搜索", null, Icons.Outlined.Search, 0) { page = SettingsPage.Search },
                            SettingsDirectoryEntry("通用", null, Icons.Outlined.Settings, 5) { page = SettingsPage.General },
                        ),
                    )
                    SettingsDirectoryGroup(
                        "工具与扩展",
                        listOf(
                            SettingsDirectoryEntry("浏览器", null, Icons.Outlined.Language, 3) { page = SettingsPage.Browser },
                            SettingsDirectoryEntry("桌面", null, Icons.Outlined.Computer, 0) { page = SettingsPage.Desktop },
                            SettingsDirectoryEntry("代理", null, Icons.Outlined.Link, 1) { page = SettingsPage.Proxy },
                            SettingsDirectoryEntry("技能", null, Icons.Outlined.Extension, 2) { page = SettingsPage.Skills },
                            SettingsDirectoryEntry("MCP", null, Icons.Outlined.Build, 4) { page = SettingsPage.Mcp },
                        ),
                    )
                    SettingsDirectoryGroup(
                        "本机与信息",
                        listOf(
                            SettingsDirectoryEntry("后台提醒", "本设备", Icons.Outlined.Notifications, 1) { page = SettingsPage.Notifications },
                            SettingsDirectoryEntry("关于", null, Icons.Outlined.Info, 5) { page = SettingsPage.About },
                        ),
                    )
                } else {
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                        XNoticeBanner("鉴权以外的设置需要连接节点后使用。")
                    }
                }
                Spacer(Modifier.height(24.dp))
            }
        }
        return
    }

    when (current) {
        SettingsPage.Auth -> SettingsSubScaffold("鉴权", session, onBack = { page = null }) {
            AuthContent(container)
        }
        SettingsPage.Appearance -> AppearancePage(container, session, onBack = { page = null })
        SettingsPage.Models -> ModelsPage(container, session, onBack = { page = null })
        SettingsPage.Search -> SearchPage(container, session, onBack = { page = null })
        SettingsPage.General -> GeneralPage(container, session, onBack = { page = null })
        SettingsPage.Browser -> BrowserPage(container, session, onBack = { page = null })
        SettingsPage.Desktop -> DesktopPage(container, session, onBack = { page = null })
        SettingsPage.Proxy -> ProxyPage(container, session, onBack = { page = null })
        SettingsPage.Skills -> SkillsPage(container, session, onBack = { page = null })
        SettingsPage.Mcp -> McpPage(container, session, onBack = { page = null })
        SettingsPage.Notifications -> NotificationsPage(container, onBack = { page = null })
        SettingsPage.About -> AboutPage(container, session, onBack = { page = null })
    }
}

private fun themeLabel(theme: String): String = when (theme) {
    "light" -> "亮色"
    "dark" -> "暗色"
    else -> "跟随系统"
}

private data class SettingsDirectoryEntry(
    val title: String,
    val value: String?,
    val icon: androidx.compose.ui.graphics.vector.ImageVector,
    val tint: Int,
    val onClick: () -> Unit,
)

@Composable
private fun SettingsDirectoryGroup(title: String, entries: List<SettingsDirectoryEntry>) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 24.dp)) {
        XGroupTitle(title)
        XGroupCard {
            entries.forEachIndexed { index, entry ->
                SettingsRow(
                    title = entry.title,
                    value = entry.value,
                    icon = entry.icon,
                    tint = entry.tint,
                    onClick = entry.onClick,
                )
                if (index != entries.lastIndex) XCardRowDivider(60.dp)
            }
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
    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        TopBar(title = title, subtitle = session?.let { "正在配置：${it.label}" }, onBack = onBack)
        DividerLine()
        BackHandler { onBack() }
        Box(Modifier.fillMaxSize()) { content() }
    }
}

@Composable
internal fun NodeImpactHint(session: SessionInfo?) {
    if (session == null) return
    val c = LocalXColors.current
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Outlined.Info, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(14.dp))
        Spacer(Modifier.width(6.dp))
        Text(
            "这些设置保存在节点 ${session.label} 上，会影响使用同一节点的其他客户端。",
            color = c.tertiary,
            style = XType.caption(),
        )
    }
}

@Composable
internal fun LoadingPane(error: String?, onRetry: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    LaunchedEffect(error) {
        if (!error.isNullOrBlank()) showAppToast(context, error)
    }
    if (error == null) {
        androidx.compose.foundation.layout.Box(
            Modifier.fillMaxSize(),
            contentAlignment = Alignment.Center,
        ) {
            Text("正在加载…", color = c.tertiary, style = XType.body())
        }
    } else {
        XStatusPane(
            text = "请检查节点连接后重试。",
            title = "加载失败",
            actionText = "重试",
            onAction = onRetry,
            modifier = Modifier.fillMaxSize(),
        )
    }
}

private fun LayoutCoordinates?.windowCenter(): Offset? {
    val coords = this ?: return null
    if (!coords.isAttached) return null
    return coords.localToWindow(Offset(coords.size.width / 2f, coords.size.height / 2f))
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ChoiceChips(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    enabled: Boolean = true,
    onSelectAt: ((String, Offset?) -> Unit)? = null,
) {
    val c = LocalXColors.current
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((value, label) in options) {
            val active = value == selected
            val coordinates = remember { mutableStateOf<LayoutCoordinates?>(null) }
            Box(
                Modifier
                    .then(
                        if (onSelectAt != null) {
                            Modifier.onGloballyPositioned { coordinates.value = it }
                        } else {
                            Modifier
                        },
                    )
                    .heightIn(min = 48.dp)
                    .background(if (active) c.blueSoft else c.surface, RoundedCornerShape(UiRadius.sm))
                    .border(if (active) 1.dp else UiRadius.hairline, if (active) c.blue else c.borderStrong, RoundedCornerShape(UiRadius.sm))
                    .clickable(enabled = enabled, role = androidx.compose.ui.semantics.Role.Button) {
                        if (onSelectAt != null) {
                            onSelectAt(value, coordinates.value.windowCenter())
                        } else {
                            onSelect(value)
                        }
                    }
                    .padding(horizontal = 14.dp, vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    color = when {
                        !enabled -> c.caption
                        active -> c.blue
                        else -> c.text
                    },
                    style = XType.base(13f, 1.4f, if (active) FontWeight.SemiBold else FontWeight.Normal),
                    maxLines = 2,
                )
            }
        }
    }
}

@Composable
internal fun FieldLabel(text: String, hint: String? = null) {
    val c = LocalXColors.current
    Column(Modifier.padding(bottom = 6.dp)) {
        Text(text, style = XType.base(14f, 1.4f, FontWeight.Medium), color = c.text)
        if (hint != null) Text(hint, color = c.tertiary, style = XType.caption())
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
            XDialogActionButton(
                text = confirmLabel,
                onClick = onConfirm,
                primary = !danger,
                danger = danger,
            )
        },
    ) {
        Text(text, color = c.secondary, style = XType.body())
    }
}

internal suspend fun refreshMeta(container: AppContainer) {
    try {
        val raw = container.settingsRepository.getMeta()
        val meta: NodeMeta = HarnessApi.validateMeta(raw)
        container.nodeManager.updateMeta(meta)
    } catch (_: Throwable) {
    }
}

// ------------------------------------------------------------------ 外观

@Composable
private fun AppearancePage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val appearance by container.appearance.state.collectAsState()
    val reveal = LocalThemeRevealController.current
    val systemDark = isSystemInDarkTheme()
    var busy by remember { mutableStateOf(false) }

    DisposableEffect(Unit) {
        onDispose { reveal.onAppearancePageLeft() }
    }

    fun set(field: String, value: Any, origin: Offset?) {
        reveal.select(
            field = field,
            value = value,
            originWindow = origin?.let { RevealPoint(it.x, it.y) },
            systemDark = systemDark,
            write = {
                busy = true
                try {
                    container.appearance.setAppearance(field, value)
                } finally {
                    busy = false
                }
            },
            reportError = { message -> showAppToast(context, message) },
        )
    }

    SettingsSubScaffold("外观", session, onBack) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
            Text(
                "外观仅保存在本机，换节点不变。",
                color = c.tertiary, style = XType.caption(),
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
            )
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                XGroupCard {
                    Column(Modifier.padding(16.dp)) {
                        FieldLabel("主题")
                        ChoiceChips(
                            listOf("system" to "跟随系统", "light" to "亮色", "dark" to "暗色"),
                            appearance.theme,
                            { set("theme", it, null) },
                            enabled = !busy,
                            onSelectAt = { value, center -> set("theme", value, center) },
                        )
                    }
                    XCardRowDivider()
                    Column(Modifier.padding(16.dp)) {
                        FieldLabel("配色")
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            for (palette in PaletteId.entries) {
                                val active = appearance.palette == palette
                                val swatch = paletteSwatchFor(palette, c.dark)
                                val coordinates = remember(palette) { mutableStateOf<LayoutCoordinates?>(null) }
                                Row(
                                    Modifier
                                        .heightIn(min = 48.dp)
                                        .onGloballyPositioned { coordinates.value = it }
                                        .background(if (active) c.blueSoft else c.bgSoft, RoundedCornerShape(UiRadius.sm))
                                        .border(
                                            if (active) 1.dp else UiRadius.hairline,
                                            if (active) c.blue else c.border,
                                            RoundedCornerShape(UiRadius.sm),
                                        )
                                        .clickable(enabled = !busy) {
                                            set("palette", palette.wire, coordinates.value.windowCenter())
                                        }
                                        .padding(horizontal = 10.dp, vertical = 8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Box(
                                        Modifier
                                            .size(16.dp)
                                            .background(swatch, CircleShape)
                                            .border(1.dp, c.border, CircleShape),
                                    )
                                    Spacer(Modifier.width(6.dp))
                                    Text(
                                        palette.labelZh,
                                        style = XType.base(13f, 1.4f, if (active) FontWeight.SemiBold else FontWeight.Normal),
                                        color = if (active) c.blue else c.text,
                                    )
                                }
                            }
                        }
                    }
                    XCardRowDivider()
                    Column(Modifier.padding(16.dp)) {
                        FieldLabel("语言")
                        ChoiceChips(
                            listOf("zh" to "中文", "en" to "English"), appearance.locale,
                            { set("locale", it, null) }, enabled = !busy,
                        )
                    }
                    XCardRowDivider()
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp).heightIn(min = 56.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("字号", style = XType.base(14f, 1.4f, FontWeight.Medium), color = c.text, modifier = Modifier.weight(1f))
                        XButton(
                            onClick = { set("fontSize", (appearance.fontSize - 1).coerceAtLeast(12), null) },
                            primary = false,
                            enabled = !busy && appearance.fontSize > 12,
                        ) { fg -> Icon(Icons.Outlined.Remove, contentDescription = "减小字号", tint = fg, modifier = Modifier.size(18.dp)) }
                        Spacer(Modifier.width(10.dp))
                        Text("${appearance.fontSize}", style = XType.title16(), color = c.text)
                        Spacer(Modifier.width(10.dp))
                        XButton(
                            onClick = { set("fontSize", (appearance.fontSize + 1).coerceAtMost(20), null) },
                            primary = false,
                            enabled = !busy && appearance.fontSize < 20,
                        ) { fg -> Icon(Icons.Outlined.Add, contentDescription = "增大字号", tint = fg, modifier = Modifier.size(18.dp)) }
                    }
                }
                XGroupCard {
                    Column(Modifier.fillMaxWidth().padding(16.dp)) {
                        Text("示例消息随设置实时预览", color = c.tertiary, style = XType.caption())
                        Spacer(Modifier.height(8.dp))
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                            Box(
                                Modifier
                                    .background(c.bubble, RoundedCornerShape(UiMetrics.userBubbleRadius.dp))
                                    .padding(
                                        horizontal = UiMetrics.userBubblePaddingH.dp,
                                        vertical = UiMetrics.userBubblePaddingV.dp,
                                    ),
                            ) {
                                Text("看看工作区里有什么", style = MaterialTheme.typography.bodyLarge, color = c.text)
                            }
                        }
                        Spacer(Modifier.height(12.dp))
                        Text(
                            "工作区里有两个文件：周报.md、计划.md。要我把它们整理成一份周报吗？",
                            style = MaterialTheme.typography.bodyLarge,
                            color = c.text,
                        )
                    }
                }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}

private fun paletteSwatchFor(id: PaletteId, dark: Boolean): Color = buildColors(dark, id).blue

// ------------------------------------------------------------------ 搜索

@Composable
private fun SearchPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var settings by remember { mutableStateOf(JsonObject()) }
    var provider by remember { mutableStateOf("off") }
    var mode by remember { mutableStateOf("balanced") }
    var hasKey by remember { mutableStateOf(false) }
    var apiKey by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var confirmClear by remember { mutableStateOf(false) }

    fun applySettings(raw: JsonObject) {
        settings = raw
        provider = raw.str("webSearchProvider", "off").ifEmpty { "off" }
        mode = raw.str("webSearchMode", "balanced").ifEmpty { "balanced" }
        hasKey = raw.bool("webSearchHasKey")
        apiKey = ""
    }

    suspend fun load() {
        loading = true; loadError = null
        try {
            applySettings(container.settingsRepository.getSettings())
        } catch (e: Throwable) {
            loadError = e.message ?: "加载设置失败"
        } finally {
            loading = false
        }
    }
    LaunchedEffect(session?.generation) { load() }

    fun persist(patch: JsonObject, onDone: () -> Unit = {}) {
        if (busy) return
        busy = true
        val previous = Triple(provider, mode, hasKey)
        scope.launch {
            try {
                val saved = container.settingsRepository.applySettings(patch)
                applySettings(saved)
                showAppToast(context, "已保存")
            } catch (e: Throwable) {
                provider = previous.first; mode = previous.second; hasKey = previous.third
                showAppToast(context, e.message ?: "保存失败，已回滚")
            } finally {
                busy = false
                onDone()
            }
        }
    }

    SettingsSubScaffold("搜索", session, onBack) {
        if (loading) { LoadingPane(loadError) { scope.launch { load() } }; return@SettingsSubScaffold }
        if (loadError != null) { LoadingPane(loadError) { scope.launch { load() } }; return@SettingsSubScaffold }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
            NodeImpactHint(session)
            Text("模型用这里的服务搜索公开网页。密钥只存在节点，不会发给模型。", color = c.muted, style = MaterialTheme.typography.bodySmall)
            Spacer(Modifier.height(12.dp))
            FieldLabel("搜索服务")
            ChoiceChips(
                listOf("off" to "关闭", "bocha" to "博查", "brave" to "Brave", "deepseek" to "DeepSeek", "duckduckgo" to "DuckDuckGo"),
                provider, { next ->
                    val patch = Json.obj("webSearchProvider" to next, "webSearchMode" to mode)
                    if (apiKey.isNotBlank()) patch.addProperty("webSearchApiKey", apiKey.trim())
                    provider = next
                    persist(patch)
                }, enabled = !busy,
            )
            if (provider != "off") {
                Spacer(Modifier.height(14.dp))
                FieldLabel("搜索模式")
                ChoiceChips(
                    listOf("speed" to "速度", "balanced" to "均衡", "quality" to "质量"),
                    mode, { next -> mode = next; persist(Json.obj("webSearchProvider" to provider, "webSearchMode" to next)) },
                    enabled = !busy,
                )
                Spacer(Modifier.height(14.dp))
                if (provider == "duckduckgo") {
                    Text("DuckDuckGo 不需要 API Key。", color = c.muted, style = MaterialTheme.typography.bodySmall)
                } else {
                    FieldLabel(
                        "API Key",
                        if (hasKey) "已配置密钥；留空保持不变" else "尚未配置密钥",
                    )
                    XTextField(
                        value = apiKey, onValueChange = { apiKey = it },
                        placeholder = if (hasKey) "已配置，留空不变" else "输入 API Key",
                        password = true, enabled = !busy, modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(Modifier.height(8.dp))
                    Row {
                        XButton("保存", onClick = {
                            val patch = Json.obj("webSearchProvider" to provider, "webSearchMode" to mode)
                            if (apiKey.isNotBlank()) patch.addProperty("webSearchApiKey", apiKey.trim())
                            persist(patch)
                        }, enabled = !busy && apiKey.isNotBlank())
                        Spacer(Modifier.width(8.dp))
                        XButton("清除密钥", onClick = { confirmClear = true }, primary = false, danger = true, enabled = !busy && hasKey)
                    }
                }
            }
        }
    }
    if (confirmClear) {
        ConfirmDialog(
            title = "清除搜索密钥？", text = "将明确清除节点保存的联网搜索 API Key。",
            confirmLabel = "清除", danger = true,
            onConfirm = {
                confirmClear = false
                persist(Json.obj("webSearchClearKey" to true))
            },
            onDismiss = { confirmClear = false },
        )
    }
}

// ------------------------------------------------------------------ 通用

@Composable
private fun GeneralPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var settings by remember { mutableStateOf(JsonObject()) }
    var busy by remember { mutableStateOf(false) }
    var contextDraft by remember { mutableStateOf("") }
    var confirmDanger by remember { mutableStateOf(false) }

    suspend fun load() {
        loading = true; loadError = null
        try {
            val raw = container.settingsRepository.getSettings()
            settings = raw
            contextDraft = (raw.get("contextSizeK")?.takeIf { !it.isJsonNull }?.let { runCatching { it.asInt }.getOrNull() } ?: 128).toString()
        } catch (e: Throwable) {
            loadError = e.message ?: "加载设置失败"
        } finally {
            loading = false
        }
    }
    LaunchedEffect(session?.generation) { load() }

    fun saveAppearance(field: String, value: Any) {
        if (busy) return
        busy = true
        val previous = settings
        val optimistic = previous.deepCopy().also { o ->
            when (value) {
                is Boolean -> o.addProperty(field, value)
                is Number -> o.addProperty(field, value.toInt())
                else -> o.addProperty(field, value.toString())
            }
        }
        settings = optimistic
        scope.launch {
            try {
                val saved = container.settingsRepository.applyAppearance(Json.obj(field to value))
                settings = saved
                if (field == "busySend") container.store.setPref(ChatController.KEY_BUSY_SEND, saved.str("busySend", value.toString()))
            } catch (e: Throwable) {
                settings = previous
                showAppToast(context, e.message ?: "保存失败，已回滚")
            } finally {
                busy = false
            }
        }
    }

    fun saveSettings(patch: JsonObject, rollback: JsonObject = settings) {
        if (busy) return
        busy = true
        val previous = settings
        scope.launch {
            try {
                val saved = container.settingsRepository.applySettings(patch)
                settings = saved
                refreshMeta(container)
            } catch (e: Throwable) {
                settings = rollback
                showAppToast(context, e.message ?: "保存失败，已回滚")
            } finally {
                busy = false
            }
        }
    }

    SettingsSubScaffold("通用", session, onBack) {
        if (loading || loadError != null) {
            LoadingPane(loadError) { scope.launch { load() } }
            return@SettingsSubScaffold
        }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
            NodeImpactHint(session)
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("忙时发送")
                ChoiceChips(
                    listOf("queue" to "排队（等待当前回复结束）", "now" to "立即插话"),
                    settings.str("busySend", "queue"),
                    { saveAppearance("busySend", it) }, enabled = !busy,
                )
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("分发任务后")
                ChoiceChips(
                    listOf("wait" to "等待任务报告", "continue" to "继续"),
                    settings.str("afterDispatch", "wait"),
                    { saveAppearance("afterDispatch", it) }, enabled = !busy,
                )
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("多任务执行")
                ChoiceChips(
                    listOf("parallel" to "并行", "serial" to "串行"),
                    settings.str("multiTask", "parallel"),
                    { saveAppearance("multiTask", it) }, enabled = !busy,
                )
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("异常恢复")
                ChoiceChips(
                    listOf("stop" to "中断未完成任务", "continue" to "继续"),
                    settings.str("onCrashTasks", "stop"),
                    { saveAppearance("onCrashTasks", it) }, enabled = !busy,
                )
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("中断策略")
                ChoiceChips(
                    listOf("stop" to "直接停止", "message" to "通知工作子智能体收尾"),
                    settings.str("onInterrupt", "stop"),
                    { saveAppearance("onInterrupt", it) }, enabled = !busy,
                )
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("图片处理")
                ChoiceChips(
                    listOf("tool" to "工具读取（read_image）", "direct" to "内联发送"),
                    settings.str("imageRead", "tool"),
                    { saveAppearance("imageRead", it) }, enabled = !busy,
                )
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("工作步骤展示")
                ChoiceChips(
                    listOf("compact" to "简洁", "standard" to "标准", "detailed" to "详细", "verbose" to "完全展开"),
                    settings.str("transcriptView", "standard"),
                    { saveAppearance("transcriptView", it) }, enabled = !busy,
                )
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("工作步骤收起时机")
                ChoiceChips(
                    listOf("completion" to "回答结束后", "next-input" to "下次有新消息时"),
                    settings.str("collapseTiming", "completion"),
                    { saveAppearance("collapseTiming", it) }, enabled = !busy,
                )
            }
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                FieldLabel("收起后显示的回复")
                ChoiceChips(
                    listOf("all" to "全部回复", "final" to "仅最终回答"),
                    settings.str("foldedReplies", "all"),
                    { saveAppearance("foldedReplies", it) }, enabled = !busy,
                )
            }
            SectionSwitchRow(
                title = "代码块默认折叠",
                hint = "新代码块先收起，可逐块展开",
                checked = settings.bool("codeBlockCollapsed", true),
                enabled = !busy,
            ) { next -> saveAppearance("codeBlockCollapsed", next) }
            DividerLine()
            Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp)) {
                FieldLabel("节点权限", "放宽权限会影响该节点上的命令执行范围")
                ChoiceChips(
                    listOf(
                        "read-only" to "只读",
                        "workspace-write" to "工作区可写",
                        "danger-full-access" to "完全访问",
                    ),
                    settings.str("permission", "workspace-write"),
                    { next ->
                        if (next == "danger-full-access" && settings.str("permission") != "danger-full-access") {
                            confirmDanger = true
                        } else {
                            saveSettings(Json.obj("permission" to next))
                        }
                    },
                    enabled = !busy,
                )
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    FieldLabel("上下文上限（K tokens）", "8–1024，实际窗口取此值与模型上限的较小者")
                }
                XTextField(
                    value = contextDraft, onValueChange = { contextDraft = it.filter { ch -> ch.isDigit() }.take(4) },
                    modifier = Modifier.width(90.dp), keyboardType = KeyboardType.Number, enabled = !busy,
                )
                Spacer(Modifier.width(8.dp))
                XButton("保存", onClick = {
                    val value = contextDraft.toIntOrNull()
                    if (value == null || value !in 8..1024) {
                        showAppToast(context, "上下文上限需为 8–1024 之间的整数")
                    } else {
                        saveSettings(Json.obj("contextSizeK" to value))
                    }
                }, enabled = !busy)
            }
            Text("桌面自启与截图快捷键不适用于 Android，已隐藏。", color = c.muted, fontSize = 11.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            Spacer(Modifier.height(24.dp))
        }
    }
    if (confirmDanger) {
        ConfirmDialog(
            title = "放宽节点权限？",
            text = "「完全访问」允许节点上的智能体读写工作区之外的文件并执行更高权限操作。请确认你信任当前任务与节点。",
            confirmLabel = "确认放开", danger = true,
            onConfirm = { confirmDanger = false; saveSettings(Json.obj("permission" to "danger-full-access")) },
            onDismiss = { confirmDanger = false },
        )
    }
}

// ------------------------------------------------------------------ 代理

@Composable
private fun ProxyPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var saved by remember { mutableStateOf("") }
    var draft by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var confirmClear by remember { mutableStateOf(false) }
    val dirty = draft.trim() != saved.trim()

    suspend fun load() {
        loading = true; loadError = null
        try {
            val raw = container.settingsRepository.getSettings()
            saved = raw.str("httpProxy", "").trim()
            draft = saved
        } catch (e: Throwable) {
            loadError = e.message ?: "加载设置失败"
        } finally {
            loading = false
        }
    }
    LaunchedEffect(session?.generation) { load() }

    fun persist(value: String) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                val raw = container.settingsRepository.applySettings(Json.obj("httpProxy" to value.trim()))
                saved = raw.str("httpProxy", "").trim()
                draft = saved
                showAppToast(context, if (saved.isEmpty()) "已恢复直连" else "已保存节点代理")
            } catch (e: Throwable) {
                draft = saved
                showAppToast(context, e.message ?: "保存失败，已回滚")
            } finally {
                busy = false
            }
        }
    }

    fun goBack() {
        if (dirty) confirmClear = true else onBack()
    }
    BackHandler { goBack() }

    SettingsSubScaffold("代理", session, { goBack() }) {
        if (loading || loadError != null) {
            LoadingPane(loadError) { scope.launch { load() } }
            return@SettingsSubScaffold
        }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
            NodeImpactHint(session)
            Text("配置的是节点访问外网时使用的 HTTP 代理，不会修改手机的网络设置。", color = c.muted, style = MaterialTheme.typography.bodySmall)
            Spacer(Modifier.height(8.dp))
            Text(
                if (saved.isEmpty()) "当前：直连（未使用代理）" else "当前已保存代理：$saved",
                style = MaterialTheme.typography.bodyMedium, color = c.text,
            )
            Spacer(Modifier.height(12.dp))
            FieldLabel("代理地址", "例如 http://127.0.0.1:7890；留空表示直连")
            XTextField(
                value = draft, onValueChange = { draft = it },
                placeholder = "http://host:port", enabled = !busy, modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Uri,
            )
            Spacer(Modifier.height(10.dp))
            Row {
                XButton("保存代理", onClick = { persist(draft) }, enabled = !busy && dirty)
                Spacer(Modifier.width(8.dp))
                XButton("清空并使用直连", onClick = {
                    if (saved.isNotEmpty()) confirmClear = true else { draft = ""; persist("") }
                }, primary = false, danger = true, enabled = !busy && (saved.isNotEmpty() || draft.isNotEmpty()))
            }
            if (dirty) {
                Spacer(Modifier.height(8.dp))
                Text("有未保存的更改，返回前会确认放弃。", color = c.warn, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
    if (confirmClear) {
        ConfirmDialog(
            title = if (saved.isNotEmpty()) "清空代理并恢复直连？" else "放弃未保存的更改？",
            text = if (saved.isNotEmpty() && draft.isNotBlank() && draft.trim() != saved.trim()) "当前有未保存修改。确认将清空节点已保存的代理并恢复直连。"
            else if (saved.isNotEmpty()) "将清除节点保存的代理设置，节点之后直接访问网络。"
            else "返回将丢弃当前输入的代理地址。",
            confirmLabel = if (saved.isNotEmpty()) "清空并直连" else "放弃",
            danger = saved.isNotEmpty(),
            onConfirm = {
                confirmClear = false
                if (saved.isNotEmpty()) persist("") else { draft = saved; onBack() }
            },
            onDismiss = { confirmClear = false },
        )
    }
}

// -------------------------------------------------------------- 后台提醒

@Composable
private fun NotificationsPage(container: AppContainer, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val manager = container.notifications
    var refresh by remember { mutableStateOf(0) }
    var hasPermission by remember { mutableStateOf(manager.hasPermission()) }
    var master by remember { mutableStateOf(manager.masterEnabled()) }
    var done by remember { mutableStateOf(manager.enabled("chat_done")) }
    var reminder by remember { mutableStateOf(manager.enabled("schedule_reminder")) }
    var approval by remember { mutableStateOf(manager.enabled("approval_ask")) }
    var background by remember { mutableStateOf(manager.backgroundEnabled()) }

    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        hasPermission = granted
        refresh += 1
        if (!granted) showAppToast(context, "未授予通知权限")
    }
    LaunchedEffect(refresh) { hasPermission = manager.hasPermission() }

    SettingsSubScaffold("后台提醒", null, onBack) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
            Text(
                "通知设置只保存在本机，不写入节点设置。聊天已聚焦时不会弹出通知；同一节点同一事件只提示一次。",
                color = c.tertiary, style = XType.caption(),
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
            if (!hasPermission) {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
                    XNoticeBanner("尚未授予系统通知权限；拒绝权限不会阻塞聊天与连接。")
                    Spacer(Modifier.height(8.dp))
                    XButton("请求通知权限", onClick = {
                        if (android.os.Build.VERSION.SDK_INT >= 33) {
                            permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                        } else {
                            hasPermission = true
                        }
                    }, primary = false)
                }
            }
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                Column {
                    XGroupTitle("本机提醒")
                    XGroupCard {
                        SectionSwitchRow(
                            "允许后台提醒",
                            "关闭后不显示任何本地通知",
                            master,
                            icon = Icons.Outlined.Notifications,
                            tint = 1,
                        ) { next ->
                            master = next
                            manager.setMasterEnabled(next)
                        }
                        XCardRowDivider(60.dp)
                        SectionSwitchRow("回复完成", "节点回复完成时提示", done, enabled = master) { next ->
                            done = next; manager.setEnabled("chat_done", next)
                        }
                        XCardRowDivider()
                        SectionSwitchRow("提醒到期", "计划提醒触发时提示", reminder, enabled = master) { next ->
                            reminder = next; manager.setEnabled("schedule_reminder", next)
                        }
                        XCardRowDivider()
                        SectionSwitchRow("等待审批", "节点等待用户许可或回答时提示", approval, enabled = master) { next ->
                            approval = next; manager.setEnabled("approval_ask", next)
                        }
                    }
                }
                Column {
                    XGroupTitle("后台连接")
                    XGroupCard {
                        SectionSwitchRow(
                            "后台保持通知连接",
                            "仅在用户主动开启且节点已连接时运行前台服务；仅连接期间接收提醒，Android 可能回收后台进程，用户强行停止应用后不承诺送达。",
                            background,
                        ) { next ->
                            background = next
                            manager.setBackgroundEnabled(next)
                            container.syncForegroundService()
                        }
                    }
                }
                Column {
                    XGroupTitle("系统通道")
                    XGroupCard {
                        SettingsRow(
                            "系统通知设置",
                            icon = Icons.Outlined.Settings,
                            tint = 5,
                            onClick = {
                                runCatching {
                                    val intent = if (android.os.Build.VERSION.SDK_INT >= 26) {
                                        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                                    } else {
                                        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}"))
                                    }
                                    context.startActivity(intent)
                                }
                            },
                        )
                        XCardRowDivider(60.dp)
                        Column(Modifier.padding(16.dp)) {
                            Text("推送通道", style = XType.base(14f, 1.45f, FontWeight.Medium), color = c.text)
                            Spacer(Modifier.height(4.dp))
                            Text(
                                "推送提供方：none（无 Google 服务 / 未配置 FCM）。无 GMS 或未配置 Firebase 时自动降级为仅 SSE 活跃期间与前台服务期间提示，不接入其他厂商推送。",
                                color = c.tertiary, style = XType.caption(),
                            )
                        }
                    }
                }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}

// ------------------------------------------------------------------ 关于

@Composable
private fun AboutPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val c = LocalXColors.current
    SettingsSubScaffold("关于", session, onBack) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    BrandMark(48.dp)
                    Spacer(Modifier.width(12.dp))
                    Column {
                        Text("芽 Xgrass Chat", style = XType.title18(), color = c.text)
                        Text("Android 原生客户端", color = c.tertiary, style = XType.caption())
                    }
                }
            }
            Spacer(Modifier.height(16.dp))
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                Column {
                    XGroupTitle("应用")
                    XGroupCard {
                        val appRows = listOf(
                            "应用版本" to "v${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})",
                            "应用包名" to BuildConfig.APPLICATION_ID,
                            "构建类型" to if (BuildConfig.DEBUG) "Debug" else "Release",
                            "Server 地址" to container.connections.effectiveServerUrl(),
                        )
                        appRows.forEachIndexed { index, (label, value) ->
                            SettingsRow(label, value = value)
                            if (index != appRows.lastIndex) XCardRowDivider()
                        }
                    }
                }
                Column {
                    XGroupTitle("节点")
                    XGroupCard {
                        val nodeRows = listOf(
                            "当前节点" to (session?.label ?: "未连接"),
                            "节点 ID" to (session?.harnessId ?: "—"),
                            "节点协议版本" to (session?.protocolVersion?.let { "v$it" } ?: "—"),
                            "节点模型" to (session?.let { "${it.provider}/${it.model}" } ?: "—"),
                            "节点权限" to (session?.permission ?: "—"),
                            "节点工作目录" to (session?.workdir ?: "—"),
                            "节点应用" to "仅手机视图，运行在节点",
                        )
                        nodeRows.forEachIndexed { index, (label, value) ->
                            SettingsRow(label, value = value)
                            if (index != nodeRows.lastIndex) XCardRowDivider()
                        }
                    }
                }
                Column {
                    XGroupTitle("说明")
                    XGroupCard {
                        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            AboutNote("Android 客户端是远程壳：工具、浏览器、任务与文件都在节点机器上执行，不在手机上运行 xgrass-harness、CUA、PTY 或 Apps 运行时。")
                            AboutNote("应用中心：手机连接节点后可搜索、打开、刷新、关闭和启停节点应用，只保留一个活动应用视图。关闭应用只释放手机视图并撤销该应用会话，不会停止节点应用；停止应用会停止节点上的运行时。")
                            AboutNote("连接与中继：已认领账号节点优先局域网，不可达时回退原生中继。中继打开应用时使用与 Server/Host 的 XGRASS_RELAY_WEB_ORIGIN 一致的可信 Web Origin（默认 https://chat.example.com，详见 docs/deploy-relay.md）；直连、手填和局域网连接不附带中继凭据。")
                            AboutNote("证书限制：系统 WebView 只信任系统 CA。仅由当前会话信任的局域网私有 CA 无法安全支持 WebView 的 HTTPS/WSS，会显示明确错误并保留原生聊天；不会跳过证书校验、信任所有用户 CA 或降级到 HTTP。请为节点配置系统受信证书。")
                            AboutNote("内置 Tasks 的原生任务详情桥依赖 AndroidX WebKit 的 WebMessageListener；不可用时只禁用原生详情入口并提示。开发约束见 built-in-skills/app-development/SKILL.md。")
                        }
                    }
                }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}

@Composable
private fun AboutNote(text: String) {
    val c = LocalXColors.current
    Text(text, color = c.tertiary, style = XType.caption())
}

