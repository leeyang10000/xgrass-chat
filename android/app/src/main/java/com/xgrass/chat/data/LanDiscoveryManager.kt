package com.xgrass.chat.data

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import com.xgrass.chat.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.net.Inet4Address
import java.util.ArrayDeque
import java.util.Locale
import java.util.concurrent.TimeUnit

/** Service type advertised by the Host (mdns-sd) and returned by Android NSD callbacks. */
const val XGRASS_SERVICE_TYPE = "_xgrass-harness._tcp.local."

/** Browse type passed to NsdManager.discoverServices: Android NSD rejects the `.local.` suffix. */
const val XGRASS_NSD_BROWSE_TYPE = "_xgrass-harness._tcp."

/**
 * Normalizes NSD service types by ignoring case, trailing dots and an optional
 * `.local` suffix, so browsing `_xgrass-harness._tcp.` matches callbacks that
 * return `_xgrass-harness._tcp.local.`.
 */
fun matchesNsdServiceType(
    serviceType: String?,
    expected: String = XGRASS_NSD_BROWSE_TYPE,
): Boolean {
    fun normalize(value: String?): String {
        var normalized = value?.trim().orEmpty().lowercase(Locale.ROOT).trimEnd('.')
        if (normalized.endsWith(".local")) {
            normalized = normalized.removeSuffix(".local").trimEnd('.')
        }
        return normalized
    }
    val actual = normalize(serviceType)
    return actual.isNotEmpty() && actual == normalize(expected)
}

data class LanDiscoveryState(
    val started: Boolean = false,
    val scanning: Boolean = false,
    val rows: List<LanRow> = emptyList(),
    val error: String? = null,
    val permissionDenied: Boolean = false,
    val networkAvailable: Boolean = true,
    val networkLabel: String = "",
    val everResolved: Boolean = false,
    val emulatorNetwork: Boolean = false,
)

/**
 * Continuous Android NSD/mDNS discovery for the Host's _xgrass-harness._tcp.local. service.
 * Android NSD only accepts `_xgrass-harness._tcp.` for browsing (the system appends `.local`),
 * while callbacks report `.local` variants that are matched by [matchesNsdServiceType].
 * Incremental by harness id, keeps lost rows for 5s, invalidates old network
 * callbacks on Wi-Fi changes, and shares one discovery session across callers.
 */
class LanDiscoveryManager(
    context: Context,
    private val store: SecureStore,
) {
    private val appContext = context.applicationContext
    private val nsd = appContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val connectivity = appContext.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    private val wifi = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    private val mainHandler = Handler(Looper.getMainLooper())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private val registry = LanRegistry()
    private val owners = HashSet<String>()
    private val resolveQueue = ArrayDeque<Pair<NsdServiceInfo, String>>()
    private val serviceToHarness = HashMap<String, String>()
    private val generation = java.util.concurrent.atomic.AtomicLong(0)

    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private var listenerStopping = false
    private var pendingStart = false
    private var resolving = false
    private var multicastLock: WifiManager.MulticastLock? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var graceJob: Job? = null
    private var retryJob: Job? = null
    private var hostProbeJob: Job? = null
    private var emulatorHostRow: LanRow? = null
    private var retryAttempt = 0
    private var foregroundOwner: String? = null
    private val hostProbeClient = OkHttpClient.Builder()
        .followRedirects(false)
        .followSslRedirects(false)
        .connectTimeout(1500, TimeUnit.MILLISECONDS)
        .readTimeout(1500, TimeUnit.MILLISECONDS)
        .callTimeout(2500, TimeUnit.MILLISECONDS)
        .build()

    private val _state = MutableStateFlow(LanDiscoveryState())
    val state: StateFlow<LanDiscoveryState> = _state

    /** Start (or join) the shared discovery session for a caller (panel/account picker). */
    fun start(owner: String, foreground: Boolean = false) {
        owners.add(owner)
        if (foreground) foregroundOwner = owner
        val emulator = isDebugEmulator()
        if (!hasNearbyWifiPermission() && !emulator) {
            if (!_state.value.started || !_state.value.permissionDenied) reportPermissionDenied()
            return
        }
        if (_state.value.started && !_state.value.permissionDenied) {
            startHostProbeIfNeeded()
            if (hasNearbyWifiPermission() && discoveryListener == null && !pendingStart) {
                startNsdBrowse(clear = false)
            }
            return
        }
        _state.value = LanDiscoveryState(
            started = true,
            scanning = true,
            networkAvailable = true,
            emulatorNetwork = emulator,
        )
        registerNetworkCallback()
        acquireMulticastLock()
        startHostProbeIfNeeded()
        if (hasNearbyWifiPermission()) startNsdBrowse(clear = true)
    }

    private fun isDebugEmulator(): Boolean =
        BuildConfig.DEBUG && isEmulatorDevice(
            fingerprint = Build.FINGERPRINT,
            model = Build.MODEL,
            manufacturer = Build.MANUFACTURER,
            hardware = Build.HARDWARE,
            product = Build.PRODUCT,
        )

    private fun hasNearbyWifiPermission(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            appContext.checkSelfPermission(Manifest.permission.NEARBY_WIFI_DEVICES) ==
            PackageManager.PERMISSION_GRANTED

    /** Android 13+ nearby Wi-Fi permission missing: show the denied state without starting NSD or retrying. */
    private fun reportPermissionDenied() {
        retryJob?.cancel(); retryJob = null
        pendingStart = false
        if (discoveryListener != null) stopCurrentDiscoveryListener()
        _state.value = _state.value.copy(
            started = true,
            scanning = false,
            error = null,
            permissionDenied = true,
            emulatorNetwork = isDebugEmulator(),
            rows = mergedRows(),
        )
        if (isDebugEmulator()) startHostProbeIfNeeded()
    }

    fun stop(owner: String) {
        owners.remove(owner)
        if (foregroundOwner == owner) foregroundOwner = null
        if (owners.isNotEmpty()) return
        stopInternal()
    }

    /** Foreground/background transitions: panel close/background stops scanning and callbacks. */
    fun setForeground(owner: String, foreground: Boolean) {
        if (foreground) {
            foregroundOwner = owner
            if (owner !in owners) start(owner, foreground = true)
            if (!_state.value.scanning || _state.value.error != null) requestRefresh()
        } else {
            if (foregroundOwner == owner) foregroundOwner = null
            if (owners.remove(owner)) {
                if (owners.isEmpty()) stopInternal()
            }
        }
    }

    /** Manual refresh/retry: never runs a second concurrent browse. */
    fun requestRefresh() {
        if (!_state.value.started) return
        val emulator = isDebugEmulator()
        if (!hasNearbyWifiPermission() && !emulator) {
            reportPermissionDenied()
            return
        }
        if (emulator) {
            hostProbeJob?.cancel()
            hostProbeJob = null
        }
        startHostProbeIfNeeded()
        if (!hasNearbyWifiPermission()) return
        if (!_state.value.networkAvailable) {
            // Re-check connectivity; network callback will resume discovery.
            refreshNetworkAvailability()
            return
        }
        if (_state.value.permissionDenied) {
            // Permission was granted after a denied state: re-arm session resources.
            _state.value = _state.value.copy(permissionDenied = false, scanning = true, error = null)
            registerNetworkCallback()
            acquireMulticastLock()
        }
        retryJob?.cancel()
        retryJob = null
        retryAttempt = 0
        startNsdBrowse(clear = false)
    }

    private fun stopInternal() {
        retryJob?.cancel(); retryJob = null
        graceJob?.cancel(); graceJob = null
        hostProbeJob?.cancel(); hostProbeJob = null
        emulatorHostRow = null
        stopNsdBrowse()
        unregisterNetworkCallback()
        releaseMulticastLock()
        retryAttempt = 0
        pendingStart = false
        generation.incrementAndGet()
        registry.clear()
        resolveQueue.clear()
        serviceToHarness.clear()
        _state.value = LanDiscoveryState(started = false)
    }

    private fun acquireMulticastLock() {
        if (multicastLock?.isHeld == true) return
        runCatching {
            val lock = wifi?.createMulticastLock("xgrass-mdns") ?: return
            lock.setReferenceCounted(false)
            lock.acquire()
            multicastLock = lock
        }
    }

    private fun releaseMulticastLock() {
        runCatching { multicastLock?.let { if (it.isHeld) it.release() } }
        multicastLock = null
    }

    private fun registerNetworkCallback() {
        if (networkCallback != null) return
        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = refreshNetworkAvailability()
            override fun onLost(network: Network) = refreshNetworkAvailability()
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) = refreshNetworkAvailability()
        }
        runCatching { connectivity.registerDefaultNetworkCallback(cb) }
        networkCallback = cb
        refreshNetworkAvailability()
    }

    private fun unregisterNetworkCallback() {
        networkCallback?.let { runCatching { connectivity.unregisterNetworkCallback(it) } }
        networkCallback = null
    }

    private fun refreshNetworkAvailability() {
        if (!_state.value.started) return
        val network = connectivity.activeNetwork
        val caps = if (network != null) connectivity.getNetworkCapabilities(network) else null
        val hasInternet = caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
        val isLan = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true ||
            caps?.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) == true
        val emulator = isDebugEmulator()
        val label = when {
            emulator && !isLan -> "模拟器网络"
            caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true -> "Wi-Fi"
            caps?.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) == true -> "以太网"
            caps?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true -> "移动网络"
            else -> ""
        }
        val available = lanDiscoveryNetworkAvailable(hasInternet, isLan, emulator)
        val previous = _state.value.networkAvailable
        if (!available) {
            if (_state.value.networkAvailable || _state.value.rows.isNotEmpty()) {
                // New network: invalidate old callbacks, candidates and pending resolutions.
                generation.incrementAndGet()
                stopNsdBrowse()
                registry.clear()
                resolveQueue.clear()
                serviceToHarness.clear()
                resolveState = ResolveState()
                _state.value = _state.value.copy(
                    rows = mergedRows(),
                    scanning = false,
                    networkAvailable = false,
                    networkLabel = label,
                    emulatorNetwork = emulator,
                    error = null,
                )
            }
            return
        }
        if (previous != available || _state.value.networkLabel != label) {
            // Switching Wi-Fi invalidates old callbacks and restarts fresh discovery.
            generation.incrementAndGet()
            stopNsdBrowse()
            if (previous != available) {
                registry.clear()
                resolveQueue.clear()
                serviceToHarness.clear()
                resolveState = ResolveState()
            }
            _state.value = _state.value.copy(
                rows = mergedRows(),
                networkAvailable = true,
                networkLabel = label,
                emulatorNetwork = emulator,
            )
            startHostProbeIfNeeded()
            if (hasNearbyWifiPermission()) startNsdBrowse(clear = previous != available)
        }
    }

    private var resolveState = ResolveState()

    private data class ResolveState(val resolving: Boolean = false)

    private fun startNsdBrowse(clear: Boolean) {
        if (!hasNearbyWifiPermission()) {
            reportPermissionDenied()
            return
        }
        val gen = generation.incrementAndGet()
        retryJob?.cancel()
        retryJob = null
        resolveState = ResolveState()
        resolveQueue.clear()
        if (clear) {
            registry.clear()
            serviceToHarness.clear()
            _state.value = _state.value.copy(rows = emptyList(), everResolved = false)
        }
        pendingStart = true
        if (discoveryListener == null) {
            launchNsdBrowse(gen)
        } else {
            // NsdManager rejects a start racing the previous stop; wait for its stop callback first.
            stopCurrentDiscoveryListener()
        }
    }

    private fun launchNsdBrowse(gen: Long) {
        pendingStart = false
        listenerStopping = false
        if (!hasNearbyWifiPermission()) {
            reportPermissionDenied()
            return
        }
        try {
            val listener = object : NsdManager.DiscoveryListener {
                override fun onDiscoveryStarted(regType: String) {
                    if (discoveryListener !== this) return
                    if (generation.get() != gen || pendingStart || listenerStopping) return
                    retryAttempt = 0
                    _state.value = _state.value.copy(
                        scanning = true, error = null, permissionDenied = false,
                        rows = registry.snapshot(),
                    )
                }

                override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                    if (discoveryListener !== this) return
                    if (generation.get() != gen || pendingStart || listenerStopping) return
                    if (!matchesNsdServiceType(serviceInfo.serviceType)) return
                    resolveQueue.add(serviceInfo to gen.toString())
                    runNextResolve()
                }

                override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                    if (discoveryListener !== this) return
                    if (generation.get() != gen || pendingStart || listenerStopping) return
                    val id = serviceToHarness.remove(serviceInfo.serviceName)
                    if (id != null) {
                        registry.onLost(id, System.currentTimeMillis())
                        publishRows()
                        scheduleGraceTick(gen)
                    }
                }

                override fun onDiscoveryStopped(serviceType: String) {
                    if (discoveryListener !== this) return
                    discoveryListener = null
                    listenerStopping = false
                    if (pendingStart) {
                        launchNsdBrowse(generation.get())
                    } else if (generation.get() == gen) {
                        _state.value = _state.value.copy(scanning = false)
                    }
                }

                override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                    if (discoveryListener !== this) return
                    discoveryListener = null
                    listenerStopping = false
                    val wantNext = pendingStart
                    pendingStart = false
                    if (errorCode == NsdManager.FAILURE_ALREADY_ACTIVE) {
                        // Not fatal: stop any lingering old session and retry promptly.
                        runCatching { nsd.stopServiceDiscovery(this) }
                        scheduleAlreadyActiveRetry()
                        return
                    }
                    if (wantNext) {
                        launchNsdBrowse(generation.get())
                        return
                    }
                    if (generation.get() != gen) return
                    handleDiscoveryFailure(gen, discoveryErrorText(errorCode))
                }

                override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                    if (discoveryListener !== this) return
                    discoveryListener = null
                    listenerStopping = false
                    if (pendingStart) {
                        launchNsdBrowse(generation.get())
                    }
                }
            }
            discoveryListener = listener
            nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
            _state.value = _state.value.copy(scanning = true, permissionDenied = false, error = null)
        } catch (e: SecurityException) {
            discoveryListener = null
            listenerStopping = false
            pendingStart = false
            handleDiscoveryFailure(gen, "缺少局域网发现权限", permissionDenied = true)
        } catch (e: Throwable) {
            discoveryListener = null
            listenerStopping = false
            pendingStart = false
            handleDiscoveryFailure(gen, "局域网发现异常：${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun scheduleAlreadyActiveRetry() {
        if (owners.isEmpty()) return
        if (!_state.value.started || !_state.value.networkAvailable) return
        retryJob?.cancel()
        retryJob = scope.launch {
            delay(250)
            retryJob = null
            if (_state.value.started && _state.value.networkAvailable && owners.isNotEmpty()) {
                startNsdBrowse(clear = false)
            }
        }
    }

    private fun handleDiscoveryFailure(gen: Long, message: String, permissionDenied: Boolean = false) {
        if (generation.get() != gen) return
        discoveryListener = null
        listenerStopping = false
        pendingStart = false
        _state.value = _state.value.copy(
            scanning = false,
            error = message,
            permissionDenied = permissionDenied,
            rows = mergedRows(),
        )
        if (permissionDenied) {
            retryJob?.cancel()
            retryJob = null
            return
        }
        if (owners.isEmpty()) return
        if (!_state.value.networkAvailable) return
        retryJob?.cancel()
        val delayMs = minOf(30_000L, 1000L shl minOf(retryAttempt, 5))
        retryAttempt += 1
        retryJob = scope.launch {
            delay(delayMs)
            retryJob = null
            if (_state.value.started && _state.value.networkAvailable && hasNearbyWifiPermission()) {
                startNsdBrowse(clear = false)
            }
        }
    }

    private fun discoveryErrorText(errorCode: Int): String = when (errorCode) {
        0 -> "系统局域网发现服务不可用（错误 0）"
        1 -> "局域网发现请求被拒绝（错误 1）"
        3 -> "局域网发现已在运行（错误 3）"
        else -> "无法启动局域网发现（错误 $errorCode）"
    }

    private fun stopNsdBrowse() {
        pendingStart = false
        stopCurrentDiscoveryListener()
        resolveState = ResolveState()
        resolveQueue.clear()
    }

    private fun stopCurrentDiscoveryListener() {
        val listener = discoveryListener ?: return
        if (listenerStopping) return
        listenerStopping = true
        runCatching { nsd.stopServiceDiscovery(listener) }.onFailure {
            discoveryListener = null
            listenerStopping = false
            if (pendingStart) {
                launchNsdBrowse(generation.get())
            }
        }
    }

    private fun runNextResolve() {
        if (resolveState.resolving) return
        val next = resolveQueue.poll() ?: return
        val (info, genText) = next
        val gen = genText.toLongOrNull() ?: return
        if (generation.get() != gen) return
        resolveState = ResolveState(resolving = true)
        try {
            nsd.resolveService(info, object : NsdManager.ResolveListener {
                override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                    if (gen == generation.get()) {
                        resolveState = ResolveState()
                        runNextResolve()
                    }
                }

                override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                    if (gen == generation.get()) {
                        handleResolved(serviceInfo)
                        resolveState = ResolveState()
                        runNextResolve()
                    }
                }
            })
        } catch (e: Throwable) {
            resolveState = ResolveState()
            if (gen == generation.get()) runNextResolve()
        }
    }

    private fun handleResolved(info: NsdServiceInfo) {
        val attrs = info.attributes ?: emptyMap()
        val id = attrs["id"]?.toString(Charsets.UTF_8)?.trim().orEmpty()
        if (id.isEmpty()) return
        val port = info.port
        if (port <= 0 || port > 65535) return
        val name = attrs["name"]?.toString(Charsets.UTF_8)?.trim().orEmpty().ifEmpty { "Xgrass Node" }
        val ver = attrs["ver"]?.toString(Charsets.UTF_8)?.trim().orEmpty()
        val host = preferredHost(info)
        if (host.isEmpty()) return
        serviceToHarness[info.serviceName] = id
        val accepted = registry.onResolved(id, name, ver, host, port)
        if (accepted) {
            _state.value = _state.value.copy(everResolved = true)
        }
        publishRows()
        scheduleGraceTick(generation.get())
    }

    private fun preferredHost(info: NsdServiceInfo): String {
        @Suppress("DEPRECATION")
        val addresses = info.host?.hostAddress?.let { listOf(it) } ?: emptyList()
        val v4 = ArrayList<String>()
        for (addr in addresses) {
            val parsed = runCatching { java.net.InetAddress.getByName(addr) }.getOrNull()
            if (parsed is Inet4Address && isRoutableIpv4(parsed)) v4.add(parsed.hostAddress.orEmpty())
        }
        v4.firstOrNull()?.let { return it }
        val hostname = info.host?.hostName?.trimEnd('.')?.lowercase(Locale.ROOT).orEmpty()
        return hostname
    }

    private fun isRoutableIpv4(ip: Inet4Address): Boolean =
        !ip.isLoopbackAddress && !ip.isAnyLocalAddress && !ip.isLinkLocalAddress &&
            !ip.isMulticastAddress && ip.address.last().toInt() and 0xff != 255

    private fun mergedRows(): List<LanRow> {
        val nsd = registry.snapshot()
        val extra = emulatorHostRow ?: return nsd
        if (nsd.any { it.host.equals(extra.host, ignoreCase = true) && it.port == extra.port }) return nsd
        return listOf(extra) + nsd
    }

    private fun publishRows() {
        _state.value = _state.value.copy(rows = mergedRows(), emulatorNetwork = isDebugEmulator())
    }

    private fun startHostProbeIfNeeded() {
        if (!isDebugEmulator()) return
        if (hostProbeJob != null) return
        hostProbeJob = scope.launch {
            while (isActive && _state.value.started) {
                val found = withContext(Dispatchers.IO) { probeEmulatorHost() }
                if (!isActive) return@launch
                val previous = emulatorHostRow
                emulatorHostRow = found
                if (found != previous) publishRows()
                delay(EMULATOR_PROBE_INTERVAL_MS)
            }
        }
    }

    private fun probeEmulatorHost(): LanRow? {
        for (origin in emulatorHostProbeOrigins()) {
            val found = runCatching {
                val request = Request.Builder().url("$origin/api/meta").get().build()
                hostProbeClient.newCall(request).execute().use { response ->
                    looksLikeHarnessProbeStatus(response.code)
                }
            }.getOrDefault(false)
            if (found) return emulatorHostLanRow(origin)
        }
        return null
    }

    private fun scheduleGraceTick(gen: Long) {
        graceJob?.cancel()
        graceJob = scope.launch {
            delay(5000)
            if (generation.get() != gen) return@launch
            registry.tick(System.currentTimeMillis(), 5000)
            publishRows()
        }
    }

    fun dispose() {
        owners.clear()
        stopInternal()
        scope.cancel()
    }

    companion object {
        /** Android NSD browse type (no `.local.`); Host still advertises [XGRASS_SERVICE_TYPE]. */
        const val SERVICE_TYPE = XGRASS_NSD_BROWSE_TYPE
        /** Emulator host probe is an active probe and refreshes every 30 seconds. */
        const val EMULATOR_PROBE_INTERVAL_MS = 30_000L
    }
}

private fun CoroutineScope.cancel() {
    (coroutineContext[Job])?.cancel()
}

