package com.xgrass.chat.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.BuildConfig
import com.xgrass.chat.data.AccountState
import com.xgrass.chat.data.ClaimedKey
import com.xgrass.chat.data.ConnectOutcome
import com.xgrass.chat.data.ConnectionUiState
import com.xgrass.chat.data.LanBinding
import com.xgrass.chat.data.LanConnectTarget
import com.xgrass.chat.data.LanDiscoveryState
import com.xgrass.chat.data.LanRow
import com.xgrass.chat.data.isEmulatorDevice
import com.xgrass.chat.data.lanOrigin
import com.xgrass.chat.data.ManualNode
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

private data class LanDialogState(
    val target: LanConnectTarget,
    val apiKey: String = "",
    val remember: Boolean = true,
    val showKey: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
    val hint: String? = null,
    val closedHint: Boolean = false,
)

private data class ManualDialogState(
    val existingId: String? = null,
    val name: String = "",
    val origin: String = "",
    val token: String = "",
    val showKey: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
)

private data class CertTrustState(
    val origin: String,
    val pem: String,
    val target: LanConnectTarget? = null,
    val manual: ManualDialogState? = null,
)

private data class LanRowView(
    val id: String,
    val name: String,
    val host: String,
    val port: Int,
    val present: Boolean,
    val conflict: Boolean,
    val binding: LanBinding?,
    val current: Boolean,
    val mismatch: Boolean,
    val version: String = "",
    val scheme: String = "https",
    val skipIdentityCheck: Boolean = false,
) {
    val origin: String get() = lanOrigin(host, port, scheme)
    fun toLanRow(): LanRow = LanRow(
        id, name, version, host, port, present = present, conflict = conflict,
        scheme = scheme, skipIdentityCheck = skipIdentityCheck,
    )
}

@Composable
fun ConnectionScreen(container: AppContainer, onClose: (() -> Unit)?) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    fun L(zh: String, en: String) = if (locale == "en") en else zh
    ProductScopePanel(container, onClose)
}

@Composable
private fun ProductScopePanel(container: AppContainer, onClose: (() -> Unit)?) {
    val c = LocalXColors.current
    val scope = rememberCoroutineScope()
    val session by container.nodeManager.info.collectAsState()
    val discovery by container.lanDiscovery.state.collectAsState()
    val account by container.connections.account.collectAsState()
    val connection by container.connections.connection.collectAsState()
    val bindings by container.connections.lanBindings.collectAsState()
    val manualNodes by container.connections.manualNodes.collectAsState()
    val lanReauth by container.connections.lanReauth.collectAsState()

    var showServerAuth by remember { mutableStateOf(false) }
    var lanInfo by remember { mutableStateOf(false) }
    var manualInfo by remember { mutableStateOf(false) }
    var serverInfo by remember { mutableStateOf(false) }
    var lanDialog by remember { mutableStateOf<LanDialogState?>(null) }
    var lanDialogJob by remember { mutableStateOf<Job?>(null) }
    var manualDialog by remember { mutableStateOf<ManualDialogState?>(null) }
    var manualJob by remember { mutableStateOf<Job?>(null) }
    var certTrust by remember { mutableStateOf<CertTrustState?>(null) }
    var forgotTarget by remember { mutableStateOf<LanBinding?>(null) }
    var deleteManual by remember { mutableStateOf<ManualNode?>(null) }
    var claimOpen by remember { mutableStateOf(false) }
    var logoutConfirm by remember { mutableStateOf(false) }
    var showLocalAppearance by remember { mutableStateOf(false) }
    var claimedManualTarget by remember { mutableStateOf<ClaimedKey?>(null) }
    var actionError by remember { mutableStateOf<String?>(null) }
    var actionNotice by remember { mutableStateOf<String?>(null) }

    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    // Android 13+ requires NEARBY_WIFI_DEVICES before starting NSD discovery.
    var nearbyPermissionRequested by remember { mutableStateOf(false) }
    var panelActive by remember { mutableStateOf(true) }
    DisposableEffect(Unit) {
        onDispose { panelActive = false }
    }
    fun hasNearbyWifiPermission(): Boolean =
        Build.VERSION.SDK_INT < 33 ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.NEARBY_WIFI_DEVICES) ==
            PackageManager.PERMISSION_GRANTED

    val nearbyPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { _ ->
        // Granted starts NSD; denied records permissionDenied without NSD or retries.
        if (panelActive && lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
            container.connections.startLanScan("panel", foreground = true)
        }
    }
    val startLanScanOrRequestPermission: () -> Unit by rememberUpdatedState(newValue = {
        when {
            !panelActive -> Unit
            Build.VERSION.SDK_INT >= 33 && !hasNearbyWifiPermission() -> {
                val emulator = BuildConfig.DEBUG && isEmulatorDevice(
                    fingerprint = Build.FINGERPRINT,
                    model = Build.MODEL,
                    manufacturer = Build.MANUFACTURER,
                    hardware = Build.HARDWARE,
                    product = Build.PRODUCT,
                )
                if (emulator) container.connections.startLanScan("panel", foreground = true)
                if (!nearbyPermissionRequested) {
                    nearbyPermissionRequested = true
                    nearbyPermissionLauncher.launch(Manifest.permission.NEARBY_WIFI_DEVICES)
                } else if (!emulator) {
                    container.connections.startLanScan("panel", foreground = true)
                }
            }
            else -> container.connections.startLanScan("panel", foreground = true)
        }
    })
    fun refreshLanScanOrRequestPermission() {
        val emulator = BuildConfig.DEBUG && isEmulatorDevice(
            fingerprint = Build.FINGERPRINT,
            model = Build.MODEL,
            manufacturer = Build.MANUFACTURER,
            hardware = Build.HARDWARE,
            product = Build.PRODUCT,
        )
        if (emulator) container.connections.refreshLanScan()
        if (Build.VERSION.SDK_INT >= 33 && !hasNearbyWifiPermission()) {
            nearbyPermissionRequested = true
            nearbyPermissionLauncher.launch(Manifest.permission.NEARBY_WIFI_DEVICES)
        } else if (!emulator) {
            container.connections.refreshLanScan()
        }
    }

    // Shared foreground discovery session: starts on panel visible, stops on background/close.
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> startLanScanOrRequestPermission()
                Lifecycle.Event.ON_STOP -> container.connections.stopLanScan("panel", foreground = true)
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        if (lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
            startLanScanOrRequestPermission()
        }
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            container.connections.stopLanScan("panel", foreground = true)
        }
    }

    fun handleLanOutcome(outcome: ConnectOutcome, dialog: LanDialogState) {
        when (outcome) {
            is ConnectOutcome.Success -> {
                lanDialog = null
                actionError = null
                actionNotice = outcome.notice
            }
            is ConnectOutcome.NeedKey -> {
                if (outcome.message?.contains("无效") == true || outcome.message?.contains("撤销") == true) {
                    // Invalid key: blank input and show the re-entry message.
                    lanDialog = dialog.copy(apiKey = "", busy = false, error = outcome.message, hint = outcome.message)
                } else {
                    lanDialog = dialog.copy(busy = false, error = outcome.message, hint = outcome.message)
                }
                if (outcome.certificatePem != null) {
                    certTrust = CertTrustState(dialog.target.origin, outcome.certificatePem, target = dialog.target)
                }
            }
            is ConnectOutcome.Error -> {
                lanDialog = dialog.copy(busy = false, error = outcome.message)
                if (outcome.certificatePem != null) {
                    certTrust = CertTrustState(dialog.target.origin, outcome.certificatePem, target = dialog.target)
                }
            }
            ConnectOutcome.Cancelled -> {
                lanDialog = null
                actionError = null
            }
        }
    }

    fun submitLanDialog() {
        val dialog = lanDialog ?: return
        if (dialog.busy) return
        val key = dialog.apiKey.trim()
        if (key.isEmpty()) {
            lanDialog = dialog.copy(error = "请输入 API Key")
            return
        }
        val updated = dialog.copy(busy = true, error = null)
        lanDialog = updated
        actionError = null
        lanDialogJob = scope.launch {
            val outcome = container.connections.connectLanWithKey(updated.target, key, updated.remember)
            if (lanDialog?.target?.harnessId == updated.target.harnessId) {
                handleLanOutcome(outcome, updated)
            }
        }
    }

    fun connectRow(view: LanRowView) {
        if (view.conflict) {
            actionError = "检测到同一节点 ID 出现在不同主机，已拒绝连接"
            return
        }
        if (view.current) {
            onClose?.invoke()
            return
        }
        val binding = view.binding
        val target = LanConnectTarget(
            harnessId = view.id, name = view.name, host = view.host, port = view.port,
            isChange = binding != null && (binding.needsReentry || view.mismatch),
            scheme = view.scheme, skipIdentityCheck = view.skipIdentityCheck,
        )
        when {
            binding == null || binding.token.isNullOrBlank() -> {
                val hint = if (binding?.needsReentry == true) "API Key 无效或已撤销，请重新输入" else null
                lanDialog = LanDialogState(
                    target = target.copy(isChange = binding != null && !binding.needsReentry && view.mismatch),
                    remember = true,
                    hint = hint,
                    error = if (binding?.needsReentry == true) "API Key 无效或已撤销，请重新输入" else null,
                )
            }
            view.mismatch || !binding.matchesTarget(view.host, view.port, binding.certPem) -> {
                lanDialog = LanDialogState(
                    target = target.copy(isChange = true),
                    remember = true,
                    hint = "主机、端口或信任关系已变化，请重新确认并输入 API Key",
                )
            }
            else -> {
                actionError = null
                scope.launch {
                    val outcome = container.connections.connectLanRow(view.toLanRow())
                    when (outcome) {
                        is ConnectOutcome.Success -> {
                            actionNotice = outcome.notice
                            actionError = null
                        }
                        is ConnectOutcome.NeedKey -> {
                            lanDialog = LanDialogState(
                                target = target,
                                remember = true,
                                hint = outcome.message,
                                error = outcome.message,
                            )
                        }
                        is ConnectOutcome.Error -> {
                            actionError = outcome.message
                            if (outcome.certificatePem != null) {
                                // Trust changed: never auto-send the old key to a new certificate.
                                certTrust = CertTrustState(view.origin, outcome.certificatePem, target = target.copy(isChange = true))
                            }
                        }
                        ConnectOutcome.Cancelled -> Unit
                    }
                }
            }
        }
    }

    LaunchedEffect(lanReauth) {
        val req = lanReauth ?: return@LaunchedEffect
        container.connections.clearLanReauth()
        val existing = bindings.firstOrNull { it.harnessId == req.harnessId }
        val target = LanConnectTarget(
            harnessId = req.harnessId,
            name = req.name.ifBlank { existing?.name ?: "Xgrass Node" },
            host = req.host,
            port = req.port,
            isChange = req.isChange,
            isOnce = existing?.token == null && !req.hasSavedBinding,
            scheme = req.scheme,
        )
        lanDialog = LanDialogState(
            target = target,
            remember = true,
            hint = req.message,
            error = req.message,
        )
    }

    if (showServerAuth) {
        ServerAuthPage(container, onBack = { showServerAuth = false })
        return
    }
    if (showLocalAppearance) {
        AppearancePage(container, session = null, onBack = { showLocalAppearance = false })
        return
    }
    if (onClose != null) {
        BackHandler {
            if (lanDialog == null && manualDialog == null && certTrust == null &&
                forgotTarget == null && deleteManual == null && !claimOpen && !logoutConfirm
            ) {
                onClose()
            }
        }
    }

    val rows = remember(discovery.rows, bindings, session, connection.connectingKey) {
        val remappedLive = discovery.rows.associate { live ->
            val bound = if (live.skipIdentityCheck) {
                bindings.firstOrNull { it.host.equals(live.host, ignoreCase = true) && it.port == live.port }
            } else {
                null
            }
            val id = bound?.harnessId ?: live.harnessId
            id to live.copy(harnessId = id, skipIdentityCheck = live.skipIdentityCheck && bound == null)
        }
        val liveById = remappedLive
        val savedById = bindings.associateBy { it.harnessId }
        val ids = LinkedHashSet<String>()
        session?.takeIf { it.source == "lan" }?.let { ids.add(it.bindingHarnessId ?: it.harnessId) }
        remappedLive.keys.forEach { ids.add(it) }
        bindings.forEach { ids.add(it.harnessId) }
        ids.map { id ->
            val live = liveById[id]
            val binding = savedById[id]
            val host = live?.host?.takeIf { it.isNotBlank() } ?: binding?.host.orEmpty()
            val port = live?.port?.takeIf { it > 0 } ?: binding?.port ?: 443
            val current = session?.source == "lan" && (session?.bindingHarnessId == id || session?.harnessId == id)
            val mismatch = binding != null && live != null && live.present && !binding.matchesTarget(live.host, live.port, binding.certPem)
            LanRowView(
                id = id,
                name = live?.name?.takeIf { it.isNotBlank() } ?: binding?.name ?: "Xgrass Node",
                host = host,
                port = port,
                present = live?.present == true,
                conflict = live?.conflict == true,
                binding = binding,
                current = current,
                mismatch = mismatch,
                version = live?.version.orEmpty(),
                scheme = live?.scheme ?: "https",
                skipIdentityCheck = live?.skipIdentityCheck == true,
            )
        }
    }

    val summary = when {
        session != null && session?.source == "lan" -> "${session?.label} · 局域网"
        session != null && session?.source == "manual" -> "${session?.label} · 手填直连"
        session != null && session?.source == "relay" -> "${session?.label} · 中继"
        session != null -> "${session?.label} · 局域网"
        connection.connectingKey != null -> connection.connectingLabel ?: "正在连接…"
        else -> "未连接"
    }

    Box(Modifier.fillMaxSize().background(c.bg)) {
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp),
        ) {
            Row(Modifier.fillMaxWidth().height(52.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.End) {
                if (onClose != null && session != null) {
                    IconAction("×", onClose, contentDescription = "关闭连接面板")
                }
            }
            Column(Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 18.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                BrandMark(56.dp)
                Spacer(Modifier.height(10.dp))
                Text("Xgrass", style = MaterialTheme.typography.titleLarge)
                Spacer(Modifier.height(4.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (session != null) {
                        Box(Modifier.padding(end = 6.dp).background(c.brand, RoundedCornerShape(4.dp)).padding(4.dp))
                    }
                    Text(summary, color = if (session != null) c.text else c.muted, style = MaterialTheme.typography.bodyMedium)
                }
            }
            if (connection.error != null) {
                ErrorBanner(connection.error)
                Spacer(Modifier.height(8.dp))
            }
            if (actionError != null) {
                ErrorBanner(actionError)
                Spacer(Modifier.height(8.dp))
            }
            if (connection.notice != null && actionNotice == null) NoticeBanner(connection.notice)
            if (actionNotice != null) NoticeBanner(actionNotice)
            if (connection.notice != null || actionNotice != null) Spacer(Modifier.height(8.dp))

            // ---------------------------------------------------------- LAN group
            SectionHeader(
                title = "局域网",
                infoOpen = lanInfo,
                onInfo = { lanInfo = !lanInfo },
                trailing = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (discovery.scanning) {
                            Text("扫描中", color = c.muted, fontSize = 12.sp, modifier = Modifier.padding(end = 6.dp))
                        }
                        Text(
                            "刷新",
                            color = c.blue,
                            fontSize = 13.sp,
                            modifier = Modifier
                                .clickable { refreshLanScanOrRequestPermission() }
                                .padding(horizontal = 10.dp, vertical = 12.dp),
                        )
                    }
                },
            )
            if (lanInfo) {
                Text(
                    "节点需开启 LAN + TLS 才会出现在这里。自动持续扫描只接收广播线索，不发送 API Key，也不会自动连接或切换节点。" +
                        if (discovery.emulatorNetwork) {
                            " 模拟器无法用 mDNS 发现电脑上的节点；Debug 会探测 http://127.0.0.1:3000（adb reverse）和 http://10.0.2.2:3000。"
                        } else {
                            ""
                        },
                    color = c.muted, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                )
            }
            DiscoveryNotice(discovery, onRefresh = { refreshLanScanOrRequestPermission() })
            if (rows.isEmpty()) {
                if (discovery.started && discovery.scanning && discovery.rows.isEmpty()) {
                    Text("正在扫描局域网设备…", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                } else if (discovery.started && !discovery.scanning) {
                    Text("暂无设备", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                } else {
                    Text("暂无设备", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                }
            } else {
                Column(Modifier.fillMaxWidth()) {
                    for (row in rows) {
                        LanDeviceRow(
                            row = row,
                            session = session,
                            connectingLabel = if (connection.connectingKey == row.id) connection.connectingLabel else null,
                            onClick = { connectRow(row) },
                            onChangeKey = {
                                val b = row.binding ?: return@LanDeviceRow
                                lanDialog = LanDialogState(
                                    target = LanConnectTarget(row.id, b.name, b.host, b.port, isChange = true),
                                    remember = true,
                                    hint = "输入新的 API Key；验证成功前会保留原有有效记录。",
                                )
                            },
                            onForget = { row.binding?.let { forgotTarget = it } },
                        )
                    }
                }
            }
            Spacer(Modifier.height(12.dp))

            // ------------------------------------------------------- Manual group
            SectionHeader(
                title = "手填直连",
                infoOpen = manualInfo,
                onInfo = { manualInfo = !manualInfo },
                trailing = {
                    IconAction("＋", { manualDialog = ManualDialogState() }, contentDescription = "添加手填节点")
                },
            )
            if (manualInfo) {
                Text(
                    "主动指定 HTTPS 节点地址直连，不依赖登录或局域网发现。仅连接你信任的节点；地址或 Key 变化时可重新添加。",
                    color = c.muted, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                )
            }
            if (manualNodes.isEmpty()) {
                Text("暂无设备", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            } else {
                Column(Modifier.fillMaxWidth()) {
                    for (node in manualNodes) {
                        val connected = session?.source == "manual" && (session?.tier == node.id || session?.origin == node.origin)
                        val connecting = connection.connectingKey == node.id
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .heightIn(min = 52.dp)
                                .background(if (connected) c.blueSoft.copy(alpha = 0.45f) else Color.Transparent, RoundedCornerShape(12.dp))
                                .border(1.dp, if (connected) c.blue.copy(alpha = 0.35f) else Color.Transparent, RoundedCornerShape(12.dp))
                                .clickable(enabled = !connecting) { container.connections.connectSavedManual(node) }
                                .padding(horizontal = 12.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(node.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Spacer(Modifier.width(8.dp))
                                    Text(node.origin.removePrefix("https://").removePrefix("http://"), color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                            }
                            when {
                                connected -> Text("已连接", color = c.brand, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                connecting -> Text(connection.connectingLabel ?: "连接中", color = c.blue, fontSize = 13.sp)
                                else -> Text("连接", color = c.blue, fontSize = 13.sp, modifier = Modifier.clickable { container.connections.connectSavedManual(node) }.padding(8.dp))
                            }
                            SmallMenu(items = listOf("删除" to { deleteManual = node }))
                        }
                    }
                }
            }
            Spacer(Modifier.height(12.dp))

            // ------------------------------------------------------- Server group
            SectionHeader(
                title = "登录 Server",
                infoOpen = serverInfo,
                onInfo = { serverInfo = !serverInfo },
                trailing = {
                    IconAction("＋", {
                        if (account.user == null) showServerAuth = true else claimOpen = true
                    }, contentDescription = if (account.user == null) "登录 Server" else "认领节点")
                },
            )
            if (serverInfo) {
                Text(
                    "登录后可获取账号已认领的节点：同一 Wi-Fi 下优先局域网自动发现，否则通过 Server 签发的短期访问会话连接节点的受信任域名。局域网独立入口不会自动取用账号 Key。",
                    color = c.muted, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                )
            }
            ServerSection(
                account = account,
                session = session,
                connection = connection,
                onLogin = { showServerAuth = true },
                onLogout = { logoutConfirm = true },
                onClaim = { claimOpen = true },
                onRefresh = { container.connections.refreshKeys() },
                onConnect = { relativeKey -> container.connections.connectClaimedNode(relativeKey) },
                onConnectManual = { key -> claimedManualTarget = key },
            )
            if (session == null) {
                Box(Modifier.fillMaxWidth().padding(top = 22.dp), contentAlignment = Alignment.Center) {
                    Text(
                        "本机外观与语言",
                        color = c.muted,
                        fontSize = 12.sp,
                        modifier = Modifier
                            .clickable { showLocalAppearance = true }
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                    )
                }
            }
            Spacer(Modifier.height(32.dp))
        }
    }

    // --------------------------------------------------------------- Dialogs
    lanDialog?.let { dialog ->
        val live = discovery.rows.firstOrNull { it.harnessId == dialog.target.harnessId }
        val available = live != null && live.present && !live.conflict
        LanKeyDialog(
            dialog = dialog,
            available = available,
            onChangeKey = { value -> lanDialog = lanDialog?.copy(apiKey = value, error = null) },
            onToggleShow = { lanDialog = lanDialog?.copy(showKey = !dialog.showKey) },
            onToggleRemember = { lanDialog = lanDialog?.copy(remember = it) },
            onCancel = {
                if (dialog.busy) {
                    lanDialogJob?.cancel()
                }
                lanDialog = null
                actionError = null
            },
            onSubmit = { submitLanDialog() },
        )
    }

    certTrust?.let { trust ->
        AlertDialog(
            onDismissRequest = { certTrust = null },
            title = { Text("节点证书不受信任") },
            text = {
                Column {
                    Text("无法验证 ${trust.origin} 的 TLS 证书。请仅在确认这是你信任的节点时继续。继续后仍会校验证书与主机名，不会跳过校验。")
                    if (trust.target != null) {
                        Spacer(Modifier.height(8.dp))
                        Text("信任新证书后需要重新输入该设备的 API Key，旧 Key 不会自动发送到新目标。", color = c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                }
            },
            confirmButton = {
                Text(
                    "信任此证书",
                    color = c.blue,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.clickable {
                        container.connections.trustCertificate(trust.origin, trust.pem)
                        val target = trust.target
                        val manual = trust.manual
                        certTrust = null
                        if (target != null) {
                            lanDialog = LanDialogState(
                                target = target,
                                remember = true,
                                hint = "已信任新证书，请重新输入 API Key",
                            )
                        }
                        if (manual != null) {
                            val updated = manual.copy(busy = true, error = null)
                            manualDialog = updated
                            manualJob = scope.launch {
                                val outcome = container.connections.connectManual(updated.name, updated.origin, updated.token, existingId = updated.existingId)
                                if (manualDialog?.existingId == updated.existingId && manualDialog?.origin == updated.origin) {
                                    when (outcome) {
                                        is ConnectOutcome.Success -> manualDialog = null
                                        is ConnectOutcome.Error -> manualDialog = updated.copy(busy = false, error = outcome.message)
                                        else -> manualDialog = updated.copy(busy = false)
                                    }
                                }
                            }
                        }
                    }.padding(12.dp),
                )
            },
            dismissButton = {
                Text("取消", color = c.muted, modifier = Modifier.clickable { certTrust = null }.padding(12.dp))
            },
        )
    }

    manualDialog?.let { dialog ->
        ManualNodeDialog(
            dialog = dialog,
            onChange = { updated -> manualDialog = updated },
            onCancel = {
                if (dialog.busy) manualJob?.cancel()
                manualDialog = null
            },
            onSubmit = {
                val current = manualDialog ?: return@ManualNodeDialog
                if (current.busy) return@ManualNodeDialog
                if (current.origin.trim().isEmpty()) {
                    manualDialog = current.copy(error = "请输入节点地址")
                    return@ManualNodeDialog
                }
                if (current.token.trim().isEmpty()) {
                    manualDialog = current.copy(error = "请输入节点 API Key")
                    return@ManualNodeDialog
                }
                val busy = current.copy(busy = true, error = null)
                manualDialog = busy
                manualJob = scope.launch {
                    val outcome = container.connections.connectManual(busy.name, busy.origin, busy.token, existingId = busy.existingId)
                    when (outcome) {
                        is ConnectOutcome.Success -> {
                            manualDialog = null
                            actionNotice = "已连接并保存手填节点"
                        }
                        is ConnectOutcome.Error -> {
                            manualDialog = busy.copy(busy = false, error = outcome.message)
                            if (outcome.certificatePem != null) {
                                certTrust = CertTrustState(
                                    origin = try {
                                        com.xgrass.chat.data.HarnessApi.normalizeOrigin(busy.origin, BuildConfig.DEBUG).toString().trimEnd('/')
                                    } catch (_: Throwable) { busy.origin.trim().trimEnd('/') },
                                    pem = outcome.certificatePem,
                                    manual = busy,
                                )
                            }
                        }
                        else -> manualDialog = busy.copy(busy = false)
                    }
                }
            },
        )
    }

    forgotTarget?.let { binding ->
        AlertDialog(
            onDismissRequest = { forgotTarget = null },
            title = { Text("忘记「${binding.name}」？") },
            text = { Text("将删除本机保存的局域网绑定与 API Key。如果正在使用此设备会断开连接；不会撤销节点 Key，也不影响手填直连与 Server 账号。") },
            confirmButton = {
                Text(
                    "忘记此设备", color = c.danger, fontWeight = FontWeight.Medium,
                    modifier = Modifier.clickable {
                        container.connections.forgetLanDevice(binding.harnessId)
                        forgotTarget = null
                    }.padding(12.dp),
                )
            },
            dismissButton = { Text("取消", color = c.muted, modifier = Modifier.clickable { forgotTarget = null }.padding(12.dp)) },
        )
    }

    deleteManual?.let { node ->
        AlertDialog(
            onDismissRequest = { deleteManual = null },
            title = { Text("删除「${node.name}」？") },
            text = { Text("将只删除本机保存的手填节点记录；如果正在使用此节点会断开连接。") },
            confirmButton = {
                Text(
                    "删除", color = c.danger, fontWeight = FontWeight.Medium,
                    modifier = Modifier.clickable {
                        scope.launch { container.connections.forgetManualNode(node) }
                        deleteManual = null
                    }.padding(12.dp),
                )
            },
            dismissButton = { Text("取消", color = c.muted, modifier = Modifier.clickable { deleteManual = null }.padding(12.dp)) },
        )
    }

    if (claimOpen) {
        ClaimDialog(
            onDismiss = { claimOpen = false },
            onSubmit = { apiKey -> container.connections.claimKey(apiKey) },
        )
    }

    claimedManualTarget?.let { key ->
        var origin by remember(key.id) { mutableStateOf("") }
        XDialog(title = "手填地址连接「${key.displayName}」", onDismiss = { claimedManualTarget = null }) {
            Text(
                "主动指定 HTTPS 节点地址直连该已认领节点：先无凭据校验 TLS，再发送账号节点 Key 并校验 /api/meta 身份与协议；不会跟随跳转，也不会回退到其他来源。",
                color = c.muted, style = MaterialTheme.typography.bodySmall,
            )
            Spacer(Modifier.height(8.dp))
            XTextField(
                value = origin, onValueChange = { origin = it }, placeholder = "https://node.example.com",
                modifier = Modifier.fillMaxWidth(), keyboardType = KeyboardType.Uri,
            )
            Spacer(Modifier.height(12.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                XButton("取消", onClick = { claimedManualTarget = null }, primary = false)
                Spacer(Modifier.width(8.dp))
                XButton("连接", onClick = {
                    val target = origin.trim()
                    if (target.isNotEmpty()) {
                        container.connections.connectClaimedNode(key, target)
                        claimedManualTarget = null
                    }
                }, enabled = origin.isNotBlank())
            }
        }
    }

    if (logoutConfirm) {
        AlertDialog(
            onDismissRequest = { logoutConfirm = false },
            title = { Text("退出 Server 账号？") },
            text = { Text("退出会注销当前会话并解绑本设备通知；正在连接的账号节点将断开，独立局域网与手填直连不受影响。") },
            confirmButton = {
                Text(
                    "退出", color = c.danger, fontWeight = FontWeight.Medium,
                    modifier = Modifier.clickable {
                        logoutConfirm = false
                        scope.launch { container.connections.logout() }
                    }.padding(12.dp),
                )
            },
            dismissButton = { Text("取消", color = c.muted, modifier = Modifier.clickable { logoutConfirm = false }.padding(12.dp)) },
        )
    }
}

@Composable
private fun SectionHeader(
    title: String,
    infoOpen: Boolean,
    onInfo: () -> Unit,
    trailing: @Composable () -> Unit,
) {
    val c = LocalXColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .padding(top = 8.dp)
            .heightIn(min = 40.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.width(4.dp))
        Box(
            Modifier.size(34.dp).clickable { onInfo() },
            contentAlignment = Alignment.Center,
        ) {
            Text("ⓘ", color = if (infoOpen) c.blue else c.muted, fontSize = 15.sp)
        }
        Spacer(Modifier.weight(1f))
        trailing()
    }
}

@Composable
private fun DiscoveryNotice(state: LanDiscoveryState, onRefresh: () -> Unit) {
    val c = LocalXColors.current
    when {
        state.started && state.permissionDenied && !state.emulatorNetwork -> ErrorBanner("缺少「附近设备」权限，无法扫描附近节点。请授予附近设备权限后点刷新。")
        state.started && state.error != null -> Text(
            "${state.error}。将自动重试（退避最长 30 秒）。",
            color = c.danger, style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp).clickable { onRefresh() },
        )
        state.started && !state.networkAvailable && !state.emulatorNetwork -> Text(
            "当前没有可用的局域网（${state.networkLabel.ifEmpty { "未连接 Wi-Fi / 以太网" }}）。连接 Wi-Fi 后会自动重新发现。",
            color = c.muted, style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
        )
        state.started && state.emulatorNetwork && state.rows.none { it.present } -> Text(
            "模拟器无法通过 mDNS 发现电脑。桌面端使用动态端口，Windows 请在项目根目录运行 npm run android:reverse 后刷新。也可手填 http://10.0.2.2:实际端口。",
            color = c.muted, style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
        )
        state.started && state.everResolved && state.rows.none { it.present } -> Text(
            "暂无设备（保留已记住设备）。",
            color = c.muted, style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
        )
    }
}

@Composable
private fun LanDeviceRow(
    row: LanRowView,
    session: SessionInfo?,
    connectingLabel: String?,
    onClick: () -> Unit,
    onChangeKey: () -> Unit,
    onForget: () -> Unit,
) {
    val c = LocalXColors.current
    val binding = row.binding
    val statusText: String
    val statusColor: Color
    when {
        row.current -> { statusText = "已连接"; statusColor = c.brand }
        connectingLabel != null -> { statusText = connectingLabel; statusColor = c.blue }
        row.conflict -> { statusText = "身份异常"; statusColor = c.danger }
        binding?.needsReentry == true -> { statusText = "需重新输入"; statusColor = c.warn }
        binding != null && (row.mismatch || !binding.matchesTarget(row.host, row.port, binding.certPem)) -> { statusText = "需重新确认"; statusColor = c.warn }
        binding?.token != null && row.present -> { statusText = "已记住"; statusColor = c.muted }
        binding?.token != null && !row.present -> { statusText = "未发现 · 已记住"; statusColor = c.muted }
        row.present -> { statusText = "连接"; statusColor = c.blue }
        else -> { statusText = "未发现"; statusColor = c.muted }
    }
    val hasMenu = binding != null
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 54.dp)
            .background(if (row.current) c.blueSoft.copy(alpha = 0.45f) else Color.Transparent, RoundedCornerShape(12.dp))
            .border(1.dp, if (row.current) c.blue.copy(alpha = 0.35f) else Color.Transparent, RoundedCornerShape(12.dp))
            .clickable(enabled = connectingLabel == null) { onClick() }
            .padding(start = 12.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                row.name,
                style = MaterialTheme.typography.bodyLarge,
                color = if (row.present || binding != null || row.current) c.text else c.muted,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            if (row.host.isNotEmpty()) {
                Text(
                    "${row.host.removePrefix("https://")}:${row.port}",
                    color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (row.current) {
                Box(Modifier.padding(end = 5.dp).background(c.brand, RoundedCornerShape(4.dp)).padding(4.dp))
            }
            Text(statusText, color = statusColor, fontSize = 13.sp, maxLines = 1)
        }
        if (hasMenu) {
            SmallMenu(items = listOf("更换 API Key" to onChangeKey, "忘记此设备" to onForget))
        } else {
            Spacer(Modifier.width(8.dp))
        }
    }
}

@Composable
private fun SmallMenu(items: List<Pair<String, () -> Unit>>) {
    val c = LocalXColors.current
    var expanded by remember { mutableStateOf(false) }
    Box {
        Box(
            Modifier.size(42.dp).clickable { expanded = true },
            contentAlignment = Alignment.Center,
        ) {
            Text("⋯", color = c.muted, fontSize = 20.sp)
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            for ((label, action) in items) {
                DropdownMenuItem(
                    text = { Text(label, color = if (label.startsWith("忘记") || label.startsWith("删除")) c.danger else c.text) },
                    onClick = {
                        expanded = false
                        action()
                    },
                )
            }
        }
    }
}

@Composable
private fun ServerSection(
    account: AccountState,
    session: SessionInfo?,
    connection: ConnectionUiState,
    onLogin: () -> Unit,
    onLogout: () -> Unit,
    onClaim: () -> Unit,
    onRefresh: () -> Unit,
    onConnect: (ClaimedKey) -> Unit,
    onConnectManual: (ClaimedKey) -> Unit,
) {
    val c = LocalXColors.current
    if (account.restoring) {
        Text("正在恢复账号…", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        return
    }
    if (account.user == null) {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .clickable { onLogin() }
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("暂无设备", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
            Text("登录 / 注册", color = c.blue, fontSize = 13.sp)
        }
        ErrorBanner(account.error, Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
        return
    }
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(account.user.email, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text("退出", color = c.danger, fontSize = 13.sp, modifier = Modifier.clickable { onLogout() }.padding(8.dp))
        Text("认领", color = c.blue, fontSize = 13.sp, modifier = Modifier.clickable { onClaim() }.padding(8.dp))
        Text("刷新", color = c.blue, fontSize = 13.sp, modifier = Modifier.clickable { onRefresh() }.padding(8.dp))
    }
    ErrorBanner(account.error, Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
    if (account.keysError != null) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("获取节点失败：${account.keysError}", color = c.danger, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
            Text("重试", color = c.blue, fontSize = 13.sp, modifier = Modifier.clickable { onRefresh() }.padding(6.dp))
        }
    }
    if (account.keysLoading && account.keys.isEmpty()) {
        Text("正在获取已认领节点…", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
    } else if (account.keys.isEmpty()) {
        Text("暂无设备。点击「认领」输入节点 API Key 后可在这里自动选址连接。", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
    } else {
        Column(Modifier.fillMaxWidth()) {
            for (key in account.keys) {
                val current = session != null && session.harnessId == key.harnessId &&
                    (session.source == "relay" || session.source == "account-lan" || session.source == "account-manual")
                val connecting = connection.connectingKey == key.id
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 52.dp)
                        .background(if (current) c.blueSoft.copy(alpha = 0.45f) else Color.Transparent, RoundedCornerShape(12.dp))
                        .border(1.dp, if (current) c.blue.copy(alpha = 0.35f) else Color.Transparent, RoundedCornerShape(12.dp))
                        .clickable(enabled = !connecting && connection.connectingKey == null) { onConnect(key) }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(key.displayName, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            when {
                                key.relayEndpoint != null -> "中继 · ${key.relayEndpoint.removePrefix("https://")}"
                                key.relayStatus == "disabled" || key.relayStatus == "unsupported" -> "仅局域网（远程访问未开启）"
                                key.relayStatus == "connecting" -> "中继连接中"
                                key.relayStatus == "offline" || key.relayStatus == "revoked" -> "中继离线"
                                else -> key.harnessId.takeLast(12)
                            },
                            color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    when {
                        current -> {
                            val source = when (session?.source) {
                                "relay" -> "中继"
                                "account-manual" -> "手填"
                                else -> "局域网"
                            }
                            Column(horizontalAlignment = Alignment.End) {
                                Text("已连接", color = c.brand, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                Text(source, color = c.muted, fontSize = 11.sp)
                            }
                        }
                        connecting -> Text(connection.connectingLabel ?: "连接中", color = c.blue, fontSize = 13.sp)
                        else -> Text("连接", color = c.blue, fontSize = 13.sp, modifier = Modifier.padding(6.dp))
                    }
                    SmallMenu(items = listOf("手填地址连接" to { onConnectManual(key) }))
                }
            }
        }
    }
}

@Composable
private fun LanKeyDialog(
    dialog: LanDialogState,
    available: Boolean,
    onChangeKey: (String) -> Unit,
    onToggleShow: () -> Unit,
    onToggleRemember: (Boolean) -> Unit,
    onCancel: () -> Unit,
    onSubmit: () -> Unit,
) {
    val c = LocalXColors.current
    val existing = dialog.target.isChange
    val title = when {
        existing && dialog.hint?.contains("更换") != true && dialog.hint?.contains("新的") != true -> "重新连接「${dialog.target.name}」"
        dialog.target.isChange && dialog.hint?.contains("新的") == true -> "更换「${dialog.target.name}」的 API Key"
        dialog.target.isChange -> "重新确认「${dialog.target.name}」"
        dialog.hint?.contains("无效") == true || dialog.hint?.contains("撤销") == true -> "重新连接「${dialog.target.name}」"
        else -> "连接「${dialog.target.name}」"
    }
    XDialog(title = title, onDismiss = { if (!dialog.busy) onCancel() }) {
        Text(dialog.target.origin, color = c.muted, style = MaterialTheme.typography.bodyMedium)
        Spacer(Modifier.height(10.dp))
        if (!available) {
            NoticeBanner("设备已不在局域网中，已暂停提交。等待重新发现后再继续（不会将输入转交其他设备）。")
            Spacer(Modifier.height(8.dp))
        }
        if (dialog.hint != null) {
            Text(dialog.hint, color = if (dialog.error != null) c.warn else c.muted, style = MaterialTheme.typography.bodySmall)
            Spacer(Modifier.height(8.dp))
        }
        Text("API Key", style = MaterialTheme.typography.bodySmall, color = c.muted)
        Spacer(Modifier.height(4.dp))
        XTextField(
            value = dialog.apiKey,
            onValueChange = { if (!dialog.busy) onChangeKey(it) },
            placeholder = "xg_…",
            password = true,
            showPassword = dialog.showKey,
            enabled = !dialog.busy,
            modifier = Modifier.fillMaxWidth(),
            keyboardType = KeyboardType.Password,
            trailing = {
                Box(
                    Modifier.size(36.dp).clickable(enabled = !dialog.busy) { onToggleShow() },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(if (dialog.showKey) "◉" else "○", color = c.muted, fontSize = 18.sp)
                }
            },
        )
        ErrorBanner(dialog.error, Modifier.padding(top = 8.dp))
        Spacer(Modifier.height(8.dp))
        Row(
            Modifier.fillMaxWidth().clickable(enabled = !dialog.busy) { onToggleRemember(!dialog.remember) },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(if (dialog.remember) "☑" else "□", fontSize = 16.sp, color = c.text)
            Spacer(Modifier.width(8.dp))
            Text("记住此设备", style = MaterialTheme.typography.bodyMedium)
            Spacer(Modifier.width(6.dp))
            Text("（使用 Android Keystore 加密保存）", color = c.muted, fontSize = 11.sp)
        }
        Spacer(Modifier.height(14.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            XButton(if (dialog.busy) "取消验证" else "取消", onClick = onCancel, primary = false)
            Spacer(Modifier.width(8.dp))
            XButton(
                text = if (dialog.busy) "验证中…" else "连接",
                onClick = onSubmit,
                enabled = !dialog.busy && available && dialog.apiKey.isNotBlank(),
            )
        }
    }
}

@Composable
private fun ManualNodeDialog(
    dialog: ManualDialogState,
    onChange: (ManualDialogState) -> Unit,
    onCancel: () -> Unit,
    onSubmit: () -> Unit,
) {
    val c = LocalXColors.current
    XDialog(title = "手填直连", onDismiss = { if (!dialog.busy) onCancel() }) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Text("名称", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = dialog.name, onValueChange = { onChange(dialog.copy(name = it, error = null)) },
                placeholder = "书房电脑", enabled = !dialog.busy, modifier = Modifier.fillMaxWidth(),
                onImeAction = { },
            )
            Spacer(Modifier.height(10.dp))
            Text("节点地址", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = dialog.origin, onValueChange = { onChange(dialog.copy(origin = it, error = null)) },
                placeholder = "https://node.example.com", enabled = !dialog.busy, modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Uri,
            )
            Spacer(Modifier.height(10.dp))
            Text("节点 Key", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = dialog.token, onValueChange = { onChange(dialog.copy(token = it, error = null)) },
                placeholder = "xg_…", password = true, showPassword = dialog.showKey,
                enabled = !dialog.busy, modifier = Modifier.fillMaxWidth(),
                trailing = {
                    Box(
                        Modifier.size(36.dp).clickable(enabled = !dialog.busy) { onChange(dialog.copy(showKey = !dialog.showKey)) },
                        contentAlignment = Alignment.Center,
                    ) { Text(if (dialog.showKey) "◉" else "○", color = c.muted, fontSize = 18.sp) }
                },
            )
            ErrorBanner(dialog.error, Modifier.padding(top = 8.dp))
            Spacer(Modifier.height(8.dp))
            Text("仅连接你信任的节点。", color = c.muted, style = MaterialTheme.typography.bodySmall)
            Spacer(Modifier.height(14.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                XButton(if (dialog.busy) "取消验证" else "取消", onClick = onCancel, primary = false)
                Spacer(Modifier.width(8.dp))
                XButton(if (dialog.busy) "验证中…" else "验证并连接", onClick = onSubmit, enabled = !dialog.busy)
            }
        }
    }
}

@Composable
private fun ClaimDialog(onDismiss: () -> Unit, onSubmit: suspend (String) -> String?) {
    val c = LocalXColors.current
    val scope = rememberCoroutineScope()
    var key by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    XDialog(title = "认领节点", onDismiss = { if (!busy) onDismiss() }) {
        Text("输入节点上创建的 API Key，认领后可在 Server 列表中自动选址连接。", color = c.muted, style = MaterialTheme.typography.bodySmall)
        Spacer(Modifier.height(8.dp))
        XTextField(
            value = key, onValueChange = { key = it; error = null }, placeholder = "xg_…",
            password = true, enabled = !busy, modifier = Modifier.fillMaxWidth(),
        )
        ErrorBanner(error, Modifier.padding(top = 8.dp))
        Spacer(Modifier.height(12.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            XButton("取消", onClick = onDismiss, primary = false, enabled = !busy)
            Spacer(Modifier.width(8.dp))
            XButton(if (busy) "认领中…" else "认领", onClick = {
                if (busy) return@XButton
                busy = true; error = null
                scope.launch {
                    val err = onSubmit(key)
                    busy = false
                    if (err == null) onDismiss() else error = err
                }
            }, enabled = !busy && key.isNotBlank())
        }
    }
}

@Composable
private fun ServerAuthPage(container: AppContainer, onBack: () -> Unit) {
    val c = LocalXColors.current
    val scope = rememberCoroutineScope()
    val account by container.connections.account.collectAsState()
    var mode by remember { mutableStateOf("login") }
    var email by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var invite by remember { mutableStateOf("") }
    var showPassword by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var serverUrl by remember { mutableStateOf(container.connections.effectiveServerUrl()) }
    val busy = account.busy

    androidx.activity.compose.BackHandler(enabled = !busy) { onBack() }

    Column(Modifier.fillMaxSize().background(c.bg)) {
        TopBar(title = "账号", onBack = onBack)
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 24.dp),
        ) {
            Spacer(Modifier.height(16.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) {
                TabLabel("登录", mode == "login") { mode = "login"; error = null }
                Spacer(Modifier.width(36.dp))
                TabLabel("注册", mode == "register") { mode = "register"; error = null }
            }
            Spacer(Modifier.height(20.dp))
            if (BuildConfig.DEBUG) {
                Text("Server 地址（Debug 可覆盖）", style = MaterialTheme.typography.bodySmall, color = c.muted)
                Spacer(Modifier.height(4.dp))
                XTextField(
                    value = serverUrl, onValueChange = { serverUrl = it; error = null },
                    placeholder = "http://127.0.0.1:3100", enabled = !busy, modifier = Modifier.fillMaxWidth(),
                    keyboardType = KeyboardType.Uri,
                )
                Text("127.0.0.1:3100 仅配合 adb reverse tcp:3100 tcp:3100；Release 固定使用 https://chat-server.example.com。", color = c.muted, fontSize = 11.sp)
                Spacer(Modifier.height(12.dp))
            } else {
                Text("Server：${account.serverUrl}", color = c.muted, style = MaterialTheme.typography.bodySmall)
                Spacer(Modifier.height(12.dp))
            }
            Text("邮箱", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = email, onValueChange = { email = it; error = null },
                placeholder = "name@example.com", enabled = !busy, modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Email, onImeAction = { },
            )
            if (mode == "register") {
                Spacer(Modifier.height(10.dp))
                Text("邀请码", style = MaterialTheme.typography.bodySmall, color = c.muted)
                Spacer(Modifier.height(4.dp))
                XTextField(
                    value = invite, onValueChange = { invite = it; error = null },
                    placeholder = "邀请码", enabled = !busy, modifier = Modifier.fillMaxWidth(),
                )
            }
            Spacer(Modifier.height(10.dp))
            Text("密码", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = password, onValueChange = { password = it; error = null },
                placeholder = "至少 8 个字符", password = true, showPassword = showPassword,
                enabled = !busy, modifier = Modifier.fillMaxWidth(), imeAction = androidx.compose.ui.text.input.ImeAction.Done,
                onImeAction = { },
                trailing = {
                    Box(
                        Modifier.size(36.dp).clickable { showPassword = !showPassword },
                        contentAlignment = Alignment.Center,
                    ) { Text(if (showPassword) "◉" else "○", color = c.muted, fontSize = 18.sp) }
                },
            )
            Spacer(Modifier.height(8.dp))
            if (error != null) ErrorBanner(error)
            if (account.error != null && error == null) ErrorBanner(account.error)
            Spacer(Modifier.height(12.dp))
            XButton(
                text = when {
                    busy -> if (mode == "login") "正在登录…" else "正在注册…"
                    mode == "login" -> "登录"
                    else -> "注册"
                },
                onClick = {
                    if (busy) return@XButton
                    if (email.trim().isEmpty() || password.isEmpty()) {
                        error = "请输入邮箱和密码"
                        return@XButton
                    }
                    if (mode == "register" && invite.trim().isEmpty()) {
                        error = "请输入邀请码"
                        return@XButton
                    }
                    if (BuildConfig.DEBUG) container.connections.setDebugServerOverride(serverUrl)
                    error = null
                    scope.launch {
                        val result = if (mode == "login") container.connections.login(email, password)
                        else container.connections.register(email, password, invite)
                        if (result == null) onBack() else error = result
                    }
                },
                enabled = !busy,
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(12.dp))
            Text("登录态使用可撤销的 Bearer session，不发送浏览器 Cookie；账号凭据永远不会附加到节点请求。", color = c.muted, style = MaterialTheme.typography.bodySmall)
            Spacer(Modifier.height(24.dp))
        }
    }
}

@Composable
internal fun TabLabel(text: String, active: Boolean, onClick: () -> Unit) {
    val c = LocalXColors.current
    Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.clickable { onClick() }) {
        Text(text, color = if (active) c.text else c.muted, fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal)
        Spacer(Modifier.height(4.dp))
        Box(Modifier.width(48.dp).height(3.dp).background(if (active) c.blue else Color.Transparent, RoundedCornerShape(2.dp)))
    }
}

@Composable
fun XDialog(title: String, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val c = LocalXColors.current
    Dialog(onDismissRequest = onDismiss) {
        Surface(shape = RoundedCornerShape(18.dp), color = c.surface) {
            Column(Modifier.fillMaxWidth().padding(18.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Box(Modifier.size(36.dp).clickable { onDismiss() }, contentAlignment = Alignment.Center) {
                        Text("×", color = c.muted, fontSize = 18.sp)
                    }
                }
                Spacer(Modifier.height(6.dp))
                content()
            }
        }
    }
}


