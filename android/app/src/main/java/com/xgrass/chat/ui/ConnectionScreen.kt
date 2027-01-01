package com.xgrass.chat.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import com.xgrass.chat.domain.certificateDetails
import com.xgrass.chat.domain.manualEntries
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ChevronLeft
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.CircularProgressIndicator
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextDecoration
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
import com.xgrass.chat.data.AccountDeviceSelector
import com.xgrass.chat.data.ClaimedKey
import com.xgrass.chat.data.ConnectOutcome
import com.xgrass.chat.data.ConnectionUiState
import com.xgrass.chat.data.LAN_NOTICE_WAIT_MS
import com.xgrass.chat.data.LanBinding
import com.xgrass.chat.data.LanConnectTarget
import com.xgrass.chat.data.LanDiscoveryNotice
import com.xgrass.chat.data.LanRow
import com.xgrass.chat.data.LanNoticeKind
import com.xgrass.chat.data.ManualNode
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.isEmulatorDevice
import com.xgrass.chat.data.lanOrigin
import com.xgrass.chat.data.resolveLanDiscoveryNotice
import com.xgrass.chat.domain.localNodeRowStatus
import com.xgrass.chat.domain.shouldStartLocalNode
import com.xgrass.chat.node.NodeHostService
import com.xgrass.chat.node.NodePhase
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.XDialogActionButton
import com.xgrass.chat.ui.components.XDialogShell
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.showAppToast
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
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

private fun debugEmulator(): Boolean = BuildConfig.DEBUG && isEmulatorDevice(
    fingerprint = Build.FINGERPRINT,
    model = Build.MODEL,
    manufacturer = Build.MANUFACTURER,
    hardware = Build.HARDWARE,
    product = Build.PRODUCT,
)

@Composable
fun ConnectionScreen(container: AppContainer, onClose: (() -> Unit)?) {
    val connections = container.connections
    val session by container.nodeManager.info.collectAsState()
    val account by connections.account.collectAsState()
    val reauth by connections.lanReauth.collectAsState()
    val certificate by connections.certificatePrompt.collectAsState()
    var route by rememberSaveable { mutableStateOf("home") }
    var manageLocalNode by rememberSaveable { mutableStateOf(false) }
    val close: (() -> Unit)? = if (session != null && onClose != null) ({
        connections.cancelPendingSelection()
        onClose()
    }) else null
    if (manageLocalNode) {
        NodeHostManagementScreen(container, onBack = { manageLocalNode = false })
        return
    }
    val other: () -> Unit = {
        connections.cancelPendingSelection()
        route = "other"
    }
    BackHandler(enabled = close != null && route == "home") { close?.invoke() }
    if (route != "other") reauth?.let { request ->
        val scope = rememberCoroutineScope()
        val discovery by container.lanDiscovery.state.collectAsState()
        var job by remember(request) { mutableStateOf<Job?>(null) }
        var dialog by remember(request) {
            mutableStateOf(LanDialogState(LanConnectTarget(request.harnessId, request.name, request.host, request.port,
                isChange = request.isChange, scheme = request.scheme), error = request.message))
        }
        LanKeyDialog(dialog, available = discovery.rows.none { it.harnessId == request.harnessId && it.conflict },
            onChangeKey = { dialog = dialog.copy(apiKey = it, error = null) },
            onToggleShow = { dialog = dialog.copy(showKey = !dialog.showKey) },
            onToggleRemember = { dialog = dialog.copy(remember = it) },
            onCancel = { job?.cancel(); connections.cancelPendingSelection(); connections.clearLanReauth() },
            onSubmit = {
                if (!dialog.busy) {
                    dialog = dialog.copy(busy = true, error = null)
                    job = scope.launch {
                        when (val result = connections.connectLanWithKey(dialog.target, dialog.apiKey, dialog.remember)) {
                            is ConnectOutcome.Success, ConnectOutcome.Cancelled -> connections.clearLanReauth()
                            is ConnectOutcome.NeedKey -> dialog = dialog.copy(busy = false, error = result.message)
                            is ConnectOutcome.Error -> dialog = dialog.copy(busy = false, error = if (result.certificatePem == null)
                                result.message else "节点证书已变化，请在其他连接方式中重新验证")
                        }
                    }
                }
            })
    }
    when {
        route == "auth" -> AuthScreen(container, onBack = { route = "home" }, onRequireLogin = { route = "home" })
        route == "other" -> OtherConnectionsScreen(
            container, if (!account.hasSession) "返回登录" else "返回",
            onBack = { connections.cancelPendingSelection(); route = "home" },
            onManageLocal = { manageLocalNode = true },
        )
        account.hasSession -> AccountDevicesView(container, session != null, close, other, onAuth = {
            connections.cancelPendingSelection()
            route = "auth"
        })
        else -> LoginView(container, session != null, other, close)
    }
    certificate?.let { prompt ->
        CertificateDialog(prompt.origin, prompt.pem, onDecision = { prompt.decision.complete(it) })
    }
}

@Composable
internal fun ConnectionPanelHost(
    scroll: androidx.compose.foundation.ScrollState = rememberScrollState(),
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(16.dp)
    BoxWithConstraints(
        Modifier.fillMaxSize().background(c.bg).drawBehind {
            val step = 28.dp.toPx()
            val line = c.text.copy(alpha = if (c.dark) .10f else .08f)
            for (i in 0..(size.width / step).toInt()) drawLine(line, Offset(i * step, 0f), Offset(i * step, size.height), 1.dp.toPx())
            for (i in 0..(size.height / step).toInt()) drawLine(line, Offset(0f, i * step), Offset(size.width, i * step), 1.dp.toPx())
        }.safeDrawingPadding().imePadding(),
    ) {
        val gutter = if (maxWidth < 360.dp) 12.dp else 24.dp
        Box(
            Modifier.fillMaxWidth().verticalScroll(scroll).heightIn(min = maxHeight).padding(gutter),
            contentAlignment = Alignment.Center,
        ) {
            Column(
                Modifier.widthIn(max = 420.dp).fillMaxWidth().background(c.surface, shape)
                    .border(UiRadius.hairline, c.borderStrong, shape)
                    .padding(start = 22.dp, top = 24.dp, end = 22.dp, bottom = 20.dp),
                content = content,
            )
        }
    }
}

@Composable
private fun CertificateDialog(origin: String, pem: String, reenterKey: Boolean = false, onDecision: (Boolean) -> Unit) {
    val c = LocalXColors.current
    val details = remember(pem) { certificateDetails(pem) }
    XDialogShell(
        title = "节点证书不受信任", onDismiss = { onDecision(false) }, dismissOnClickOutside = false,
        actions = {
            XDialogActionButton("取消", onClick = { onDecision(false) })
            XDialogActionButton("信任并继续", primary = true, enabled = details != null, onClick = { onDecision(true) })
        },
    ) {
        Text(origin, color = c.text, style = MaterialTheme.typography.titleSmall)
        Text("无法验证该节点的 TLS 证书。请核对节点上的 SHA-256 指纹，确认一致后再继续。仍会验证主机名和节点身份。", color = c.secondary)
        if (details == null) ErrorBanner("无法读取证书指纹，已停止连接") else {
            Text("主体：${details.subject}", color = c.secondary, style = MaterialTheme.typography.bodySmall)
            SelectionContainer { Text(details.fingerprint, color = c.text, style = XType.mono(12f)) }
        }
        if (reenterKey) Text("信任新证书后需要重新输入 API Key，旧 Key 不会自动发送到新目标。", color = c.secondary)
    }
}

@Composable
private fun LoginView(
    container: AppContainer,
    embedded: Boolean,
    onOther: () -> Unit,
    onClose: (() -> Unit)? = null,
) {
    val c = LocalXColors.current
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val en = LocalAppLocale.current == "en"
    val account by container.connections.account.collectAsState()
    var mode by rememberSaveable { mutableStateOf("login") }
    var email by rememberSaveable { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var invite by remember { mutableStateOf("") }
    var showPassword by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var showServerEdit by rememberSaveable { mutableStateOf(false) }
    var serverDraft by rememberSaveable(account.serverUrl) { mutableStateOf(account.serverUrl) }
    var serverError by remember { mutableStateOf<String?>(null) }
    var testBusy by remember { mutableStateOf(false) }
    var testOk by remember { mutableStateOf<Boolean?>(null) }
    var testMessage by remember { mutableStateOf<String?>(null) }
    var draftTestBusy by remember { mutableStateOf(false) }
    var draftTestOk by remember { mutableStateOf<Boolean?>(null) }
    var draftTestMessage by remember { mutableStateOf<String?>(null) }
    val busy = account.busy
    val shownError = error ?: account.error
    val emailFocus = remember { FocusRequester() }
    val passwordFocus = remember { FocusRequester() }
    val inviteFocus = remember { FocusRequester() }
    val serverFocus = remember { FocusRequester() }

    LaunchedEffect(account.notice) {
        val message = account.notice ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        container.connections.clearAccountNotice()
    }
    LaunchedEffect(shownError) {
        val message = shownError ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        if (account.error == message) {
            error = message
            container.connections.clearAccountError()
        }
    }

    fun switchMode(next: String) {
        if (busy) return
        mode = next
        // Keep email; clear password, invite code and stale errors.
        password = ""
        invite = ""
        error = null
        showPassword = false
    }

    fun applyDraftIfNeeded(): String? {
        if (!BuildConfig.SERVER_OVERRIDE_ALLOWED) return null
        val current = container.connections.effectiveServerUrl()
        if (serverDraft.trim().trimEnd('/') == current) return null
        val err = container.connections.setDebugServerOverride(serverDraft)
        if (err == null) {
            serverDraft = container.connections.effectiveServerUrl()
            serverError = null
        } else {
            serverError = err
        }
        return err
    }

    fun submit() {
        if (busy) return
        if (email.trim().isEmpty()) {
            error = "请输入邮箱"
            runCatching { emailFocus.requestFocus() }
            return
        }
        if (password.isEmpty()) {
            error = "请输入密码"
            runCatching { passwordFocus.requestFocus() }
            return
        }
        if (mode == "register" && invite.trim().isEmpty()) {
            error = "请输入邀请码"
            runCatching { inviteFocus.requestFocus() }
            return
        }
        val serverErr = applyDraftIfNeeded()
        if (serverErr != null) {
            error = serverErr
            runCatching { serverFocus.requestFocus() }
            return
        }
        error = null
        focusManager.clearFocus()
        keyboard?.hide()
        scope.launch {
            val result = if (mode == "register") {
                container.connections.register(email, password, invite)
            } else {
                container.connections.login(email, password)
            }
            if (result != null) error = result else {
                password = ""
                invite = ""
            }
        }
    }

    val connection by container.connections.connection.collectAsState()
    ConnectionPanelHost {
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            Box(Modifier.fillMaxWidth()) {
                BrandMark(56.dp, Modifier.align(Alignment.Center))
                if (embedded && onClose != null) Box(Modifier.align(Alignment.TopEnd)) {
                    XInlineIconButton(Icons.Outlined.Close, "关闭连接面板", onClick = onClose, tint = c.secondary)
                }
            }
            Spacer(Modifier.height(10.dp))
            Text("Xgrass", style = MaterialTheme.typography.titleLarge, modifier = Modifier.testTag("login-brand-title"))
            Spacer(Modifier.height(14.dp))
            if (account.restoring || connection.connectingLabel != null) {
                Row(Modifier.fillMaxWidth().padding(bottom = 14.dp).semantics { liveRegion = LiveRegionMode.Polite },
                    verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(16.dp), color = c.blue, strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                    Text(connection.connectingLabel ?: "正在连接上次的节点…", style = MaterialTheme.typography.bodySmall, color = c.muted)
                }
            } else if (connection.error != null) {
                ErrorBanner(connection.error)
                XButton("重试", onClick = { container.connections.retryRestore() }, primary = false, enabled = !busy,
                    modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp))
            }
            Text(if (en) "Email" else "邮箱", style = MaterialTheme.typography.bodySmall, color = c.muted, modifier = Modifier.fillMaxWidth())
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = email,
                onValueChange = { email = it; error = null },
                placeholder = "name@example.com",
                enabled = !busy,
                error = error == "请输入邮箱",
                modifier = Modifier.fillMaxWidth().semantics { contentType = ContentType.Username },
                keyboardType = KeyboardType.Email,
                imeAction = ImeAction.Next,
                onImeAction = { passwordFocus.requestFocus() },
                focusRequester = emailFocus,
            )
            Spacer(Modifier.height(10.dp))
            val passwordLabel = if (en) "Password" else "密码"
            Text(passwordLabel, style = MaterialTheme.typography.bodySmall, color = c.muted, modifier = Modifier.fillMaxWidth())
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = password,
                onValueChange = { password = it; error = null },
                placeholder = if (mode == "register") (if (en) "At least 8 characters" else "至少 8 个字符") else passwordLabel,
                password = true,
                showPassword = showPassword,
                enabled = !busy,
                error = error == "请输入密码",
                modifier = Modifier.fillMaxWidth(),
                imeAction = if (mode == "register") ImeAction.Next else ImeAction.Done,
                onImeAction = {
                    if (mode == "register") inviteFocus.requestFocus() else submit()
                },
                focusRequester = passwordFocus,
                trailing = {
                    PasswordToggle(
                        visible = showPassword,
                        enabled = !busy,
                        onToggle = { showPassword = !showPassword },
                    )
                },
            )
            if (mode == "register") {
                Spacer(Modifier.height(10.dp))
                Text(if (en) "Invitation code (required)" else "邀请码（必填）", style = MaterialTheme.typography.bodySmall, color = c.muted, modifier = Modifier.fillMaxWidth())
                Spacer(Modifier.height(4.dp))
                XTextField(
                    value = invite,
                    onValueChange = { invite = it; error = null },
                    placeholder = "XG-XXXXXXXX",
                    enabled = !busy,
                    modifier = Modifier.fillMaxWidth(),
                    imeAction = ImeAction.Done,
                    onImeAction = { submit() },
                    focusRequester = inviteFocus,
                )
            }
            ErrorBanner(shownError, Modifier.padding(top = 8.dp).semantics { liveRegion = LiveRegionMode.Polite })
            Spacer(Modifier.height(14.dp))
            XButton(
                text = when {
                    busy && mode == "login" -> if (en) "Signing in…" else "正在登录…"
                    busy -> if (en) "Registering…" else "正在注册…"
                    mode == "login" -> if (en) "Sign in" else "登录"
                    else -> if (en) "Register" else "注册"
                },
                onClick = { submit() },
                enabled = !busy,
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(8.dp))
            XButton(
                text = if (testBusy) (if (en) "Testing…" else "正在测试…") else (if (en) "Test connection" else "测试连接"),
                onClick = {
                    if (testBusy || busy) return@XButton
                    testBusy = true
                    testMessage = null
                    scope.launch {
                        val result = container.connections.testServer()
                        testBusy = false
                        testOk = result.ok
                        testMessage = if (result.ok) {
                            "Server 可达（${result.latencyMs} ms）"
                        } else {
                            "无法连接 Server：${result.error ?: "未知错误"}"
                        }
                    }
                },
                primary = false,
                enabled = !busy && !testBusy,
                modifier = Modifier.fillMaxWidth(),
            )
            if (testMessage != null) {
                Spacer(Modifier.height(4.dp))
                Text(
                    testMessage!!,
                    color = if (testOk == true) c.muted else c.danger,
                    fontSize = 12.sp,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            Spacer(Modifier.height(8.dp))
            Text(
                if (mode == "register") (if (en) "Already have an account? Sign in" else "已有账号？返回登录")
                else (if (en) "No account? Register" else "没有账号？注册"),
                color = c.blue,
                style = XType.base(13f * LocalXFontScale.current, 1.4f),
                modifier = Modifier.clickable(enabled = !busy, role = Role.Button) {
                    switchMode(if (mode == "login") "register" else "login")
                }.padding(horizontal = 8.dp, vertical = 15.dp),
            )
            if (BuildConfig.SERVER_OVERRIDE_ALLOWED) {
                Spacer(Modifier.height(6.dp))
                Text(
                    if (showServerEdit) "收起 Server 地址" else "Server 地址",
                    color = c.muted,
                    fontSize = 12.sp,
                    modifier = Modifier.clickable(enabled = !busy) { showServerEdit = !showServerEdit }.padding(6.dp),
                )
                if (showServerEdit) {
                    Column(Modifier.fillMaxWidth()) {
                        XTextField(
                            value = serverDraft,
                            onValueChange = { serverDraft = it; serverError = null; error = null; draftTestMessage = null },
                            placeholder = account.serverUrl,
                            enabled = !busy && !draftTestBusy,
                            modifier = Modifier.fillMaxWidth(),
                            keyboardType = KeyboardType.Uri,
                            imeAction = ImeAction.Done,
                            focusRequester = serverFocus,
                        )
                        Spacer(Modifier.height(6.dp))
                        XButton(
                            text = if (draftTestBusy) "正在测试…" else "测试草稿地址",
                            onClick = {
                                if (draftTestBusy || busy) return@XButton
                                draftTestBusy = true
                                draftTestMessage = null
                                scope.launch {
                                    val result = container.connections.testServer(serverDraft)
                                    draftTestBusy = false
                                    draftTestOk = result.ok
                                    draftTestMessage = if (result.ok) {
                                        "草稿地址可达（${result.latencyMs} ms）"
                                    } else {
                                        "草稿地址无法连接：${result.error ?: "未知错误"}"
                                    }
                                }
                            },
                            primary = false,
                            enabled = !busy && !draftTestBusy,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        if (draftTestMessage != null) {
                            Spacer(Modifier.height(4.dp))
                            Text(
                                draftTestMessage!!,
                                color = if (draftTestOk == true) c.muted else c.danger,
                                fontSize = 12.sp,
                            )
                        }
                        Spacer(Modifier.height(6.dp))
                        XButton(
                            text = "保存 Server 地址",
                            onClick = { applyDraftIfNeeded() },
                            primary = false,
                            enabled = !busy,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Text(
                            "当前：${account.serverUrl}。Debug 可修改唯一地址（HTTPS；回环地址可用 HTTP）；修改后需要重新登录，Release 固定正式地址。",
                            color = c.muted, fontSize = 11.sp,
                            modifier = Modifier.padding(top = 4.dp),
                        )
                        if (serverError != null) {
                            Spacer(Modifier.height(6.dp))
                            ErrorBanner(serverError)
                        }
                    }
                }
            }
            Spacer(Modifier.height(14.dp))
            Box(Modifier.fillMaxWidth().height(1.dp).background(c.border))
            Spacer(Modifier.height(12.dp))
            XButton(if (en) "Other connection methods" else "选择其他连接方式", onClick = onOther, primary = false, enabled = !busy, modifier = Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun AccountDevicesView(
    container: AppContainer,
    embedded: Boolean,
    onClose: (() -> Unit)?,
    onOther: () -> Unit,
    onAuth: () -> Unit,
) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val account by container.connections.account.collectAsState()
    val connection by container.connections.connection.collectAsState()
    val session by container.nodeManager.info.collectAsState()
    val scroll = rememberScrollState()
    var logoutConfirm by remember { mutableStateOf(false) }
    val user = account.user
    val keys = remember(account.keys) { AccountDeviceSelector.dedupe(account.keys) }
    val busyConnecting = connection.connectingKey != null
    val checking = account.restoring || busyConnecting || (account.keysLoading && account.keys.isEmpty())

    LaunchedEffect(account.error) {
        val message = account.error ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
    }
    LaunchedEffect(account.keysError) {
        val message = account.keysError ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, "获取节点失败：$message")
    }

    val problem = account.error ?: account.keysError ?: connection.error
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(account.hasSession, account.user?.id, account.restoring) {
        if (account.hasSession && !account.restoring) {
            container.connections.refreshKeys()
        }
    }
    DisposableEffect(account.hasSession, lifecycleOwner) {
        if (!account.hasSession) {
            return@DisposableEffect onDispose { }
        }
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> container.connections.startLanScan("account-devices", foreground = true)
                Lifecycle.Event.ON_STOP -> container.connections.stopLanScan("account-devices", foreground = true)
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        if (lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
            container.connections.startLanScan("account-devices", foreground = true)
        }
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            container.connections.stopLanScan("account-devices", foreground = true)
        }
    }
    ConnectionPanelHost(scroll) {
        Column(Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text("账号与设备", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    if (user != null) {
                        Text(user.email, color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                if (account.hasSession) {
                    Text(
                        "退出登录",
                        color = c.danger,
                        fontSize = 13.sp,
                        modifier = Modifier.clickable(enabled = !account.busy) { logoutConfirm = true }.padding(8.dp),
                    )
                }
                if (embedded && onClose != null) {
                    XInlineIconButton(
                        icon = Icons.Outlined.Close,
                        contentDescription = "关闭连接面板",
                        onClick = onClose,
                        visualSize = 40.dp,
                        iconSize = 20.dp,
                        tint = c.secondary,
                    )
                }
            }
            if (embedded && session != null) {
                Text(
                    "当前设备：${session?.label}" + when (session?.source) {
                        "relay" -> " · 中继"
                        "lan", "account-lan" -> " · 局域网"
                        "manual", "account-manual" -> " · 手填"
                        "embedded" -> " · 本机"
                        else -> ""
                    },
                    color = c.muted, fontSize = 12.sp,
                )
                Spacer(Modifier.height(6.dp))
            }
            if (account.serverReachable != null) {
                Text(
                    if (account.serverReachable == true) "Server 可达" else "无法连接 Server",
                    color = if (account.serverReachable == true) c.muted else c.danger,
                    fontSize = 12.sp,
                    modifier = Modifier.padding(bottom = 4.dp),
                )
            }
            if (account.targetLabel != null && (account.error != null || checking)) {
                Text(
                    "目标设备：${account.targetLabel}",
                    color = c.muted, fontSize = 12.sp,
                    modifier = Modifier.padding(bottom = 6.dp),
                )
            }
            if (problem != null) {
                ErrorBanner(problem, Modifier.padding(vertical = 8.dp))
            } else if (checking) {
                Row(
                    Modifier.padding(vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircularProgressIndicator(Modifier.size(16.dp), color = c.blue, strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                    Text(
                        connection.connectingLabel ?: if (account.keysLoading) "正在检查连接…" else "正在连接…",
                        color = c.muted, style = MaterialTheme.typography.bodySmall,
                    )
                }
            }

            Spacer(Modifier.height(8.dp))
            val keysRefreshing = account.keysLoading
            val refreshSpin = rememberInfiniteTransition(label = "account-keys-refresh")
            val refreshAngle by refreshSpin.animateFloat(
                initialValue = 0f,
                targetValue = 360f,
                animationSpec = infiniteRepeatable(
                    animation = tween(durationMillis = 800, easing = LinearEasing),
                    repeatMode = RepeatMode.Restart,
                ),
                label = "account-keys-refresh-angle",
            )
            Row(
                Modifier.fillMaxWidth().heightIn(min = 44.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("账号设备", style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.weight(1f))
                XInlineIconButton(
                    icon = Icons.Outlined.Refresh,
                    contentDescription = "刷新账号设备",
                    onClick = { container.connections.refreshKeys() },
                    tint = c.secondary,
                    iconSize = 18.dp,
                    visualSize = 32.dp,
                    touchSize = 44.dp,
                    enabled = account.hasSession && !account.restoring && !keysRefreshing,
                    modifier = Modifier.rotate(if (keysRefreshing) refreshAngle else 0f),
                )
            }
            Spacer(Modifier.height(2.dp))
            when {
                keys.isEmpty() && (account.keysLoading || checking) -> {
                    Text("正在加载账号设备…", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(vertical = 8.dp))
                }
                keys.isEmpty() -> {
                    if (problem != null) {
                        Text(
                            "账号设备加载失败。",
                            color = c.muted, style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.padding(vertical = 8.dp),
                        )
                    } else {
                        Text(
                            "账号下暂无可用设备。请前往鉴权认领节点 Key，或选择其他连接方式。",
                            color = c.muted, style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.padding(vertical = 8.dp),
                        )
                        XButton("前往鉴权认领 Key", onClick = onAuth, modifier = Modifier.fillMaxWidth())
                        Spacer(Modifier.height(8.dp))
                        XButton("选择其他连接方式", onClick = onOther, primary = false, modifier = Modifier.fillMaxWidth())
                        Spacer(Modifier.height(8.dp))
                    }
                }
                else -> {
                    if (account.error == null && !checking && session == null && keys.size > 1) {
                        Text(
                            "请选择要连接的设备",
                            color = c.muted, style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.padding(bottom = 6.dp),
                        )
                    }
                    Column(Modifier.fillMaxWidth()) {
                        for (key in keys) {
                            val current = session != null && session?.harnessId == key.harnessId &&
                                (session?.source == "relay" || session?.source == "account-lan" || session?.source == "account-manual")
                            val connecting = connection.connectingKey == key.id
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .heightIn(min = 56.dp)
                                    .padding(vertical = 3.dp)
                                    .background(if (current) c.blueSoft else c.surface, RoundedCornerShape(UiRadius.md))
                                    .border(UiRadius.hairline, if (current) c.blue.copy(alpha = 0.35f) else c.border, RoundedCornerShape(UiRadius.md))
                                    .clickable(enabled = !connecting && !busyConnecting) {
                                        container.connections.connectClaimedNode(key)
                                    }
                                    .padding(horizontal = 12.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text(key.displayName, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        when {
                                            account.targetHarnessId == key.harnessId && account.error != null && account.targetLabel != null -> account.targetLabel.orEmpty()
                                            !key.relayEndpoint.isNullOrBlank() -> "中继 · ${key.relayEndpoint.removePrefix("https://")}"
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
                                            Text("已连接", color = c.green, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                            Text(source, color = c.muted, fontSize = 11.sp)
                                        }
                                    }
                                    connecting -> Text(connection.connectingLabel ?: "连接中", color = c.blue, fontSize = 13.sp)
                                    else -> Text(
                                        AccountDeviceSelector.statusLabel(key),
                                        color = c.muted,
                                        fontSize = 13.sp,
                                        modifier = Modifier.padding(6.dp),
                                    )
                                }
                            }
                        }
                    }
                }
            }
            Spacer(Modifier.height(14.dp))
            Text(
                "其他连接方式",
                color = c.muted,
                fontSize = 13.sp,
                textDecoration = TextDecoration.Underline,
                modifier = Modifier.clickable(onClick = onOther).padding(vertical = 8.dp, horizontal = 4.dp),
            )
            Spacer(Modifier.height(28.dp))
        }
    }

    if (logoutConfirm) {
        ConfirmDialog(
            title = "退出 Server 账号？",
            text = "退出会注销当前会话并解绑本设备通知；账号建立的节点连接会断开，独立局域网与手填直连配置不受影响，也不会撤销节点 Key。",
            confirmLabel = "退出",
            danger = true,
            onConfirm = {
                logoutConfirm = false
                container.scope.launch { container.connections.logout() }
            },
            onDismiss = { logoutConfirm = false },
        )
    }
}

@Composable
private fun OtherConnectionsScreen(
    container: AppContainer,
    backLabel: String,
    onBack: () -> Unit,
    onManageLocal: () -> Unit = {},
) {
    val c = LocalXColors.current
    val scope = rememberCoroutineScope()
    val session by container.nodeManager.info.collectAsState()
    val discovery by container.lanDiscovery.state.collectAsState()
    val connection by container.connections.connection.collectAsState()
    val nodeState by container.nodeHost.state.collectAsState()
    val bindings by container.connections.lanBindings.collectAsState()
    val legacyNodes by container.connections.manualNodes.collectAsState()
    val manualNodes = remember(legacyNodes, bindings) { legacyNodes + bindings.flatMap { it.manualEntries() } }
    val lanReauth by container.connections.lanReauth.collectAsState()

    var localInfo by remember { mutableStateOf(false) }
    var lanInfo by remember { mutableStateOf(false) }
    var manualInfo by remember { mutableStateOf(false) }
    var lanDialog by remember { mutableStateOf<LanDialogState?>(null) }
    var lanDialogJob by remember { mutableStateOf<Job?>(null) }
    var manualDialog by remember { mutableStateOf<ManualDialogState?>(null) }
    var manualJob by remember { mutableStateOf<Job?>(null) }
    var certTrust by remember { mutableStateOf<CertTrustState?>(null) }
    var forgotTarget by remember { mutableStateOf<LanBinding?>(null) }
    var deleteManual by remember { mutableStateOf<ManualNode?>(null) }
    var actionError by remember { mutableStateOf<String?>(null) }
    var actionNotice by remember { mutableStateOf<String?>(null) }

    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var nearbyPermissionRequested by rememberSaveable { mutableStateOf(false) }
    var panelActive by remember { mutableStateOf(true) }
    var panelStarted by remember {
        mutableStateOf(lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED))
    }
    var noticeNowMs by remember { mutableStateOf(SystemClock.elapsedRealtime()) }

    LaunchedEffect(
        discovery.started,
        discovery.waitingSinceMs,
        discovery.discoveryConfirmed,
        discovery.permissionDenied,
        discovery.networkAvailable,
        discovery.emulatorNetwork,
    ) {
        noticeNowMs = SystemClock.elapsedRealtime()
        val since = discovery.waitingSinceMs
        if (discovery.started && since != null && !discovery.emulatorNetwork &&
            discovery.networkAvailable && !discovery.permissionDenied &&
            noticeNowMs - since < LAN_NOTICE_WAIT_MS
        ) {
            while (true) {
                delay(500)
                noticeNowMs = SystemClock.elapsedRealtime()
                if (noticeNowMs - since >= LAN_NOTICE_WAIT_MS) break
            }
        }
    }

    LaunchedEffect(connection.error) {
        val message = connection.error ?: return@LaunchedEffect
        actionError = message
        container.connections.clearNotice()
    }
    LaunchedEffect(connection.notice) {
        val message = connection.notice ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        container.connections.clearNotice()
    }
    LaunchedEffect(actionNotice) {
        val message = actionNotice ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        actionNotice = null
    }

    fun hasNearbyWifiPermission(): Boolean =
        Build.VERSION.SDK_INT < 33 ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.NEARBY_WIFI_DEVICES) ==
            PackageManager.PERMISSION_GRANTED

    val nearbyPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { _ ->
        if (panelActive && lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
            container.connections.startLanScan("panel", foreground = true)
        }
    }
    val startLanScanOrRequestPermission: () -> Unit by rememberUpdatedState(newValue = {
        if (!panelActive || !panelStarted) return@rememberUpdatedState
        val emulator = debugEmulator()
        when {
            Build.VERSION.SDK_INT >= 33 && !hasNearbyWifiPermission() -> {
                if (emulator) container.connections.startLanScan("panel", foreground = true)
                // Request only once while this direct list is visible; never on login.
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
        val emulator = debugEmulator()
        if (emulator) {
            container.connections.refreshLanScan()
            return
        }
        if (Build.VERSION.SDK_INT >= 33 && !hasNearbyWifiPermission()) {
            nearbyPermissionRequested = true
            nearbyPermissionLauncher.launch(Manifest.permission.NEARBY_WIFI_DEVICES)
        } else {
            container.connections.refreshLanScan()
        }
    }

    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> {
                    panelStarted = true
                    startLanScanOrRequestPermission()
                }
                Lifecycle.Event.ON_STOP -> {
                    panelStarted = false
                    container.connections.stopLanScan("panel", foreground = true)
                }
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        if (lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
            panelStarted = true
            startLanScanOrRequestPermission()
        }
        onDispose {
            panelActive = false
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
            onBack()
            return
        }
        val binding = view.binding
        val target = LanConnectTarget(
            harnessId = view.id, name = view.name, host = view.host, port = view.port,
            isChange = binding != null && (binding.needsReentry || view.mismatch),
            scheme = view.scheme, skipIdentityCheck = view.skipIdentityCheck,
        )
        when {
            binding?.needsReentry == true -> {
                lanDialog = LanDialogState(
                    target = target.copy(isChange = false),
                    remember = true,
                    hint = "API Key 需要重新输入；已保留设备与路由",
                    error = "API Key 需要重新输入",
                )
            }
            binding == null || binding.token.isNullOrBlank() -> {
                actionError = null
                scope.launch {
                    val outcome = container.connections.connectLanWithKey(target, "", true)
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
                                certTrust = CertTrustState(view.origin, outcome.certificatePem, target = target)
                            }
                        }
                        ConnectOutcome.Cancelled -> actionError = null
                    }
                }
            }
            view.mismatch || !binding.hasTrustedIdentityFor(view.host) -> {
                lanDialog = LanDialogState(
                    target = target.copy(isChange = true),
                    remember = true,
                    hint = "主机或信任关系已变化，请重新确认并输入 API Key",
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

    BackHandler {
        if (lanDialog == null && manualDialog == null && certTrust == null &&
            forgotTarget == null && deleteManual == null
        ) {
            onBack()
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
        val savedById = bindings.associateBy { it.harnessId }
        val ids = LinkedHashSet<String>()
        session?.takeIf { it.source == "lan" }?.let { ids.add(it.bindingHarnessId ?: it.harnessId) }
        remappedLive.keys.forEach { ids.add(it) }
        bindings.filter { b -> b.allRoutes().any { it.lan } }.forEach { ids.add(it.harnessId) }
        ids.map { id ->
            val live = remappedLive[id]
            val binding = savedById[id]
            val savedRoute = binding?.primaryRoute()?.takeIf { it.lan } ?: binding?.allRoutes()?.lastOrNull { it.lan }
            val host = live?.host?.takeIf { it.isNotBlank() } ?: savedRoute?.host.orEmpty()
            val port = live?.port?.takeIf { it > 0 } ?: savedRoute?.port ?: 443
            val current = session?.source == "lan" && (session?.bindingHarnessId == id || session?.harnessId == id)
            // Same host + pinned certificate may reuse the key across ports; a
            // different host, missing pin or conflict requires explicit confirmation.
            val mismatch = binding != null && live != null && live.present && (
                !live.host.equals(binding.host, ignoreCase = true) ||
                    !binding.hasTrustedIdentityFor(live.host) ||
                    binding.needsReentry
                )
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
                scheme = live?.scheme ?: savedRoute?.scheme ?: "https",
                skipIdentityCheck = live?.skipIdentityCheck == true,
            )
        }
    }

    val hasOnlineRows = rows.any { it.present }
    val hasRememberedRows = rows.any { !it.present && it.binding != null }
    val lanNotice = resolveLanDiscoveryNotice(
        state = discovery,
        nowMs = noticeNowMs,
        hasOnlineRows = hasOnlineRows,
        hasRememberedRows = hasRememberedRows,
    )

    ConnectionPanelHost {
        Column(Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    Modifier
                        .heightIn(min = 48.dp)
                        .clickable {
                            if (lanDialog?.busy == true) lanDialogJob?.cancel()
                            if (manualDialog?.busy == true) manualJob?.cancel()
                            onBack()
                        }
                        .padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Outlined.ChevronLeft, contentDescription = null, tint = c.blue, modifier = Modifier.size(20.dp))
                    Spacer(Modifier.width(2.dp))
                    Text(backLabel, color = c.blue, style = XType.base(14f, 1.4f, FontWeight.Medium))
                }
                Spacer(Modifier.weight(1f))
                Text("其他连接方式", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            }

            // ---------------------------------------------------------- Local group (peer of LAN)
            val localConnecting = connection.connectingKey?.startsWith("embedded:") == true
            val localConnected = session?.source == "embedded" &&
                session?.harnessId != null &&
                session?.harnessId == nodeState.harnessId
            SectionHeader(
                title = "本机",
                infoOpen = localInfo,
                onInfo = { localInfo = !localInfo },
                trailing = {},
            )
            if (localInfo) {
                Text(
                    "在手机上启动完整 Rust 节点并直连，不依赖登录或局域网发现。",
                    color = c.muted, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 6.dp),
                )
            }
            LocalLanDeviceRow(
                phase = nodeState.phase,
                error = nodeState.error,
                origin = nodeState.origin,
                connected = localConnected,
                connecting = localConnecting,
                onConnect = {
                    if (localConnected) {
                        onBack()
                        return@LocalLanDeviceRow
                    }
                    if (localConnecting || nodeState.phase == NodePhase.STOPPING) return@LocalLanDeviceRow
                    if (shouldStartLocalNode(nodeState.phase)) {
                        container.nodeHost.retainForRetry()
                        NodeHostService.start(context)
                    }
                    actionError = null
                    scope.launch {
                        when (val outcome = container.connections.waitAndConnectEmbedded()) {
                            is ConnectOutcome.Success -> {
                                actionNotice = outcome.notice
                                actionError = null
                            }
                            is ConnectOutcome.Error -> actionError = outcome.message
                            is ConnectOutcome.NeedKey -> actionError = outcome.message
                            ConnectOutcome.Cancelled -> actionError = null
                        }
                    }
                },
                onManage = onManageLocal,
                onStop = { NodeHostService.stopNode(context) },
            )
            Spacer(Modifier.height(12.dp))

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
                    "节点需开启 LAN + TLS 才会出现在这里。自动发现只接收系统广播线索，不发送 API Key，也不会自动连接或切换节点。" +
                        if (discovery.emulatorNetwork) {
                            " 模拟器无法用 mDNS 发现电脑上的节点；Debug 会每 30 秒探测一次 http://127.0.0.1:3000（adb reverse）和 http://10.0.2.2:3000。"
                        } else {
                            ""
                        },
                    color = c.muted, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 6.dp),
                )
            }
            DiscoveryNotice(lanNotice, onRefresh = { refreshLanScanOrRequestPermission() })
            val lanRows = rows.filter { row ->
                (nodeState.harnessId.isNullOrBlank() || row.id != nodeState.harnessId) &&
                    (nodeState.origin.isNullOrBlank() || lanOrigin(row.host, row.port, row.scheme) != nodeState.origin)
            }
            if (lanRows.isEmpty()) {
                if (lanNotice == null) {
                    Text(
                        "暂无设备",
                        color = c.muted, style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 8.dp),
                    )
                }
            } else {
                Column(Modifier.fillMaxWidth()) {
                    for (row in lanRows) {
                        LanDeviceRow(
                            row = row,
                            session = session,
                            connectingLabel = if (connection.connectingKey == row.id) connection.connectingLabel else null,
                            onClick = { connectRow(row) },
                            onChangeKey = {
                                val b = row.binding ?: return@LanDeviceRow
                                lanDialog = LanDialogState(
                                    target = LanConnectTarget(row.id, b.name, row.host, row.port, isChange = true, scheme = row.scheme),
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
                    XInlineIconButton(
                        icon = Icons.Outlined.Add,
                        contentDescription = "添加手填节点",
                        onClick = { manualDialog = ManualDialogState() },
                        visualSize = 40.dp,
                        iconSize = 22.dp,
                        tint = c.secondary,
                    )
                },
            )
            if (manualInfo) {
                Text(
                    "主动指定 HTTPS 节点地址直连，不依赖登录或局域网发现。仅连接你信任的节点；地址或 Key 变化时可重新添加。",
                    color = c.muted, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 6.dp),
                )
            }
            if (manualNodes.isEmpty()) {
                Text("暂无设备", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 8.dp, vertical = 8.dp))
            } else {
                Column(Modifier.fillMaxWidth()) {
                    for (node in manualNodes) {
                        val connected = session?.source == "manual" && (session?.tier == node.id || session?.origin == node.origin)
                        val connecting = connection.connectingKey == node.id
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .heightIn(min = 52.dp)
                                .background(if (connected) c.blueSoft else Color.Transparent, RoundedCornerShape(UiRadius.md))
                                .border(UiRadius.hairline, if (connected) c.blue.copy(alpha = 0.35f) else Color.Transparent, RoundedCornerShape(UiRadius.md))
                                .clickable(enabled = !connecting) { container.connections.connectSavedManual(node) }
                                .padding(horizontal = 12.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(node.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(node.origin.substringAfter("://"), color = c.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            when {
                                connected -> Text("已连接", color = c.green, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                connecting -> Text(connection.connectingLabel ?: "连接中", color = c.blue, fontSize = 13.sp)
                                else -> Text("连接", color = c.blue, fontSize = 13.sp, modifier = Modifier.padding(8.dp))
                            }
                            SmallMenu(items = listOf(
                                "编辑" to { manualDialog = ManualDialogState(existingId = node.id, name = node.name, origin = node.origin) },
                                "删除" to { deleteManual = node },
                            ))
                        }
                    }
                }
            }
            ErrorBanner(actionError, Modifier.padding(top = 8.dp))
        }
    }

    // --------------------------------------------------------------- Dialogs
    lanDialog?.takeIf { certTrust == null }?.let { dialog ->
        val live = discovery.rows.firstOrNull { it.harnessId == dialog.target.harnessId }
        val saved = bindings.firstOrNull { it.harnessId == dialog.target.harnessId }
        val savedTargetUsable = saved != null && live?.conflict != true && (
            saved.host.equals(dialog.target.host, ignoreCase = true) &&
                saved.hasTrustedIdentityFor(dialog.target.host)
            )
        // Remembered devices may use their last verified address when discovery is
        // silent; conflicts still pause submission. New devices require a live row.
        val available = live?.conflict != true && (live?.present == true || savedTargetUsable)
        LanKeyDialog(
            dialog = dialog,
            available = available,
            onChangeKey = { value -> lanDialog = lanDialog?.copy(apiKey = value, error = null) },
            onToggleShow = { lanDialog = lanDialog?.copy(showKey = !dialog.showKey) },
            onToggleRemember = { lanDialog = lanDialog?.copy(remember = it) },
            onCancel = {
                if (dialog.busy) lanDialogJob?.cancel()
                lanDialog = null
                actionError = null
            },
            onSubmit = { submitLanDialog() },
        )
    }

    certTrust?.let { trust ->
        CertificateDialog(trust.origin, trust.pem, reenterKey = trust.target != null) { confirmed ->
            certTrust = null
            if (!confirmed) return@CertificateDialog
            container.connections.trustCertificate(trust.origin, trust.pem)
            trust.target?.let { target ->
                lanDialog = LanDialogState(target, remember = lanDialog?.remember ?: true, hint = "已信任新证书，请重新输入 API Key")
            }
            trust.manual?.let { manual ->
                val updated = manual.copy(busy = true, error = null)
                manualDialog = updated
                manualJob = scope.launch {
                    val outcome = container.connections.connectManual(updated.name, updated.origin, updated.token, existingId = updated.existingId)
                    if (manualDialog == updated) {
                        manualDialog = when (outcome) {
                            is ConnectOutcome.Success -> null
                            is ConnectOutcome.Error -> updated.copy(busy = false, error = outcome.message)
                            else -> updated.copy(busy = false)
                        }
                    }
                }
            }
        }
    }

    manualDialog?.takeIf { certTrust == null }?.let { dialog ->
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
                // LAN/manual key is optional until the node has user-created keys.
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
                        is ConnectOutcome.NeedKey -> manualDialog = busy.copy(busy = false, error = outcome.message)
                        ConnectOutcome.Cancelled -> manualDialog = busy.copy(busy = false)
                    }
                }
            },
        )
    }

    forgotTarget?.let { binding ->
        ConfirmDialog(
            title = "忘记「${binding.name}」？",
            text = "只删除本机保存的局域网绑定；若没有手填直连关联，也会删除保存的 API Key。不会撤销远端 Key，不影响账号设备。",
            confirmLabel = "忘记此设备",
            danger = true,
            onConfirm = {
                if (!container.connections.forgetLanAssociation(binding)) actionError = "设备绑定已变化，请重试"
                forgotTarget = null
            },
            onDismiss = { forgotTarget = null },
        )
    }

    deleteManual?.let { node ->
        ConfirmDialog(
            title = "删除「${node.name}」？",
            text = "将只删除本机保存的手填节点记录；如果正在使用此节点会断开连接。",
            confirmLabel = "删除",
            danger = true,
            onConfirm = {
                scope.launch { container.connections.forgetManualNode(node) }
                deleteManual = null
            },
            onDismiss = { deleteManual = null },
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
        XInlineIconButton(
            icon = Icons.Outlined.Info,
            contentDescription = if (infoOpen) "收起说明" else "查看说明",
            onClick = onInfo,
            visualSize = 36.dp,
            iconSize = 18.dp,
            tint = if (infoOpen) c.blue else c.tertiary,
        )
        Spacer(Modifier.weight(1f))
        trailing()
    }
}

@Composable
private fun DiscoveryNotice(notice: LanDiscoveryNotice?, onRefresh: () -> Unit) {
    val c = LocalXColors.current
    if (notice == null) return
    if (notice.kind == LanNoticeKind.PERMISSION_DENIED) {
        ErrorBanner(notice.text)
        return
    }
    Text(
        notice.text,
        color = if (notice.isError) c.danger else c.muted,
        style = MaterialTheme.typography.bodySmall,
        modifier = Modifier
            .padding(horizontal = 16.dp, vertical = 4.dp)
            .then(
                if (notice.kind == LanNoticeKind.DISCOVERY_ERROR) {
                    Modifier.clickable { onRefresh() }
                } else {
                    Modifier
                },
            ),
    )
}

@Composable
private fun LocalLanDeviceRow(
    phase: NodePhase,
    error: String?,
    origin: String?,
    connected: Boolean,
    connecting: Boolean,
    onConnect: () -> Unit,
    onManage: () -> Unit,
    onStop: () -> Unit,
) {
    val c = LocalXColors.current
    val status = localNodeRowStatus(phase, connected, connecting)
    val statusColor = when {
        status.connected -> c.green
        connecting || phase == NodePhase.STARTING -> c.blue
        phase == NodePhase.FAILED -> c.danger
        else -> c.blue
    }
    val subtitle = when {
        phase == NodePhase.FAILED && !error.isNullOrBlank() -> error
        !origin.isNullOrBlank() -> origin.removePrefix("https://").removePrefix("http://")
        else -> null
    }
    val hasMenu = phase == NodePhase.RUNNING || phase == NodePhase.STARTING
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 54.dp)
            .background(if (status.connected) c.blueSoft else Color.Transparent, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, if (status.connected) c.blue.copy(alpha = 0.35f) else Color.Transparent, RoundedCornerShape(UiRadius.md))
            .clickable(enabled = !status.busy || status.connected, role = Role.Button, onClick = onConnect)
            .padding(start = 12.dp, end = 4.dp, top = 6.dp, bottom = 6.dp)
            .testTag("local-lan-row")
            .semantics { contentDescription = "本机 · ${status.status}" },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                status.title,
                style = MaterialTheme.typography.bodyLarge,
                color = c.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (subtitle != null) {
                Text(
                    subtitle,
                    color = if (phase == NodePhase.FAILED) c.danger else c.muted,
                    style = MaterialTheme.typography.bodySmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (status.connected) {
                Box(Modifier.padding(end = 5.dp).background(c.green, RoundedCornerShape(4.dp)).padding(4.dp))
            }
            if (status.busy && !status.connected) {
                CircularProgressIndicator(
                    Modifier
                        .padding(end = 6.dp)
                        .size(13.dp),
                    color = c.blue,
                    strokeWidth = 1.5.dp,
                )
            }
            Text(
                status.status,
                color = statusColor,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.widthIn(max = 116.dp),
            )
        }
        if (hasMenu) {
            val items = buildList {
                if (phase == NodePhase.RUNNING) add("管理" to onManage)
                add("停止" to onStop)
            }
            SmallMenu(items = items)
        } else {
            Spacer(Modifier.width(8.dp))
        }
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
        row.current -> { statusText = "已连接"; statusColor = c.green }
        connectingLabel != null -> { statusText = connectingLabel; statusColor = c.blue }
        row.conflict -> { statusText = "身份冲突（同一软件号出现在其他主机）"; statusColor = c.danger }
        binding?.needsReentry == true -> { statusText = "需重新输入 API Key"; statusColor = c.warn }
        binding != null && (row.mismatch || !binding.hasTrustedIdentityFor(row.host)) -> { statusText = "待确认信任"; statusColor = c.warn }
        binding?.token != null && row.present -> { statusText = "已记住 · 可连接"; statusColor = c.muted }
        binding?.token != null && !row.present -> { statusText = "离线 · 已记住"; statusColor = c.muted }
        row.present -> { statusText = "连接"; statusColor = c.blue }
        else -> { statusText = "离线"; statusColor = c.muted }
    }
    val hasMenu = binding != null
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 54.dp)
            .background(if (row.current) c.blueSoft else Color.Transparent, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, if (row.current) c.blue.copy(alpha = 0.35f) else Color.Transparent, RoundedCornerShape(UiRadius.md))
            .clickable(enabled = connectingLabel == null && !row.conflict, role = Role.Button) { onClick() }
            .padding(start = 12.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                "${row.name} · …${row.id.takeLast(6)}",
                style = MaterialTheme.typography.bodyLarge,
                color = if (row.present || binding != null || row.current) c.text else c.muted,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (row.current) {
                Box(Modifier.padding(end = 5.dp).background(c.green, RoundedCornerShape(4.dp)).padding(4.dp))
            }
            Text(statusText, color = statusColor, style = MaterialTheme.typography.bodySmall, modifier = Modifier.widthIn(max = 116.dp))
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
        XInlineIconButton(
            icon = Icons.Outlined.MoreVert,
            contentDescription = "更多操作",
            onClick = { expanded = true },
            visualSize = 36.dp,
            iconSize = 20.dp,
            tint = c.tertiary,
        )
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
    val keyFocus = remember { FocusRequester() }
    val title = when {
        dialog.hint?.contains("更换") == true || dialog.hint?.contains("新的") == true -> "更换「${dialog.target.name}」的 API Key"
        existing -> "确认「${dialog.target.name}」"
        dialog.hint?.contains("重新输入") == true || dialog.hint?.contains("拒绝") == true -> "重新输入「${dialog.target.name}」的 API Key"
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
        Text("API Key（未设用户密钥时可留空）", style = MaterialTheme.typography.bodySmall, color = c.muted)
        Spacer(Modifier.height(4.dp))
        XTextField(
            value = dialog.apiKey,
            onValueChange = { if (!dialog.busy) onChangeKey(it) },
            placeholder = "可选",
            password = true,
            showPassword = dialog.showKey,
            enabled = !dialog.busy,
            modifier = Modifier.fillMaxWidth(),
            imeAction = ImeAction.Go,
            onImeAction = {
                if (!dialog.busy && available) onSubmit()
            },
            focusRequester = keyFocus,
            trailing = {
                PasswordToggle(
                    visible = dialog.showKey,
                    enabled = !dialog.busy,
                    onToggle = onToggleShow,
                    description = "显示或隐藏 API Key",
                )
            },
        )
        ErrorBanner(dialog.error, Modifier.padding(top = 8.dp))
        Spacer(Modifier.height(8.dp))
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(
                value = dialog.remember, enabled = !dialog.busy, role = Role.Checkbox, onValueChange = onToggleRemember,
            ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                if (dialog.remember) Icons.Outlined.CheckCircle else Icons.Outlined.RadioButtonUnchecked,
                contentDescription = null,
                tint = if (dialog.remember) c.blue else c.tertiary,
                modifier = Modifier.size(20.dp),
            )
            Spacer(Modifier.width(8.dp))
            Text("记住此设备", style = MaterialTheme.typography.bodyMedium, color = c.text)
            Spacer(Modifier.width(6.dp))
            Text("（取消只用于本次连接，不会覆盖已保存的 Key）", color = c.tertiary, fontSize = 11.sp)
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
    val nameFocus = remember { FocusRequester() }
    val originFocus = remember { FocusRequester() }
    val keyFocus = remember { FocusRequester() }
    XDialog(title = if (dialog.existingId == null) "手填直连" else "编辑手填节点", onDismiss = { if (!dialog.busy) onCancel() }) {
        Column {
            Text(if (dialog.existingId == null) "仅连接经过证书与身份验证的节点" else "请重新输入节点 Key，验证成功后才会更新本机记录。",
                color = c.secondary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(bottom = 12.dp))
            Text("名称", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = dialog.name, onValueChange = { onChange(dialog.copy(name = it, error = null)) },
                placeholder = "书房电脑", enabled = !dialog.busy, modifier = Modifier.fillMaxWidth(),
                imeAction = ImeAction.Next,
                onImeAction = { originFocus.requestFocus() },
                focusRequester = nameFocus,
            )
            Spacer(Modifier.height(10.dp))
            Text("节点地址", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = dialog.origin, onValueChange = { onChange(dialog.copy(origin = it, error = null)) },
                placeholder = "https://node.example.com", enabled = !dialog.busy, modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Uri,
                imeAction = ImeAction.Next,
                onImeAction = { keyFocus.requestFocus() },
                focusRequester = originFocus,
            )
            Spacer(Modifier.height(10.dp))
            Text("节点 Key（局域网未设用户密钥时可留空）", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = dialog.token, onValueChange = { onChange(dialog.copy(token = it, error = null)) },
                placeholder = "可选", password = true, showPassword = dialog.showKey,
                enabled = !dialog.busy, modifier = Modifier.fillMaxWidth(),
                imeAction = ImeAction.Go,
                onImeAction = { if (!dialog.busy) onSubmit() },
                focusRequester = keyFocus,
                trailing = {
                    PasswordToggle(
                        visible = dialog.showKey,
                        enabled = !dialog.busy,
                        onToggle = { onChange(dialog.copy(showKey = !dialog.showKey)) },
                        description = "显示或隐藏节点 Key",
                    )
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
private fun PasswordToggle(
    visible: Boolean,
    enabled: Boolean,
    onToggle: () -> Unit,
    description: String = "显示或隐藏密码",
) {
    val c = LocalXColors.current
    XInlineIconButton(
        icon = if (visible) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility,
        contentDescription = description,
        onClick = onToggle,
        enabled = enabled,
        visualSize = 32.dp,
        iconSize = 18.dp,
        tint = c.tertiary,
    )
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
    XDialogShell(
        title = title,
        onDismiss = onDismiss,
        onClose = onDismiss,
        content = content,
    )
}


