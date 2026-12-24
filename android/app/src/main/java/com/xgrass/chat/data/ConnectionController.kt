package com.xgrass.chat.data

import com.google.gson.JsonObject
import com.xgrass.chat.BuildConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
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
    val origin: String get() = lanOrigin(host, port, scheme)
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
    ) : ConnectOutcome
    data object Cancelled : ConnectOutcome
}

/** Account, manual, LAN binding and claimed-node auto-selection connection flows. */
class ConnectionController(
    private val store: SecureStore,
    internal val nodeManager: NodeSessionManager,
    private val previewRepository: PreviewRepository,
    private val lanDiscovery: LanDiscoveryManager? = null,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _account = MutableStateFlow(AccountState(serverUrl = effectiveServerUrl(), restoring = true))
    val account: StateFlow<AccountState> = _account
    private val _connection = MutableStateFlow(ConnectionUiState())
    val connection: StateFlow<ConnectionUiState> = _connection
    private val _lanReauth = MutableStateFlow<LanReauthRequest?>(null)
    val lanReauth: StateFlow<LanReauthRequest?> = _lanReauth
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

    fun effectiveServerUrl(): String {
        val fallback = BuildConfig.DEFAULT_SERVER_URL
        if (!BuildConfig.SERVER_OVERRIDE_ALLOWED) return fallback
        val raw = store.getPref("server_url_debug", "").trim()
        if (raw.isEmpty()) return fallback
        return try {
            ServerApi.normalizeBaseUrl(raw, allowHttp = serverAllowHttp(raw))
        } catch (_: Throwable) {
            fallback
        }
    }

    /** Dev-only unique Server address editor. Returns an error message or null. */
    fun setDebugServerOverride(url: String): String? {
        if (!BuildConfig.SERVER_OVERRIDE_ALLOWED) return "正式版固定 Server 地址"
        val normalized = try {
            ServerApi.normalizeBaseUrl(url.trim(), allowHttp = serverAllowHttp(url.trim()))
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
        store.setPref("server_url_debug", normalized)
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
    }

    /** Probe an explicit draft URL or the effective Server URL. Never uses credentials. */
    suspend fun testServer(rawUrl: String? = null): HealthResult = withContext(Dispatchers.IO) {
        val target = rawUrl?.trim()?.takeIf { it.isNotEmpty() } ?: effectiveServerUrl()
        val normalized = try {
            ServerApi.normalizeBaseUrl(target, allowHttp = serverAllowHttp(target))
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
            _account.value = _account.value.copy(keysLoading = true, keysError = null)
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

    private fun restoreAccount() {
        sessionEpoch.incrementAndGet()
        val selection = selectionGeneration.incrementAndGet()
        cancelScheduledJobs()
        invalidateActiveConnectionAttempts()
        val epoch = sessionEpoch.get()
        val token = store.getAccountToken()
        val url = effectiveServerUrl()
        if (token.isNullOrBlank()) {
            _account.value = AccountState(serverUrl = url, restoring = false, hasSession = false)
            return
        }
        _account.value = AccountState(
            serverUrl = url,
            restoring = true,
            hasSession = true,
            user = null,
            keys = emptyList(),
        )
        restoreJob = scope.launch {
            try {
                val api = ServerApi(url, token, allowHttp = serverAllowHttp(url))
                val me = withTimeout(15_000) { api.me() }
                if (!isEpoch(epoch)) return@launch
                store.setAccount(token, url, toUserJson(me.user))
                _account.value = _account.value.copy(
                    user = me.user,
                    serverUrl = url,
                    restoring = true,
                    hasSession = true,
                    error = null,
                    notice = null,
                    keysLoading = true,
                    keysError = null,
                )
                registerDeviceBestEffort(epoch, api)
                startPollers(epoch, url)
                val keys = withTimeout(15_000) { api.listKeys() }
                if (!isEpoch(epoch)) return@launch
                _account.value = _account.value.copy(
                    keys = keys,
                    keysLoading = false,
                    keysError = null,
                    restoring = false,
                    error = null,
                    notice = null,
                )
                fetchDevicesBestEffort(epoch, api)
                decideAndAutoConnect(epoch, selection, me.user, keys, url)
            } catch (e: TimeoutCancellationException) {
                if (isEpoch(epoch)) {
                    _account.value = _account.value.copy(
                        restoring = false,
                        hasSession = true,
                        keysLoading = false,
                        error = "检查账号超时，请重试",
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: ServerError) {
                if (!isEpoch(epoch)) return@launch
                if (e.status == 401) {
                    expireAccount("登录已过期，请重新登录", epoch)
                } else {
                    _account.value = _account.value.copy(
                        restoring = false,
                        hasSession = true,
                        keysLoading = false,
                        error = if (e.network) "无法连接 Server：${e.message}" else e.message,
                    )
                }
            } catch (e: Throwable) {
                if (isEpoch(epoch)) {
                    _account.value = _account.value.copy(
                        restoring = false,
                        hasSession = true,
                        keysLoading = false,
                        error = e.message ?: "恢复账号失败",
                    )
                }
            }
        }
    }

    /** Retry the startup/restore check (network errors, keys load failure, offline target). */
    fun retryRestore() {
        val token = store.getAccountToken()
        val url = effectiveServerUrl()
        if (token.isNullOrBlank()) {
            _account.value = AccountState(serverUrl = url, restoring = false, hasSession = false)
            return
        }
        sessionEpoch.incrementAndGet()
        val epoch = sessionEpoch.get()
        val selection = selectionGeneration.incrementAndGet()
        cancelScheduledJobs()
        invalidateActiveConnectionAttempts()
        val cachedUser = _account.value.user
        _account.value = _account.value.copy(
            serverUrl = url,
            restoring = cachedUser == null,
            hasSession = true,
            error = null,
            notice = null,
            keysError = null,
            keysLoading = true,
            targetHarnessId = null,
            targetLabel = null,
        )
        restoreJob = scope.launch {
            try {
                val api = ServerApi(url, token, allowHttp = serverAllowHttp(url))
                val user = cachedUser ?: withTimeout(15_000) { api.me() }.user.also { restored ->
                    if (!isEpoch(epoch)) return@launch
                    store.setAccount(token, url, toUserJson(restored))
                    _account.value = _account.value.copy(user = restored, serverUrl = url)
                }
                if (!isEpoch(epoch)) return@launch
                registerDeviceBestEffort(epoch, api)
                startPollers(epoch, url)
                val keys = withTimeout(15_000) { api.listKeys() }
                if (!isEpoch(epoch)) return@launch
                _account.value = _account.value.copy(
                    user = user,
                    keys = keys,
                    keysLoading = false,
                    keysError = null,
                    restoring = false,
                    hasSession = true,
                    error = null,
                    notice = null,
                )
                fetchDevicesBestEffort(epoch, api)
                decideAndAutoConnect(epoch, selection, user, keys, url)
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
            throw e
        } catch (e: Throwable) {
            if (!isEpoch(epoch)) return@withContext null
            message = describeServerError(e)
            _account.value = _account.value.copy(busy = false, error = message)
        }
        message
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
            val keys = withTimeout(15_000) { api.listKeys() }
            if (!isEpoch(epoch)) return
            _account.value = _account.value.copy(
                keys = keys,
                keysLoading = false,
                keysError = null,
                restoring = false,
                error = null,
            )
            fetchDevicesBestEffort(epoch, api)
            decideAndAutoConnect(epoch, selection, user, keys, url)
        } catch (e: TimeoutCancellationException) {
            if (isEpoch(epoch)) {
                _account.value = _account.value.copy(
                    keysLoading = false,
                    keysError = "加载账号设备超时，请重试",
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
                    keys = emptyList(),
                    keysError = describeServerError(e),
                )
            }
        } catch (e: Throwable) {
            if (isEpoch(epoch)) {
                _account.value = _account.value.copy(
                    keysLoading = false,
                    keys = emptyList(),
                    keysError = e.message ?: "获取节点失败",
                )
            }
        }
    }

    private fun decideAndAutoConnect(
        epoch: Long,
        selection: Long,
        user: ServerUser,
        keys: List<ClaimedKey>,
        url: String,
    ) {
        if (!isEpoch(epoch)) return
        // The user already chose another connection (direct/device) while the
        // keys request was in flight: update keys only, never auto-connect.
        if (selectionGeneration.get() != selection) return
        val last = store.lastDevice(url, user.id)
        when (val decision = AccountDeviceSelector.decide(keys, last)) {
            is AccountDeviceDecision.Connect -> {
                _account.value = _account.value.copy(
                    lastDeviceId = last,
                    error = null,
                    targetHarnessId = null,
                    targetLabel = null,
                )
                startClaimedConnect(epoch, url, user, decision.key, manualOrigin = null, auto = true)
            }
            is AccountDeviceDecision.HistoryMissing -> {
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
        val current = _account.value
        if (busy && current.busy) return false
        _account.value = current.copy(busy = busy, error = if (busy) null else current.error)
        return true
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
        _account.value = AccountState(serverUrl = effectiveServerUrl(), restoring = false, hasSession = false)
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
            withTimeout(15_000) { api.claimKey(apiKey) }
            if (!isEpoch(epoch)) return@withContext "登录状态已变更"
            refreshKeys()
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
                val message = when {
                    e.code == "invalid_token" -> "API Key 格式无效，须为 xg_ 加 32–128 位字母数字 _-"
                    e.code == "token_conflict" -> "该 API Key 已存在"
                    e.status == 401 -> "节点认证已失效，请重新连接"
                    e.status == 403 -> "当前节点凭据无权创建 API Key"
                    e.network -> e.message ?: "无法连接到节点"
                    else -> e.message ?: "创建失败"
                }
                Result.failure(IllegalStateException(message))
            } catch (e: Throwable) {
                Result.failure(IllegalStateException(e.message ?: "创建失败"))
            }
        }

    private fun registerDeviceBestEffort(epoch: Long, api: ServerApi) {
        scope.launch {
            if (!isEpoch(epoch)) return@launch
            runCatching {
                val provider = store.getPref("push_provider", "none").ifEmpty { "none" }
                val pushToken = store.getPref("push_token", "").ifEmpty { null }
                val finalProvider = if (provider == "fcm" && pushToken == null) "none" else provider
                api.registerDevice(store.deviceId(), finalProvider, pushToken)
            }
        }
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
        _account.value = _account.value.copy(error = null)
        val initialLabel = if (auto) "正在连接 ${key.displayName}" else "扫描中"
        _connection.value = ConnectionUiState(connectingKey = key.id, connectingLabel = initialLabel)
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
                        runCatching { store.setLastDevice(url, user.id, key.harnessId) }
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
        lanDiscovery?.start("account", foreground = false)
        try {
            val deadline = System.currentTimeMillis() + 2600
            var candidate: LanRow? = null
            while (System.currentTimeMillis() < deadline) {
                if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
                val state = lanDiscovery?.state?.value ?: LanDiscoveryState()
                val rows = state.rows
                val row = rows.firstOrNull { it.harnessId == key.harnessId && it.present && !it.conflict }
                if (row != null) {
                    candidate = row
                    break
                }
                val hasConflict = rows.any { it.harnessId == key.harnessId && it.conflict }
                if (hasConflict) break
                if (state.permissionDenied && !state.emulatorNetwork) break
                if (!state.networkAvailable) break
                delay(150)
            }
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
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
                if (outcome is ConnectOutcome.Success) return outcome
                if (outcome is ConnectOutcome.Error && (outcome.status != null || outcome.message.contains("证书") ||
                        outcome.message.contains("身份") || outcome.message.contains("协议") || outcome.message.contains("HTTPS"))) {
                    return outcome // terminal: never silently fall back after auth/cert/identity/protocol failure
                }
                // Only unreachable/network candidates advance to native relay.
            }
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
            if (key.relayEndpoint.isNullOrBlank()) {
                val permissionDenied = lanDiscovery?.state?.value?.permissionDenied == true &&
                    lanDiscovery?.state?.value?.emulatorNetwork != true
                val reason = when {
                    permissionDenied -> "未授权局域网发现且该节点没有可用的远程访问端点；请授予附近设备权限、手填直连或选择其他连接方式"
                    key.relayStatus == "disabled" || key.relayStatus == "unsupported" -> "节点未开启远程访问，且未在局域网发现该节点"
                    key.relayStatus == "connecting" -> "远程访问正在建立连接，请稍后重试"
                    key.relayStatus == "offline" || key.relayStatus == "revoked" -> "远程访问离线，且未在局域网发现该节点"
                    else -> "无可用地址：未在局域网发现该节点，且没有可用的远程访问端点。可手填直连或选择其他连接方式"
                }
                return ConnectOutcome.Error(reason)
            }
            val origin = trustedRelayOrigin(key.relayEndpoint)
                ?: return ConnectOutcome.Error("远程访问端点不在受信任的节点域名范围内")
            updateConnection { it.copy(connectingLabel = "正在通过中继连接") }
            return connectClaimedAt(
                key, origin, "中继", attempt, epoch,
                expectedHarnessId = key.harnessId, pinnedCertPem = null, trustedRelay = true,
            )
        } finally {
            lanDiscovery?.stop("account")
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
        val tls = HarnessApi.verifyTls(
            origin, pinnedCertPem,
            allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(origin),
            phase = RequestPhase.TLS,
        )
        val verifiedCert = tls.getOrNull()
        tls.exceptionOrNull()?.let { failure ->
            val he = failure as? HarnessError
            return ConnectOutcome.Error(
                if (he?.certificate == true) "节点 TLS 证书不受信任：${he.message}" else (he?.message ?: "TLS 验证失败"),
                certificatePem = he?.certificatePem,
                status = null,
            )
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
            return ConnectOutcome.Error(e.message ?: "连接失败", status = e.status)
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

        /** Accept only `https://chat-nodes.example.com/n/<label>` on default 443. */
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
            if (host != "chat-nodes.example.com") return null
            var path = parsed.encodedPath
            if (path.endsWith("/")) path = path.trimEnd('/')
            if (!path.startsWith("/n/")) return null
            val label = path.substring("/n/".length)
            if (!RELAY_LABEL.matches(label)) return null
            return "https://$host/n/$label"
        }
    }

    private fun isLoopback(raw: String): Boolean = isLoopbackOrigin(raw)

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
        connectManualInternal(name, originRaw, token, existingId, persist, attempt, epoch)
    }

    private suspend fun connectManualInternal(
        name: String,
        originRaw: String,
        token: String,
        existingId: String?,
        persist: Boolean,
        attempt: Long,
        epoch: Long,
    ): ConnectOutcome {
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        NodeDiag.logConnect(attempt, epoch, null, "manual", existingId, "begin", if (persist) "persist" else "once")
        val tokenTrim = token.trim()
        if (tokenTrim.isEmpty()) return ConnectOutcome.Error("需要节点 API Key")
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
        val originKey = routeKeyForOrigin(origin)
        val routeOwner = store.listLanBindings().firstOrNull { binding ->
            binding.allRoutes().any { it.key() == originKey }
        }
        // Reusing a saved key always prefers the binding's pinned certificate;
        // a new address cache never overrides it.
        val pinned = when {
            routeOwner != null && routeOwner.hasTrustedIdentityFor(host) -> routeOwner.certPem
            else -> store.trustedCert(origin)
        }
        val allowHttp = BuildConfig.DEBUG && isLoopback(origin)
        val tls = HarnessApi.verifyTls(origin, pinned, allowLoopbackHttp = allowHttp, phase = RequestPhase.TLS)
        val verifiedCert = tls.getOrNull()
        tls.exceptionOrNull()?.let { failure ->
            val he = failure as? HarnessError
            return ConnectOutcome.Error(
                he?.message ?: "TLS 验证失败",
                certificatePem = he?.certificatePem,
                status = null,
            )
        }
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        if (isHttps && verifiedCert.isNullOrBlank()) {
            return ConnectOutcome.Error("TLS 验证未取得对端证书，已取消连接")
        }
        val certToPin = if (isHttps) verifiedCert else null
        val meta = try {
            HarnessApi.probeNodeMeta(
                origin, tokenTrim, null, certToPin,
                allowLoopbackHttp = allowHttp,
            )
        } catch (e: HarnessError) {
            return manualConnectErrorOutcome(e)
        }
        if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
        val existing = store.lanBinding(meta.harnessId)
        if (existing != null && existing.isUsableCredential &&
            !existing.token.isNullOrBlank() && existing.token != tokenTrim
        ) {
            // Different key for the same harness id: keep the original binding until the
            // user explicitly chooses "更换 Key" via the device list.
            return ConnectOutcome.Error("该设备已保存其他 API Key，请在设备列表使用「更换 Key」明确替换")
        }
        val label = name.trim().ifEmpty { origin.removePrefix("https://").removePrefix("http://") }
        val displayName = existing?.name?.takeIf { it.isNotBlank() } ?: label
        val merged = if (existing != null) {
            existing.withVerifiedRoute(
                scheme = scheme, host = host, port = port,
                verifiedCertPem = certToPin.orEmpty(), displayName = displayName,
                newToken = tokenTrim, asManualRoute = true,
            )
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
                routes = listOf(NodeRoute(scheme, host, port, manual = true)),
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
            tier = existingId,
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
            } else if (legacyManual != null) {
                // New record is durable; now remove the legacy manual copy (idempotent).
                runCatching {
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
        else -> ConnectOutcome.Error(e.message ?: "连接失败", status = e.status)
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
                val outcome = connectManualInternal(
                    node.name, node.origin, node.token, existingId = node.id, persist = false, attempt = attempt, epoch = epoch,
                )
                if (!isAttemptCurrent(attempt, epoch)) return@launch
                when (outcome) {
                    is ConnectOutcome.Success -> updateConnection { ConnectionUiState(notice = "已连接 ${node.name}") }
                    is ConnectOutcome.Error -> updateConnection {
                        ConnectionUiState(error = outcome.message)
                    }
                    is ConnectOutcome.NeedKey -> updateConnection { ConnectionUiState(error = outcome.message ?: "需要节点 Key") }
                    ConnectOutcome.Cancelled -> updateConnection { ConnectionUiState() }
                }
            } finally {
                val self = coroutineContext[Job]
                if (self != null) connectJobs.remove(node.id, self)
            }
        }
        connectJobs[node.id] = job
    }

    suspend fun forgetManualNode(node: ManualNode): Boolean = withContext(Dispatchers.IO) {
        val current = nodeManager.current()
        if (current != null && current.source == "manual" && current.tier == node.id) {
            nodeManager.disconnect()
            previewRepository.onSessionReset()
        }
        val next = store.manualNodes().filterNot { it.id == node.id }
        runCatching { store.saveManualNodes(next) }.isSuccess.also { refreshManualNodes() }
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
        if (binding.needsReentry || binding.token.isNullOrBlank()) {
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
            target, binding.token, remember = true, saveBinding = true,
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
        if (key.isEmpty()) return@withContext ConnectOutcome.Error("请输入 API Key")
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
            val bindingAtStart = existingBinding
            val sameTrustedHost = bindingAtStart != null && bindingAtStart.hasTrustedIdentityFor(host)
            val confirmedCache = store.trustedCert(origin)
            val pinned: String? = when {
                bindingAtStart == null -> confirmedCache
                autoReuseSavedKey -> {
                    // Automatic reuse only on the bound host with the binding's own
                    // certificate; another origin's cached cert can never override it.
                    if (!sameTrustedHost) {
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
                )
            }
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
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
                if (e.isNodeAuthRejected) {
                    if (autoReuseSavedKey && bindingAtStart != null && bindingAtStart.token == key) {
                        // Saved credential explicitly rejected: stop auto-retries via
                        // needsReentry while keeping encrypted record, device and routes.
                        val marked = store.markLanBindingInvalid(
                            bindingAtStart.harnessId,
                            expectedToken = key,
                            expectedVersion = bindingAtStart.credentialVersion,
                        )
                        refreshBindings()
                        if (marked) {
                            _lanReauth.value = LanReauthRequest(
                                harnessId = bindingAtStart.harnessId,
                                name = bindingAtStart.name.ifBlank { target.name },
                                host = host, port = port,
                                message = "节点拒绝了当前 API Key（401），请重新输入；已保留设备与路由",
                                isChange = false,
                                hasSavedBinding = store.lanBinding(bindingAtStart.harnessId) != null,
                                certificatePem = certToPin,
                                scheme = scheme,
                            )
                        }
                        return ConnectOutcome.NeedKey("节点拒绝了当前 API Key（401），请重新输入")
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
                    e.message ?: "验证失败", certificatePem = e.certificatePem, status = e.status,
                )
            }
            if (!isAttemptCurrent(attempt, epoch)) return ConnectOutcome.Cancelled
            val boundId = if (target.skipIdentityCheck) meta.harnessId else target.harnessId
            val snapshot = store.lanBinding(boundId) ?: existingBinding?.takeIf { it.harnessId == boundId }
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
        store.forgetLanBinding(harnessId)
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
        explicitTrust[origin] = pem
        store.setTrustedCert(origin, pem)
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
