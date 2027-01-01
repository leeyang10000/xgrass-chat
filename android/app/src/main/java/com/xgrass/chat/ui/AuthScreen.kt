package com.xgrass.chat.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.outlined.ChevronLeft
import androidx.compose.material3.Icon
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.CreatedNodeKey
import com.xgrass.chat.data.NodeKeyMeta
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.NoticeTone
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.XGroupTitle
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.XNoticeBanner
import kotlinx.coroutines.launch

/**
 * Settings → Auth. Matches iOS AuthSettingsPage: account summary plus node
 * key create/list. Claim lives on the connection panel.
 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
fun AuthContent(
    container: AppContainer,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val account by container.connections.account.collectAsState()
    val session by container.nodeManager.info.collectAsState()

    val user = account.user
    Column(modifier.fillMaxWidth().dismissKeyboardOnTap().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        Spacer(Modifier.height(8.dp))
        NoticeBanner("节点会保留一把初始化中继密钥（不可删除），只用于远程访问，不锁局域网。局域网未添加其他用户密钥前可免密连接。新 Key 只显示一次。")
        Spacer(Modifier.height(12.dp))
        XGroupTitle("账号")
        SettingsGroup {
            if (user != null) {
                SettingsInfoLine("邮箱", user.email)
                XCardRowDivider(14.dp)
                SettingsInfoLine("服务器", account.serverUrl)
            } else {
                Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("未登录", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                    Text("节点直连仍可管理本机节点 Key。", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
                }
            }
            session?.let {
                XCardRowDivider(14.dp)
                SettingsInfoLine("当前节点", it.label)
            }
        }
        Spacer(Modifier.height(12.dp))
        NodeKeysSection(container)
        Spacer(Modifier.height(24.dp))
    }
}

@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun NodeKeysSection(container: AppContainer) {
    val c = LocalXColors.current
    val session by container.nodeManager.info.collectAsState()
    val account by container.connections.account.collectAsState()
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    var keys by remember { mutableStateOf<List<NodeKeyMeta>>(emptyList()) }
    var loading by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    var newName by remember { mutableStateOf("") }
    var newToken by remember { mutableStateOf("") }
    var showNewToken by remember { mutableStateOf(false) }
    var created by remember { mutableStateOf<CreatedNodeKey?>(null) }
    var createdCopied by remember { mutableStateOf(false) }
    var createBusy by remember { mutableStateOf(false) }
    var renameTarget by remember { mutableStateOf<NodeKeyMeta?>(null) }
    var renameDraft by remember { mutableStateOf("") }
    var revokeTarget by remember { mutableStateOf<NodeKeyMeta?>(null) }

    fun loadKeys() {
        val connected = session
        if (connected == null) {
            keys = emptyList()
            loading = false
            return
        }
        val generation = connected.generation
        loading = true
        error = null
        scope.launch {
            val result = container.connections.listNodeKeys()
            if (container.nodeManager.info.value?.generation != generation) return@launch
            loading = false
            result.fold(
                onSuccess = { keys = it },
                onFailure = { error = it.message ?: "无法读取节点 Key" },
            )
        }
    }

    fun submitCreate() {
        if (createBusy) return
        if (newName.trim().isEmpty()) {
            error = "请填写密钥名称"
            return
        }
        createBusy = true
        error = null
        val generation = session?.generation
        scope.launch {
            val result = container.connections.createManagedNodeKey(newName, newToken)
            createBusy = false
            if (container.nodeManager.info.value?.generation != generation) return@launch
            result.fold(
                onSuccess = {
                    created = it
                    createdCopied = false
                    newName = ""
                    newToken = ""
                    showNewToken = false
                    loadKeys()
                },
                onFailure = { error = it.message ?: "创建失败" },
            )
        }
    }

    LaunchedEffect(session?.generation) {
        created = null
        createdCopied = false
        newName = ""
        newToken = ""
        showNewToken = false
        notice = null
        error = null
        loadKeys()
    }

    if (notice != null) NoticeBanner(notice)
    if (error != null) ErrorBanner(error)
    if (session == null) {
        XNoticeBanner("连接节点后可查看与管理节点 API Key。", tone = NoticeTone.Warn)
        return
    }
    XGroupTitle("创建节点 API Key")
    SettingsGroup {
        Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val shown = created
            if (shown != null) {
                Text("已创建「${shown.name}」，请立即复制保存；关闭后不再显示。", color = c.amber, style = MaterialTheme.typography.bodySmall)
                SelectionContainer {
                    Text(shown.token, color = c.text, style = MaterialTheme.typography.bodySmall)
                }
                FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    XButton(
                        text = if (createdCopied) "已复制" else "复制",
                        onClick = {
                            clipboard.setText(AnnotatedString(shown.token))
                            createdCopied = true
                        },
                        primary = false,
                    )
                    if (account.user != null) {
                        XButton(
                            text = "认领到账号",
                            onClick = {
                                scope.launch {
                                    val err = container.connections.claimKey(shown.token)
                                    if (err == null) {
                                        notice = "已认领到账号"
                                        created = null
                                    } else {
                                        error = err
                                    }
                                }
                            },
                            primary = false,
                        )
                    }
                    XButton(
                        text = "我已保存，关闭展示",
                        onClick = { created = null; createdCopied = false },
                        primary = false,
                    )
                }
            } else {
                FieldLabel("密钥名称", "例如 Android")
                XTextField(
                    value = newName,
                    onValueChange = { newName = it },
                    placeholder = "密钥名称",
                    enabled = !createBusy,
                    modifier = Modifier.fillMaxWidth(),
                    imeAction = ImeAction.Next,
                )
                FieldLabel("API Key", "留空则自动生成；手填须为字母或数字")
                XTextField(
                    value = newToken,
                    onValueChange = { newToken = it },
                    placeholder = "留空则自动生成",
                    password = true,
                    showPassword = showNewToken,
                    enabled = !createBusy,
                    modifier = Modifier.fillMaxWidth(),
                    keyboardType = KeyboardType.Password,
                    imeAction = ImeAction.Done,
                    onImeAction = { submitCreate() },
                    trailing = {
                        XInlineIconButton(
                            icon = if (showNewToken) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility,
                            contentDescription = if (showNewToken) "隐藏 API Key" else "显示 API Key",
                            onClick = { showNewToken = !showNewToken },
                            enabled = !createBusy,
                            visualSize = 32.dp,
                            iconSize = 18.dp,
                            tint = c.tertiary,
                        )
                    },
                )
                XButton(
                    text = if (createBusy) "创建中…" else "创建 API Key",
                    onClick = { submitCreate() },
                    enabled = !createBusy,
                )
            }
        }
    }
    Spacer(Modifier.height(8.dp))
    XGroupTitle("节点 Key 列表")
    if (loading) {
        Text("读取节点 Key…", color = c.muted, style = MaterialTheme.typography.bodySmall)
    } else if (keys.isEmpty()) {
        SettingsGroup {
            Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("暂无节点 Key", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                Text("创建后会出现在这里。若无法读取列表，请检查当前节点凭据权限。", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
            }
        }
    } else {
        SettingsGroup {
            keys.forEachIndexed { index, key ->
                if (index > 0) XCardRowDivider(14.dp)
                SettingsRow(
                    title = key.name,
                    subtitle = buildString {
                        append(key.id)
                        if (key.default && !key.revoked) append(" · 仅用于远程访问，不影响局域网")
                        if (key.revoked) append(" · 已撤销")
                    },
                    trailing = {
                        when {
                            key.default && !key.revoked -> AuthKeyKindBadge("中继默认", AuthKeyBadgeTone.Relay)
                            key.revoked -> AuthKeyKindBadge("已撤销", AuthKeyBadgeTone.Revoked)
                            else -> Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text(
                                    "重命名",
                                    color = c.blue,
                                    fontSize = 12.sp,
                                    modifier = Modifier.clickable {
                                        renameTarget = key
                                        renameDraft = key.name
                                    }.padding(8.dp),
                                )
                                Text(
                                    "撤销",
                                    color = c.danger,
                                    fontSize = 12.sp,
                                    modifier = Modifier.clickable { revokeTarget = key }.padding(8.dp),
                                )
                            }
                        }
                    },
                )
            }
        }
    }
    Spacer(Modifier.height(8.dp))
    Text(
        "本机只保存连接所用的 Key；列表中的元数据不会返回明文令牌。忘记本机记录不会撤销远端节点 Key。",
        color = c.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    renameTarget?.let { target ->
        XDialog(title = "重命名节点 Key", onDismiss = { renameTarget = null }) {
            XTextField(
                value = renameDraft,
                onValueChange = { renameDraft = it },
                placeholder = "新名称",
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(12.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                XButton("取消", onClick = { renameTarget = null }, primary = false)
                Spacer(Modifier.width(8.dp))
                XButton(
                    "保存",
                    onClick = {
                        val id = target.id
                        val name = renameDraft
                        renameTarget = null
                        scope.launch {
                            val result = container.connections.renameNodeKey(id, name)
                            result.fold(
                                onSuccess = { notice = "已重命名"; loadKeys() },
                                onFailure = { error = it.message ?: "重命名失败" },
                            )
                        }
                    },
                )
            }
        }
    }
    revokeTarget?.let { target ->
        ConfirmDialog(
            title = "撤销该节点 Key？",
            text = "撤销后使用该 Key 的其他客户端会立即失效。",
            confirmLabel = "撤销 Key",
            danger = true,
            onConfirm = {
                val id = target.id
                revokeTarget = null
                scope.launch {
                    val result = container.connections.revokeNodeKey(id)
                    result.fold(
                        onSuccess = { notice = "已撤销节点 Key"; loadKeys() },
                        onFailure = { error = it.message ?: "撤销失败" },
                    )
                }
            },
            onDismiss = { revokeTarget = null },
        )
    }
}

@Composable
fun AuthScreen(container: AppContainer, onBack: () -> Unit, onRequireLogin: (() -> Unit)? = null) {
    val c = LocalXColors.current
    val account by container.connections.account.collectAsState()
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    val en = LocalAppLocale.current == "en"
    var input by remember(account.user?.id, account.serverUrl) { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember(account.user?.id, account.serverUrl) { mutableStateOf<String?>(null) }
    fun submit() {
        if (busy || input.isBlank()) return
        val key = input.trim()
        busy = true
        error = null
        focus.clearFocus()
        scope.launch {
            error = container.connections.claimKey(key)
            busy = false
            if (error == null) {
                input = ""
                onBack()
            }
        }
    }
    BackHandler { if (!busy) onBack() }
    ConnectionPanelHost {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f).heightIn(min = 48.dp).clickable(enabled = !busy, onClick = onBack),
                verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.ChevronLeft, contentDescription = null, tint = c.blue, modifier = Modifier.size(20.dp))
                Text(if (en) "Back" else "返回", color = c.blue, style = MaterialTheme.typography.bodyMedium)
            }
            Text(if (en) "Authorization" else "鉴权", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.weight(1f))
        }
        Spacer(Modifier.height(12.dp))
        if (account.user == null) {
            Text(if (en) "Sign in to your Server account before claiming a node key." else "认领节点 Key 需要先登录 Server 账号。", color = c.secondary)
            Spacer(Modifier.height(12.dp))
            XButton(if (en) "Sign in" else "前往登录", onClick = onRequireLogin ?: onBack, modifier = Modifier.fillMaxWidth())
        } else {
            Text(if (en) "Enter the node API key to add this device to your account." else "输入节点生成的 API Key，节点会出现在账号认领列表。", color = c.secondary)
            Spacer(Modifier.height(12.dp))
            XTextField(input, { input = it; error = null }, placeholder = if (en) "Node API key" else "节点 API Key",
                password = true, enabled = !busy, modifier = Modifier.fillMaxWidth(), keyboardType = KeyboardType.Password,
                imeAction = ImeAction.Done, onImeAction = { submit() })
            Spacer(Modifier.height(12.dp))
            XButton(if (busy) (if (en) "Claiming…" else "认领中…") else (if (en) "Claim key" else "认领到账号"),
                onClick = { submit() }, enabled = !busy && input.isNotBlank(), modifier = Modifier.fillMaxWidth())
            ErrorBanner(error, Modifier.padding(top = 8.dp).semantics { liveRegion = LiveRegionMode.Polite })
        }
    }
}

private enum class AuthKeyBadgeTone { Relay, Revoked }

@Composable
private fun AuthKeyKindBadge(text: String, tone: AuthKeyBadgeTone) {
    val c = LocalXColors.current
    val foreground = if (tone == AuthKeyBadgeTone.Relay) c.blue else c.red
    val background = if (tone == AuthKeyBadgeTone.Relay) c.blueSoft else c.red.copy(alpha = 0.12f)
    val border = if (tone == AuthKeyBadgeTone.Relay) c.blueBorder else c.red.copy(alpha = 0.28f)
    val shape = RoundedCornerShape(UiRadius.pill)
    Text(
        text,
        color = foreground,
        fontSize = 10.sp,
        fontWeight = FontWeight.Medium,
        maxLines = 1,
        overflow = TextOverflow.Clip,
        modifier = Modifier
            .clip(shape)
            .background(background)
            .border(UiRadius.hairline, border, shape)
            .padding(horizontal = 6.dp, vertical = 2.dp),
    )
}
