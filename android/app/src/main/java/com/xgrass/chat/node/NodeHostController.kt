package com.xgrass.chat.node

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import com.google.gson.JsonArray
import com.google.gson.JsonObject
import com.xgrass.chat.BuildConfig
import com.xgrass.chat.data.CreatedNodeKey
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.NodeKeyMeta
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.net.Inet4Address
import java.security.SecureRandom
import java.util.Base64
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

enum class NodePhase { STOPPED, STARTING, RUNNING, STOPPING, FAILED }

/**
 * The foreground service must not [android.app.Service.stopSelf] on the
 * initial STOPPED emission: that races ACTION_START, destroys the service,
 * and [NodeHostController.requestStopNow] aborts the in-flight native start
 * so the UI waits until “本机节点启动超时”.
 */
fun shouldStopNodeHostService(phase: NodePhase, seenLive: Boolean): Boolean =
    phase == NodePhase.FAILED || (phase == NodePhase.STOPPED && seenLive)

fun isLiveNodeHostPhase(phase: NodePhase): Boolean =
    phase == NodePhase.STARTING || phase == NodePhase.RUNNING || phase == NodePhase.STOPPING

data class NodeHostState(
    val phase: NodePhase = NodePhase.STOPPED,
    val error: String? = null,
    val harnessId: String? = null,
    val origin: String? = null,
    val hostEpoch: String? = null,
    val lanAddresses: List<String> = emptyList(),
)

interface NodeControlHandler {
    fun onControlRequest(hostEpoch: String, requestId: String, requestJson: String)
    fun onControlCancel(hostEpoch: String, requestId: String)
    fun onControlRevoked(hostEpoch: String)
    fun onReleaseTask(hostEpoch: String, grantEpoch: Long, taskId: Long)
}

/**
 * Owns the single embedded Rust node lifecycle. Start/stop are serialized;
 * stale native callbacks are rejected by hostEpoch. The private management
 * credential lives only in memory for the running instance.
 */
class NodeHostController(
    context: Context,
    private val beforeStop: () -> Unit = {},
    private val onLanStatusChanged: (JsonObject?) -> Unit = {},
) {
    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val opLock = Mutex()
    private val stopRequested = AtomicBoolean(false)
    private val connectivity = appContext.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    private val lanPublisher = LanPublisher(appContext)
    private val networkAddresses = ConcurrentHashMap<Int, List<String>>()
    private var networkCallback: ConnectivityManager.NetworkCallback? = null

    @Volatile private var ready: EmbeddedReady? = null
    @Volatile private var manageToken: String? = null
    @Volatile private var management: NodeManagementClient? = null
    @Volatile private var nodeName: String = "Xgrass Phone"

    private val _state = MutableStateFlow(NodeHostState())
    val state: StateFlow<NodeHostState> = _state
    private val _lanStatus = MutableStateFlow<JsonObject?>(null)
    val lanStatus: StateFlow<JsonObject?> = _lanStatus
    private val _relayStatus = MutableStateFlow<JsonObject?>(null)
    val relayStatus: StateFlow<JsonObject?> = _relayStatus
    val publishState: StateFlow<LanPublishState> = lanPublisher.state

    var controlHandler: NodeControlHandler? = null

    private val callbacks = object : NativeCallbacks {
        override fun onControlRequest(hostEpoch: String, requestId: String, requestJson: String) {
            if (ready?.hostEpoch != hostEpoch) return
            controlHandler?.onControlRequest(hostEpoch, requestId, requestJson)
        }

        override fun onControlCancel(hostEpoch: String, requestId: String) {
            if (ready?.hostEpoch != hostEpoch) return
            controlHandler?.onControlCancel(hostEpoch, requestId)
        }

        override fun onControlRevoked(hostEpoch: String) {
            if (ready?.hostEpoch != hostEpoch) return
            controlHandler?.onControlRevoked(hostEpoch)
        }

        override fun onReleaseTask(hostEpoch: String, grantEpoch: Long, taskId: Long) {
            if (ready?.hostEpoch != hostEpoch) return
            controlHandler?.onReleaseTask(hostEpoch, grantEpoch, taskId)
        }
    }

    fun currentReady(): EmbeddedReady? = ready
    fun currentHostEpoch(): String? = ready?.hostEpoch
    fun isManagedOrigin(origin: String): Boolean = ready?.origin == origin

    fun start() {
        scope.launch {
            opLock.withLock {
                val current = _state.value.phase
                if (current == NodePhase.STARTING || current == NodePhase.RUNNING) return@withLock
                stopRequested.set(false)
                if (current == NodePhase.STARTING || current == NodePhase.RUNNING) return@withLock
                if (!NativeHostBridge.libraryLoaded) {
                    _state.value = NodeHostState(
                        phase = NodePhase.FAILED,
                        error = "当前安装包不包含本机节点原生库（native_library_unavailable）",
                    )
                    return@withLock
                }
                _state.value = NodeHostState(phase = NodePhase.STARTING)
                registerNetworkMonitor()
                val rootDir = File(appContext.noBackupFilesDir, "xgrass-node").apply { mkdirs() }
                if (!rootDir.isDirectory || !rootDir.canWrite()) {
                    _state.value = NodeHostState(
                        phase = NodePhase.FAILED,
                        error = "无法创建私有节点目录",
                    )
                    return@withLock
                }
                val token = randomToken()
                val addresses = combinedLanAddresses()
                val config = JsonObject().apply {
                    addProperty("rootDir", rootDir.absolutePath)
                    addProperty("manageToken", token)
                    add("lanAddresses", JsonArray().apply { addresses.forEach { add(it) } })
                    addProperty("relayWebOrigin", BuildConfig.RELAY_WEB_ORIGIN)
                    addProperty("relayNodeSuffix", BuildConfig.RELAY_NODE_HOST)
                }
                val result = withContext(Dispatchers.IO) {
                    NativeHostBridge.start(config.toString(), callbacks)
                }
                if (result is StartNativeResult.Failed) {
                    unregisterNetworkMonitor()
                    _state.value = NodeHostState(phase = NodePhase.FAILED, error = result.error)
                    return@withLock
                }
                val started = (result as StartNativeResult.Ready).ready
                if (stopRequested.get()) {
                    // Stop requested while starting: release created resources.
                    withContext(Dispatchers.IO) { NativeHostBridge.stop(started.hostEpoch) }
                    unregisterNetworkMonitor()
                    _state.value = NodeHostState(phase = NodePhase.STOPPED)
                    return@withLock
                }
                ready = started
                manageToken = token
                management = NodeManagementClient(started.origin, token, started.trustedCertPem)
                _state.value = NodeHostState(
                    phase = NodePhase.RUNNING,
                    harnessId = started.harnessId,
                    origin = started.origin,
                    hostEpoch = started.hostEpoch,
                    lanAddresses = addresses,
                )
                // Initial control projection is pushed by the AppContainer observer.
                runCatching { refreshStatusInternal() }
            }
        }
    }

    fun stop() {
        stopRequested.set(true)
        if (_state.value.phase == NodePhase.STARTING) {
            // The start coroutine observes stopRequested and stops the native instance.
            return
        }
        scope.launch {
            opLock.withLock {
                if (_state.value.phase == NodePhase.STOPPED || _state.value.phase == NodePhase.FAILED) {
                    unregisterNetworkMonitor()
                    cleanupLocal()
                    _state.value = NodeHostState(phase = NodePhase.STOPPED)
                    return@withLock
                }
                _state.value = _state.value.copy(phase = NodePhase.STOPPING)
                runCatching { beforeStop() }
                val current = ready
                if (current != null) {
                    withContext(Dispatchers.IO) { NativeHostBridge.stop(current.hostEpoch) }
                }
                cleanupLocal()
                unregisterNetworkMonitor()
                _state.value = NodeHostState(phase = NodePhase.STOPPED)
            }
        }
    }

    /** Called from service onDestroy without waiting. */
    fun requestStopNow() {
        stopRequested.set(true)
        val current = ready
        ready = null
        scope.launch {
            runCatching { beforeStop() }
            if (current != null) {
                withContext(Dispatchers.IO) { NativeHostBridge.stop(current.hostEpoch) }
            }
            cleanupLocal()
            unregisterNetworkMonitor()
            _state.value = NodeHostState(phase = NodePhase.STOPPED)
        }
    }

    private fun cleanupLocal() {
        ready = null
        manageToken = null
        management = null
        _lanStatus.value = null
        _relayStatus.value = null
        onLanStatusChanged(null)
        lanPublisher.stop()
    }

    fun retainForRetry() {
        if (_state.value.phase == NodePhase.FAILED) {
            _state.value = NodeHostState(phase = NodePhase.STOPPED)
        }
    }

    fun pushControlState(hostEpoch: String, projectionJson: String) {
        val current = ready ?: return
        if (current.hostEpoch != hostEpoch) return
        NativeHostBridge.pushControlState(hostEpoch, projectionJson)
    }

    fun cancelControlRequest(hostEpoch: String, requestId: String) {
        val current = ready ?: return
        if (current.hostEpoch != hostEpoch) return
        NativeHostBridge.cancelControlRequest(hostEpoch, requestId)
    }

    // -------------------------------------------------------------- management

    private suspend fun refreshStatusInternal() {
        val client = management ?: return
        val status = runCatching { client.status() }.getOrNull()
        if (status != null) {
            val name = status.get("harness_name")?.takeIf { it.isJsonPrimitive }?.asString
            if (!name.isNullOrBlank()) nodeName = name
            status.get("lan")?.takeIf { it.isJsonObject }?.asJsonObject?.let { applyLanStatus(it) }
            status.get("relay")?.takeIf { it.isJsonObject }?.asJsonObject?.let { _relayStatus.value = it }
        } else {
            runCatching { client.lanStatus() }.getOrNull()?.let { applyLanStatus(it) }
        }
        refreshLanPublisher()
    }

    private fun applyLanStatus(status: JsonObject) {
        _lanStatus.value = status
        onLanStatusChanged(status)
    }

    private fun refreshLanPublisher() {
        val current = ready ?: return
        val status = _lanStatus.value ?: return
        val enabled = status.get("enabled")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val listening = status.get("listening")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val port = runCatching { status.get("port")?.asInt ?: 0 }.getOrDefault(0)
        val addresses = runCatching {
            status.getAsJsonArray("addresses")?.mapNotNull { it.takeIf { e -> e.isJsonPrimitive }?.asString } ?: emptyList()
        }.getOrDefault(emptyList())
        lanPublisher.sync(enabled && listening, current.harnessId, nodeName, port, addresses)
    }

    suspend fun refreshStatus(): JsonObject? {
        val client = management ?: return null
        return withContext(Dispatchers.IO) {
            val status = runCatching { client.status() }.getOrNull()
            if (status != null) {
                val name = status.get("harness_name")?.takeIf { it.isJsonPrimitive }?.asString
                if (!name.isNullOrBlank()) nodeName = name
                status.get("lan")?.takeIf { it.isJsonObject }?.asJsonObject?.let { applyLanStatus(it) }
                status.get("relay")?.takeIf { it.isJsonObject }?.asJsonObject?.let { _relayStatus.value = it }
                refreshLanPublisher()
            }
            status
        }
    }

    suspend fun refreshLanStatus(): JsonObject? {
        val client = management ?: return null
        return withContext(Dispatchers.IO) {
            val view = runCatching { client.lanStatus() }.getOrNull()
            if (view != null) applyLanStatus(view)
            refreshLanPublisher()
            view
        }
    }

    suspend fun setLanEnabled(enabled: Boolean): Result<JsonObject> {
        val client = management ?: return Result.failure(IllegalStateException("本机节点未运行"))
        return withContext(Dispatchers.IO) {
            runCatching {
                val view = client.setLan(enabled)
                applyLanStatus(view)
                refreshLanPublisher()
                view
            }
        }
    }

    suspend fun refreshRelayStatus(): JsonObject? {
        val client = management ?: return null
        return withContext(Dispatchers.IO) {
            runCatching { client.relayStatus() }.getOrNull()?.also { _relayStatus.value = it }
        }
    }

    suspend fun setRelayEnabled(enabled: Boolean): Result<JsonObject> {
        val client = management ?: return Result.failure(IllegalStateException("本机节点未运行"))
        return withContext(Dispatchers.IO) {
            runCatching {
                client.setRelay(enabled).also { _relayStatus.value = it }
            }
        }
    }

    suspend fun listKeys(): Result<List<NodeKeyMeta>> {
        val client = management ?: return Result.failure(IllegalStateException("本机节点未运行"))
        return withContext(Dispatchers.IO) { runCatching { client.listKeys() } }
    }

    suspend fun createKey(name: String): Result<CreatedNodeKey> {
        val client = management ?: return Result.failure(IllegalStateException("本机节点未运行"))
        return withContext(Dispatchers.IO) { runCatching { client.createKey(name) } }
    }

    suspend fun revokeKey(id: String): Result<Unit> {
        val client = management ?: return Result.failure(IllegalStateException("本机节点未运行"))
        return withContext(Dispatchers.IO) { runCatching { client.revokeKey(id) } }
    }

    suspend fun bindToServer(serverUrl: String, sessionToken: String, name: String): Result<JsonObject> {
        val client = management ?: return Result.failure(IllegalStateException("本机节点未运行"))
        return withContext(Dispatchers.IO) {
            runCatching {
                val result = client.loginServer(serverUrl, sessionToken, name)
                refreshStatusInternal()
                result
            }
        }
    }

    suspend fun pushRelayServerPolicy() {
        // Relay manager reads Server status on its own loop; nothing extra needed.
    }

    // ---------------------------------------------------------- network/LAN IP

    private fun registerNetworkMonitor() {
        if (networkCallback != null) return
        val request = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
            .build()
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                runCatching {
                    val lp = connectivity.getLinkProperties(network)
                    networkAddresses[network.hashCode()] = lanIpsFrom(lp)
                }
                notifyLanAddressesChanged()
            }

            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                networkAddresses[network.hashCode()] = lanIpsFrom(linkProperties)
                notifyLanAddressesChanged()
            }

            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                if (!capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                    !capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
                ) {
                    networkAddresses.remove(network.hashCode())
                    notifyLanAddressesChanged()
                }
            }

            override fun onLost(network: Network) {
                networkAddresses.remove(network.hashCode())
                notifyLanAddressesChanged()
            }

            override fun onUnavailable() {
                notifyLanAddressesChanged()
            }
        }
        networkCallback = callback
        runCatching { connectivity.requestNetwork(request, callback) }
            .onFailure { networkCallback = null }
    }

    private fun unregisterNetworkMonitor() {
        val callback = networkCallback ?: return
        networkCallback = null
        networkAddresses.clear()
        runCatching { connectivity.unregisterNetworkCallback(callback) }
    }

    private fun lanIpsFrom(lp: LinkProperties?): List<String> {
        if (lp == null) return emptyList()
        return lp.linkAddresses.mapNotNull { link ->
            val address = link.address
            if (address is Inet4Address && !address.isLoopbackAddress && !address.isLinkLocalAddress) {
                address.hostAddress
            } else null
        }.distinct()
    }

    private fun combinedLanAddresses(): List<String> {
        // Include current active network properties even before a callback fires.
        val out = LinkedHashSet<String>()
        networkAddresses.values.forEach { out.addAll(it) }
        if (out.isEmpty()) {
            runCatching {
                val active = connectivity.activeNetwork
                val caps = connectivity.getNetworkCapabilities(active)
                val lp = connectivity.getLinkProperties(active)
                if (caps != null && (caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
                        caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET))
                ) {
                    out.addAll(lanIpsFrom(lp))
                }
            }
        }
        return out.toList()
    }

    private fun notifyLanAddressesChanged() {
        val addresses = combinedLanAddresses()
        _state.value = _state.value.copy(lanAddresses = addresses)
        val current = ready ?: return
        scope.launch {
            withContext(Dispatchers.IO) {
                NativeHostBridge.updateLan(current.hostEpoch, addresses.joinToString(","))
            }
            runCatching { refreshLanStatus() }
        }
    }

    private fun randomToken(): String {
        val bytes = ByteArray(32)
        SecureRandom().nextBytes(bytes)
        return Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
    }
}
