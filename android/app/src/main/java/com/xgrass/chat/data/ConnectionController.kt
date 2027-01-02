package com.xgrass.chat.data

import android.os.Build
import com.xgrass.chat.BuildConfig
import com.xgrass.chat.domain.LocalRestoreTarget
import com.xgrass.chat.domain.defaultServerUrl
import com.xgrass.chat.domain.isFallbackEligible
import com.xgrass.chat.domain.isUnreachable
import com.xgrass.chat.domain.selectLocalRestore
import com.xgrass.chat.domain.withoutAssociation
import com.xgrass.chat.node.NodeHostController
import com.xgrass.chat.node.NodePhase
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

data class AccountState(
    val user: ServerUser? = null,
    val serverUrl: String = "",
    val restoring: Boolean = true,
    val hasSession: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
    val notice: String? = null,
    val keys: List<ClaimedKey> = emptyList(),
    val keysLoading: Boolean = false,
    val keysError: String? = null,
    val serverReachable: Boolean? = null,
    val serverHealthAt: Long? = null,
    val serverHealthError: String? = null,
    val devices: List<DeviceInfo> = emptyList(),
    val lastDeviceId: String? = null,
    val targetHarnessId: String? = null,
    val targetLabel: String? = null,
)

data class ConnectionUiState(
    val connectingKey: String? = null,
    val connectingLabel: String? = null,
    val error: String? = null,
    val notice: String? = null,
)

data class LanConnectTarget(
    val harnessId: String,
    val name: String,
    val host: String,
    val port: Int,
    val isChange: Boolean = false,
    val isOnce: Boolean = false,
    val scheme: String = "https",
    val skipIdentityCheck: Boolean = false,
) {
    val origin: String get() = NodeRoute(scheme, host, port).origin
}

data class LanReauthRequest(
    val harnessId: String,
    val name: String,
    val host: String,
    val port: Int,
    val message: String,
    val isChange: Boolean,
    val hasSavedBinding: Boolean,
    val certificatePem: String? = null,
    val scheme: String = "https",
)

sealed interface ConnectOutcome {
    data class Success(val notice: String? = null) : ConnectOutcome
    data class NeedKey(val message: String? = null, val certificatePem: String? = null) : ConnectOutcome
    data class Error(
        val message: String,
        val certificatePem: String? = null,
        val status: Int? = null,
        val unreachable: Boolean = false,
        val fallbackEligible: Boolean = unreachable,
    ) : ConnectOutcome
    data object Cancelled : ConnectOutcome
}

/** Account, manual, LAN binding and claimed-node auto-selection connection flows. */
class ConnectionController(
    private val store: SecureStore,
    internal val nodeManager: NodeSessionManager,
    private val previewRepository: PreviewRepository,
    private val lanDiscovery: LanDiscoveryManager? = null,
    private val notificationPermission: () -> Boolean = { false },
    private val nodeHost: NodeHostController? = null,
    private val startEmbeddedNode: () -> Unit = {},
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val deviceNotifications = DeviceNotifications(store)
    internal val notificationState = deviceNotifications.state
    private val _account = MutableStateFlow(AccountState(serverUrl = effectiveServerUrl(), restoring = true))
    val account: StateFlow<AccountState> = _account
    private val _connection = MutableStateFlow(ConnectionUiState())
    val connection: StateFlow<ConnectionUiState> = _connection
    private val _lanReauth = MutableStateFlow<LanReauthRequest?>(null)
    val lanReauth: StateFlow<LanReauthRequest?> = _lanReauth
    internal class CertificatePrompt(val origin: String, val pem: String) {
        val decision = CompletableDeferred<Boolean>()
    }
    private val _certificatePrompt = MutableStateFlow<CertificatePrompt?>(null)
    internal val certificatePrompt: StateFlow<CertificatePrompt?> = _certificatePrompt
    private val _manualNodes = MutableStateFlow(store.manualNodes())
    val manualNodes: StateFlow<List<ManualNode>> = _manualNodes
    private val _lanBindings = MutableStateFlow(store.listLanBindings())
    val lanBindings: StateFlow<List<LanBinding>> = _lanBindings

    /** Invalidates in-flight connection attempts atomically with the session manager. */
    private val attemptGate = ConnectionAttemptGate()
    /** Invalidates account/restore/key work on login/logout/URL change. */
    private val sessionEpoch = AtomicLong(0)
    /** Superseded when the user explicitly chooses any direct/account device. */
    private val selectionGeneration = AtomicLong(0)
    private var restoreJob: Job? = null
    private var keysJob: Job? = null
    private var healthJob: Job? = null
    private var keysLoopJob: Job? = null
    @Volatile private var appInBackground = false
    @Volatile internal var pollIntervalMs: Long = 30_000L
    private val connectJobs = ConcurrentHashMap<String, Job>()
    /** Certificates explicitly confirmed by the user during this process (trust dialog). */
    private val explicitTrust = ConcurrentHashMap<String, String>()

    init {
        nodeManager.onNodeAuthFailure = { session, failure ->
            handleNodeAuthFailure(session, failure)
        }
        // Unified bindings include legacy LAN records directly and merge routes below.
        restoreAccount()
    }

    // ---------------------------------------------------------- Server URL

    private fun defaultServer(): String {
        val emulator = BuildConfig.DEBUG && runCatching {
            isEmulatorDevice(Build.FINGERPRINT, Build.MODEL, Build.MANUFACTURER, Build.HARDWARE, Build.PRODUCT)
        }.getOrDefault(false)
        return defaultServerUrl(BuildConfig.DEFAULT_SERVER_URL, BuildConfig.DEBUG, emulator)
    }

    private fun normalizeServer(raw: String): String {
        val parsed = raw.toHttpUrlOrNull()
        require(parsed != null && parsed.username.isEmpty() && parsed.password.isEmpty()) { "Server 地址无效" }
        return ServerApi.normalizeBaseUrl(raw, allowHttp = serverAllowHttp(raw))
    }

    fun effectiveServerUrl(): String {
        val fallback = defaultServer()
        if (!BuildConfig.SERVER_OVERRIDE_ALLOWED) return fallback
        val raw = store.getPref("server_url_debug", "").trim()
        if (raw.isEmpty()) return fallback
        return try {
            normalizeServer(raw)
        } catch (_: Throwable) {
            fallback
        }
    }

    /** Dev-only unique Server address editor. Returns an error message or null. */
    fun setDebugServerOverride(url: String): String? {
        if (!BuildConfig.SERVER_OVERRIDE_ALLOWED) return "正式版固定 Server 地址"
        val normalized = try {
            if (url.isBlank()) defaultServer() else normalizeServer(url.trim())
        } catch (e: Throwable) {
            return e.message ?: "Server 地址无效"
        }
        val previous = effectiveServerUrl()
        if (normalized == previous) return null
        sessionEpoch.incrementAndGet()
        cancelScheduledJobs()
        invalidateActiveConnectionAttempts()
        disconnectAccountSession("server_url_changed")
        store.clearAccount()
        store.setPref("server_url_debug", if (url.isBlank()) "" else normalized)
        _connection.value = ConnectionUiState()
        _lanReauth.value = null
        _account.value = AccountState(
            serverUrl = effectiveServerUrl(),
            restoring = false,
            hasSession = false,
            notice = "已切换 Server 地址，请重新登录",
        )
        return null
    }

    fun serverAllowHttp(url: String): Boolean {
        if (!BuildConfig.DEBUG) return false
        return isLoopbackOrigin(url)
    }

    private fun serverApi(token: String? = null, url: String = effectiveServerUrl()): ServerApi =
        ServerApi(url, token ?: store.getAccountToken(), allowHttp = serverAllowHttp(url))

    private fun isEpoch(epoch: Long): Boolean = sessionEpoch.get() == epoch

    private fun isAttemptCurrent(attempt: Long, epoch: Long): Boolean =
        attemptGate.isCurrent(attempt) && isEpoch(epoch)

    private fun cancelScheduledJobs() {
        deviceNotifications.reset()
        restoreJob?.cancel(); restoreJob = null
        keysJob?.cancel(); keysJob = null
        healthJob?.cancel(); healthJob = null
        keysLoopJob?.cancel(); keysLoopJob = null
    }

    private fun pollBackoffMs(attempt: Int): Long =
        minOf(pollIntervalMs, 2_000L shl (attempt - 1).coerceIn(0, 4))

    /** Pause UI polling while the app is in the background. */
    fun onAppBackground() {
        appInBackground = true
    }

    /** Foreground resumes health/keys polling immediately for an active session. */
    fun onAppForeground() {
        if (!appInBackground) return
        appInBackground = false
        if (!_account.value.hasSession || store.getAccountToken().isNullOrBlank()) return
        healthJob?.cancel(); healthJob = null
        keysLoopJob?.cancel(); keysLoopJob = null
        val epoch = sessionEpoch.get()
        val url = _account.value.serverUrl.ifBlank { effectiveServerUrl() }
        startPollers(epoch, url, immediateKeys = true)
        refreshDeviceRegistration()
    }

    /** Probe an explicit draft URL or the effective Server URL. Never uses credentials. */
    suspend fun testServer(rawUrl: String? = null): HealthResult = withContext(Dispatchers.IO) {
        val target = rawUrl?.trim()?.ifEmpty { defaultServer() } ?: effectiveServerUrl()
        val normalized = try {
            normalizeServer(target)
        } catch (e: Throwable) {
            return@withContext HealthResult(ok = false, error = e.message ?: "Server 地址无效")
        }
        ServerApi(normalized, null, allowHttp = serverAllowHttp(normalized)).health()
    }

    private fun startPollers(epoch: Long, url: String, immediateKeys: Boolean = false) {
        if (appInBackground) return
        if (!_account.value.hasSession || store.getAccountToken().isNullOrBlank()) return
        if (healthJob?.isActive != true) {
            healthJob = scope.launch { healthPollLoop(epoch, url) }
        }
        if (keysLoopJob?.isActive != true) {
            keysLoopJob = scope.launch { keysPollLoop(epoch, url, immediateKeys) }
        }
    }

    private suspend fun healthPollLoop(epoch: Long, url: String) {
        var attempt = 0
        while (isEpoch(epoch) && _account.value.hasSession && !store.getAccountToken().isNullOrBlank()) {
            var delayMs = pollIntervalMs
            if (!appInBackground) {
                val result = try {
                    ServerApi(url, null, allowHttp = serverAllowHttp(url)).health()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Throwable) {
                    HealthResult(ok = false, error = e.message ?: "无法连接 Server")
                }
                if (!isEpoch(epoch)) return
                if (result.ok) {
                    attempt = 0
                    _account.value = _account.value.copy(
                        serverReachable = true,
                        serverHealthAt = System.currentTimeMillis(),
                        serverHealthError = null,
                    )
                    delayMs = pollIntervalMs
                } else {
                    attempt = (attempt + 1).coerceAtMost(5)
                    _account.value = _account.value.copy(
                        serverReachable = false,
                        serverHealthAt = System.currentTimeMillis(),
                        serverHealthError = result.error ?: "无法连接 Server",
                    )
                    delayMs = pollBackoffMs(attempt)
                }
            }
            delay(delayMs)
        }
    }

    private suspend fun keysPollLoop(epoch: Long, url: String, immediate: Boolean) {
        var attempt = 0
        var delayMs = if (immediate) 0L else pollIntervalMs
        while (isEpoch(epoch) && _account.value.hasSession && !store.getAccountToken().isNullOrBlank()) {
            if (delayMs > 0) delay(delayMs)
            if (!isEpoch(epoch) || !_account.value.hasSession) return
            if (appInBackground) {
                delayMs = pollIntervalMs
                continue
            }
            if (_account.value.keysLoading) {
                delayMs = pollIntervalMs
                continue
            }
            val token = store.getAccountToken() ?: return
            val current = _account.value
            if (current.keys.isEmpty()) {
                _account.value = current.copy(keysLoading = true)
            }
            val ok = refreshKeysSuspend(epoch, url, token)
            if (!isEpoch(epoch)) return
            if (ok) {
                attempt = 0
                delayMs = pollIntervalMs
            } else {
                attempt = (attempt + 1).coerceAtMost(5)
                delayMs = pollBackoffMs(attempt)
            }
        }
    }

    private fun cancelConnectJobs() {
        for (job in connectJobs.values) job.cancel()
        connectJobs.clear()
    }

    private fun invalidateActiveConnectionAttempts() {
        cancelConnectJobs()
        synchronized(nodeManager) { attemptGate.invalidate() }
    }

    private fun beginConnectionAttempt(): Long {
        cancelConnectJobs()
        return synchronized(nodeManager) { attemptGate.begin() }
    }

    private fun isAccountSession(session: NodeSession?): Boolean =
        session != null && (session.source == "relay" || session.source == "account-lan" || session.source == "account-manual")

    private fun disconnectAccountSession(reason: String) {
        val session = nodeManager.current()
        if (isAccountSession(session)) {
            nodeManager.disconnect()
            previewRepository.onSessionReset()
        }
    }

    // ------------------------------------------------------------- restore

    fun retryRestore() = restoreAccount()

    private fun restoreAccount() {
        val epoch = beginAccountAction()
        val selection = selectionGeneration.incrementAndGet()
        val url = effectiveServerUrl()
        val storedUrl = runCatching { normalizeServer(store.getAccountServerUrl()) }.getOrNull()
        val token = store.getAccountToken()?.takeIf { it.isNotBlank() && storedUrl == url }
        if (token == null && !store.getAccountToken().isNullOrBlank()) store.clearAccount()
        val cached = token?.let { Json.parseObject(store.getAccountUserJson()) }?.let {
            if (it.str("id").isBlank() || it.str("email").isBlank()) null
            else ServerUser(it.str("id"), it.str("email"), it.str("created_at"), it.str("role", "user"))
        }
        val preferEmbedded = store.lastConnection()?.source == "embedded" && nodeManager.current() == null
        val local = if (preferEmbedded) null else localTarget(url, cached, token != null)
        val previous = _account.value
        val keepKeys = cached != null && cached.id == previous.user?.id
        _connection.update { it.copy(connectingKey = null, connectingLabel = null) }
        _account.value = previous.copy(
            serverUrl = url,
            restoring = token != null || local != null || preferEmbedded,
            hasSession = token != null,
            user = cached,
            keysLoading = token != null && (!keepKeys || previous.keys.isEmpty()),
            keys = if (keepKeys) previous.keys else emptyList(),
            busy = false,
        )
        if (token == null && local == null && !preferEmbedded) return
        restoreJob = scope.launch {
            try {
                if (token == null) {
                    if (preferEmbedded) restoreEmbedded(epoch, selection)
                    else if (local != null) restoreLocal(local, epoch, selection)
                    if (isEpoch(epoch)) _account.update { it.copy(restoring = false) }
                    return@launch
                }
                val api = ServerApi(url, token, allowHttp = serverAllowHttp(url))
                coroutineScope {
                    val userJob = async { withTimeout(15_000) { api.me() } }
                    val keysJob = async { loadAccountKeys(epoch, api) }
                    if (preferEmbedded) restoreEmbedded(epoch, selection)
                    else if (local != null) restoreLocal(local, epoch, selection)
                    val user = userJob.await().user
                    if (!isEpoch(epoch)) return@coroutineScope
                    store.setAccount(token, url, toUserJson(user))
                    _account.update { it.copy(user = user, serverUrl = url, hasSession = true) }
                    registerDeviceBestEffort(epoch, api)
                    startPollers(epoch, url)
                    val keys = keysJob.await()
                    if (!isEpoch(epoch)) return@coroutineScope
                    _account.value = _account.value.copy(
                        user = user,
                        keys = if (_account.value.keysError == null) keys else _account.value.keys,
                        keysLoading = false,
                        restoring = false,
                        hasSession = true,
                        notice = null,
                    )
                    fetchDevicesBestEffort(epoch, api)
                    if (_account.value.keysError == null && store.lastConnection()?.source != "embedded") {
                        decideAndAutoConnect(epoch, selection, user, keys, url)
                    }
                }
            } catch (e: TimeoutCancellationException) {
                if (isEpoch(epoch)) {
                    _account.value = _account.value.copy(
                        restoring = false,
                        keysLoading = false,
                        error = "检查账号超时，请重试",
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: ServerError) {
                if (!isEpoch(epoch)) return@launch
                if (e.status == 401) expireAccount("登录已过期，请重新登录", epoch)
                else _account.value = _account.value.copy(
                    restoring = false,
                    keysLoading = false,
                    hasSession = true,
                    error = if (e.network) "无法连接 Server：${e.message}" else e.message,
                )
            } catch (e: Throwable) {
                if (isEpoch(epoch)) {
                    _account.value = _account.value.copy(
                        restoring = false,
                        keysLoading = false,
                        hasSession = true,
                        error = e.message ?: "恢复账号失败",
                    )
                }
            }
        }
    }

    private fun localTarget(url: String, user: ServerUser?, hasAccount: Boolean): LocalRestoreTarget? {
        if (nodeManager.current() != null) return null
        return selectLocalRestore(store.lastConnection(), store.listLanBindings(), hasAccount,
            user?.let { store.lastDevice(url, it.id) })
    }

    fun cancelPendingSelection() {
        selectionGeneration.incrementAndGet()
        invalidateActiveConnectionAttempts()
        _connection.update { it.copy(connectingKey = null, connectingLabel = null) }
    }

    private fun rememberConnection(last: LastConnection, attempt: Long, epoch: Long) {
        synchronized(nodeManager) {
            if (!isAttemptCurrent(attempt, epoch) || nodeManager.current()?.harnessId != last.harnessId) return
            store.setLastConnection(last)
            if (last.source == "embedded") return
            val account = _account.value
            account.user?.let { store.setLastDevice(account.serverUrl, it.id, last.harnessId) }
        }
    }

    private suspend fun restoreEmbedded(epoch: Long, selection: Long) {
        synchronized(nodeManager) {
            if (!isEpoch(epoch) || nodeManager.current() != null) return
            if (!selectionGeneration.compareAndSet(selection, selection + 1)) return
        }
        try {
            startEmbeddedNode()
            when (val outcome = waitAndConnectEmbedded()) {
                is ConnectOutcome.Success, ConnectOutcome.Cancelled -> Unit
                is ConnectOutcome.NeedKey, is ConnectOutcome.Error -> returnToDevicePicker(
                    (outcome as? ConnectOutcome.Error)?.message ?: "无法连接上次的节点，请选择设备",
                )
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Throwable) {
            returnToDevicePicker("无法连接上次的节点，请选择设备")
        }
    }

    /** Auto-restore failed: drop the in-flight connect and leave the holder on the device list. */
    private fun returnToDevicePicker(message: String) {
        if (nodeManager.current() != null) return
        _connection.value = ConnectionUiState(
            error = message.ifBlank { "无法连接上次的节点，请选择设备" },
        )
    }

    private suspend fun restoreLocal(target: LocalRestoreTarget, epoch: Long, selection: Long) {
        val binding = target.binding
        val id = binding.harnessId
        val attempt = synchronized(nodeManager) {
            if (!isEpoch(epoch) || nodeManager.current() != null || !selectionGeneration.compareAndSet(selection, selection + 1)) return
            attemptGate.begin()
        }
        val owner = "restore-$attempt"
        fun current() = isAttemptCurrent(attempt, epoch) && nodeManager.current() == null
        fun fail(message: String) {
            if (current()) _connection.value = ConnectionUiState(error = message)
        }
        fun conflict() = lanDiscovery?.state?.value?.rows?.any { it.harnessId == id && it.conflict } == true
        suspend fun tryRoute(route: NodeRoute): Boolean {
            if (!current()) return true
            if (conflict()) {
                fail("同一节点 ID 出现在不同主机，已停止自动连接")
                return true
            }
            val token = binding.token.orEmpty()
            val outcome = if (target.manual) {
                connectManualInternal(binding.name, route.manualOrigin, token, route.key(), true, attempt, epoch,
                    expectedBinding = binding, saved = true)
            } else {
                performLanConnect(LanConnectTarget(id, binding.name, route.host, route.port, scheme = route.scheme),
                    token, remember = true, saveBinding = true, existingBinding = binding,
                    attempt = attempt, epoch = epoch, autoReuseSavedKey = true)
            }
            when (outcome) {
                is ConnectOutcome.Error -> {
                    if (outcome.unreachable) return false
                    fail(outcome.message)
                }
                is ConnectOutcome.NeedKey -> fail(outcome.message ?: "需要重新输入 API Key")
                is ConnectOutcome.Success -> if (isAttemptCurrent(attempt, epoch)) _connection.value = ConnectionUiState()
                ConnectOutcome.Cancelled -> Unit
            }
            return true
        }
        try {
            val label = binding.name.ifBlank { "上次的节点" }
            _connection.value = ConnectionUiState(id, "正在连接 $label…")
            if (!target.manual) lanDiscovery?.start(owner)
            if (!binding.isUsableCredential) {
                if (!target.manual && binding.hasTrustedIdentityFor(binding.host) && binding.scheme == "https" && current()) {
                    val open = performLanConnect(
                        LanConnectTarget(id, label, binding.host, binding.port, scheme = binding.scheme),
                        "", remember = true, saveBinding = true, existingBinding = binding,
                        attempt = attempt, epoch = epoch, autoReuseSavedKey = false,
                    )
                    when (open) {
                        is ConnectOutcome.Success -> {
                            if (isAttemptCurrent(attempt, epoch)) _connection.value = ConnectionUiState()
                            return
                        }
                        is ConnectOutcome.NeedKey -> {
                            _lanReauth.value = LanReauthRequest(
                                id, label, binding.host, binding.port,
                                open.message ?: "需要重新输入局域网 API Key",
                                false, true, binding.certPem, binding.scheme,
                            )
                            fail(open.message ?: "请重新输入「$label」的 API Key")
                            return
                        }
                        is ConnectOutcome.Error -> {
                            _lanReauth.value = LanReauthRequest(
                                id, label, binding.host, binding.port,
                                open.message, false, true, binding.certPem, binding.scheme,
                            )
                            fail(open.message)
                            return
                        }
                        ConnectOutcome.Cancelled -> return
                    }
                }
                fail("请重新输入「$label」的 API Key")
                return
            }
            val routes = target.routes()
            for (route in routes) if (tryRoute(route)) return
            if (!target.manual && lanDiscovery != null) {
                val deadline = System.nanoTime() + 4_000_000_000L
                while (current() && System.nanoTime() < deadline) {
                    val state = lanDiscovery.state.value
                    if (conflict()) return fail("同一节点 ID 出现在不同主机，已停止自动连接")
                    if (state.permissionDenied && !state.emulatorNetwork) break
                    val live = state.rows.firstOrNull { it.harnessId == id && it.present && !it.skipIdentityCheck }
                    if (live != null) {
                        if (live.scheme != "https" || !binding.canReuseKeyOn(live.host, binding.certPem)) {
                            return fail("主机或信任关系已变化，请重新确认并输入 API Key")
                        }
                        val route = NodeRoute(live.scheme, live.host, live.port)
                        if (routes.none { it.sameEndpoint(route) } && tryRoute(route)) return
                        break
                    }
                    delay(150)
                }
            }
            fail(if (routes.isEmpty()) "请在其他连接方式中重新验证「$label」" else "无法连上「$label」，请检查节点地址与网络后重试")
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            fail(e.message ?: "恢复节点失败，请重试")
        } finally {
            if (!target.manual) lanDiscovery?.stop(owner)
            if (isAttemptCurrent(attempt, epoch)) _connection.update { it.copy(connectingKey = null, connectingLabel = null) }
        }
    }

    private fun toUserJson(user: ServerUser): String = Json.obj(
        "id" to user.id, "email" to user.email, "created_at" to user.createdAt, "role" to user.role,
    ).toString()

    fun clearNotice() = updateConnection { it.copy(notice = null, error = null) }

    fun clearAccountNotice() {
        _account.value = _account.value.copy(notice = null)
    }

    fun clearAccountError() {
        _account.value = _account.value.copy(error = null)
    }

    fun clearLanReauth() {
        _lanReauth.value = null
    }

    private fun updateConnection(transform: (ConnectionUiState) -> ConnectionUiState) {
        _connection.value = transform(_connection.value)
    }

    private fun refreshBindings() {
        _lanBindings.value = store.listLanBindings()
    }

    fun refreshManualNodes() {
        _manualNodes.value = store.manualNodes()
    }

    // ------------------------------------------------------------- account

    private fun beginAccountAction(): Long {
        val epoch = sessionEpoch.incrementAndGet()
        cancelScheduledJobs()
        invalidateActiveConnectionAttempts()
        _connection.value = ConnectionUiState()
        _account.update { it.copy(restoring = false) }
        return epoch
    }

    suspend fun login(email: String, password: String): String? = withContext(Dispatchers.IO) {
        if (!setBusy(true)) return@withContext "正在处理，请稍候"
        val epoch = beginAccountAction()
        val selection = selectionGeneration.incrementAndGet()
        val url = effectiveServerUrl()
        var message: String? = null
        try {
            val api = ServerApi(url, null, allowHttp = serverAllowHttp(url))
            val auth = withTimeout(15_000) { api.login(email, password) }
            if (!isEpoch(epoch)) return@withContext "登录已取消"
            store.setAccount(auth.token, url, toUserJson(auth.user))
            _account.value = AccountState(
                user = auth.user,
                serverUrl = url,
                restoring = false,
                hasSession = true,
                busy = false,
                keysLoading = true,
            )
            _connection.value = ConnectionUiState()
            val authedApi = ServerApi(url, auth.token, allowHttp = serverAllowHttp(url))
            registerDeviceBestEffort(epoch, authedApi)
            startPollers(epoch, url)
            keysJob = scope.launch {
                resolveKeysAfterAuth(epoch, selection, url, auth.token, auth.user)
            }
        } catch (e: TimeoutCancellationException) {
            message = "登录超时，请重试"
            _account.value = _account.value.copy(busy = false, error = message)
        } catch (e: CancellationException) {
            if (isEpoch(epoch)) _account.update { it.copy(busy = false, restoring = false) }
            throw e
        } catch (e: Throwable) {
            if (!isEpoch(epoch)) return@withContext null
            message = describeServerError(e)
            _account.value = _account.value.copy(busy = false, error = message)
        }
        message
    }

    suspend fun register(email: String, password: String, inviteCode: String): String? = withContext(Dispatchers.IO) {
        if (!setBusy(true)) return@withContext "正在处理，请稍候"
        val epoch = beginAccountAction()
        val selection = selectionGeneration.incrementAndGet()
        val url = effectiveServerUrl()
        var message: String? = null
        try {
            val api = ServerApi(url, null, allowHttp = serverAllowHttp(url))
            val auth = withTimeout(15_000) { api.register(email, password, inviteCode) }
            if (!isEpoch(epoch)) return@withContext "注册已取消"
            store.setAccount(auth.token, url, toUserJson(auth.user))
            _account.value = AccountState(
                user = auth.user,
                serverUrl = url,
                restoring = false,
                hasSession = true,
                busy = false,
                keysLoading = true,
            )
            _connection.value = ConnectionUiState()
            val authedApi = ServerApi(url, auth.token, allowHttp = serverAllowHttp(url))
            registerDeviceBestEffort(epoch, authedApi)
            startPollers(epoch, url)
            keysJob = scope.launch {
                resolveKeysAfterAuth(epoch, selection, url, auth.token, auth.user)
            }
        } catch (e: TimeoutCancellationException) {
            message = "注册超时，请重试"
            _account.value = _account.value.copy(busy = false, error = message)
        } catch (e: CancellationException) {
            if (isEpoch(epoch)) _account.update { it.copy(busy = false, restoring = false) }
            throw e
        } catch (e: Throwable) {
            if (!isEpoch(epoch)) return@withContext null
            message = describeServerError(e)
            _account.value = _account.value.copy(busy = false, error = message)
        }
        message
    }

    private suspend fun loadAccountKeys(epoch: Long, api: ServerApi): List<ClaimedKey> {
        return try {
            val keys = withTimeout(15_000) { api.listKeys() }
            if (isEpoch(epoch)) {
                _account.update { it.copy(keys = keys, keysLoading = false, keysError = null) }
            }
            keys
        } catch (e: TimeoutCancellationException) {
            if (isEpoch(epoch)) {
                _account.update { it.copy(keysLoading = false, keysError = "加载账号设备超时，请重试") }
            }
            emptyList()
        } catch (e: CancellationException) {
            throw e
        } catch (e: ServerError) {
            if (e.status == 401) throw e
            if (isEpoch(epoch)) {
                _account.update { it.copy(keysLoading = false, keysError = describeServerError(e)) }
            }
            emptyList()
        } catch (e: Throwable) {
            if (isEpoch(epoch)) {
                _account.update { it.copy(keysLoading = false, keysError = e.message ?: "获取节点失败") }
            }
            emptyList()
        }
    }

    private suspend fun resolveKeysAfterAuth(
        epoch: Long,
        selection: Long,
        url: String,
        token: String,
        user: ServerUser,
    ) {
        try {
            val api = ServerApi(url, token, allowHttp = serverAllowHttp(url))
            coroutineScope {
                val keysJob = async { loadAccountKeys(epoch, api) }
                if (store.lastConnection()?.source == "embedded") restoreEmbedded(epoch, selection)
                else localTarget(url, user, true)?.let { restoreLocal(it, epoch, selection) }
                val keys = keysJob.await()
                if (!isEpoch(epoch)) return@coroutineScope
                _account.value = _account.value.copy(
                    keys = if (_account.value.keysError == null) keys else _account.value.keys,
                    keysLoading = false,
                    restoring = false,
                    error = if (_account.value.keysError == null) null else _account.value.error,
                )
                fetchDevicesBestEffort(epoch, api)
                if (_account.value.keysError == null && store.lastConnection()?.source != "embedded") {
                    decideAndAutoConnect(epoch, selection, user, keys, url)
                }
            }
        } catch (e: TimeoutCancellationException) {
            if (isEpoch(epoch)) {
                _account.value = _account.value.copy(
                    keysLoading = false,
                    keysError = "加载账号设备超时，请重试",
                    restoring = false,
                )
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: ServerError) {
            if (!isEpoch(epoch)) return
            if (e.status == 401) {
                expireAccount("登录已过期，请重新登录", epoch)
            } else {
                _account.value = _account.value.copy(
                    keysLoading = false,
                    restoring = false,
                    keysError = describeServerError(e),
                )
            }
        } catch (e: Throwable) {
            if (isEpoch(epoch)) {
                _account.value = _account.value.copy(
                    keysLoading = false,
                    restoring = false,
                    keysError = e.message ?: "获取节点失败",
                )
            }
        }
    }

    private suspend fun decideAndAutoConnect(
        epoch: Long,
        selection: Long,
        user: ServerUser,
        keys: List<ClaimedKey>,
        url: String,
    ) {
        if (!isEpoch(epoch)) return
        // The user already chose another connection (direct/device) while the
        // keys request was in flight: update keys only, never auto-connect.
        if (selectionGeneration.get() != selection || nodeManager.current() != null) return
        val last = store.lastDevice(url, user.id)
        when (val decision = AccountDeviceSelector.decide(AccountDeviceSelector.dedupe(keys), last)) {
            is AccountDeviceDecision.Connect -> {
                _account.value = _account.value.copy(
                    lastDeviceId = last,
                    error = null,
                    targetHarnessId = null,
                    targetLabel = null,
                )
                synchronized(nodeManager) {
                    if (isEpoch(epoch) && selectionGeneration.get() == selection && nodeManager.current() == null) {
                        startClaimedConnect(epoch, url, user, decision.key, manualOrigin = null, auto = true)
                    }
                }
            }
            is AccountDeviceDecision.HistoryMissing -> {
                val local = selectLocalRestore(null, store.listLanBindings(), true, decision.harnessId)
                if (local != null && local.routes().isNotEmpty()) {
                    restoreLocal(local, epoch, selection)
                    return
                }
                val tail = if (decision.harnessId.length > 6) decision.harnessId.takeLast(6) else decision.harnessId
                _account.value = _account.value.copy(
                    lastDeviceId = last,
                    error = "上次连接的设备已不在当前账号的授权设备中，请重新选择设备或前往鉴权。",
                    targetHarnessId = decision.harnessId,
                    targetLabel = "上次设备 · $tail",
                )
            }
            AccountDeviceDecision.ZeroDevices -> {
                _account.value = _account.value.copy(
                    lastDeviceId = last,
                    error = null,
                    targetHarnessId = null,
                    targetLabel = null,
                )
            }
            is AccountDeviceDecision.MultipleDevices -> {
                _account.value = _account.value.copy(
                    lastDeviceId = last,
                    error = null,
                    targetHarnessId = null,
                    targetLabel = null,
                )
            }
        }
    }

    private fun setBusy(busy: Boolean): Boolean {
        while (true) {
            val current = _account.value
            if (busy && current.busy) return false
            if (_account.compareAndSet(current, current.copy(busy = busy, error = if (busy) null else current.error))) return true
        }
    }

    private fun describeServerError(e: Throwable): String = when (e) {
        is ServerError -> when (e.code) {
            "invite_required" -> "请输入邀请码"
            "invite_invalid" -> "邀请码无效"
            "invite_expired" -> "邀请码已过期"
            "invite_exhausted" -> "邀请码使用次数已用完"
            "invite_revoked" -> "邀请码已被撤销"
            "email_taken" -> "该邮箱已注册"
            "account_disabled" -> "账号已被禁用"
            "invalid_credentials" -> "邮箱或密码不正确"
            "rate_limited" -> "请求过于频繁，请稍后再试"
            "invalid_email" -> "邮箱格式不正确"
            "invalid_password" -> "密码至少需要 8 个字符"
            else -> when {
                e.status == 401 -> "登录会话无效或已过期，请重新登录"
                e.network -> e.message ?: "无法连接 Server"
                else -> e.message ?: "请求失败"
            }
        }
        else -> e.message ?: "请求失败"
    }

    suspend fun logout() = withContext(Dispatchers.IO) {
        val token = store.getAccountToken()
        val url = effectiveServerUrl()
        sessionEpoch.incrementAndGet()
        cancelScheduledJobs()
        invalidateActiveConnectionAttempts()
        disconnectAccountSession("logout")
        _lanReauth.value = null
        _connection.value = ConnectionUiState()
        store.clearAccount()
        _account.value = AccountState(serverUrl = effectiveServerUrl(), restoring = false, hasSession = false,
            notice = "已退出 Server 账号；独立局域网与手填直连不受影响")
        if (!token.isNullOrBlank()) {
            val api = ServerApi(url, token, allowHttp = serverAllowHttp(url))
            runCatching {
                val list = withTimeout(5_000) { api.listDevices() }
                val id = list.firstOrNull { it.deviceId == store.deviceId() }?.id
                if (!id.isNullOrBlank()) withTimeout(5_000) { api.deleteDevice(id) }
            }
            runCatching { withTimeout(5_000) { api.logout() } }
        }
    }

    /** Test-only: stop restore/health/keys jobs without touching stored credentials. */
    internal fun shutdownForTest() {
        sessionEpoch.incrementAndGet()
        cancelScheduledJobs()
        invalidateActiveConnectionAttempts()
    }

    private fun expireAccount(message: String, epoch: Long = sessionEpoch.get()) {
        if (!isEpoch(epoch)) return
        sessionEpoch.incrementAndGet()
        cancelScheduledJobs()
        invalidateActiveConnectionAttempts()
        disconnectAccountSession("session_expired")
        _lanReauth.value = null
        store.clearAccount()
        _connection.value = ConnectionUiState()
        _account.value = AccountState(
            serverUrl = effectiveServerUrl(),
            restoring = false,
            hasSession = false,
            notice = message,
        )
    }

    fun refreshKeys() {
        val token = store.getAccountToken() ?: return
        val url = effectiveServerUrl()
        val epoch = sessionEpoch.get()
        if (_account.value.keysLoading) return
        keysJob?.cancel()
        _account.value = _account.value.copy(keysLoading = true, keysError = null)
        keysJob = scope.launch {
            refreshKeysSuspend(epoch, url, token)
        }
    }

    private suspend fun refreshKeysSuspend(epoch: Long, url: String, token: String): Boolean {
        try {
            val api = ServerApi(url, token, allowHttp = serverAllowHttp(url))
            val keys = withTimeout(15_000) { api.listKeys() }
            if (!isEpoch(epoch)) return false
            _account.value = _account.value.copy(
                keys = keys,
                keysLoading = false,
                keysError = null,
            )
            fetchDevicesBestEffort(epoch, api)
            return true
        } catch (e: TimeoutCancellationException) {
            if (isEpoch(epoch)) {
                _account.value = _account.value.copy(keysLoading = false, keysError = "刷新节点超时，请重试")
            }
            return false
        } catch (e: CancellationException) {
            throw e
        } catch (e: ServerError) {
            if (!isEpoch(epoch)) return false
            if (e.status == 401) {
                expireAccount("登录已过期，请重新登录", epoch)
            } else {
                _account.value = _account.value.copy(keysLoading = false, keysError = describeServerError(e))
            }
            return false
        } catch (e: Throwable) {
            if (isEpoch(epoch)) {
                _account.value = _account.value.copy(keysLoading = false, keysError = e.message ?: "获取节点失败")
            }
            return false
        }
    }

    suspend fun claimKey(apiKey: String): String? = withContext(Dispatchers.IO) {
        val token = store.getAccountToken() ?: return@withContext "请先登录账号"
        val epoch = sessionEpoch.get()
        val url = effectiveServerUrl()
        if (apiKey.trim().isEmpty()) return@withContext "请输入节点 API Key"
        try {
            val api = ServerApi(url, token, allowHttp = serverAllowHttp(url))
            withTimeout(15_000) { api.claimKey(apiKey.trim()) }
            if (!isEpoch(epoch)) return@withContext "登录状态已变更"
            if (nodeManager.current() == null) retryRestore() else refreshKeys()
            null
        } catch (e: TimeoutCancellationException) {
            "认领超时，请重试"
        } catch (e: CancellationException) {
            throw e
        } catch (e: ServerError) {
            if (e.status == 401) {
                expireAccount("登录已过期，请重新登录", epoch)
                "登录已过期，请重新登录"
            } else {
                describeServerError(e)
            }
        } catch (e: Throwable) {
            e.message ?: "认领失败"
        }
    }

    /**
     * Create an ordinary node key for the currently connected node. Blank token
     * lets the node generate a random `xg_` key.
     */
    suspend fun createNodeKey(name: String, token: String?): Result<CreatedNodeKey> =
        withContext(Dispatchers.IO) {
            val api = nodeManager.currentApi()
                ?: return@withContext Result.failure(IllegalStateException("请先连接节点"))
            val effectiveName = name.trim().ifEmpty { "新 key" }
            val customToken = token?.trim()?.takeIf { it.isNotEmpty() }
            try {
                val created = withTimeout(15_000) { api.createKey(effectiveName, customToken) }
                Result.success(created)
            } catch (e: TimeoutCancellationException) {
                Result.failure(IllegalStateException("创建超时，请重试"))
            } catch (e: CancellationException) {
                throw e
            } catch (e: HarnessError) {
                Result.failure(IllegalStateException(describeNodeKeyError(e, "创建失败")))
            } catch (e: Throwable) {
                Result.failure(IllegalStateException(e.message ?: "创建失败"))
            }
        }

    suspend fun listNodeKeys(): Result<List<NodeKeyMeta>> =
        withContext(Dispatchers.IO) {
            val api = nodeManager.currentApi()
                ?: return@withContext Result.failure(IllegalStateException("请先连接节点"))
            try {
                Result.success(withTimeout(15_000) { api.listNodeKeys() })
            } catch (e: TimeoutCancellationException) {
                Result.failure(IllegalStateException("读取超时，请重试"))
            } catch (e: CancellationException) {
                throw e
            } catch (e: HarnessError) {
                Result.failure(IllegalStateException(describeNodeKeyError(e, "无法读取节点 Key")))
            } catch (e: Throwable) {
                Result.failure(IllegalStateException(e.message ?: "无法读取节点 Key"))
            }
        }

    suspend fun createManagedNodeKey(name: String, token: String? = null): Result<CreatedNodeKey> =
        withContext(Dispatchers.IO) {
            val api = nodeManager.currentApi()
                ?: return@withContext Result.failure(IllegalStateException("请先连接节点"))
            val effectiveName = name.trim()
            if (effectiveName.isEmpty()) {
                return@withContext Result.failure(IllegalStateException("请输入密钥名称"))
            }
            val customToken = token?.trim()?.takeIf { it.isNotEmpty() }
            try {
                Result.success(withTimeout(15_000) { api.createNodeManagedKey(effectiveName, customToken) })
            } catch (e: TimeoutCancellationException) {
                Result.failure(IllegalStateException("创建超时，请重试"))
            } catch (e: CancellationException) {
                throw e
            } catch (e: HarnessError) {
                Result.failure(IllegalStateException(describeNodeKeyError(e, "创建失败")))
            } catch (e: Throwable) {
                Result.failure(IllegalStateException(e.message ?: "创建失败"))
            }
        }

    suspend fun renameNodeKey(id: String, name: String): Result<Unit> =
        withContext(Dispatchers.IO) {
            val api = nodeManager.currentApi()
                ?: return@withContext Result.failure(IllegalStateException("请先连接节点"))
            val trimmed = name.trim()
            if (trimmed.isEmpty()) {
                return@withContext Result.failure(IllegalStateException("请输入新名称"))
            }
            try {
                withTimeout(15_000) { api.renameNodeKey(id, trimmed) }
                Result.success(Unit)
            } catch (e: TimeoutCancellationException) {
                Result.failure(IllegalStateException("重命名超时，请重试"))
            } catch (e: CancellationException) {
                throw e
            } catch (e: HarnessError) {
                Result.failure(IllegalStateException(describeNodeKeyError(e, "重命名失败")))
            } catch (e: Throwable) {
                Result.failure(IllegalStateException(e.message ?: "重命名失败"))
            }
        }

    suspend fun revokeNodeKey(id: String): Result<Unit> =
        withContext(Dispatchers.IO) {
            val api = nodeManager.currentApi()
                ?: return@withContext Result.failure(IllegalStateException("请先连接节点"))
            try {
                withTimeout(15_000) { api.revokeNodeKey(id) }
                Result.success(Unit)
            } catch (e: TimeoutCancellationException) {
                Result.failure(IllegalStateException("撤销超时，请重试"))
            } catch (e: CancellationException) {
                throw e
            } catch (e: HarnessError) {
                Result.failure(IllegalStateException(describeNodeKeyError(e, "撤销失败")))
            } catch (e: Throwable) {
                Result.failure(IllegalStateException(e.message ?: "撤销失败"))
            }
        }

    private fun describeNodeKeyError(e: HarnessError, fallback: String): String = when {
        e.code == "invalid_token" -> "API Key 格式无效，须为字母或数字"
        e.code == "token_conflict" -> "该 API Key 已存在"
        e.status == 401 -> "节点认证已失效，请重新连接"
        e.status == 403 -> "当前节点凭据无权管理 API Key"
        e.network -> e.message ?: "无法连接到节点"
        else -> e.message ?: fallback
    }

    private fun registerDeviceBestEffort(epoch: Long, api: ServerApi) {
        scope.launch {
            deviceNotifications.register(api, notificationPermission()) { isEpoch(epoch) }
        }
    }

    private fun notificationApi(): ServerApi? {
        val account = _account.value
        if (!account.hasSession || account.serverUrl != store.getAccountServerUrl()) return null
        val token = store.getAccountToken()?.takeIf { it.isNotBlank() } ?: return null
        return serverApi(token, account.serverUrl)
    }

    fun refreshDeviceRegistration() {
        val epoch = sessionEpoch.get()
        if (!notificationState.value.busy) notificationApi()?.let { registerDeviceBestEffort(epoch, it) }
    }

    fun setDeviceNotification(kind: String, enabled: Boolean) {
        val epoch = sessionEpoch.get()
        val api = notificationApi()
        scope.launch { deviceNotifications.setEnabled(kind, enabled, api) { isEpoch(epoch) } }
    }

    private fun fetchDevicesBestEffort(epoch: Long, api: ServerApi) {
        scope.launch {
            if (!isEpoch(epoch)) return@launch
            runCatching {
                val devices = api.listDevices()
                if (isEpoch(epoch)) _account.value = _account.value.copy(devices = devices)
            }
        }
    }

    // -------------------------------------------------- claimed-node connect

    private fun startClaimedConnect(
        epoch: Long,
        url: String,
        user: ServerUser,
        key: ClaimedKey,
        manualOrigin: String?,
        auto: Boolean,
    ) {
        val attempt = beginConnectionAttempt()
        if (!isEpoch(epoch)) return
        val initialLabel = if (auto) "正在连接 ${key.displayName}" else "扫描中"
        _connection.update { it.copy(connectingKey = key.id, connectingLabel = initialLabel) }
        val job = scope.launch {
            try {
                val outcome = if (!manualOrigin.isNullOrBlank()) {
                    connectClaimedAt(key, manualOrigin, "手填地址", attempt, epoch)
                } else {
                    connectClaimedAuto(key, attempt, epoch)
                }
                if (!isAttemptCurrent(attempt, epoch)) return@launch
                when (outcome) {
                    is ConnectOutcome.Success -> {
                        val accepted = nodeManager.current()
                        if (!isAttemptCurrent(attempt, epoch) || accepted == null) return@launch
                        if (_account.value.serverUrl != url || _account.value.user?.id != user.id) return@launch
                        rememberConnection(LastConnection("claimed", key.harnessId), attempt, epoch)
                        _account.value = _account.value.copy(
                            lastDeviceId = key.harnessId,
                            error = null,
                            targetHarnessId = null,
                            targetLabel = null,
                        )
                        _connection.value = ConnectionUiState(notice = outcome.notice ?: "已连接 ${key.displayName}")
                    }
                    is ConnectOutcome.Error -> {
                        val message = outcome.message
                        _connection.value = ConnectionUiState(error = message)
                        _account.value = _account.value.copy(
                            error = message,
                            targetHarnessId = key.harnessId,
                            targetLabel = key.displayName,
                        )
                    }
                    is ConnectOutcome.NeedKey -> {
                        val message = outcome.message ?: "需要节点 Key"
                        _connection.value = ConnectionUiState(error = message)
                        _account.value = _account.value.copy(
                            error = message,
                            targetHarnessId = key.harnessId,
                            targetLabel = key.displayName,
                        )
                    }
                    ConnectOutcome.Cancelled -> {
                        if (isAttemptCurrent(attempt, epoch)) _connection.value = ConnectionUiState()
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                if (isAttemptCurrent(attempt, epoch)) {
                    val message = e.message ?: "连接失败"
                    _connection.value = ConnectionUiState(error = message)
                    _account.value = _account.value.copy(
                        error = message,
                        targetHarnessId = key.harnessId,
                        targetLabel = key.displayName,
                    )
                }
            } finally {
                val self = coroutineContext[Job]
                if (self != null) connectJobs.remove(key.id, self)
            }
        }
        connectJobs[key.id] = job
    }

    /** Connect an account-claimed node: LAN first (if discovered), then native relay. */
    fun connectClaimedNode(key: ClaimedKey, manualOrigin: String? = null) {
        val user = _account.value.user ?: return
        selectionGeneration.incrementAndGet()
        val epoch = sessionEpoch.get()
        val url = _account.value.serverUrl.ifBlank { effectiveServerUrl() }
        refreshKeys()
        startClaimedConnect(epoch, url, user, key, manualOrigin, auto = false)
    }

    fun cancelConnect(harnessOrKeyId: String) {
        val job = connectJobs.remove(harnessOrKeyId)
        job?.cancel()
        if (job != null) synchronized(nodeManager) { attemptGate.invalidate() }
        if (_connection.value.connectingKey == harnessOrKeyId) {
            updateConnection { ConnectionUiState() }
        }
    }

    private suspend fun connectClaimedAuto(key: ClaimedKey, attempt: Long, epoch: Long): ConnectOutcome {
        // Account selection shares the same discovery session (LAN priority).
        val owner = "account-$attempt"
        lanDiscovery?.start(owner, foreground = false)
        try {
            updateConnection { it.copy(connectingLabel = "正在发现局域网节点…") }
            val deadline = System.nanoTime() + 2_600_000_000L
            var candidate: LanRow? = null
            while (lanDiscovery != null && System.nanoTime() < deadline) {
                if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
                val state = lanDiscovery.state.value
                val rows = state.rows
                val row = rows.firstOrNull { it.harnessId == key.harnessId && it.present && !it.conflict && !it.skipIdentityCheck && it.scheme == "https" }
                if (row != null) {
                    candidate = row
                    break
                }
                val hasConflict = rows.any { it.harnessId == key.harnessId && it.conflict }
                if (hasConflict) break
                if (state.permissionDenied && !state.emulatorNetwork) break
                if (state.started && !state.starting && !state.networkAvailable) break
                delay(150)
            }
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
            var lanFailure: ConnectOutcome.Error? = null
            if (candidate != null) {
                updateConnection { it.copy(connectingLabel = "正在通过局域网连接") }
                val localBinding = store.lanBinding(key.harnessId)
                val trusted = if (localBinding != null && localBinding.hasTrustedIdentityFor(candidate.host)) {
                    localBinding.certPem
                } else {
                    store.trustedCert(candidate.origin)
                }
                val outcome = connectClaimedAt(
                    key, candidate.origin, "局域网", attempt, epoch,
                    expectedHarnessId = key.harnessId, pinnedCertPem = trusted,
                )
                if (outcome !is ConnectOutcome.Error || !outcome.fallbackEligible) return outcome
                lanFailure = outcome
            }
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
            val liveKey = _account.value.keys.firstOrNull { it.id == key.id } ?: key
            if (liveKey.relayStatus != "ready" || liveKey.relayEndpoint.isNullOrBlank()) {
                if (lanFailure != null) return lanFailure
                val permissionDenied = lanDiscovery?.state?.value?.permissionDenied == true &&
                    lanDiscovery?.state?.value?.emulatorNetwork != true
                val reason = when {
                    permissionDenied -> "未授权局域网发现且该节点没有可用的远程访问端点；请授予附近设备权限、手填直连或选择其他连接方式"
                    liveKey.relayStatus == "disabled" || liveKey.relayStatus == "unsupported" -> "节点未开启远程访问，且未在局域网发现该节点"
                    liveKey.relayStatus == "connecting" -> "远程访问正在建立连接，请稍后重试"
                    liveKey.relayStatus == "offline" || liveKey.relayStatus == "revoked" -> "远程访问离线，且未在局域网发现该节点"
                    else -> "无可用地址：未在局域网发现该节点，且没有可用的远程访问端点。可手填直连或选择其他连接方式"
                }
                return ConnectOutcome.Error(reason)
            }
            val origin = trustedRelayOrigin(liveKey.relayEndpoint)
                ?: return lanFailure ?: ConnectOutcome.Error("远程访问端点不在受信任的节点域名范围内")
            updateConnection { it.copy(connectingLabel = "正在通过中继连接") }
            return connectClaimedAt(
                liveKey, origin, "中继", attempt, epoch,
                expectedHarnessId = liveKey.harnessId, pinnedCertPem = null, trustedRelay = true,
            )
        } finally {
            lanDiscovery?.stop(owner)
        }
    }

    private suspend fun connectClaimedAt(
        key: ClaimedKey,
        rawOrigin: String,
        label: String,
        attempt: Long,
        epoch: Long,
        expectedHarnessId: String? = key.harnessId,
        pinnedCertPem: String? = null,
        trustedRelay: Boolean = false,
    ): ConnectOutcome {
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        NodeDiag.logConnect(attempt, epoch, null, if (trustedRelay) "relay" else "account", key.harnessId, "begin", "claimed")
        val origin = try {
            val normalized = HarnessApi.normalizeOrigin(rawOrigin, allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(rawOrigin)).toString()
            if (trustedRelay) {
                trustedRelayOrigin(normalized) ?: return ConnectOutcome.Error("远程访问端点不在受信任的节点域名范围内")
            }
            normalized.trimEnd('/')
        } catch (e: HarnessError) {
            return ConnectOutcome.Error(e.message ?: "节点地址无效")
        }
        val isHttps = origin.startsWith("https://")
        var tls = HarnessApi.verifyTls(origin, pinnedCertPem, allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(origin))
        val failure = tls.exceptionOrNull() as? HarnessError
        // Account LAN connect falls back to relay instead of blocking on a trust prompt.
        if (!trustedRelay && label != "局域网" && failure?.certificate == true && !failure.certificatePem.isNullOrBlank()) {
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
            val prompt = CertificatePrompt(origin, failure.certificatePem)
            _certificatePrompt.value = prompt
            val confirmed = try { prompt.decision.await() } finally { _certificatePrompt.compareAndSet(prompt, null) }
            if (!confirmed || !isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
            tls = HarnessApi.verifyTls(origin, prompt.pem)
            if (tls.isSuccess && isAttemptCurrent(attempt, epoch)) trustCertificate(origin, prompt.pem)
        }
        val verifiedCert = tls.getOrNull()
        tls.exceptionOrNull()?.let { error ->
            val he = error as? HarnessError
            return ConnectOutcome.Error(
                he?.message ?: "TLS 验证失败",
                unreachable = he?.isUnreachable() == true,
                fallbackEligible = he?.isFallbackEligible() == true,
            )
        }
        if (label == "局域网" && lanDiscovery?.state?.value?.rows?.any { it.harnessId == key.harnessId && it.conflict } == true) {
            return ConnectOutcome.Error("同一节点 ID 出现在不同主机，已停止连接")
        }
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        if (isHttps && verifiedCert.isNullOrBlank()) {
            return ConnectOutcome.Error("TLS 验证未取得对端证书，已取消连接")
        }
        val certToPin = if (isHttps) verifiedCert else null
        val relayAccess = if (trustedRelay) RelayAccess(serverApi(), key.harnessId, key.id) else null
        val meta = try {
            HarnessApi.probeNodeMeta(
                origin, key.token, expectedHarnessId, certToPin,
                allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(origin),
                relayAccess = relayAccess,
            )
        } catch (e: HarnessError) {
            relayAccess?.disconnect()
            return ConnectOutcome.Error(
                e.message ?: "连接失败",
                status = e.status,
                unreachable = e.isUnreachable(),
                fallbackEligible = e.isFallbackEligible(),
            )
        } catch (e: Throwable) {
            relayAccess?.disconnect()
            throw e
        }
        val sessionSource = if (trustedRelay) "relay" else if (label == "手填地址") "account-manual" else "account-lan"
        val session = nodeManager.switchToIfCurrent(
            harnessId = key.harnessId,
            label = key.displayName,
            origin = origin,
            token = key.token,
            source = sessionSource,
            meta = meta,
            trustedCertPem = certToPin,
            tier = label,
            relayAccess = relayAccess,
            guard = { isAttemptCurrent(attempt, epoch) },
        )
        if (session == null) {
            relayAccess?.disconnect()
            return ConnectOutcome.Cancelled
        }
        return ConnectOutcome.Success()
    }

    fun trustedRelayOrigin(raw: String): String? = Companion.trustedRelayOrigin(raw)

    companion object {
        private val RELAY_LABEL = Regex("^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$")
        private val LOCAL_SESSION_SOURCES = setOf("lan", "manual", "account-lan", "account-manual")

        /** Accept only `https://<RELAY_NODE_HOST>/n/<label>` on default 443. */
        fun trustedRelayOrigin(raw: String): String? {
            val trimmed = raw.trim()
            val rawNoQuery = trimmed.substringBefore('?').substringBefore('#')
            if (rawNoQuery.contains("/../") || rawNoQuery.endsWith("/..") ||
                rawNoQuery.contains("/./") || rawNoQuery.endsWith("/.") ||
                rawNoQuery.contains("%2e", ignoreCase = true)
            ) {
                return null
            }
            val parsed = trimmed.toHttpUrlOrNull() ?: return null
            if (parsed.scheme != "https") return null
            if (parsed.username.isNotEmpty() || parsed.password.isNotEmpty()) return null
            if (parsed.query != null || parsed.fragment != null) return null
            if (parsed.port != 443) return null
            val host = parsed.host.lowercase()
            if (host != BuildConfig.RELAY_NODE_HOST.lowercase()) return null
            var path = parsed.encodedPath
            if (path.endsWith("/")) path = path.trimEnd('/')
            if (!path.startsWith("/n/")) return null
            val label = path.substring("/n/".length)
            if (!RELAY_LABEL.matches(label)) return null
            return "https://$host/n/$label"
        }
    }

    private fun isLoopback(raw: String): Boolean = isLoopbackOrigin(raw)

    /** Existing same-origin Server session token for explicit local node binding. */
    suspend fun accountSessionForNodeBind(): Pair<String, String>? = withContext(Dispatchers.IO) {
        if (!_account.value.hasSession) return@withContext null
        val token = store.getAccountToken()?.takeIf { it.isNotBlank() } ?: return@withContext null
        val url = _account.value.serverUrl.ifBlank { effectiveServerUrl() }
        if (url.isBlank()) return@withContext null
        url to token
    }

    // -------------------------------------------------------- embedded phone node

    /**
     * Wait until the embedded node is RUNNING (the UI starts
     * [com.xgrass.chat.node.NodeHostService] first), then [connectEmbedded].
     */
    suspend fun waitAndConnectEmbedded(timeoutMs: Long = 45_000L): ConnectOutcome {
        val host = nodeHost ?: return ConnectOutcome.Error("本机节点不可用")
        if (host.state.value.phase == NodePhase.RUNNING) return connectEmbedded()
        if (host.state.value.phase == NodePhase.STOPPING) {
            updateConnection { it.copy(connectingKey = null, connectingLabel = null, error = "本机节点正在停止") }
            return ConnectOutcome.Error("本机节点正在停止")
        }
        updateConnection {
            it.copy(connectingKey = "embedded:local", connectingLabel = "正在启动本机节点…", error = null, notice = null)
        }
        val readyState = try {
            withTimeout(timeoutMs) {
                var leftIdle = host.state.value.phase == NodePhase.STARTING ||
                    host.state.value.phase == NodePhase.RUNNING
                host.state.first { state ->
                    when (state.phase) {
                        NodePhase.RUNNING, NodePhase.FAILED -> true
                        NodePhase.STARTING, NodePhase.STOPPING -> {
                            leftIdle = true
                            false
                        }
                        NodePhase.STOPPED -> leftIdle
                    }
                }
            }
        } catch (_: TimeoutCancellationException) {
            updateConnection { it.copy(connectingKey = null, connectingLabel = null, error = "本机节点启动超时") }
            return ConnectOutcome.Error("本机节点启动超时")
        } catch (e: CancellationException) {
            updateConnection { it.copy(connectingKey = null, connectingLabel = null) }
            throw e
        }
        return when (readyState.phase) {
            NodePhase.RUNNING -> connectEmbedded()
            NodePhase.FAILED -> {
                val message = readyState.error ?: "本机节点启动失败"
                updateConnection { it.copy(connectingKey = null, connectingLabel = null, error = message) }
                ConnectOutcome.Error(message)
            }
            NodePhase.STOPPED, NodePhase.STOPPING, NodePhase.STARTING -> {
                updateConnection { it.copy(connectingKey = null, connectingLabel = null, error = "本机节点在启动完成前被停止") }
                ConnectOutcome.Error("本机节点在启动完成前被停止")
            }
        }
    }

    /**
     * Connect to the embedded Rust node using only the trusted JNI Ready
     * (origin + business token + pinned local TLS certificate). Does not touch
     * LAN bindings, emulator probes, account restore or manual node records.
     */
    suspend fun connectEmbedded(): ConnectOutcome = withContext(Dispatchers.IO) {
        val host = nodeHost ?: return@withContext ConnectOutcome.Error("本机节点不可用")
        val ready = host.currentReady() ?: return@withContext ConnectOutcome.Error("本机节点尚未启动")
        if (host.state.value.phase != NodePhase.RUNNING || host.currentHostEpoch() != ready.hostEpoch) {
            return@withContext ConnectOutcome.Error("本机节点尚未运行完成")
        }
        val epoch = sessionEpoch.get()
        selectionGeneration.incrementAndGet()
        val attempt = beginConnectionAttempt()
        updateConnection {
            it.copy(connectingKey = "embedded:${ready.harnessId}", connectingLabel = "正在连接本机节点…", error = null, notice = null)
        }
        try {
            val meta = try {
                HarnessApi.probeNodeMeta(
                    origin = ready.origin,
                    token = ready.businessToken,
                    expectedHarnessId = ready.harnessId,
                    pinnedCertPem = ready.trustedCertPem,
                    allowLoopbackHttp = false,
                )
            } catch (e: HarnessError) {
                updateConnection { it.copy(error = e.message ?: "本机节点验证失败") }
                return@withContext ConnectOutcome.Error(e.message ?: "本机节点验证失败", status = e.status)
            }
            if (meta.protocolVersion != 1 || meta.harnessId != ready.harnessId) {
                updateConnection { it.copy(error = "本机节点身份或协议不匹配") }
                return@withContext ConnectOutcome.Error("本机节点身份或协议不匹配")
            }
            if (!isAttemptCurrent(attempt, epoch) || host.currentHostEpoch() != ready.hostEpoch) {
                updateConnection { it.copy(connectingKey = null, connectingLabel = null) }
                return@withContext ConnectOutcome.Cancelled
            }
            val session = nodeManager.switchToIfCurrent(
                harnessId = ready.harnessId,
                label = "本机节点",
                origin = ready.origin,
                token = ready.businessToken,
                source = "embedded",
                meta = meta,
                trustedCertPem = ready.trustedCertPem,
                guard = {
                    isAttemptCurrent(attempt, epoch) && host.currentHostEpoch() == ready.hostEpoch
                },
            )
            if (session == null) {
                updateConnection { it.copy(connectingKey = null, connectingLabel = null) }
                return@withContext ConnectOutcome.Cancelled
            }
            rememberConnection(LastConnection("embedded", session.harnessId), attempt, epoch)
            updateConnection {
                it.copy(connectingKey = null, connectingLabel = null, error = null, notice = "已连接本机节点")
            }
            ConnectOutcome.Success("已连接本机节点")
        } finally {
            updateConnection { it.copy(connectingKey = null, connectingLabel = null) }
        }
    }

    // -------------------------------------------------------- manual direct

    suspend fun connectManual(
        name: String,
        originRaw: String,
        token: String,
        existingId: String? = null,
        persist: Boolean = true,
    ): ConnectOutcome = withContext(Dispatchers.IO) {
        val epoch = sessionEpoch.get()
        selectionGeneration.incrementAndGet()
        val attempt = beginConnectionAttempt()
        val editing = existingId?.let { id -> store.listLanBindings().firstOrNull { binding ->
            binding.allRoutes().any { it.manual && it.key() == id }
        } }
        if (existingId != null && editing == null && store.manualNodes().none { it.id == existingId }) {
            return@withContext ConnectOutcome.Error("手填节点已删除，请重新添加")
        }
        connectManualInternal(name, originRaw, token, existingId, persist, attempt, epoch, expectedBinding = editing)
    }

    private suspend fun connectManualInternal(
        name: String,
        originRaw: String,
        token: String,
        existingId: String?,
        persist: Boolean,
        attempt: Long,
        epoch: Long,
        expectedBinding: LanBinding? = null,
        saved: Boolean = false,
    ): ConnectOutcome {
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        NodeDiag.logConnect(attempt, epoch, null, "manual", expectedBinding?.harnessId, "begin", if (persist) "persist" else "once")
        val tokenTrim = token.trim()
        val origin = try {
            HarnessApi.normalizeOrigin(originRaw, allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(originRaw))
                .toString().trimEnd('/')
        } catch (e: HarnessError) {
            return ConnectOutcome.Error(e.message ?: "节点地址无效")
        }
        val parsed = origin.toHttpUrlOrNull() ?: return ConnectOutcome.Error("节点地址无效")
        val host = parsed.host
        val port = parsed.port
        val scheme = parsed.scheme
        val isHttps = scheme == "https"
        val legacyManual = existingId?.let { id -> store.manualNodes().firstOrNull { it.id == id } }
        if (parsed.username.isNotEmpty() || parsed.password.isNotEmpty() || parsed.query != null || parsed.fragment != null) {
            return ConnectOutcome.Error("节点地址不能包含账号、密码、查询参数或片段")
        }
        val originKey = routeKeyForOrigin(origin)
        val manualPath = parsed.encodedPath.trimEnd('/')
        val routeOwner = store.listLanBindings().firstOrNull { binding ->
            binding.allRoutes().any { it.key() == originKey }
        }
        val expected = expectedBinding ?: routeOwner
        if (expectedBinding != null && store.lanBinding(expectedBinding.harnessId) != expectedBinding) {
            return ConnectOutcome.Error("设备绑定已变化，请重试")
        }
        if (saved && expectedBinding != null && (!isHttps || !expectedBinding.canReuseKeyOn(host, expectedBinding.certPem) ||
                expectedBinding.allRoutes().none { it.manual && it.key() == originKey && it.manualPath == manualPath })) {
            return ConnectOutcome.Error("请编辑手填节点，重新确认地址并输入 API Key")
        }
        val pinned = when {
            !saved && explicitTrust[origin] != null && explicitTrust[origin] == store.trustedCert(origin) -> explicitTrust[origin]
            expected != null && expected.hasTrustedIdentityFor(host) -> expected.certPem
            else -> store.trustedCert(origin)
        }
        val allowHttp = BuildConfig.DEBUG && isLoopback(origin)
        val tls = HarnessApi.verifyTls(origin, pinned, allowLoopbackHttp = allowHttp, phase = RequestPhase.TLS)
        val verifiedCert = tls.getOrNull()
        tls.exceptionOrNull()?.let { failure ->
            val he = failure as? HarnessError
            return ConnectOutcome.Error(
                if (saved && he?.certificate == true) "节点证书已变化，请编辑手填节点并重新输入 API Key" else he?.message ?: "TLS 验证失败",
                certificatePem = if (saved) null else he?.certificatePem,
                unreachable = he?.isUnreachable() == true,
            )
        }
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        if (isHttps && verifiedCert.isNullOrBlank()) {
            return ConnectOutcome.Error("TLS 验证未取得对端证书，已取消连接")
        }
        val certToPin = if (isHttps) verifiedCert else null
        if (saved && expectedBinding != null && !expectedBinding.canReuseKeyOn(host, certToPin)) {
            return ConnectOutcome.Error("节点证书已变化，请编辑手填节点并重新输入 API Key")
        }
        val meta = try {
            HarnessApi.probeNodeMeta(
                origin, tokenTrim, expected?.harnessId ?: legacyManual?.harnessId, certToPin,
                allowLoopbackHttp = allowHttp,
            )
        } catch (e: HarnessError) {
            if (e.isNodeAuthRejected && saved && expectedBinding != null && isAttemptCurrent(attempt, epoch)) {
                store.markLanBindingInvalid(expectedBinding.harnessId, tokenTrim, expectedBinding.credentialVersion)
                refreshBindings()
            }
            return manualConnectErrorOutcome(e)
        }
        currentCoroutineContext().ensureActive()
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        val existing = store.lanBinding(meta.harnessId)
        if (expectedBinding != null && existing != expectedBinding) return ConnectOutcome.Cancelled
        val editing = expectedBinding != null && !saved
        if (existing != null && existing.isUsableCredential && (!editing || existing.allRoutes().any { it.lan }) &&
            !existing.token.isNullOrBlank() && existing.token != tokenTrim
        ) {
            // Different key for the same harness id: keep the original binding until the
            // user explicitly chooses "更换 Key" via the device list.
            return ConnectOutcome.Error("该设备已保存其他 API Key，请在设备列表使用「更换 Key」明确替换")
        }
        val label = name.trim().ifEmpty { origin.removePrefix("https://").removePrefix("http://") }
        val displayName = if (editing) label else existing?.name?.takeIf { it.isNotBlank() } ?: label
        val merged = if (existing != null) {
            val updated = existing.withVerifiedRoute(
                scheme = scheme, host = host, port = port,
                verifiedCertPem = certToPin.orEmpty(), displayName = displayName,
                newToken = tokenTrim, asManualRoute = true, manualPath = manualPath,
                bumpCredentialVersion = editing,
            ).copy(name = displayName)
            if (editing && existingId != null && existingId != originKey) {
                updated.withoutAssociation(existingId) ?: return ConnectOutcome.Cancelled
            } else updated
        } else {
            LanBinding(
                harnessId = meta.harnessId,
                name = displayName,
                host = host,
                port = port,
                certPem = certToPin,
                token = tokenTrim,
                needsReentry = false,
                scheme = scheme,
                credentialVersion = 1,
                certHost = host,
                routes = listOf(NodeRoute(scheme, host, port, manual = true, manualPath = manualPath)),
            ).normalized()
        }
        val shouldPersist = persist || legacyManual != null
        val expectedToken = existing?.token
        val expectedVersion = existing?.credentialVersion
        val session = nodeManager.switchToIfCurrent(
            harnessId = meta.harnessId,
            label = displayName,
            origin = origin,
            token = tokenTrim,
            source = "manual",
            meta = meta,
            trustedCertPem = certToPin,
            tier = originKey,
            bindingHarnessId = meta.harnessId,
            credentialVersion = merged.credentialVersion,
            guard = {
                isAttemptCurrent(attempt, epoch) &&
                    bindingPreconditionHolds(meta.harnessId, existing, expectedToken, expectedVersion)
            },
        )
        if (session == null) return ConnectOutcome.Cancelled
        var notice: String? = null
        if (shouldPersist && isAttemptCurrent(attempt, epoch)) {
            val saved = runCatching {
                store.saveLanBindingIfCurrent(
                    binding = merged,
                    expectedToken = expectedToken,
                    expectedVersion = expectedVersion,
                    mustExist = existing != null,
                )
            }.getOrDefault(false)
            refreshBindings()
            if (!saved) {
                val now = store.lanBinding(meta.harnessId)
                if (existing != null && now == null) {
                    // Forgotten while verification was in flight: never resurrect.
                    if (nodeManager.isCurrent(session.generation)) {
                        nodeManager.disconnect()
                        previewRepository.onSessionReset()
                    }
                    return ConnectOutcome.Error("设备已被忘记")
                }
                if (existing != null && now != null &&
                    (now.token != existing.token || now.credentialVersion != existing.credentialVersion)
                ) {
                    if (nodeManager.isCurrent(session.generation)) {
                        nodeManager.disconnect()
                        previewRepository.onSessionReset()
                    }
                    return ConnectOutcome.Error("保存期间设备绑定已变化，请重试")
                }
                notice = "本次已连接，未能记住"
            } else {
                rememberConnection(LastConnection("manual", meta.harnessId, originKey), attempt, epoch)
                if (legacyManual != null) runCatching {
                    store.saveManualNodes(store.manualNodes().filterNot { it.id == legacyManual.id })
                }
            }
            refreshManualNodes()
        } else if (!shouldPersist) {
            refreshBindings()
        }
        return ConnectOutcome.Success(notice)
    }

    private fun manualConnectErrorOutcome(e: HarnessError): ConnectOutcome = when {
        e.isNodeAuthRejected -> ConnectOutcome.Error(
            "节点拒绝了当前 API Key（401），请检查后重试；已保留已保存的设备记录",
            status = 401,
        )
        e.isNodeForbidden -> ConnectOutcome.Error("权限不足（403），当前 API Key 无权访问节点", status = 403)
        e.status == 503 || e.code == "auth_unavailable" ->
            ConnectOutcome.Error("节点认证服务暂不可用（${e.status ?: 503}），请稍后重试", status = e.status)
        e.code == "identity_mismatch" -> ConnectOutcome.Error(e.message ?: "节点身份不匹配")
        else -> ConnectOutcome.Error(e.message ?: "连接失败", status = e.status, unreachable = e.isUnreachable())
    }

    private fun bindingPreconditionHolds(
        harnessId: String,
        snapshot: LanBinding?,
        expectedToken: String?,
        expectedVersion: Long?,
    ): Boolean {
        if (snapshot == null) return true
        val current = store.lanBinding(harnessId) ?: return false
        if (expectedVersion != null && current.credentialVersion != expectedVersion) return false
        if (expectedToken != null && current.token != expectedToken) return false
        return true
    }

    fun connectSavedManual(node: ManualNode) {
        val epoch = sessionEpoch.get()
        selectionGeneration.incrementAndGet()
        val attempt = beginConnectionAttempt()
        _connection.value = ConnectionUiState(connectingKey = node.id, connectingLabel = "连接中")
        val job = scope.launch {
            try {
                val binding = node.harnessId?.let { store.lanBinding(it) }
                val outcome = when {
                    binding != null && !binding.isUsableCredential -> ConnectOutcome.Error("请编辑该节点并重新输入 API Key")
                    binding == null && store.manualNodes().none { it == node } -> ConnectOutcome.Error("手填节点已删除")
                    else -> connectManualInternal(
                        node.name, node.origin, binding?.token ?: node.token, existingId = node.id,
                        persist = true, attempt = attempt, epoch = epoch, expectedBinding = binding, saved = true,
                    )
                }
                if (!isAttemptCurrent(attempt, epoch)) return@launch
                when (outcome) {
                    is ConnectOutcome.Success -> updateConnection { ConnectionUiState(notice = "已连接 ${node.name}") }
                    is ConnectOutcome.Error -> updateConnection {
                        ConnectionUiState(error = outcome.message)
                    }
                    is ConnectOutcome.NeedKey -> updateConnection { ConnectionUiState(error = outcome.message ?: "需要节点 Key") }
                    ConnectOutcome.Cancelled -> updateConnection { ConnectionUiState() }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (isAttemptCurrent(attempt, epoch)) _connection.value = ConnectionUiState(error = e.message ?: "连接失败")
            } finally {
                val self = coroutineContext[Job]
                if (self != null) connectJobs.remove(node.id, self)
            }
        }
        connectJobs[node.id] = job
    }

    suspend fun forgetManualNode(node: ManualNode): Boolean = withContext(Dispatchers.IO) {
        val binding = node.harnessId?.let { store.lanBinding(it) }
        if (binding != null) return@withContext forgetAssociation(binding, node.id)
        cancelPendingSelection()
        val next = store.manualNodes().filterNot { it.id == node.id }
        val saved = store.saveManualNodes(next)
        if (saved && nodeManager.current()?.let { it.source == "manual" && it.tier == node.id } == true) {
            nodeManager.disconnect()
            previewRepository.onSessionReset()
        }
        refreshManualNodes()
        saved
    }

    internal fun forgetLanAssociation(binding: LanBinding) = forgetAssociation(binding, null)

    private fun forgetAssociation(binding: LanBinding, manualId: String?): Boolean {
        cancelPendingSelection()
        if (store.lanBinding(binding.harnessId) != binding) return false
        val next = binding.withoutAssociation(manualId)
        val saved = if (next == null) store.forgetLanBinding(binding.harnessId)
            else store.saveLanBindingIfCurrent(next, binding.token, binding.credentialVersion, mustExist = true)
        if (!saved) return false
        val source = if (manualId == null) "lan" else "manual"
        val last = store.lastConnection()
        if (last?.source == source && last.harnessId == binding.harnessId && last.manualId == manualId) {
            store.setLastConnection(null)
        }
        val current = nodeManager.current()
        if (current?.source == source && current.harnessId == binding.harnessId &&
            (manualId == null || routeKeyForOrigin(current.origin) == manualId)) {
            nodeManager.disconnect()
            previewRepository.onSessionReset()
        }
        if (manualId == null && _lanReauth.value?.harnessId == binding.harnessId) clearLanReauth()
        refreshBindings()
        refreshManualNodes()
        return true
    }

    // -------------------------------------------------------------- LAN group

    fun startLanScan(owner: String, foreground: Boolean) {
        if (foreground) lanDiscovery?.setForeground(owner, true) else lanDiscovery?.start(owner)
    }

    fun stopLanScan(owner: String, foreground: Boolean) {
        if (foreground) lanDiscovery?.setForeground(owner, false) else lanDiscovery?.stop(owner)
    }

    fun refreshLanScan() = lanDiscovery?.requestRefresh()

    /**
     * Row click: remembered trusted devices verify and connect without input;
     * otherwise returns NeedKey for the key dialog. Never auto-sends a key to a
     * changed host/port/trust target.
     */
    suspend fun connectLanRow(row: LanRow): ConnectOutcome = withContext(Dispatchers.IO) {
        val epoch = sessionEpoch.get()
        selectionGeneration.incrementAndGet()
        val attempt = beginConnectionAttempt()
        NodeDiag.logConnect(attempt, epoch, null, "lan", row.harnessId, "begin", "row")
        if (row.conflict) return@withContext ConnectOutcome.Error("检测到同一节点 ID 出现在不同主机，已拒绝连接")
        val binding = store.lanBinding(row.harnessId)
        if (binding == null) {
            return@withContext ConnectOutcome.NeedKey(
                if (row.conflict) "节点身份异常" else null,
            )
        }
        if (!binding.isUsableCredential) {
            return@withContext ConnectOutcome.NeedKey("API Key 需要重新输入")
        }
        if (!binding.hasTrustedIdentityFor(row.host)) {
            return@withContext ConnectOutcome.NeedKey("主机或信任关系已变化，请重新确认并输入 API Key")
        }
        // Same host + pinned certificate may reuse the key across port changes;
        // new port becomes the verified route only after TLS + key + harness_id pass.
        val target = LanConnectTarget(
            row.harnessId, binding.name.ifBlank { row.name }, row.host, row.port,
            scheme = row.scheme, skipIdentityCheck = row.skipIdentityCheck,
        )
        performLanConnect(
            target, binding.token.orEmpty(), remember = true, saveBinding = true,
            existingBinding = binding, attempt = attempt, epoch = epoch, autoReuseSavedKey = true,
        )
    }

    suspend fun connectLanWithKey(
        target: LanConnectTarget,
        apiKey: String,
        remember: Boolean,
    ): ConnectOutcome = withContext(Dispatchers.IO) {
        val epoch = sessionEpoch.get()
        selectionGeneration.incrementAndGet()
        val attempt = beginConnectionAttempt()
        val key = apiKey.trim()
        NodeDiag.logConnect(attempt, epoch, null, "lan", target.harnessId, "begin", if (target.isChange) "change_key" else "key")
        // Empty key probes open LAN; 401 then asks the user for a key.
        val existing = store.lanBinding(target.harnessId)
        performLanConnect(
            target, key, remember, saveBinding = remember, existingBinding = existing,
            attempt = attempt, epoch = epoch, autoReuseSavedKey = false,
        )
    }

    private suspend fun performLanConnect(
        target: LanConnectTarget,
        key: String,
        remember: Boolean,
        saveBinding: Boolean,
        existingBinding: LanBinding?,
        attempt: Long,
        epoch: Long,
        autoReuseSavedKey: Boolean,
    ): ConnectOutcome {
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        try {
            updateConnection { it.copy(connectingKey = target.harnessId, connectingLabel = "验证中", error = null, notice = null) }
            val allowHttp = BuildConfig.DEBUG && isLoopback(target.origin)
            val origin = try {
                HarnessApi.normalizeOrigin(target.origin, allowLoopbackHttp = allowHttp).toString().trimEnd('/')
            } catch (e: HarnessError) {
                return ConnectOutcome.Error(e.message ?: "节点地址无效")
            }
            val parsed = origin.toHttpUrlOrNull() ?: return ConnectOutcome.Error("节点地址无效")
            val host = parsed.host
            val port = parsed.port
            val scheme = parsed.scheme
            val isHttps = scheme == "https"
            if (target.harnessId.isBlank() || (target.skipIdentityCheck &&
                    !(BuildConfig.DEBUG && allowHttp && target.harnessId == EMULATOR_HOST_HARNESS_ID && !autoReuseSavedKey))) {
                return ConnectOutcome.Error("节点身份无效")
            }
            fun conflict() = lanDiscovery?.state?.value?.rows?.any { it.harnessId == target.harnessId && it.conflict } == true
            if (conflict()) return ConnectOutcome.Error("节点身份冲突，已停止连接")
            val bindingAtStart = existingBinding
            val sameTrustedHost = bindingAtStart != null && bindingAtStart.hasTrustedIdentityFor(host)
            val confirmedCache = store.trustedCert(origin)
            val pinned: String? = when {
                bindingAtStart == null -> confirmedCache
                autoReuseSavedKey -> {
                    // Automatic reuse only on the bound host with the binding's own
                    // certificate; another origin's cached cert can never override it.
                    if (!sameTrustedHost || !bindingAtStart.host.equals(host, true) || bindingAtStart.scheme != scheme) {
                        return ConnectOutcome.NeedKey("主机或信任关系已变化，请先确认信任并重新输入 API Key")
                    }
                    bindingAtStart.certPem
                }
                sameTrustedHost -> {
                    // Binding cert stays authoritative for all ports; a cached/confirmed
                    // certificate on another origin never overrides it. Certificate
                    // rotation is allowed only after the user explicitly confirmed the
                    // new cert in this process.
                    val explicitlyConfirmedNow = explicitTrust[origin] == confirmedCache && !confirmedCache.isNullOrBlank()
                    if (explicitlyConfirmedNow && confirmedCache != bindingAtStart.certPem) {
                        confirmedCache
                    } else {
                        bindingAtStart.certPem
                    }
                }
                else -> {
                    // Host changed or no pinned certificate: require explicit trust
                    // confirmation before sending the key anywhere new. Existing cache
                    // entries alone never justify reusing a saved key at a new address.
                    val explicitlyConfirmedNow = explicitTrust[origin] == confirmedCache && !confirmedCache.isNullOrBlank()
                    if (!explicitlyConfirmedNow) {
                        val probe = HarnessApi.verifyTls(origin, null, allowLoopbackHttp = allowHttp, phase = RequestPhase.TLS)
                        val he = probe.exceptionOrNull() as? HarnessError
                        val pem = he?.certificatePem ?: probe.getOrNull()
                        return ConnectOutcome.Error(
                            "主机或信任关系已变化，请确认信任后重新输入 API Key",
                            certificatePem = pem,
                        )
                    }
                    confirmedCache
                }
            }
            val tls = HarnessApi.verifyTls(origin, pinned, allowLoopbackHttp = allowHttp, phase = RequestPhase.TLS)
            val verifiedCert = tls.getOrNull()
            tls.exceptionOrNull()?.let { failure ->
                val he = failure as? HarnessError
                return ConnectOutcome.Error(
                    if (he?.certificate == true) "节点 TLS 证书不受信任：${he.message}" else (he?.message ?: "TLS 验证失败"),
                    certificatePem = he?.certificatePem,
                    unreachable = he?.isUnreachable() == true,
                )
            }
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
            if (conflict()) return ConnectOutcome.Error("节点身份冲突，已停止连接")
            if (autoReuseSavedKey && isHttps && bindingAtStart?.canReuseKeyOn(host, verifiedCert) != true) {
                return ConnectOutcome.NeedKey("节点证书已变化，请重新确认并输入 API Key", verifiedCert)
            }
            if (isHttps && verifiedCert.isNullOrBlank()) {
                return ConnectOutcome.Error("TLS 验证未取得对端证书，已取消连接")
            }
            val certToPin = if (isHttps) verifiedCert else null
            val expectedId = if (target.skipIdentityCheck) null else target.harnessId
            val meta = try {
                HarnessApi.probeNodeMeta(
                    origin, key, expectedId, certToPin, allowLoopbackHttp = allowHttp,
                )
            } catch (e: HarnessError) {
                if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
                if (e.isNodeAuthRejected) {
                    val savedToken = bindingAtStart?.token.orEmpty()
                    if (autoReuseSavedKey && bindingAtStart != null && savedToken == key) {
                        // Saved credential explicitly rejected: stop auto-retries via
                        // needsReentry while keeping encrypted record, device and routes.
                        val marked = store.markLanBindingInvalid(
                            bindingAtStart.harnessId,
                            expectedToken = bindingAtStart.token,
                            expectedVersion = bindingAtStart.credentialVersion,
                        )
                        refreshBindings()
                        if (marked) {
                            _lanReauth.value = LanReauthRequest(
                                harnessId = bindingAtStart.harnessId,
                                name = bindingAtStart.name.ifBlank { target.name },
                                host = host, port = port,
                                message = if (key.isEmpty()) {
                                    "该节点已启用密钥，请输入 API Key"
                                } else {
                                    "节点拒绝了当前 API Key（401），请重新输入；已保留设备与路由"
                                },
                                isChange = false,
                                hasSavedBinding = store.lanBinding(bindingAtStart.harnessId) != null,
                                certificatePem = certToPin,
                                scheme = scheme,
                            )
                        }
                        return ConnectOutcome.NeedKey(
                            if (key.isEmpty()) "该节点已启用密钥，请输入 API Key"
                            else "节点拒绝了当前 API Key（401），请重新输入",
                        )
                    }
                    if (key.isEmpty()) {
                        return ConnectOutcome.NeedKey("该节点已启用密钥，请输入 API Key")
                    }
                    // First input, temporary connection or key change: reject only this
                    // input; the saved binding stays untouched.
                    return ConnectOutcome.NeedKey(
                        if (target.isChange) "新的 API Key 被节点拒绝（401），已保留原有绑定，请重新输入"
                        else "节点拒绝了该 API Key（401），请检查后重新输入",
                    )
                }
                if (e.isNodeForbidden) {
                    return ConnectOutcome.Error("权限不足（403），当前 API Key 无权访问该节点；已保留已保存的 Key", status = 403)
                }
                if (e.status == 503 || e.code == "auth_unavailable") {
                    return ConnectOutcome.Error(
                        "节点认证服务暂不可用（${e.status ?: 503}），已保留保存的 Key，请稍后重试",
                        status = e.status,
                    )
                }
                if (e.code == "identity_mismatch") {
                    return ConnectOutcome.Error(e.message ?: "节点身份不匹配；已保留已保存的 Key")
                }
                return ConnectOutcome.Error(
                    e.message ?: "验证失败", certificatePem = e.certificatePem, status = e.status, unreachable = e.isUnreachable(),
                )
            }
            currentCoroutineContext().ensureActive()
            val boundId = if (target.skipIdentityCheck) meta.harnessId else target.harnessId
            val snapshot = store.lanBinding(boundId)
            if (bindingAtStart != null && bindingAtStart.harnessId == boundId && bindingAtStart != snapshot) {
                return ConnectOutcome.Error(if (snapshot == null) "设备已被忘记" else "设备绑定已变化，请重试")
            }
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
            if (conflict()) return ConnectOutcome.Error("节点身份冲突，已停止连接")
            if (snapshot != null && !target.isChange && snapshot.isUsableCredential &&
                !snapshot.token.isNullOrBlank() && snapshot.token != key
            ) {
                // Never overwrite a different saved key without explicit "更换 Key".
                return ConnectOutcome.Error("该设备已保存其他 API Key，请在设备列表使用「更换 Key」明确替换")
            }
            val displayName = snapshot?.name?.takeIf { it.isNotBlank() } ?: target.name
            val shouldPersist = saveBinding && remember && isAttemptCurrent(attempt, epoch)
            val candidate: LanBinding = if (snapshot != null) {
                snapshot.withVerifiedRoute(
                    scheme = scheme, host = host, port = port,
                    verifiedCertPem = certToPin.orEmpty(), displayName = displayName,
                    newToken = key,
                )
            } else {
                LanBinding(
                    harnessId = boundId,
                    name = displayName,
                    host = host,
                    port = port,
                    certPem = certToPin,
                    token = key,
                    needsReentry = false,
                    scheme = scheme,
                    credentialVersion = 1,
                    certHost = host,
                    routes = listOf(NodeRoute(scheme, host, port, manual = false)),
                ).normalized()
            }
            if (snapshot != null && !bindingPreconditionHolds(boundId, snapshot, snapshot.token, snapshot.credentialVersion)) {
                return if (store.lanBinding(boundId) == null) ConnectOutcome.Error("设备已被忘记")
                else ConnectOutcome.Error("设备绑定已变化，请重试")
            }
            val sessionVersion = if (shouldPersist) candidate.credentialVersion else snapshot?.credentialVersion
            val session = nodeManager.switchToIfCurrent(
                harnessId = boundId,
                label = displayName,
                origin = origin,
                token = key,
                source = "lan",
                meta = meta,
                trustedCertPem = certToPin,
                tier = when {
                    target.isChange -> "change"
                    remember -> "remembered"
                    else -> "once"
                },
                bindingHarnessId = boundId,
                credentialVersion = sessionVersion,
                guard = { isAttemptCurrent(attempt, epoch) },
            )
            if (session == null) return ConnectOutcome.Cancelled
            var notice: String? = null
            if (shouldPersist) {
                val saved = runCatching {
                    store.saveLanBindingIfCurrent(
                        binding = candidate,
                        expectedToken = snapshot?.token,
                        expectedVersion = snapshot?.credentialVersion,
                        mustExist = snapshot != null,
                    )
                }.getOrDefault(false)
                refreshBindings()
                if (!saved) {
                    val now = store.lanBinding(boundId)
                    if (snapshot != null && now == null) {
                        if (nodeManager.isCurrent(session.generation)) {
                            nodeManager.disconnect()
                            previewRepository.onSessionReset()
                        }
                        return ConnectOutcome.Error("设备已被忘记")
                    }
                    if (snapshot != null && now != null &&
                        (now.token != snapshot.token || now.credentialVersion != snapshot.credentialVersion)
                    ) {
                        // Another key change/forget won the race: keep the newer binding,
                        // drop this stale session rather than overwriting it.
                        if (nodeManager.isCurrent(session.generation)) {
                            nodeManager.disconnect()
                            previewRepository.onSessionReset()
                        }
                        return ConnectOutcome.Error("保存期间设备绑定已变化，请重试")
                    }
                    notice = "本次已连接，未能记住"
                }
                if (saved) rememberConnection(LastConnection("lan", boundId), attempt, epoch)
                if (snapshot?.needsReentry == true) refreshBindings()
            } else if (!remember && saveBinding) {
                refreshBindings()
            }
            if (snapshot == null) refreshBindings()
            if (isAttemptCurrent(attempt, epoch)) {
                updateConnection { ConnectionUiState(notice = notice ?: "已连接 $displayName") }
            }
            return ConnectOutcome.Success(notice)
        } catch (e: kotlinx.coroutines.CancellationException) {
            if (isAttemptCurrent(attempt, epoch)) {
                updateConnection { it.copy(connectingKey = null, connectingLabel = null) }
            }
            return ConnectOutcome.Cancelled
        } catch (e: HarnessError) {
            return ConnectOutcome.Error(e.message ?: "连接失败", certificatePem = e.certificatePem, status = e.status)
        } catch (e: Throwable) {
            return ConnectOutcome.Error(e.message ?: "连接失败")
        } finally {
            if (isAttemptCurrent(attempt, epoch)) {
                updateConnection { it.copy(connectingKey = null, connectingLabel = null) }
            }
        }
    }

    fun forgetLanDevice(harnessId: String) {
        cancelPendingSelection()
        if (!store.forgetLanBinding(harnessId)) return
        val last = store.lastConnection()
        if (last?.harnessId == harnessId && last.source != "claimed") store.setLastConnection(null)
        val session = nodeManager.current()
        // A local/manual session bound to this device is disconnected; account
        // relay/account-direct sessions are not affected by forgetting a local binding.
        if (session != null && session.bindingHarnessId == harnessId && session.source in LOCAL_SESSION_SOURCES) {
            nodeManager.disconnect()
            previewRepository.onSessionReset()
        }
        if (_lanReauth.value?.harnessId == harnessId) _lanReauth.value = null
        refreshBindings()
        refreshManualNodes()
        updateConnection { it.copy(notice = "已忘记该设备") }
    }

    fun trustCertificate(origin: String, pem: String) {
        val normalized = origin.toHttpUrlOrNull()?.toString()?.trimEnd('/') ?: return
        explicitTrust[normalized] = pem
        store.setTrustedCert(normalized, pem)
    }

    fun handleNodeAuthFailure(session: NodeSession, failure: NodeAuthFailure) {
        NodeDiag.logConnect(
            attempt = 0L,
            epoch = sessionEpoch.get(),
            generation = session.generation,
            entry = session.source,
            harnessId = session.harnessId,
            stage = "auth_failure",
            outcome = if (failure.confirmed) "confirmed" else "unconfirmed",
            status = failure.status,
            extra = "source=${failure.source.name.lowercase()} phase=${failure.phase.name.lowercase()} code=${failure.code ?: "-"}",
        )
        scope.launch {
            val status = failure.status
            if (!failure.confirmed || status != 401) {
                // Ambiguous verification (timeout / 5xx / relay ticket / unknown
                // source): keep the live session and saved key; show a non-destructive notice.
                if (nodeManager.isCurrent(session.generation)) {
                    val message = failure.message
                        ?: "无法确认节点凭据状态，已保留保存的 Key，请稍后重试"
                    updateConnection { it.copy(error = message) }
                }
                return@launch
            }
            when (session.source) {
                "lan" -> {
                    val bindingId = session.bindingHarnessId ?: session.harnessId
                    val marked = store.markLanBindingInvalid(
                        bindingId,
                        expectedToken = session.token,
                        expectedVersion = session.credentialVersion,
                    )
                    refreshBindings()
                    if (!marked) return@launch
                    val stillSaved = store.lanBinding(bindingId) != null
                    val parsedOrigin = session.origin.toHttpUrlOrNull()
                    val request = LanReauthRequest(
                        harnessId = bindingId,
                        name = session.label,
                        host = parsedOrigin?.host ?: session.origin.substringAfter("://").substringBefore(':'),
                        port = parsedOrigin?.port ?: 443,
                        message = "节点拒绝了当前 API Key（401），请重新输入；已保留设备与路由",
                        isChange = session.tier == "change",
                        hasSavedBinding = stillSaved,
                        certificatePem = session.trustedCertPem,
                        scheme = parsedOrigin?.scheme ?: "https",
                    )
                    // Show at most one reauth prompt per device/credential.
                    if (_lanReauth.value?.harnessId != bindingId) _lanReauth.value = request
                    updateConnection {
                        ConnectionUiState(error = "节点拒绝了当前 API Key（401），请重新输入")
                    }
                }
                "manual" -> {
                    // Migrated/manual session: only suspend the matching binding conditionally.
                    val bindingId = session.bindingHarnessId
                    if (bindingId != null) {
                        val marked = store.markLanBindingInvalid(
                            bindingId,
                            expectedToken = session.token,
                            expectedVersion = session.credentialVersion,
                        )
                        refreshBindings()
                        if (!marked) return@launch
                    }
                    updateConnection {
                        ConnectionUiState(error = "节点拒绝了当前 API Key（401），请重新输入")
                    }
                    refreshManualNodes()
                }
                else -> {
                    // Account/relay session rejected: keep Server account and local
                    // bindings untouched, show target/reason and refresh devices.
                    val message = "节点拒绝该 Key 或授权已失效（401），账号仍保持登录；可重试、切换设备或前往鉴权。"
                    updateConnection { ConnectionUiState(error = message) }
                    _account.value = _account.value.copy(
                        error = message,
                        targetHarnessId = session.harnessId,
                        targetLabel = session.label,
                    )
                    refreshKeys()
                }
            }
        }
    }

    fun dispose() {
        sessionEpoch.incrementAndGet()
        cancelScheduledJobs()
        cancelConnectJobs()
        synchronized(nodeManager) { attemptGate.invalidate() }
    }
}
