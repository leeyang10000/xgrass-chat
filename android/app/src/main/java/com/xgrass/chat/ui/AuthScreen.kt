package com.xgrass.chat.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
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
import com.xgrass.chat.data.AccountDeviceSelector
import com.xgrass.chat.data.ClaimedKey
import com.xgrass.chat.data.CreatedNodeKey
import com.xgrass.chat.data.LanBinding
import com.xgrass.chat.data.ManualNode
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.showAppToast
import kotlinx.coroutines.launch

private fun claimedKeyStatusText(key: ClaimedKey): String = when {
    !key.relayEndpoint.isNullOrBlank() -> "中继 · ${key.relayEndpoint.removePrefix("https://")}"
    key.relayStatus == "disabled" || key.relayStatus == "unsupported" -> "仅局域网（远程访问未开启）"
    key.relayStatus == "connecting" -> "中继连接中"
    key.relayStatus == "offline" || key.relayStatus == "revoked" -> "中继离线"
    else -> key.harnessId.takeLast(12)
}

/**
 * Settings → Auth. Creating a node API key talks to the connected node; Server
 * claim still requires an account session.
 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
fun AuthContent(
    container: AppContainer,
    modifier: Modifier = Modifier,
    onRequireLogin: (() -> Unit)? = null,
) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val account by container.connections.account.collectAsState()
    val bindings by container.connections.lanBindings.collectAsState()
    val manualNodes by container.connections.manualNodes.collectAsState()
    val session by container.nodeManager.info.collectAsState()

    var claimInput by remember { mutableStateOf("") }
    var showClaim by remember { mutableStateOf(false) }
    var claimBusy by remember { mutableStateOf(false) }
    var forgetLan by remember { mutableStateOf<LanBinding?>(null) }
    var deleteManual by remember { mutableStateOf<ManualNode?>(null) }
    var addKeyOpen by remember { mutableStateOf(false) }
    var addKeyName by remember { mutableStateOf("") }
    var addKeyToken by remember { mutableStateOf("") }
    var showAddKeyToken by remember { mutableStateOf(false) }
    var addKeyBusy by remember { mutableStateOf(false) }
    var addKeyError by remember { mutableStateOf<String?>(null) }
    var createdKey by remember { mutableStateOf<CreatedNodeKey?>(null) }
    var createdKeyCopied by remember { mutableStateOf(false) }
    var createdKeyClaimBusy by remember { mutableStateOf(false) }
    var createdKeyClaimed by remember { mutableStateOf(false) }
    val clipboard = LocalClipboardManager.current

    fun closeAddKeyDialog() {
        if (addKeyBusy || createdKeyClaimBusy) return
        addKeyOpen = false
        addKeyName = ""
        addKeyToken = ""
        showAddKeyToken = false
        addKeyError = null
        createdKey = null
        createdKeyCopied = false
        createdKeyClaimed = false
    }

    fun openAddKeyDialog() {
        if (session == null) {
            showAppToast(context, "请先连接节点")
            return
        }
        addKeyName = ""
        addKeyToken = ""
        showAddKeyToken = false
        addKeyError = null
        createdKey = null
        createdKeyCopied = false
        createdKeyClaimBusy = false
        createdKeyClaimed = false
        addKeyOpen = true
    }

    // Clear sensitive inputs/results on account, Server or node changes.
    LaunchedEffect(account.user?.id, account.serverUrl, session?.generation) {
        claimInput = ""
        showClaim = false
        claimBusy = false
        addKeyOpen = false
        addKeyName = ""
        addKeyToken = ""
        showAddKeyToken = false
        addKeyBusy = false
        addKeyError = null
        createdKey = null
        createdKeyCopied = false
        createdKeyClaimBusy = false
        createdKeyClaimed = false
    }

    Column(modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        Spacer(Modifier.height(8.dp))
        com.xgrass.chat.ui.components.NoticeBanner("节点 API Key 只显示一次；创建新 Key 不会展示或覆盖已有密钥。")
        Spacer(Modifier.height(12.dp))
        Text("账号与节点", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Text(account.serverUrl, color = c.muted, style = MaterialTheme.typography.bodySmall)
        session?.let { Text("当前节点：${it.label}", color = c.muted, style = MaterialTheme.typography.bodySmall) }
        Spacer(Modifier.height(6.dp))
        if (account.user == null) {
            Text(
                "请先登录 Server 账号，再认领节点 Key。",
                color = c.muted,
                style = MaterialTheme.typography.bodySmall,
            )
            Spacer(Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (onRequireLogin != null) {
                    XButton("前往登录", onClick = onRequireLogin, primary = false)
                    Spacer(Modifier.width(8.dp))
                }
                XButton("添加 API Key", onClick = { openAddKeyDialog() }, primary = false)
            }
        } else {
            Text(account.user!!.email, color = c.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (account.serverReachable != null) {
                Spacer(Modifier.height(4.dp))
                Text(
                    if (account.serverReachable == true) "Server 可达" else "无法连接 Server",
                    color = if (account.serverReachable == true) c.muted else c.danger,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            Spacer(Modifier.height(8.dp))
            Text("节点 API Key", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = claimInput,
                onValueChange = { claimInput = it },
                placeholder = "xg_…",
                password = true,
                showPassword = showClaim,
                enabled = !claimBusy,
                modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Password,
                imeAction = ImeAction.Done,
                trailing = {
                    XInlineIconButton(
                        icon = if (showClaim) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility,
                        contentDescription = if (showClaim) "隐藏 Key" else "显示 Key",
                        onClick = { showClaim = !showClaim },
                        enabled = !claimBusy,
                        visualSize = 36.dp,
                        iconSize = 18.dp,
                        tint = c.tertiary,
                        touchSize = 48.dp,
                    )
                },
            )
            Spacer(Modifier.height(8.dp))
            FlowRow(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                XButton(
                    text = if (claimBusy) "认领中…" else "认领",
                    onClick = {
                        if (claimBusy || claimInput.trim().isEmpty()) return@XButton
                        claimBusy = true
                        scope.launch {
                            val err = container.connections.claimKey(claimInput)
                            claimBusy = false
                            if (err == null) {
                                claimInput = ""
                                showAppToast(context, "认领成功，账号设备列表已刷新；当前聊天连接不会被自动切换。")
                            } else {
                                showAppToast(context, err)
                            }
                        }
                    },
                    enabled = !claimBusy && claimInput.isNotBlank(),
                )
                Spacer(Modifier.width(8.dp))
                XButton(
                    text = "添加 API Key",
                    onClick = { openAddKeyDialog() },
                    primary = false,
                )
                Spacer(Modifier.width(8.dp))
                XButton(
                    text = if (account.keysLoading) "刷新中…" else "刷新设备",
                    onClick = { container.connections.refreshKeys() },
                    primary = false,
                    enabled = !account.keysLoading,
                )
            }
            if (account.keysError != null) {
                LaunchedEffect(account.keysError) {
                    showAppToast(context, "获取节点失败：${account.keysError}")
                }
                Spacer(Modifier.height(6.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "获取节点失败",
                        color = c.muted,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        "重试",
                        color = c.blue,
                        fontSize = 13.sp,
                        modifier = Modifier.clickable { container.connections.refreshKeys() }.padding(8.dp),
                    )
                }
            }
            Spacer(Modifier.height(8.dp))
            Text("已认领节点", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            if (account.keysLoading && account.keys.isEmpty()) {
                Text("正在加载已认领节点…", color = c.muted, style = MaterialTheme.typography.bodySmall)
            } else if (account.keys.isEmpty()) {
                Text("暂无已认领节点", color = c.muted, style = MaterialTheme.typography.bodySmall)
            } else {
                Column(Modifier.fillMaxWidth()) {
                    for (key in AccountDeviceSelector.dedupe(account.keys)) {
                        Row(
                            Modifier.fillMaxWidth().padding(vertical = 5.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(key.displayName, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(claimedKeyStatusText(key), color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
            }
        }

        Spacer(Modifier.height(18.dp))
        Text("已保存直连凭据", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.height(4.dp))
        Text(
            "仅保存在本机（Android Keystore 加密）；这里不展示原始 Key。忘记/删除只清除本机记录，不会撤销远端节点 Key。",
            color = c.muted,
            style = MaterialTheme.typography.bodySmall,
        )
        Spacer(Modifier.height(8.dp))
        if (bindings.isEmpty() && manualNodes.isEmpty()) {
            Text("暂未保存直连设备", color = c.muted, style = MaterialTheme.typography.bodySmall)
        } else {
            for (binding in bindings) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp)
                        .background(c.surface, RoundedCornerShape(10.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            "${binding.name.ifBlank { binding.harnessId }} · …${binding.harnessId.takeLast(6)}",
                            style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            when {
                                binding.needsReentry -> "需要重新输入 API Key"
                                binding.token.isNullOrBlank() -> "未保存 Key"
                                binding.certPem.isNullOrBlank() -> "待确认信任"
                                else -> "已保存 Key · ${binding.allRoutes().size} 个已验证地址"
                            },
                            color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        "忘记",
                        color = c.danger,
                        fontSize = 13.sp,
                        modifier = Modifier.clickable { forgetLan = binding }.padding(8.dp),
                    )
                }
            }
            for (node in manualNodes) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp)
                        .background(c.surface, RoundedCornerShape(10.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(node.name, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            node.origin.removePrefix("https://").removePrefix("http://"),
                            color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        "删除",
                        color = c.danger,
                        fontSize = 13.sp,
                        modifier = Modifier.clickable { deleteManual = node }.padding(8.dp),
                    )
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }

    forgetLan?.let { binding ->
        ConfirmDialog(
            title = "忘记「${binding.name.ifBlank { binding.harnessId }}」？",
            text = "将删除本机保存的该设备局域网与手填直连关联及 API Key；若当前本地会话属于此设备会断开。不会撤销远端节点 Key，也不影响账号设备。",
            confirmLabel = "忘记此设备",
            danger = true,
            onConfirm = {
                container.connections.forgetLanDevice(binding.harnessId)
                forgetLan = null
            },
            onDismiss = { forgetLan = null },
        )
    }
    deleteManual?.let { node ->
        ConfirmDialog(
            title = "删除「${node.name}」？",
            text = "只删除本机保存的手填节点记录，不会撤销远端节点 Key。",
            confirmLabel = "删除",
            danger = true,
            onConfirm = {
                scope.launch { container.connections.forgetManualNode(node) }
                deleteManual = null
            },
            onDismiss = { deleteManual = null },
        )
    }
    if (addKeyOpen) {
        val created = createdKey
        val addNameFocus = remember { FocusRequester() }
        val addTokenFocus = remember { FocusRequester() }
        XDialog(
            title = if (created != null) "API Key 已创建" else "添加 API Key",
            onDismiss = { closeAddKeyDialog() },
        ) {
            if (created == null) {
                Text("名称", style = MaterialTheme.typography.bodySmall, color = c.muted)
                Spacer(Modifier.height(4.dp))
                XTextField(
                    value = addKeyName,
                    onValueChange = { addKeyName = it },
                    placeholder = "新 key",
                    enabled = !addKeyBusy,
                    modifier = Modifier.fillMaxWidth(),
                    imeAction = ImeAction.Next,
                    onImeAction = { addTokenFocus.requestFocus() },
                    focusRequester = addNameFocus,
                )
                Spacer(Modifier.height(10.dp))
                Text("API Key", style = MaterialTheme.typography.bodySmall, color = c.muted)
                Spacer(Modifier.height(4.dp))
                XTextField(
                    value = addKeyToken,
                    onValueChange = { addKeyToken = it },
                    placeholder = "xg_… 留空则自动生成",
                    password = true,
                    showPassword = showAddKeyToken,
                    enabled = !addKeyBusy,
                    modifier = Modifier.fillMaxWidth(),
                    keyboardType = KeyboardType.Password,
                    imeAction = ImeAction.Done,
                    focusRequester = addTokenFocus,
                    trailing = {
                        XInlineIconButton(
                            icon = if (showAddKeyToken) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility,
                            contentDescription = if (showAddKeyToken) "隐藏 API Key" else "显示 API Key",
                            onClick = { showAddKeyToken = !showAddKeyToken },
                            enabled = !addKeyBusy,
                            visualSize = 36.dp,
                            iconSize = 18.dp,
                            tint = c.tertiary,
                            touchSize = 48.dp,
                        )
                    },
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    "手填须以 xg_ 开头；关闭后原值只显示一次。",
                    color = c.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
                ErrorBanner(addKeyError, Modifier.padding(top = 8.dp))
                Spacer(Modifier.height(14.dp))
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    XButton(
                        text = "取消",
                        onClick = { closeAddKeyDialog() },
                        primary = false,
                        enabled = !addKeyBusy,
                    )
                    Spacer(Modifier.width(8.dp))
                    XButton(
                        text = if (addKeyBusy) "创建中…" else "创建",
                        onClick = {
                            if (addKeyBusy) return@XButton
                            addKeyBusy = true
                            addKeyError = null
                            val startGeneration = container.nodeManager.currentGeneration()
                            scope.launch {
                                val result = container.connections.createNodeKey(addKeyName, addKeyToken)
                                addKeyBusy = false
                                if (container.nodeManager.currentGeneration() != startGeneration) return@launch
                                result.fold(
                                    onSuccess = { newKey ->
                                        createdKey = newKey
                                        addKeyName = ""
                                        addKeyToken = ""
                                        showAddKeyToken = false
                                        createdKeyCopied = false
                                        createdKeyClaimed = false
                                        showAppToast(context, "已创建 API Key；原值只显示这一次，请立即复制保存。")
                                    },
                                    onFailure = { addKeyError = it.message ?: "创建失败" },
                                )
                            }
                        },
                        enabled = !addKeyBusy,
                    )
                }
            } else {
                Text(created.name, color = c.muted, style = MaterialTheme.typography.bodySmall)
                Spacer(Modifier.height(6.dp))
                Column(
                    Modifier
                        .fillMaxWidth()
                        .background(c.surface, RoundedCornerShape(10.dp))
                        .padding(10.dp),
                ) {
                    SelectionContainer {
                        Text(created.token, color = c.text, style = MaterialTheme.typography.bodyMedium)
                    }
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    "请立即复制保存；关闭后无法再次查看原值。",
                    color = c.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
                ErrorBanner(addKeyError, Modifier.padding(top = 8.dp))
                Spacer(Modifier.height(8.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    XButton(
                        text = if (createdKeyCopied) "已复制" else "复制",
                        onClick = {
                            clipboard.setText(AnnotatedString(created.token))
                            createdKeyCopied = true
                            showAppToast(context, "已复制 API Key")
                        },
                        primary = false,
                        enabled = !addKeyBusy,
                    )
                    if (account.user != null) {
                        Spacer(Modifier.width(8.dp))
                        XButton(
                            text = when {
                                createdKeyClaimed -> "已认领"
                                createdKeyClaimBusy -> "认领中…"
                                else -> "认领此 Key"
                            },
                            onClick = {
                                if (createdKeyClaimBusy || createdKeyClaimed) return@XButton
                                createdKeyClaimBusy = true
                                addKeyError = null
                                val startGeneration = container.nodeManager.currentGeneration()
                                scope.launch {
                                    val err = container.connections.claimKey(created.token)
                                    createdKeyClaimBusy = false
                                    if (container.nodeManager.currentGeneration() != startGeneration) return@launch
                                    if (err == null) {
                                        createdKeyClaimed = true
                                        showAppToast(context, "认领成功，账号设备列表已刷新；当前聊天连接不会被自动切换。")
                                    } else {
                                        addKeyError = err
                                    }
                                }
                            },
                            primary = false,
                            enabled = !createdKeyClaimBusy && !createdKeyClaimed && !addKeyBusy,
                        )
                    }
                }
                Spacer(Modifier.height(14.dp))
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    XButton(
                        text = "完成",
                        onClick = { closeAddKeyDialog() },
                        enabled = !addKeyBusy && !createdKeyClaimBusy,
                    )
                }
            }
        }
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
            XTextField(input, { input = it; error = null }, placeholder = if (en) "Node API key starting with xg_" else "xg_ 开头的节点 API Key",
                password = true, enabled = !busy, modifier = Modifier.fillMaxWidth(), keyboardType = KeyboardType.Password,
                imeAction = ImeAction.Done, onImeAction = { submit() })
            Spacer(Modifier.height(12.dp))
            XButton(if (busy) (if (en) "Claiming…" else "认领中…") else (if (en) "Claim key" else "认领到账号"),
                onClick = { submit() }, enabled = !busy && input.isNotBlank(), modifier = Modifier.fillMaxWidth())
            ErrorBanner(error, Modifier.padding(top = 8.dp).semantics { liveRegion = LiveRegionMode.Polite })
        }
    }
}
