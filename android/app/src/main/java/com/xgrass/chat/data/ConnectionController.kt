package com.xgrass.chat.data

import com.google.gson.JsonObject
import com.xgrass.chat.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean

data class AccountState(
    val user: ServerUser? = null,
    val serverUrl: String = "",
    val restoring: Boolean = true,
    val busy: Boolean = false,
    val error: String? = null,
    val notice: String? = null,
    val keys: List<ClaimedKey> = emptyList(),
    val keysLoading: Boolean = false,
    val keysError: String? = null,
    val devices: List<DeviceInfo> = emptyList(),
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
    private val nodeManager: NodeSessionManager,
    private val previewRepository: PreviewRepository,
    private val lanDiscovery: LanDiscoveryManager,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _account = MutableStateFlow(AccountState(serverUrl = effectiveServerUrl()))
    val account: StateFlow<AccountState> = _account
    private val _connection = MutableStateFlow(ConnectionUiState())
    val connection: StateFlow<ConnectionUiState> = _connection
    private val _lanReauth = MutableStateFlow<LanReauthRequest?>(null)
    val lanReauth: StateFlow<LanReauthRequest?> = _lanReauth
    private val _manualNodes = MutableStateFlow(store.manualNodes())
    val manualNodes: StateFlow<List<ManualNode>> = _manualNodes
    private val _lanBindings = MutableStateFlow(store.listLanBindings())
    val lanBindings: StateFlow<List<LanBinding>> = _lanBindings

    private val lanConnectBusy = AtomicBoolean(false)
    private val connectJobs = java.util.concurrent.ConcurrentHashMap<String, kotlinx.coroutines.Job>()

    init {
        nodeManager.onNodeAuthFailure = { session, status ->
            handleNodeAuthFailure(session, status)
        }
        restoreAccount()
    }

    fun effectiveServerUrl(): String {
        val override = if (BuildConfig.DEBUG) store.getPref("server_url_debug", "") else ""
        return override.trim().ifEmpty { BuildConfig.DEFAULT_SERVER_URL }.trimEnd('/')
    }

    fun setDebugServerOverride(url: String) {
        if (!BuildConfig.DEBUG) return
        store.setPref("server_url_debug", url.trim())
        _account.value = _account.value.copy(serverUrl = effectiveServerUrl())
    }

    fun serverAllowHttp(url: String): Boolean {
        if (!BuildConfig.DEBUG) return false
        return isLoopbackOrigin(url)
    }

    private fun serverApi(token: String? = null, url: String = effectiveServerUrl()): ServerApi =
        ServerApi(url, token ?: store.getAccountToken(), allowHttp = serverAllowHttp(url))

    private fun restoreAccount() {
        val token = store.getAccountToken()
        val url = effectiveServerUrl()
        if (token.isNullOrBlank()) {
            _account.value = AccountState(serverUrl = url, restoring = false)
            return
        }
        scope.launch {
            try {
                val api = ServerApi(url, token, allowHttp = serverAllowHttp(url))
                val me = api.me()
                val userJson = toUserJson(me.user)
                _account.value = _account.value.copy(
                    user = me.user, serverUrl = url, restoring = false, error = null, busy = false,
                )
                // Keep stored server URL aligned with the active one.
                store.setAccount(token, url, userJson)
                refreshKeys()
                registerDeviceBestEffort()
            } catch (e: ServerError) {
                if (e.status == 401) {
                    expireAccount("登录会话已过期，请重新登录")
                } else {
                    _account.value = _account.value.copy(
                        restoring = false,
                        error = if (e.network) "无法连接到 Server：${e.message}" else e.message,
                    )
                }
            } catch (e: Throwable) {
                _account.value = _account.value.copy(restoring = false, error = e.message ?: "恢复账号失败")
            }
        }
    }

    private fun toUserJson(user: ServerUser): String = Json.obj(
        "id" to user.id, "email" to user.email, "created_at" to user.createdAt, "role" to user.role,
    ).toString()

    private fun restoreStoredUser(): ServerUser? {
        val o = Json.parseObject(store.getAccountUserJson()) ?: return null
        return ServerUser(
            id = o.str("id"), email = o.str("email"),
            createdAt = o.str("created_at"), role = o.str("role", "user"),
        )
    }

    fun clearNotice() = updateConnection { it.copy(notice = null, error = null) }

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

    suspend fun login(email: String, password: String): String? = withContext(Dispatchers.IO) {
        if (!setBusy(true)) return@withContext "正在处理，请稍候"
        var message: String? = null
        try {
            val url = effectiveServerUrl()
            val api = serverApi(token = null, url = url)
            val auth = api.login(email, password)
            store.setAccount(auth.token, url, toUserJson(auth.user))
            _account.value = _account.value.copy(
                user = auth.user, serverUrl = url, busy = false, error = null, notice = null, restoring = false,
            )
            refreshKeys()
            registerDeviceBestEffort()
        } catch (e: Throwable) {
            message = describeServerError(e)
            _account.value = _account.value.copy(busy = false, error = message)
        }
        message
    }

    suspend fun register(email: String, password: String, inviteCode: String): String? = withContext(Dispatchers.IO) {
        if (!setBusy(true)) return@withContext "正在处理，请稍候"
        var message: String? = null
        try {
            val url = effectiveServerUrl()
            val api = serverApi(token = null, url = url)
            val auth = api.register(email, password, inviteCode)
            store.setAccount(auth.token, url, toUserJson(auth.user))
            _account.value = _account.value.copy(
                user = auth.user, serverUrl = url, busy = false, error = null, notice = null, restoring = false,
            )
            refreshKeys()
            registerDeviceBestEffort()
        } catch (e: Throwable) {
            message = describeServerError(e)
            _account.value = _account.value.copy(busy = false, error = message)
        }
        message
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
        try {
            val api = serverApi()
            runCatching {
                val list = api.listDevices()
                val id = list.firstOrNull { it.deviceId == store.deviceId() }?.id
                if (!id.isNullOrBlank()) api.deleteDevice(id)
            }
            runCatching { api.logout() }
        } catch (_: Throwable) {
        }
        val session = nodeManager.current()
        if (session != null && (session.source == "relay" || session.source == "account-lan" || session.source == "account-manual")) {
            nodeManager.disconnect()
            previewRepository.onSessionReset()
        }
        store.clearAccount()
        _account.value = AccountState(serverUrl = effectiveServerUrl(), restoring = false)
    }

    private fun expireAccount(message: String) {
        store.clearAccount()
        val session = nodeManager.current()
        if (session != null && (session.source == "relay" || session.source == "account-lan" || session.source == "account-manual")) {
            nodeManager.disconnect()
            previewRepository.onSessionReset()
        }
        _account.value = AccountState(
            serverUrl = effectiveServerUrl(), restoring = false, error = message,
        )
    }

    fun refreshKeys() {
        val token = store.getAccountToken() ?: return
        if (_account.value.keysLoading) return
        _account.value = _account.value.copy(keysLoading = true, keysError = null)
        scope.launch {
            try {
                val api = serverApi(token)
                val keys = api.listKeys()
                _account.value = _account.value.copy(keys = keys, keysLoading = false, keysError = null)
                fetchDevicesBestEffort(api)
            } catch (e: ServerError) {
                if (e.status == 401) expireAccount("登录会话已过期，请重新登录")
                else _account.value = _account.value.copy(keysLoading = false, keysError = describeServerError(e))
            } catch (e: Throwable) {
                _account.value = _account.value.copy(keysLoading = false, keysError = e.message ?: "获取节点失败")
            }
        }
    }

    suspend fun claimKey(apiKey: String): String? = withContext(Dispatchers.IO) {
        val token = store.getAccountToken() ?: return@withContext "请先登录账号"
        if (apiKey.trim().isEmpty()) return@withContext "请输入节点 API Key"
        try {
            serverApi(token).claimKey(apiKey)
            refreshKeys()
            null
        } catch (e: ServerError) {
            if (e.status == 401) expireAccount("登录会话已过期，请重新登录")
            describeServerError(e)
        } catch (e: Throwable) {
            e.message ?: "认领失败"
        }
    }

    private fun registerDeviceBestEffort() {
        val token = store.getAccountToken() ?: return
        scope.launch {
            runCatching {
                val api = serverApi(token)
                val provider = store.getPref("push_provider", "none").ifEmpty { "none" }
                val pushToken = store.getPref("push_token", "").ifEmpty { null }
                val finalProvider = if (provider == "fcm" && pushToken == null) "none" else provider
                api.registerDevice(store.deviceId(), finalProvider, pushToken)
            }
        }
    }

    private fun fetchDevicesBestEffort(api: ServerApi) {
        scope.launch {
            runCatching {
                val devices = api.listDevices()
                _account.value = _account.value.copy(devices = devices)
            }
        }
    }

    // ------------------------------------------------- saved node connections

    /** Connect an account-claimed node: LAN first (if discovered), then native relay. */
    fun connectClaimedNode(key: ClaimedKey, manualOrigin: String? = null) {
        if (_connection.value.connectingKey != null) return
        val job = scope.launch {
            _connection.value = ConnectionUiState(connectingKey = key.id, connectingLabel = "扫描中")
            try {
                val outcome = if (!manualOrigin.isNullOrBlank()) {
                    connectClaimedAt(key, manualOrigin, "手填地址")
                } else {
                    connectClaimedAuto(key)
                }
                when (outcome) {
                    is ConnectOutcome.Success -> updateConnection {
                        ConnectionUiState(notice = outcome.notice ?: "已连接 ${key.displayName}")
                    }
                    is ConnectOutcome.Error -> updateConnection { ConnectionUiState(error = outcome.message) }
                    is ConnectOutcome.NeedKey -> updateConnection { ConnectionUiState(error = outcome.message ?: "需要节点 Key") }
                    ConnectOutcome.Cancelled -> updateConnection { ConnectionUiState() }
                }
            } finally {
                connectJobs.remove(key.id)
            }
        }
        connectJobs[key.id] = job
    }

    fun cancelConnect(harnessOrKeyId: String) {
        connectJobs.remove(harnessOrKeyId)?.cancel()
        if (_connection.value.connectingKey == harnessOrKeyId) {
            updateConnection { ConnectionUiState() }
        }
    }

    private suspend fun connectClaimedAuto(key: ClaimedKey): ConnectOutcome {
        // Account selection shares the same discovery session (LAN priority).
        lanDiscovery.start("account", foreground = false)
        try {
            val deadline = System.currentTimeMillis() + 2600
            var candidate: LanRow? = null
            while (System.currentTimeMillis() < deadline) {
                val rows = lanDiscovery.state.value.rows
                val row = rows.firstOrNull { it.harnessId == key.harnessId && it.present && !it.conflict }
                if (row != null) {
                    candidate = row
                    break
                }
                val hasConflict = rows.any { it.harnessId == key.harnessId && it.conflict }
                if (hasConflict) break
                if (!lanDiscovery.state.value.networkAvailable) break
                delay(150)
            }
            if (candidate != null) {
                updateConnection { it.copy(connectingLabel = "正在通过局域网连接") }
                val trusted = store.trustedCert(candidate.origin)
                val outcome = connectClaimedAt(key, candidate.origin, "局域网", expectedHarnessId = key.harnessId, pinnedCertPem = trusted)
                if (outcome is ConnectOutcome.Success) return outcome
                if (outcome is ConnectOutcome.Error && (outcome.status != null || outcome.message.contains("证书") ||
                        outcome.message.contains("身份") || outcome.message.contains("协议") || outcome.message.contains("HTTPS"))) {
                    return outcome // terminal: never silently fall back after auth/cert/identity/protocol failure
                }
                // Only unreachable/network candidates advance to native relay.
            }
            if (key.relayEndpoint.isNullOrBlank()) {
                val reason = when (key.relayStatus) {
                    "disabled", "unsupported" -> "节点未开启远程访问，且未在局域网发现该节点"
                    "connecting" -> "远程访问正在建立连接，请稍后重试"
                    "offline", "revoked" -> "远程访问离线，且未在局域网发现该节点"
                    else -> "无可用地址：未在局域网发现该节点，且没有可用的远程访问端点"
                }
                return ConnectOutcome.Error(reason)
            }
            val origin = trustedRelayOrigin(key.relayEndpoint)
                ?: return ConnectOutcome.Error("远程访问端点不在受信任的节点域名范围内")
            updateConnection { it.copy(connectingLabel = "正在通过中继连接") }
            return connectClaimedAt(key, origin, "中继", expectedHarnessId = key.harnessId, pinnedCertPem = null, trustedRelay = true)
        } finally {
            lanDiscovery.stop("account")
        }
    }

    private suspend fun connectClaimedAt(
        key: ClaimedKey,
        rawOrigin: String,
        label: String,
        expectedHarnessId: String? = key.harnessId,
        pinnedCertPem: String? = null,
        trustedRelay: Boolean = false,
    ): ConnectOutcome {
        val origin = try {
            val normalized = HarnessApi.normalizeOrigin(rawOrigin, allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(rawOrigin)).toString()
            if (trustedRelay) {
                trustedRelayOrigin(normalized) ?: return ConnectOutcome.Error("远程访问端点不在受信任的节点域名范围内")
            }
            normalized.trimEnd('/')
        } catch (e: HarnessError) {
            return ConnectOutcome.Error(e.message ?: "节点地址无效")
        }
        val tls = HarnessApi.verifyTls(origin, pinnedCertPem, allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(origin))
        tls.exceptionOrNull()?.let { failure ->
            val he = failure as? HarnessError
            return ConnectOutcome.Error(
                if (he?.certificate == true) "节点 TLS 证书不受信任：${he.message}" else (he?.message ?: "TLS 验证失败"),
                certificatePem = he?.certificatePem,
                status = null,
            )
        }
        val relayAccess = if (trustedRelay) RelayAccess(serverApi(), key.harnessId, key.id) else null
        val meta = try {
            HarnessApi.probeNodeMeta(
                origin, key.token, expectedHarnessId, pinnedCertPem,
                allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(origin),
                relayAccess = relayAccess,
            )
        } catch (e: HarnessError) {
            relayAccess?.disconnect()
            return ConnectOutcome.Error(e.message ?: "连接失败", status = e.status)
        }
        val sessionSource = if (trustedRelay) "relay" else if (label == "手填地址") "account-manual" else "account-lan"
        nodeManager.switchTo(
            harnessId = key.harnessId,
            label = key.displayName,
            origin = origin,
            token = key.token,
            source = sessionSource,
            meta = meta,
            trustedCertPem = pinnedCertPem,
            tier = label,
            relayAccess = relayAccess,
        )
        return ConnectOutcome.Success()
    }

    fun trustedRelayOrigin(raw: String): String? = Companion.trustedRelayOrigin(raw)

    companion object {
        /** Accept only HTTPS single-label hosts under nodes.example.com on 443. */
        fun trustedRelayOrigin(raw: String): String? {
            val parsed = raw.trim().trimEnd('/').toHttpUrlOrNull() ?: return null
            if (parsed.scheme != "https") return null
            if (parsed.username.isNotEmpty() || parsed.password.isNotEmpty()) return null
            if (parsed.encodedPath != "/" || parsed.query != null || parsed.fragment != null) return null
            if (parsed.port != 443) return null
            val host = parsed.host.lowercase()
            val suffix = "nodes.example.com"
            if (!host.endsWith(".$suffix")) return null
            val label = host.removeSuffix(".$suffix")
            if (label.isEmpty() || label.contains('.')) return null
            return "https://$host"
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
        val tokenTrim = token.trim()
        if (tokenTrim.isEmpty()) return@withContext ConnectOutcome.Error("需要节点 API Key")
        val origin = try {
            HarnessApi.normalizeOrigin(originRaw, allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(originRaw))
                .toString().trimEnd('/')
        } catch (e: HarnessError) {
            return@withContext ConnectOutcome.Error(e.message ?: "节点地址无效")
        }
        val pinned = store.trustedCert(origin)
        val tls = HarnessApi.verifyTls(origin, pinned, allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(origin))
        tls.exceptionOrNull()?.let { failure ->
            val he = failure as? HarnessError
            return@withContext ConnectOutcome.Error(
                he?.message ?: "TLS 验证失败",
                certificatePem = he?.certificatePem,
                status = null,
            )
        }
        val meta = try {
            HarnessApi.probeNodeMeta(origin, tokenTrim, null, pinned, allowLoopbackHttp = BuildConfig.DEBUG && isLoopback(origin))
        } catch (e: HarnessError) {
            return@withContext ConnectOutcome.Error(e.message ?: "连接失败", status = e.status)
        }
        nodeManager.switchTo(
            harnessId = meta.harnessId,
            label = name.trim().ifEmpty { origin.removePrefix("https://").removePrefix("http://") },
            origin = origin,
            token = tokenTrim,
            source = "manual",
            meta = meta,
            trustedCertPem = pinned,
            tier = existingId,
        )
        if (persist) {
            val existing = store.manualNodes().toMutableList()
            val id = existingId ?: existing.firstOrNull { it.origin == origin && it.id.isNotEmpty() }?.id ?: "manual-${UUID.randomUUID()}"
            val node = ManualNode(id, name.trim().ifEmpty { origin.removePrefix("https://").removePrefix("http://") }, origin, tokenTrim)
            val idx = existing.indexOfFirst { it.id == id }
            if (idx >= 0) existing[idx] = node else existing.add(node)
            runCatching { store.saveManualNodes(existing) }
            refreshManualNodes()
        }
        ConnectOutcome.Success()
    }

    fun connectSavedManual(node: ManualNode) {
        if (_connection.value.connectingKey != null) return
        val job = scope.launch {
            _connection.value = ConnectionUiState(connectingKey = node.id, connectingLabel = "连接中")
            val outcome = connectManual(node.name, node.origin, node.token, existingId = node.id, persist = false)
            when (outcome) {
                is ConnectOutcome.Success -> updateConnection { ConnectionUiState(notice = "已连接 ${node.name}") }
                is ConnectOutcome.Error -> updateConnection {
                    ConnectionUiState(error = if (outcome.status == 401) "节点 Key 无效或已撤销（401）" else outcome.message)
                }
                else -> updateConnection { ConnectionUiState() }
            }
            connectJobs.remove(node.id)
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
        if (foreground) lanDiscovery.setForeground(owner, true) else lanDiscovery.start(owner)
    }

    fun stopLanScan(owner: String, foreground: Boolean) {
        if (foreground) lanDiscovery.setForeground(owner, false) else lanDiscovery.stop(owner)
    }

    fun refreshLanScan() = lanDiscovery.requestRefresh()

    /**
     * Row click: remembered trusted devices verify and connect without input;
     * otherwise returns NeedKey for the key dialog. Never auto-sends a key to a
     * changed host/port/trust target.
     */
    suspend fun connectLanRow(row: LanRow): ConnectOutcome = withContext(Dispatchers.IO) {
        if (row.conflict) return@withContext ConnectOutcome.Error("检测到同一节点 ID 出现在不同主机，已拒绝连接")
        val binding = store.lanBinding(row.harnessId)
        if (binding == null) {
            return@withContext ConnectOutcome.NeedKey(
                if (row.conflict) "节点身份异常" else null,
            )
        }
        if (binding.needsReentry || binding.token.isNullOrBlank()) {
            return@withContext ConnectOutcome.NeedKey("API Key 无效或已撤销，请重新输入")
        }
        if (!binding.matchesTarget(row.host, row.port, binding.certPem)) {
            return@withContext ConnectOutcome.NeedKey("主机、端口或信任关系已变化，请重新确认并输入 API Key")
        }
        val target = LanConnectTarget(
            row.harnessId, binding.name.ifBlank { row.name }, row.host, row.port,
            scheme = row.scheme, skipIdentityCheck = row.skipIdentityCheck,
        )
        performLanConnect(target, binding.token, remember = true, saveBinding = false, existingBinding = binding)
    }

    suspend fun connectLanWithKey(
        target: LanConnectTarget,
        apiKey: String,
        remember: Boolean,
    ): ConnectOutcome = withContext(Dispatchers.IO) {
        val key = apiKey.trim()
        if (key.isEmpty()) return@withContext ConnectOutcome.Error("请输入 API Key")
        val existing = store.lanBinding(target.harnessId)
        performLanConnect(target, key, remember, saveBinding = remember, existingBinding = existing)
    }

    private suspend fun performLanConnect(
        target: LanConnectTarget,
        key: String,
        remember: Boolean,
        saveBinding: Boolean,
        existingBinding: LanBinding?,
    ): ConnectOutcome {
        if (!lanConnectBusy.compareAndSet(false, true)) return ConnectOutcome.Error("正在验证，请稍候")
        try {
            updateConnection { it.copy(connectingKey = target.harnessId, connectingLabel = "验证中", error = null, notice = null) }
            val allowHttp = BuildConfig.DEBUG && isLoopback(target.origin)
            val origin = try {
                HarnessApi.normalizeOrigin(target.origin, allowLoopbackHttp = allowHttp).toString().trimEnd('/')
            } catch (e: HarnessError) {
                return ConnectOutcome.Error(e.message ?: "节点地址无效")
            }
            val pinned = store.trustedCert(origin) ?: existingBinding?.certPem
            val tls = HarnessApi.verifyTls(origin, pinned, allowLoopbackHttp = allowHttp)
            tls.exceptionOrNull()?.let { failure ->
                val he = failure as? HarnessError
                return ConnectOutcome.Error(
                    he?.message ?: "TLS 验证失败",
                    certificatePem = he?.certificatePem,
                )
            }
            val expectedId = if (target.skipIdentityCheck) null else target.harnessId
            val meta = try {
                HarnessApi.probeNodeMeta(origin, key, expectedId, pinned, allowLoopbackHttp = allowHttp)
            } catch (e: HarnessError) {
                if (e.status != 401) {
                    return if (e.status == 403) ConnectOutcome.Error("权限不足（403）", status = 403)
                    else ConnectOutcome.Error(e.message ?: "验证失败", status = e.status)
                }
                if (target.isChange) {
                    // Active key replacement failure keeps the existing valid binding untouched.
                    return ConnectOutcome.NeedKey("API Key 无效或已撤销，请重新输入")
                }
                // Node explicitly rejected this key: clear only this binding's invalid key.
                if (existingBinding != null && existingBinding.token != null) {
                    store.markLanBindingInvalid(target.harnessId)
                }
                refreshBindings()
                _lanReauth.value = LanReauthRequest(
                    harnessId = target.harnessId, name = target.name, host = target.host, port = target.port,
                    message = "API Key 无效或已撤销，请重新输入", isChange = target.isChange,
                    hasSavedBinding = existingBinding != null, certificatePem = pinned,
                )
                return ConnectOutcome.NeedKey("API Key 无效或已撤销，请重新输入")
            }
            // Remembered/once semantics: only persist after full auth + meta validation.
            val certToPin = pinned ?: store.trustedCert(origin)
            val boundId = if (target.skipIdentityCheck) meta.harnessId else target.harnessId
            nodeManager.switchTo(
                harnessId = boundId,
                label = target.name,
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
            )
            var notice: String? = null
            if (saveBinding && remember) {
                // Never resurrect a device forgotten while the verification was in flight.
                if (existingBinding != null && store.lanBinding(target.harnessId) == null && store.lanBinding(boundId) == null) {
                    nodeManager.disconnect()
                    return ConnectOutcome.Error("设备已被忘记")
                }
                val saved = runCatching {
                    store.saveLanBinding(
                        LanBinding(
                            harnessId = boundId, name = target.name, host = target.host, port = target.port,
                            certPem = certToPin, token = key, needsReentry = false,
                        ),
                    )
                }.getOrDefault(false)
                refreshBindings()
                if (!saved) notice = "本次已连接，未能记住"
            } else if (!remember && saveBinding) {
                refreshBindings()
            }
            if (existingBinding?.needsReentry == true && remember && saveBinding) refreshBindings()
            if (existingBinding == null) refreshBindings()
            updateConnection { ConnectionUiState(notice = notice ?: "已连接 ${target.name}") }
            return ConnectOutcome.Success(notice)
        } catch (e: kotlinx.coroutines.CancellationException) {
            updateConnection { it.copy(connectingKey = null, connectingLabel = null) }
            return ConnectOutcome.Cancelled
        } catch (e: HarnessError) {
            return ConnectOutcome.Error(e.message ?: "连接失败", certificatePem = e.certificatePem, status = e.status)
        } catch (e: Throwable) {
            return ConnectOutcome.Error(e.message ?: "连接失败")
        } finally {
            lanConnectBusy.set(false)
            updateConnection { it.copy(connectingKey = null, connectingLabel = null) }
        }
    }

    fun forgetLanDevice(harnessId: String) {
        store.forgetLanBinding(harnessId)
        val session = nodeManager.current()
        if (session != null && session.source == "lan" && session.bindingHarnessId == harnessId) {
            nodeManager.disconnect()
            previewRepository.onSessionReset()
        }
        if (_lanReauth.value?.harnessId == harnessId) _lanReauth.value = null
        refreshBindings()
        updateConnection { it.copy(notice = "已忘记该设备") }
    }

    fun trustCertificate(origin: String, pem: String) {
        store.setTrustedCert(origin, pem)
    }

    fun handleNodeAuthFailure(session: NodeSession, status: Int) {
        scope.launch {
            when (session.source) {
                "lan" -> {
                    val binding = store.lanBinding(session.harnessId)
                    if (status == 401 && binding != null) {
                        // Marking invalid keeps the row and clears only its key.
                        if (binding.token != null) store.markLanBindingInvalid(session.harnessId)
                    }
                    refreshBindings()
                    val stillSaved = store.lanBinding(session.harnessId) != null
                    val parsedOrigin = session.origin.toHttpUrlOrNull()
                    _lanReauth.value = LanReauthRequest(
                        harnessId = session.harnessId,
                        name = session.label,
                        host = parsedOrigin?.host ?: session.origin.substringAfter("://").substringBefore(':'),
                        port = parsedOrigin?.port ?: 443,
                        message = if (status == 401) "API Key 无效或已撤销，请重新输入" else "权限不足（403），可更换 API Key",
                        isChange = status == 403 || session.tier == "change",
                        hasSavedBinding = stillSaved,
                        certificatePem = session.trustedCertPem,
                        scheme = parsedOrigin?.scheme ?: "https",
                    )
                    updateConnection {
                        ConnectionUiState(error = if (status == 401) "节点 Key 无效或已撤销（401）" else "权限不足（403）")
                    }
                }
                "manual" -> {
                    updateConnection {
                        ConnectionUiState(error = if (status == 401) "节点 Key 无效或已撤销（401）" else "权限不足（403）")
                    }
                    refreshManualNodes()
                }
                else -> {
                    updateConnection {
                        ConnectionUiState(error = if (status == 401) "节点 Key 无效或已撤销（401）" else "权限不足（403）")
                    }
                    refreshKeys()
                }
            }
        }
    }

    fun dispose() {
        connectJobs.values.forEach { it.cancel() }
        connectJobs.clear()
    }
}

