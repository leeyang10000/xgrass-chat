package com.xgrass.chat.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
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
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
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
    val c = LocalXColors.current
    val scope = rememberCoroutineScope()
    val session by container.nodeManager.info.collectAsState()
    val account by container.connections.account.collectAsState()
    val connection by container.connections.connection.collectAsState()

    // Local route within this full-screen entry: default (login/account),
    // other connection ways, or Auth. System back always returns upward.
    var route by rememberSaveable { mutableStateOf("home") }
    var authReturn by rememberSaveable { mutableStateOf("home") }

    BackHandler(enabled = onClose != null && route == "home" && session != null) {
        onClose?.invoke()
    }

    when (route) {
        "auth" -> {
            AuthScreen(
                container = container,
                onBack = { route = authReturn },
                onRequireLogin = {
                    route = "home"
                },
            )
            return
        }
        "other" -> {
            OtherConnectionsScreen(
                container = container,
                backLabel = if (account.user == null) "返回登录" else "返回",
                onBack = { route = "home" },
                onOpenAuth = {
                    authReturn = "other"
                    route = "auth"
                },
            )
            return
        }
    }

    if (session == null) {
        // Root startup/account gating: startup check first, never flash login.
        when {
            account.restoring -> StartupCheckingView(onOther = { route = "other" })
            account.user == null && account.hasSession -> RestoreErrorView(
                error = account.error,
                onRetry = { container.connections.retryRestore() },
                onOther = { route = "other" },
                onLogout = { scope.launch { container.connections.logout() } },
            )
            account.user == null -> LoginView(
                container = container,
                embedded = false,
                onOther = { route = "other" },
            )
            else -> AccountDevicesView(
                container = container,
                embedded = false,
                onClose = null,
                onOther = { route = "other" },
                onAuth = {
                    authReturn = "home"
                    route = "auth"
                },
            )
        }
        return
    }

    // In-chat connection panel (full-screen overlay).
    val user = account.user
    if (user == null) {
        if (account.restoring) {
            StartupCheckingView(onOther = { route = "other" }, onClose = onClose)
        } else {
            LoginView(
                container = container,
                embedded = true,
                onOther = { route = "other" },
                onClose = onClose,
            )
        }
    } else {
        AccountDevicesView(
            container = container,
            embedded = true,
            onClose = onClose,
            onOther = { route = "other" },
            onAuth = {
                authReturn = "home"
                route = "auth"
            },
        )
    }
}

@Composable
private fun StartupCheckingView(onOther: () -> Unit, onClose: (() -> Unit)? = null) {
    val c = LocalXColors.current
    BoxWithConstraints(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        if (onClose != null) {
            Row(
                Modifier.align(Alignment.TopEnd).statusBarsPadding().heightIn(min = 56.dp).padding(end = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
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
        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(min = maxHeight)
                .verticalScroll(rememberScrollState())
                .statusBarsPadding()
                .padding(horizontal = 24.dp, vertical = 24.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            BrandMark(56.dp)
            Spacer(Modifier.height(10.dp))
            Text("Xgrass", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(28.dp))
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.Center) {
                CircularProgressIndicator(Modifier.size(18.dp), color = c.blue, strokeWidth = 2.dp)
                Spacer(Modifier.width(10.dp))
                Text("正在检查连接…", color = c.muted, style = MaterialTheme.typography.bodyMedium)
            }
            Spacer(Modifier.height(24.dp))
            XButton("选择其他连接方式", onClick = onOther, primary = false, modifier = Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun RestoreErrorView(
    error: String?,
    onRetry: () -> Unit,
    onOther: () -> Unit,
    onLogout: () -> Unit,
) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val message = error ?: "无法连接到 Server，请检查网络后重试。"
    LaunchedEffect(message) {
        showAppToast(context, message)
    }
    BoxWithConstraints(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(min = maxHeight)
                .verticalScroll(rememberScrollState())
                .statusBarsPadding()
                .padding(horizontal = 24.dp, vertical = 24.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            BrandMark(56.dp)
            Spacer(Modifier.height(10.dp))
            Text("Xgrass", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(22.dp))
            XButton("重试", onClick = onRetry, modifier = Modifier.fillMaxWidth())
            Spacer(Modifier.height(10.dp))
            XButton("选择其他连接方式", onClick = onOther, primary = false, modifier = Modifier.fillMaxWidth())
            Spacer(Modifier.height(10.dp))
            Text(
                "退出登录",
                color = c.muted,
                fontSize = 13.sp,
                modifier = Modifier.clickable { onLogout() }.padding(12.dp),
            )
        }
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
        if (error == message) error = null
        if (account.error == message) container.connections.clearAccountError()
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
            if (result != null) error = result
        }
    }

    BoxWithConstraints(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        if (embedded && onClose != null) {
            Row(
                Modifier
                    .align(Alignment.TopEnd)
                    .statusBarsPadding()
                    .height(52.dp)
                    .padding(end = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                XInlineIconButton(
                    icon = Icons.Outlined.Close,
                    contentDescription = "关闭连接面板",
                    onClick = { onClose() },
                    visualSize = 40.dp,
                    iconSize = 20.dp,
                    tint = c.secondary,
                )
            }
        }
        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(min = maxHeight)
                .verticalScroll(rememberScrollState())
                .statusBarsPadding()
                .padding(horizontal = 24.dp, vertical = 24.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            BrandMark(56.dp)
            Spacer(Modifier.height(10.dp))
            Text("Xgrass", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(22.dp))
            Text("邮箱", style = MaterialTheme.typography.bodySmall, color = c.muted, modifier = Modifier.fillMaxWidth())
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = email,
                onValueChange = { email = it; error = null },
                placeholder = "name@example.com",
                enabled = !busy,
                modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Email,
                imeAction = ImeAction.Next,
                onImeAction = { passwordFocus.requestFocus() },
                focusRequester = emailFocus,
            )
            Spacer(Modifier.height(10.dp))
            Text("密码", style = MaterialTheme.typography.bodySmall, color = c.muted, modifier = Modifier.fillMaxWidth())
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = password,
                onValueChange = { password = it; error = null },
                placeholder = if (mode == "register") "至少 8 个字符" else "密码",
                password = true,
                showPassword = showPassword,
                enabled = !busy,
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
                Text("邀请码（必填）", style = MaterialTheme.typography.bodySmall, color = c.muted, modifier = Modifier.fillMaxWidth())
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
            Spacer(Modifier.height(14.dp))
            XButton(
                text = when {
                    busy -> if (mode == "login") "正在登录…" else "正在注册…"
                    mode == "login" -> "登录"
                    else -> "注册"
                },
                onClick = { submit() },
                enabled = !busy,
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(8.dp))
            XButton(
                text = if (testBusy) "正在测试…" else "测试连接",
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
                if (mode == "register") "已有账号？返回登录" else "没有账号？注册",
                color = c.blue,
                fontSize = 13.sp,
                modifier = Modifier.clickable(enabled = !busy) { switchMode(if (mode == "login") "register" else "login") }.padding(8.dp),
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
                            onValueChange = { serverDraft = it; serverError = null; error = null },
                            placeholder = BuildConfig.DEFAULT_SERVER_URL,
                            enabled = !busy,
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
            XButton("选择其他连接方式", onClick = onOther, primary = false, enabled = !busy, modifier = Modifier.fillMaxWidth())
            Spacer(Modifier.height(24.dp))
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
    val scope = rememberCoroutineScope()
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

    Box(Modifier.fillMaxSize().background(c.bg)) {
        Column(
            Modifier.fillMaxSize().verticalScroll(scroll).imePadding().navigationBarsPadding().padding(horizontal = 16.dp),
        ) {
            Row(
                Modifier.fillMaxWidth().statusBarsPadding().heightIn(min = 52.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text("账号与设备", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    if (user != null) {
                        Text(user.email, color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                if (user != null) {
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
                    "当前设备：${session?.label}${if (session?.source == "relay") " · 中继" else if (session?.source == "account-lan") " · 局域网" else if (session?.source == "account-manual") " · 手填" else ""}",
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
            if (checking) {
                Row(
                    Modifier.padding(vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircularProgressIndicator(Modifier.size(16.dp), color = c.blue, strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                    Text(
                        if (account.restoring) "正在检查连接…" else (connection.connectingLabel ?: "正在连接…"),
                        color = c.muted, style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
            if (account.error != null || account.keysError != null) {
                val canRetry = !checking && !account.keysLoading
                if (canRetry) {
                    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        XButton(
                            text = "重试",
                            onClick = { container.connections.retryRestore() },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        if (keys.isNotEmpty()) {
                            XButton(
                                text = "切换设备",
                                onClick = { scope.launch { scroll.animateScrollTo(scroll.maxValue) } },
                                primary = false,
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        XButton("前往鉴权", onClick = onAuth, primary = false, modifier = Modifier.fillMaxWidth())
                        XButton("选择其他连接方式", onClick = onOther, primary = false, modifier = Modifier.fillMaxWidth())
                    }
                    Spacer(Modifier.height(10.dp))
                }
            }

            Spacer(Modifier.height(8.dp))
            Text("账号设备", style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.height(6.dp))
            when {
                account.keysLoading && keys.isEmpty() -> {
                    Text("正在加载账号设备…", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(vertical = 8.dp))
                }
                keys.isEmpty() -> {
                    if (account.keysError != null) {
                        Text(
                            "账号设备加载失败，请点击重试。",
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
                                    .background(if (current) c.blueSoft.copy(alpha = 0.45f) else c.surface, RoundedCornerShape(UiRadius.md))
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
                                            Text("已连接", color = c.brand, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                            Text(source, color = c.muted, fontSize = 11.sp)
                                        }
                                    }
                                    connecting -> Text(connection.connectingLabel ?: "连接中", color = c.blue, fontSize = 13.sp)
                                    else -> Text("连接", color = c.blue, fontSize = 13.sp, modifier = Modifier.padding(6.dp))
                                }
                            }
                        }
                    }
                }
            }
            Spacer(Modifier.height(14.dp))
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "其他连接方式",
                    color = c.muted,
                    fontSize = 13.sp,
                    textDecoration = TextDecoration.Underline,
                    modifier = Modifier.clickable(onClick = onOther).padding(vertical = 8.dp, horizontal = 4.dp),
                )
                Row(
                    Modifier
                        .heightIn(min = 48.dp)
                        .clickable(onClick = onAuth)
                        .padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("设置", color = c.secondary, style = XType.base(13f, 1.4f), textDecoration = TextDecoration.Underline)
                    Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(16.dp))
                    Text("鉴权", color = c.secondary, style = XType.base(13f, 1.4f), textDecoration = TextDecoration.Underline)
                }
            }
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
                scope.launch { container.connections.logout() }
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
    onOpenAuth: () -> Unit,
) {
    val c = LocalXColors.current
    val scope = rememberCoroutineScope()
    val session by container.nodeManager.info.collectAsState()
    val discovery by container.lanDiscovery.state.collectAsState()
    val connection by container.connections.connection.collectAsState()
    val bindings by container.connections.lanBindings.collectAsState()
    val manualNodes by container.connections.manualNodes.collectAsState()
    val lanReauth by container.connections.lanReauth.collectAsState()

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
        if (message.isNotBlank()) showAppToast(context, message)
        container.connections.clearNotice()
    }
    LaunchedEffect(connection.notice) {
        val message = connection.notice ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        container.connections.clearNotice()
    }
    LaunchedEffect(actionError) {
        val message = actionError ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        actionError = null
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
            binding == null || binding.token.isNullOrBlank() || binding.needsReentry -> {
                val hint = if (binding?.needsReentry == true) "API Key 需要重新输入；已保留设备与路由" else null
                lanDialog = LanDialogState(
                    target = target.copy(isChange = binding != null && !binding.needsReentry && view.mismatch),
                    remember = true,
                    hint = hint,
                    error = if (binding?.needsReentry == true) "API Key 需要重新输入" else null,
                )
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
        bindings.forEach { ids.add(it.harnessId) }
        ids.map { id ->
            val live = remappedLive[id]
            val binding = savedById[id]
            val host = live?.host?.takeIf { it.isNotBlank() } ?: binding?.host.orEmpty()
            val port = live?.port?.takeIf { it > 0 } ?: binding?.port ?: 443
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
                scheme = live?.scheme ?: "https",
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

    Box(Modifier.fillMaxSize().background(c.bg)) {
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).imePadding().navigationBarsPadding().padding(horizontal = 16.dp),
        ) {
            Row(
                Modifier.fillMaxWidth().statusBarsPadding().heightIn(min = 56.dp),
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
            if (rows.isEmpty()) {
                if (lanNotice == null) {
                    Text(
                        "暂无设备",
                        color = c.muted, style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 8.dp),
                    )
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
                                .background(if (connected) c.blueSoft.copy(alpha = 0.45f) else Color.Transparent, RoundedCornerShape(UiRadius.md))
                                .border(UiRadius.hairline, if (connected) c.blue.copy(alpha = 0.35f) else Color.Transparent, RoundedCornerShape(UiRadius.md))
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
            Spacer(Modifier.height(16.dp))
            XButton(onClick = onOpenAuth, primary = false, modifier = Modifier.fillMaxWidth()) { fg ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("设置", color = fg, style = XType.base(14f, 1.4f, FontWeight.SemiBold))
                    Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = fg, modifier = Modifier.size(16.dp))
                    Text("鉴权", color = fg, style = XType.base(14f, 1.4f, FontWeight.SemiBold))
                }
            }
            Spacer(Modifier.height(28.dp))
        }
    }

    // --------------------------------------------------------------- Dialogs
    lanDialog?.let { dialog ->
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
        XDialogShell(
            title = "节点证书不受信任",
            onDismiss = { certTrust = null },
            onClose = { certTrust = null },
            actions = {
                XDialogActionButton("取消", onClick = { certTrust = null })
                XDialogActionButton(
                    "信任此证书",
                    primary = true,
                    onClick = {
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
                    },
                )
            },
        ) {
            Text("无法验证 ${trust.origin} 的 TLS 证书。请仅在确认这是你信任的节点时继续。继续后仍会校验证书与主机名，不会跳过校验。", color = c.secondary, style = XType.body())
            if (trust.target != null) {
                Text(
                    "信任新证书后需要重新输入该设备的 API Key，旧 Key 不会自动发送到新目标。",
                    color = c.tertiary,
                    style = XType.caption(),
                )
            }
        }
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
            text = "将删除本机保存的该设备局域网与手填直连关联及 API Key。如果正在使用此设备会断开连接；不会撤销节点 Key，不影响账号设备与 Server 账号。",
            confirmLabel = "忘记此设备",
            danger = true,
            onConfirm = {
                container.connections.forgetLanDevice(binding.harnessId)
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
            .background(if (row.current) c.blueSoft.copy(alpha = 0.45f) else Color.Transparent, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, if (row.current) c.blue.copy(alpha = 0.35f) else Color.Transparent, RoundedCornerShape(UiRadius.md))
            .clickable(enabled = connectingLabel == null) { onClick() }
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
            imeAction = ImeAction.Go,
            onImeAction = {
                if (!dialog.busy && available && dialog.apiKey.isNotBlank()) onSubmit()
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
            Modifier.fillMaxWidth().clickable(enabled = !dialog.busy) { onToggleRemember(!dialog.remember) },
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
    XDialog(title = "手填直连", onDismiss = { if (!dialog.busy) onCancel() }) {
        Column {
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
            Text("节点 Key", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = dialog.token, onValueChange = { onChange(dialog.copy(token = it, error = null)) },
                placeholder = "xg_…", password = true, showPassword = dialog.showKey,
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


