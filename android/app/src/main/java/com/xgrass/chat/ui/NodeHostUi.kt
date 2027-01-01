package com.xgrass.chat.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowBack
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.google.gson.JsonObject
import com.xgrass.chat.AppContainer
import com.xgrass.chat.cua.AppEntry
import com.xgrass.chat.cua.ControlPolicy
import com.xgrass.chat.cua.ControlProjection
import com.xgrass.chat.cua.GrantResult
import com.xgrass.chat.cua.XgrassAccessibilityService
import com.xgrass.chat.data.CreatedNodeKey
import com.xgrass.chat.data.NodeKeyMeta
import com.xgrass.chat.node.NodeHostService
import com.xgrass.chat.node.NodePhase
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeTone
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.XDialogActionButton
import com.xgrass.chat.ui.components.XDialogShell
import com.xgrass.chat.ui.components.XGroupCard
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.XNoticeBanner
import com.xgrass.chat.ui.components.XStatusTag
import com.xgrass.chat.ui.components.showAppToast
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
private fun NodeScreenScaffold(
    title: String,
    onBack: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = LocalXColors.current
    BackHandler(onBack = onBack)
    Column(Modifier.fillMaxSize().background(c.bg).safeDrawingPadding()) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            XInlineIconButton(Icons.Outlined.ArrowBack, "返回", onBack, tint = c.text)
            Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = c.text)
        }
        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp).padding(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
            content = content,
        )
    }
}

/** Local node row shown in ConnectionScreen: start, connect, manage, stop, retry. */
@Composable
fun LocalNodeSection(container: AppContainer, onManage: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val state by container.nodeHost.state.collectAsStateWithLifecycle()
    val session by container.nodeManager.info.collectAsStateWithLifecycle()
    val connection by container.connections.connection.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var connectBusy by remember { mutableStateOf(false) }
    var connectError by remember { mutableStateOf<String?>(null) }
    val connected = session?.source == "embedded" && session?.harnessId == state.harnessId

    XGroupCard(Modifier.padding(bottom = 14.dp).testTag("local-node-section")) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("本机节点", style = MaterialTheme.typography.titleSmall, color = c.text, fontWeight = FontWeight.SemiBold)
                    Text(
                        when (state.phase) {
                            NodePhase.STOPPED -> "未运行 · 在手机上直接运行完整 Rust 节点"
                            NodePhase.STARTING -> "正在启动…"
                            NodePhase.RUNNING -> "运行中 · ${state.harnessId.orEmpty()}"
                            NodePhase.STOPPING -> "正在停止…"
                            NodePhase.FAILED -> "启动失败"
                        },
                        color = c.muted, fontSize = 12.sp,
                    )
                }
                XStatusTag(
                    text = when (state.phase) {
                        NodePhase.RUNNING -> "运行中"
                        NodePhase.STARTING -> "启动中"
                        NodePhase.STOPPING -> "停止中"
                        NodePhase.FAILED -> "失败"
                        NodePhase.STOPPED -> "未启动"
                    },
                    color = when (state.phase) {
                        NodePhase.RUNNING -> c.green
                        NodePhase.FAILED -> c.danger
                        else -> c.muted
                    },
                    background = c.surfaceStrong,
                )
            }
            if (state.error != null) ErrorBanner(state.error!!)
            if (connectError != null) ErrorBanner(connectError!!)
            if (connection.connectingKey?.startsWith("embedded:") == true) {
                Text(connection.connectingLabel ?: "正在连接本机节点…", color = c.muted, fontSize = 12.sp)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                when (state.phase) {
                    NodePhase.STOPPED, NodePhase.FAILED -> {
                        XButton(
                            if (state.phase == NodePhase.FAILED) "重试启动" else "启动本机节点",
                            onClick = {
                                connectError = null
                                container.nodeHost.retainForRetry()
                                NodeHostService.start(context)
                            },
                            modifier = Modifier.weight(1f),
                        )
                    }
                    NodePhase.STARTING -> {
                        XButton("正在启动…", onClick = {}, enabled = false, modifier = Modifier.weight(1f))
                    }
                    NodePhase.STOPPING -> {
                        XButton("正在停止…", onClick = {}, enabled = false, modifier = Modifier.weight(1f))
                    }
                    NodePhase.RUNNING -> {
                        XButton(
                            if (connected) "已连接" else "连接本机",
                            onClick = {
                                if (connectBusy) return@XButton
                                connectBusy = true
                                connectError = null
                                scope.launch {
                                    when (val result = container.connections.connectEmbedded()) {
                                        is com.xgrass.chat.data.ConnectOutcome.Error -> connectError = result.message
                                        is com.xgrass.chat.data.ConnectOutcome.NeedKey -> connectError = result.message
                                        else -> Unit
                                    }
                                    connectBusy = false
                                }
                            },
                            enabled = !connected && !connectBusy,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
                if (state.phase == NodePhase.RUNNING) {
                    XButton("管理", onClick = onManage, primary = false, modifier = Modifier.weight(1f))
                }
                if (state.phase == NodePhase.RUNNING || state.phase == NodePhase.STARTING) {
                    XButton(
                        "停止",
                        onClick = {
                            connectError = null
                            NodeHostService.stopNode(context)
                        },
                        primary = false,
                        danger = true,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
fun NodeHostManagementScreen(container: AppContainer, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val nodeState by container.nodeHost.state.collectAsStateWithLifecycle()
    val lanStatus by container.nodeHost.lanStatus.collectAsStateWithLifecycle()
    val relayStatus by container.nodeHost.relayStatus.collectAsStateWithLifecycle()
    val publishState by container.nodeHost.publishState.collectAsStateWithLifecycle()
    val control by container.controlSession.state.collectAsStateWithLifecycle()
    val account by container.connections.account.collectAsStateWithLifecycle()
    val session by container.nodeManager.info.collectAsStateWithLifecycle()
    var showControl by rememberSaveable { mutableStateOf(false) }
    var keys by remember { mutableStateOf<List<NodeKeyMeta>>(emptyList()) }
    var keysError by remember { mutableStateOf<String?>(null) }
    var actionMessage by remember { mutableStateOf<String?>(null) }
    var actionError by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var createDialog by remember { mutableStateOf(false) }
    var createdKey by remember { mutableStateOf<CreatedNodeKey?>(null) }
    var revokeTarget by remember { mutableStateOf<NodeKeyMeta?>(null) }
    var bindBusy by remember { mutableStateOf(false) }
    val connected = session?.source == "embedded" && session?.harnessId == nodeState.harnessId

    if (showControl) {
        PhoneControlScreen(container, onBack = { showControl = false })
        return
    }

    fun refreshAll() {
        scope.launch {
            busy = true
            actionError = null
            runCatching { container.nodeHost.refreshStatus() }
            container.nodeHost.refreshLanStatus()
            container.nodeHost.refreshRelayStatus()
            container.nodeHost.listKeys().fold(
                onSuccess = { keys = it; keysError = null },
                onFailure = { keysError = it.message ?: "无法读取节点 Key" },
            )
            busy = false
        }
    }

    LaunchedEffect(nodeState.hostEpoch, nodeState.phase) {
        if (nodeState.phase == NodePhase.RUNNING) refreshAll()
    }
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, nodeState.phase) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME && nodeState.phase == NodePhase.RUNNING) refreshAll()
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    NodeScreenScaffold("本机节点", onBack) {
        val visibleKeys = keys.filter { !it.default && it.name != "Android Local" && !it.revoked }
        val lanEnabled = lanStatus?.get("enabled")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val lanListening = lanStatus?.get("listening")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val lanPort = runCatching { lanStatus?.get("port")?.takeIf { it.isJsonPrimitive }?.asInt }.getOrNull()
        val lanAddresses = runCatching {
            lanStatus?.getAsJsonArray("addresses")?.mapNotNull { it.takeIf { e -> e.isJsonPrimitive }?.asString } ?: emptyList()
        }.getOrDefault(emptyList())
        val lanFingerprint = lanStatus?.get("fingerprint")?.takeIf { it.isJsonPrimitive }?.asString
        val lanError = lanStatus?.get("error")?.takeIf { it.isJsonPrimitive }?.asString
        val relayEnabled = relayStatus?.get("enabled")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val relayStatusText = relayStatus?.get("status")?.takeIf { it.isJsonPrimitive }?.asString.orEmpty().ifBlank { "disabled" }
        val relayReason = relayStatus?.get("reason_code")?.takeIf { it.isJsonPrimitive }?.asString
        val relayPublic = relayStatus?.get("public_origin")?.takeIf { it.isJsonPrimitive }?.asString

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("节点状态", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                NodeInfoLine("状态", when (nodeState.phase) {
                    NodePhase.RUNNING -> "运行中"
                    NodePhase.STARTING -> "启动中"
                    NodePhase.STOPPING -> "停止中"
                    NodePhase.FAILED -> "失败：${nodeState.error ?: ""}"
                    NodePhase.STOPPED -> "未启动"
                })
                NodeInfoLine("节点 ID", nodeState.harnessId ?: "—")
                NodeInfoLine("本机地址", nodeState.origin ?: "—")
                if (nodeState.error != null) ErrorBanner(nodeState.error!!)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                    when (nodeState.phase) {
                        NodePhase.RUNNING -> {
                            XButton(
                                if (connected) "已连接本机" else "连接本机",
                                onClick = {
                                    scope.launch {
                                        when (val result = container.connections.connectEmbedded()) {
                                            is com.xgrass.chat.data.ConnectOutcome.Error -> actionError = result.message
                                            is com.xgrass.chat.data.ConnectOutcome.NeedKey -> actionError = result.message
                                            else -> actionMessage = "已连接本机节点"
                                        }
                                    }
                                },
                                enabled = !connected,
                                modifier = Modifier.weight(1f),
                            )
                            XButton("停止节点", onClick = { NodeHostService.stopNode(context) }, primary = false, danger = true, modifier = Modifier.weight(1f))
                        }
                        NodePhase.STARTING, NodePhase.STOPPING -> XButton("处理中…", onClick = {}, enabled = false, modifier = Modifier.weight(1f))
                        else -> XButton(
                            if (nodeState.phase == NodePhase.FAILED) "重试启动" else "启动本机节点",
                            onClick = {
                                container.nodeHost.retainForRetry()
                                NodeHostService.start(context)
                            },
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
            }
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("手机控制", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                Text(
                    when (control.state) {
                        ControlProjection.STATE_ACTIVE -> "控制中 · 剩余 ${formatRemaining(control.remainingMs)} · ${control.packages.size} 个应用"
                        ControlProjection.STATE_EXPIRED -> "已失效（${control.reason ?: "expired"}）"
                        ControlProjection.STATE_NEEDS_ACCESSIBILITY -> "需要开启无障碍服务"
                        ControlProjection.STATE_PAUSED -> "已暂停"
                        else -> "未开启"
                    },
                    color = c.secondary, fontSize = 13.sp,
                )
                Text(
                    "与「设置 → 桌面控制」不同：手机控制只由本机持有人限时授权，仅影响手机上选定的应用，远程客户端无法开启。",
                    color = c.muted, fontSize = 12.sp,
                )
                XButton("进入手机控制", onClick = { showControl = true }, modifier = Modifier.fillMaxWidth(), enabled = nodeState.phase == NodePhase.RUNNING)
                if (nodeState.phase != NodePhase.RUNNING) {
                    Text("请先启动本机节点。", color = c.muted, fontSize = 12.sp)
                }
            }
        }

        if (actionError != null) ErrorBanner(actionError!!)
        if (actionMessage != null) XNoticeBanner(actionMessage!!, tone = NoticeTone.Info)

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("局域网访问", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                SectionSwitchRow(
                    title = "允许同一局域网连接",
                    hint = "默认关闭。仅在 Wi-Fi/以太网可用时绑定本机局域网地址，不监听公网接口。",
                    checked = lanEnabled,
                    enabled = nodeState.phase == NodePhase.RUNNING && !busy,
                ) { next ->
                    scope.launch {
                        busy = true
                        actionError = null
                        container.nodeHost.setLanEnabled(next).fold(
                            onSuccess = { actionMessage = if (next) "局域网访问已开启" else "局域网访问已关闭" },
                            onFailure = { actionError = it.message ?: "切换失败" },
                        )
                        busy = false
                    }
                }
                if (lanError != null) ErrorBanner(lanError)
                if (lanEnabled) {
                    if (lanListening && lanPort != null) {
                        Text("监听端口：$lanPort", color = c.secondary, fontSize = 13.sp)
                        if (lanAddresses.isEmpty()) {
                            Text("没有可用的局域网 IPv4 地址（请连接 Wi-Fi 或以太网）", color = c.danger, fontSize = 12.sp)
                        } else {
                            lanAddresses.forEach { addr ->
                                SelectionContainer {
                                    Text("HTTPS 地址：https://$addr:$lanPort", color = c.text, fontSize = 13.sp)
                                }
                            }
                        }
                        if (!lanFingerprint.isNullOrBlank()) {
                            Text("证书 SHA-256 指纹", color = c.muted, fontSize = 12.sp)
                            SelectionContainer { Text(lanFingerprint, color = c.text, style = XType.mono(11f)) }
                        }
                        if (publishState.published) {
                            Text("已广播发现服务：${publishState.instanceName}", color = c.muted, fontSize = 12.sp)
                        } else if (publishState.reason != null) {
                            Text("发现服务广播失败（${publishState.reason}），请在另一台客户端手填上面的 HTTPS 地址。", color = c.amber, fontSize = 12.sp)
                        } else {
                            Text("正在广播局域网发现服务…", color = c.muted, fontSize = 12.sp)
                        }
                    } else {
                        Text("局域网监听未就绪（请保持 Wi-Fi/以太网连接，或检查错误信息）。", color = c.amber, fontSize = 12.sp)
                    }
                } else {
                    Text("关闭后局域网客户端无法连接，本机连接与中继不受影响。", color = c.muted, fontSize = 12.sp)
                }
            }
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("外部访问 Key", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text, modifier = Modifier.weight(1f))
                    XButton("新建 Key", onClick = { createDialog = true }, enabled = nodeState.phase == NodePhase.RUNNING && !busy, primary = false)
                }
                Text("仅显示在此手机创建的局域网/远程 Key 元数据；本机应用 Key 与默认业务 Key 不会显示。新建的 Key 只展示一次。", color = c.muted, fontSize = 12.sp)
                if (keysError != null) ErrorBanner(keysError!!)
                if (visibleKeys.isEmpty()) {
                    Text("暂无外部访问 Key", color = c.muted, fontSize = 13.sp, modifier = Modifier.padding(vertical = 6.dp))
                } else {
                    visibleKeys.forEach { key ->
                        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(key.name, color = c.text, fontSize = 14.sp)
                                Text("ID ${key.id} · 可在局域网或中继使用", color = c.muted, fontSize = 11.sp)
                            }
                            XButton("撤销", onClick = { revokeTarget = key }, primary = false, danger = true)
                        }
                        XCardRowDivider()
                    }
                }
            }
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Server 中继", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                Text(
                    when (relayStatusText) {
                        "ready" -> "在线" + (relayPublic?.let { " · $it" } ?: "")
                        "connecting" -> "连接中"
                        "disabled" -> "未开启"
                        "offline" -> "离线" + (relayReason?.let { "（$it）" } ?: "")
                        "rejected", "denied" -> "策略拒绝" + (relayReason?.let { "（$it）" } ?: "")
                        else -> relayStatusText + (relayReason?.let { " · $it" } ?: "")
                    },
                    color = c.secondary, fontSize = 13.sp,
                )
                if (!account.hasSession) {
                    XNoticeBanner("绑定中继前，请先在连接面板登录 Server 账号。节点会使用当前账号会话在本机完成绑定，不保存账号密码。", tone = NoticeTone.Info)
                } else {
                    val serverUrl = account.serverUrl.ifBlank { container.connections.effectiveServerUrl() }
                    Text("当前账号：${account.user?.email ?: "已登录"} · $serverUrl", color = c.muted, fontSize = 12.sp)
                    XButton(
                        if (bindBusy) "正在绑定…" else "绑定到当前账号",
                        onClick = {
                            if (bindBusy) return@XButton
                            bindBusy = true
                            actionError = null
                            scope.launch {
                                val sessionData = container.connections.accountSessionForNodeBind()
                                if (sessionData == null) {
                                    actionError = "当前账号会话不可用，请重新登录"
                                } else {
                                    container.nodeHost.bindToServer(sessionData.first, sessionData.second, "Android 手机").fold(
                                        onSuccess = { actionMessage = "已绑定到当前 Server 账号，可开启中继" },
                                        onFailure = { actionError = it.message ?: "绑定失败" },
                                    )
                                    container.nodeHost.refreshRelayStatus()
                                }
                                bindBusy = false
                            }
                        },
                        enabled = !bindBusy && nodeState.phase == NodePhase.RUNNING,
                        primary = false,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                SectionSwitchRow(
                    title = "启用 Server 中继",
                    hint = "使用节点私有回环监听与现有中继协议，不另开公网端口。关闭局域网不影响中继。",
                    checked = relayEnabled,
                    enabled = nodeState.phase == NodePhase.RUNNING && account.hasSession && !busy,
                ) { next ->
                    scope.launch {
                        busy = true
                        actionError = null
                        container.nodeHost.setRelayEnabled(next).fold(
                            onSuccess = { actionMessage = if (next) "已请求开启中继" else "已关闭中继" },
                            onFailure = { actionError = it.message ?: "切换中继失败" },
                        )
                        busy = false
                    }
                }
            }
        }
    }

    if (createDialog) {
        CreateNodeKeyDialog(
            onDismiss = { createDialog = false },
            onCreate = { name ->
                scope.launch {
                    container.nodeHost.createKey(name).fold(
                        onSuccess = { created ->
                            createDialog = false
                            createdKey = created
                            actionError = null
                            container.nodeHost.listKeys().onSuccess { keys = it }
                        },
                        onFailure = { actionError = it.message ?: "创建 Key 失败"; createDialog = false },
                    )
                }
            },
        )
    }
    createdKey?.let { created ->
        XDialogShell(
            title = "新 Key（仅显示一次）",
            onDismiss = { createdKey = null },
            actions = {
                XDialogActionButton("我已保存", primary = true, onClick = { createdKey = null })
            },
        ) {
            Text("请立即复制并妥善保存。关闭后节点不会再次显示此 Key。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            SelectionContainer {
                Text(created.token, color = c.text, style = XType.mono(12f))
            }
        }
    }
    revokeTarget?.let { key ->
        XDialogShell(
            title = "撤销 Key「${key.name}」？",
            onDismiss = { revokeTarget = null },
            actions = {
                XDialogActionButton("取消", onClick = { revokeTarget = null })
                XDialogActionButton("撤销", primary = true, onClick = {
                    revokeTarget = null
                    scope.launch {
                        container.nodeHost.revokeKey(key.id).fold(
                            onSuccess = {
                                actionMessage = "已撤销该 Key"
                                container.nodeHost.listKeys().onSuccess { keys = it }
                            },
                            onFailure = { actionError = it.message ?: "撤销失败" },
                        )
                    }
                })
            },
        ) {
            Text("撤销后使用该 Key 的连接会立即断开，未完成的请求也会终止。", color = c.secondary)
        }
    }
}

@Composable
private fun NodeInfoLine(label: String, value: String) {
    val c = LocalXColors.current
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(label, color = c.muted, fontSize = 13.sp)
        Text(value, color = c.text, fontSize = 13.sp, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun CreateNodeKeyDialog(onDismiss: () -> Unit, onCreate: (String) -> Unit) {
    val c = LocalXColors.current
    var name by remember { mutableStateOf("") }
    XDialogShell(
        title = "新建外部访问 Key",
        onDismiss = onDismiss,
        actions = {
            XDialogActionButton("取消", onClick = onDismiss)
            XDialogActionButton("创建", primary = true, enabled = name.trim().isNotEmpty(), onClick = { onCreate(name.trim()) })
        },
    ) {
        Text("名称只用于在此手机辨认设备，例如「我的电脑」。", color = c.secondary, style = MaterialTheme.typography.bodySmall)
        XTextField(value = name, onValueChange = { if (it.length <= 48) name = it }, placeholder = "Key 名称", imeAction = ImeAction.Done, modifier = Modifier.fillMaxWidth())
    }
}

@Composable
fun PhoneControlScreen(container: AppContainer, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val nodeState by container.nodeHost.state.collectAsStateWithLifecycle()
    val projection by container.controlSession.state.collectAsStateWithLifecycle()
    val lifecycleOwner = LocalLifecycleOwner.current
    var accessibilityBound by remember { mutableStateOf(XgrassAccessibilityService.isConnected()) }
    var selected by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    var durationMinutes by rememberSaveable { mutableStateOf(10) }
    var allowScreenshot by rememberSaveable { mutableStateOf(false) }
    var apps by remember { mutableStateOf<List<AppEntry>>(emptyList()) }
    var showPicker by rememberSaveable { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    var notificationsOk by remember { mutableStateOf(checkNotifications(context, container)) }
    val screenshotSupported = Build.VERSION.SDK_INT >= 34

    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        notificationsOk = granted && checkNotifications(context, container)
        if (!notificationsOk) error = "未授予通知权限，无法开始限时控制。"
    }

    fun refreshAccessibility() {
        accessibilityBound = XgrassAccessibilityService.isConnected() &&
            XgrassAccessibilityService.instance.get()?.accessibilityBound() == true
        container.refreshAccessibilityState()
    }

    LaunchedEffect(Unit) {
        refreshAccessibility()
        notificationsOk = checkNotifications(context, container)
        apps = withContext(Dispatchers.IO) { queryLaunchableApps(context) }
    }
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                refreshAccessibility()
                notificationsOk = checkNotifications(context, container)
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }
    LaunchedEffect(projection.state) {
        while (projection.state == ControlProjection.STATE_ACTIVE) {
            container.controlSession.tick()
            delay(500)
        }
    }

    NodeScreenScaffold("手机控制", onBack) {
        XNoticeBanner(
            "手机是唯一授权方：必须由手机前台持有人选择允许的应用并限时开启；远程客户端、模型或桌面「自动批准」都不能开启或延长。",
            tone = NoticeTone.Info,
        )
        if (nodeState.phase != NodePhase.RUNNING) {
            XNoticeBanner("本机节点未运行，无法开启手机控制。请先返回启动本机节点。", tone = NoticeTone.Warn)
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("无障碍服务", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                Text(
                    if (accessibilityBound) "已启用（仅在你开启限时控制后读取获准应用的窗口）"
                    else "未启用。需要手动前往系统设置开启 Xgrass 无障碍服务；已绑定服务不等于已授权。",
                    color = if (accessibilityBound) c.green else c.amber, fontSize = 13.sp,
                )
                Text("用途：读取获准应用的窗口控件信息，执行点击、替换文本、滚动、返回等操作；可选窗口截图（Android 14+）。未授权时不读取任何窗口，不缓存内容，不访问剪贴板。", color = c.muted, fontSize = 12.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    XButton("打开系统无障碍设置", onClick = {
                        runCatching { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
                    }, primary = false)
                    XButton("重新检查", onClick = { refreshAccessibility(); notificationsOk = checkNotifications(context, container) }, primary = false)
                }
            }
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("授权范围", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                Text("可控制动作：查看窗口控件树、点击元素、替换文本（仅非密码输入框）、滚动/滑动、返回、按包名启动获准应用。不提供任意脚本、全屏坐标、剪贴板、系统授权或密码输入。", color = c.muted, fontSize = 12.sp)
                XButton(
                    "选择允许的应用（已选 ${selected.size}）",
                    onClick = { showPicker = true },
                    primary = false,
                    enabled = projection.state != ControlProjection.STATE_ACTIVE,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (selected.isNotEmpty()) {
                    val labels = apps.associate { it.packageName to it.label }
                    Text(
                        selected.joinToString("、") { labels[it] ?: it },
                        color = c.text, fontSize = 13.sp,
                    )
                } else {
                    Text("首次允许列表为空，必须至少选择 1 个应用。", color = c.muted, fontSize = 12.sp)
                }
                Spacer(Modifier.height(2.dp))
                Text("控制时长", color = c.secondary, fontSize = 13.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf(5, 10, 30).forEach { minutes ->
                        XButton(
                            "$minutes 分钟",
                            onClick = { durationMinutes = minutes },
                            primary = durationMinutes == minutes,
                            enabled = projection.state != ControlProjection.STATE_ACTIVE,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
                SectionSwitchRow(
                    title = "允许窗口截图",
                    hint = if (screenshotSupported) "默认关闭。开启后，若模型支持图片且任务显式请求，才会截取当前获准窗口（不落盘、不写日志）。"
                    else "当前系统低于 Android 14，不支持窗口截图，仅提供控件信息。",
                    checked = allowScreenshot && screenshotSupported,
                    enabled = screenshotSupported && projection.state != ControlProjection.STATE_ACTIVE,
                ) { allowScreenshot = it }
                XNoticeBanner(
                    "模型与远程客户端可能看到：所选应用的窗口文本、控件角色/可用动作/边界，以及你开启截图后的窗口图像。密码框文本与动作会被过滤；Xgrass 自身、系统授权/安装/锁屏/支付界面不会被操作，遇到时任务停止并请求人工接管。",
                    tone = NoticeTone.Info,
                )
            }
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("当前状态", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                val active = projection.state == ControlProjection.STATE_ACTIVE
                Text(
                    when (projection.state) {
                        ControlProjection.STATE_ACTIVE -> "控制中 · 剩余 ${formatRemaining(projection.remainingMs)}"
                        ControlProjection.STATE_EXPIRED -> "已失效（${projection.reason ?: "expired"}），需要重新授权"
                        ControlProjection.STATE_NEEDS_ACCESSIBILITY -> "需要开启无障碍服务"
                        ControlProjection.STATE_READY_TO_GRANT -> "可授权"
                        ControlProjection.STATE_PAUSED -> "已暂停"
                        else -> "未开启"
                    },
                    color = if (active) c.green else c.secondary, fontSize = 14.sp, fontWeight = FontWeight.Medium,
                )
                Text("锁屏、手动停止、超时、无障碍解绑、节点停止、进程重建或远端撤销都会立即使授权失效；不会持久化，也不会自动恢复。", color = c.muted, fontSize = 12.sp)
                if (!notificationsOk) {
                    XNoticeBanner("通知不可用：必须先允许通知并保持常驻通知可见，才能开始限时控制。", tone = NoticeTone.Warn)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                            XButton("允许通知", onClick = { permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS) }, primary = false)
                        }
                        XButton("系统通知设置", onClick = {
                            runCatching {
                                context.startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                                    .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                            }
                        }, primary = false)
                    }
                }
                if (error != null) ErrorBanner(error!!)
                if (notice != null) XNoticeBanner(notice!!, tone = NoticeTone.Info)
                if (active) {
                    XButton("停止控制", onClick = {
                        container.controlSession.revoke("manual_stop")
                        container.controlExecutor.invalidateForGrantChange()
                        container.dispatchControlProjection()
                        notice = "已停止控制，后续动作会被拒绝"
                        error = null
                    }, danger = true, modifier = Modifier.fillMaxWidth())
                } else {
                    XButton("开始限时控制", onClick = {
                        error = null
                        notice = null
                        if (nodeState.phase != NodePhase.RUNNING) {
                            error = "请先启动本机节点。"
                        } else if (!accessibilityBound) {
                            error = "请先开启 Xgrass 无障碍服务。"
                        } else if (selected.isEmpty()) {
                            error = "请至少选择一个允许控制的应用。"
                        } else if (!notificationsOk) {
                            error = "通知不可用，请在系统设置中允许通知后重试。"
                        } else {
                            when (val result = container.controlSession.grant(
                                packages = selected,
                                durationMs = durationMinutes * 60_000L,
                                allowScreenshot = allowScreenshot && screenshotSupported,
                                accessibilityBound = accessibilityBound,
                                notificationsAvailable = notificationsOk,
                            )) {
                                is GrantResult.Rejected -> error = result.message
                                is GrantResult.Granted -> {
                                    notice = "已开启 ${durationMinutes} 分钟限时控制"
                                    container.dispatchControlProjection()
                                }
                            }
                        }
                    }, enabled = nodeState.phase == NodePhase.RUNNING, modifier = Modifier.fillMaxWidth())
                }
            }
        }
    }

    if (showPicker) {
        AppPickerDialog(
            apps = apps,
            initial = selected.toSet(),
            onDismiss = { showPicker = false },
            onConfirm = { next ->
                selected = ArrayList(next)
                showPicker = false
            },
        )
    }
}

@Composable
private fun AppPickerDialog(
    apps: List<AppEntry>,
    initial: Set<String>,
    onDismiss: () -> Unit,
    onConfirm: (Set<String>) -> Unit,
) {
    val c = LocalXColors.current
    var query by remember { mutableStateOf("") }
    var picked by remember { mutableStateOf(initial) }
    val filtered = remember(query, apps) {
        val q = query.trim().lowercase()
        if (q.isEmpty()) apps else apps.filter { it.label.lowercase().contains(q) || it.packageName.lowercase().contains(q) }
    }
    XDialogShell(
        title = "选择允许控制的应用",
        onDismiss = onDismiss,
        actions = {
            XDialogActionButton("取消", onClick = onDismiss)
            XDialogActionButton("确定（${picked.size}）", primary = true, onClick = { onConfirm(picked) })
        },
    ) {
        XTextField(value = query, onValueChange = { query = it }, placeholder = "搜索应用名称或包名", modifier = Modifier.fillMaxWidth())
        if (filtered.isEmpty()) {
            Text("没有匹配的可启动应用", color = c.muted, fontSize = 13.sp, modifier = Modifier.padding(vertical = 12.dp))
        } else {
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 420.dp)) {
                items(filtered, key = { it.packageName }) { app ->
                    val checked = app.packageName in picked
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 52.dp).clickable(role = Role.Checkbox) {
                            picked = if (checked) picked - app.packageName else picked + app.packageName
                        }.padding(horizontal = 4.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            if (checked) Icons.Outlined.CheckCircle else Icons.Outlined.RadioButtonUnchecked,
                            contentDescription = if (checked) "已选择" else "未选择",
                            tint = if (checked) c.blue else c.muted,
                            modifier = Modifier.size(22.dp),
                        )
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(app.label, color = c.text, fontSize = 14.sp)
                            Text(app.packageName, color = c.muted, fontSize = 11.sp)
                        }
                    }
                }
            }
        }
    }
}

private fun checkNotifications(context: android.content.Context, container: AppContainer): Boolean {
    if (Build.VERSION.SDK_INT >= 33 &&
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) return false
    return container.notifications.hasPermission() && NotificationManagerCompat.from(context).areNotificationsEnabled()
}

private fun queryLaunchableApps(context: android.content.Context): List<AppEntry> {
    val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val pm = context.packageManager
    val resolved = runCatching {
        if (Build.VERSION.SDK_INT >= 33) {
            pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            pm.queryIntentActivities(intent, 0)
        }
    }.getOrDefault(emptyList())
    return resolved.mapNotNull { info ->
        val pkg = info.activityInfo?.packageName ?: return@mapNotNull null
        if (!ControlPolicy.isEligiblePackage(pkg)) return@mapNotNull null
        val label = runCatching { info.loadLabel(pm)?.toString() }.getOrNull().orEmpty().ifBlank { pkg }
        AppEntry(pkg, label)
    }.distinctBy { it.packageName }.sortedBy { it.label.lowercase() }
}

private fun formatRemaining(ms: Long?): String {
    val total = ((ms ?: 0L) / 1000L).coerceAtLeast(0L)
    return "%d:%02d".format(total / 60, total % 60)
}
