package top.xgrass.chat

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
import java.util.ArrayDeque

/**
 * Continuous Android NSD/mDNS discovery for the Host's
 * `_xgrass-harness._tcp.local.` service. Discovery yields only clues; never
 * sends API keys. All callbacks are serialized on the main looper.
 */
class NativeDiscovery(
    context: Context,
    private val requestPermission: (Array<String>, Int, (Boolean) -> Unit) -> Unit,
    private val emit: (Map<String, Any?>) -> Unit,
) {
    private val appContext = context.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val nsd = appContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val connectivity = appContext.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    private val wifi = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    private val prefs = appContext.getSharedPreferences("xgrass_native", Context.MODE_PRIVATE)

    private var running = false
    private var browsing = false
    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private val resolveQueue = ArrayDeque<NsdServiceInfo>()
    private var resolving: NsdServiceInfo? = null
    private val serviceToHarness = HashMap<String, String>()
    private val serviceToOrigin = HashMap<String, String>()
    private val harnessOrigins = HashMap<String, String>()
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var lastNetworkAvailable: Boolean? = null
    private var permissionPending = false

    private fun post(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else mainHandler.post(block)
    }

    private fun hasPermission(): Boolean =
        Build.VERSION.SDK_INT < 33 ||
            appContext.checkSelfPermission(Manifest.permission.NEARBY_WIFI_DEVICES) == PackageManager.PERMISSION_GRANTED

    fun start() {
        post {
            if (running) return@post
            running = true
            if (!hasPermission()) {
                handlePermissionDeniedOrRequest()
                return@post
            }
            registerNetworkCallback()
            acquireMulticastLock()
            val available = isNetworkAvailable()
            emitNetwork(available)
            if (available) startNsd()
        }
    }

    private fun handlePermissionDeniedOrRequest() {
        emit(mapOf("type" to "permission", "granted" to false))
        if (permissionPending) return
        if (prefs.getBoolean("discovery_requested", false)) return
        prefs.edit().putBoolean("discovery_requested", true).apply()
        permissionPending = true
        requestPermission(arrayOf(Manifest.permission.NEARBY_WIFI_DEVICES), REQUEST_NEARBY_WIFI) { granted ->
            post {
                permissionPending = false
                if (!running) return@post
                if (!granted || !hasPermission()) {
                    emit(mapOf("type" to "permission", "granted" to false))
                    return@post
                }
                registerNetworkCallback()
                acquireMulticastLock()
                val available = isNetworkAvailable()
                emitNetwork(available)
                if (available) startNsd()
            }
        }
    }

    fun stop() {
        post { stopInternal(emitClear = true) }
    }

    private fun stopInternal(emitClear: Boolean) {
        running = false
        stopNsd()
        releaseMulticastLock()
        unregisterNetworkCallback()
        serviceToHarness.clear()
        serviceToOrigin.clear()
        harnessOrigins.clear()
        resolveQueue.clear()
        resolving = null
        if (emitClear) emit(mapOf("type" to "clear"))
    }

    private fun stopNsd() {
        val listener = discoveryListener
        discoveryListener = null
        browsing = false
        if (listener != null) {
            runCatching { nsd.stopServiceDiscovery(listener) }
        }
        resolveQueue.clear()
        resolving = null
    }

    private fun startNsd() {
        if (browsing || discoveryListener != null || !running) return
        if (!hasPermission()) {
            handlePermissionDeniedOrRequest()
            return
        }
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) {
                post {
                    if (discoveryListener !== this) return@post
                    browsing = true
                }
            }

            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                post {
                    if (discoveryListener !== this) return@post
                    if (!matchesServiceType(serviceInfo.serviceType)) return@post
                    resolveQueue.addLast(serviceInfo)
                    resolveNext()
                }
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                post {
                    if (discoveryListener !== this) return@post
                    val serviceName = serviceInfo.serviceName.orEmpty()
                    val harnessId = serviceToHarness.remove(serviceName)
                    serviceToOrigin.remove(serviceName)
                    if (harnessId != null && serviceToHarness.values.none { it == harnessId }) {
                        harnessOrigins.remove(harnessId)
                        emit(mapOf("type" to "lost", "harnessId" to harnessId))
                    }
                }
            }

            override fun onDiscoveryStopped(serviceType: String?) {
                post {
                    if (discoveryListener !== this) return@post
                    browsing = false
                }
            }

            override fun onStartDiscoveryFailed(serviceType: String?, errorCode: Int) {
                post {
                    if (discoveryListener !== this) return@post
                    runCatching { nsd.stopServiceDiscovery(this) }
                    discoveryListener = null
                    browsing = false
                    emit(mapOf("type" to "error", "message" to "discovery_start_failed_$errorCode"))
                }
            }

            override fun onStopDiscoveryFailed(serviceType: String?, errorCode: Int) {
                post {
                    if (discoveryListener !== this) return@post
                    runCatching { nsd.stopServiceDiscovery(this) }
                    discoveryListener = null
                    browsing = false
                }
            }
        }
        discoveryListener = listener
        runCatching {
            nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
        }.onFailure { error ->
            discoveryListener = null
            browsing = false
            emit(mapOf("type" to "error", "message" to (error.message ?: "discovery_start_failed")))
        }
    }

    private fun resolveNext() {
        if (resolving != null) return
        val info = resolveQueue.pollFirst() ?: return
        resolving = info
        val listener = object : NsdManager.ResolveListener {
            override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                post {
                    if (resolving === serviceInfo) resolving = null
                    resolveNext()
                }
            }

            override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                post {
                    if (resolving === serviceInfo) resolving = null
                    handleResolved(serviceInfo)
                    resolveNext()
                }
            }
        }
        runCatching { nsd.resolveService(info, listener) }.onFailure {
            resolving = null
            resolveNext()
        }
    }

    private fun handleResolved(info: NsdServiceInfo) {
        val attrs = info.attributes ?: emptyMap()
        val harnessId = attrs["id"]?.toString(Charsets.UTF_8)?.trim().orEmpty()
        if (harnessId.isEmpty()) return
        val port = info.port
        if (port <= 0 || port > 65535) return
        val candidates = ArrayList<String?>()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            runCatching { info.hostAddresses?.forEach { candidates.add(it?.hostAddress) } }
        }
        @Suppress("DEPRECATION")
        val legacy = info.host
        if (legacy != null) candidates.add(legacy.hostAddress)
        val host = candidates.firstNotNullOfOrNull { parseUsableLanIpv4(it) } ?: return
        val name = attrs["name"]?.toString(Charsets.UTF_8)?.trim().orEmpty().ifEmpty { "Xgrass Node" }
        val version = attrs["ver"]?.toString(Charsets.UTF_8)?.trim().orEmpty()
        val origin = "https://$host:$port"
        val previousOrigin = harnessOrigins[harnessId]
        val conflict = previousOrigin != null && previousOrigin != origin
        harnessOrigins[harnessId] = origin
        serviceToHarness[info.serviceName.orEmpty()] = harnessId
        serviceToOrigin[info.serviceName.orEmpty()] = origin
        emit(
            mapOf(
                "type" to "row",
                "harnessId" to harnessId,
                "name" to name,
                "version" to version,
                "host" to host,
                "port" to port,
                "scheme" to "https",
                "conflict" to conflict,
                "skipIdentityCheck" to false,
            ),
        )
    }

    private fun registerNetworkCallback() {
        if (networkCallback != null) return
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                post { refreshNetworkState() }
            }

            override fun onLost(network: Network) {
                post { refreshNetworkState() }
            }

            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                post { refreshNetworkState() }
            }
        }
        if (runCatching { connectivity.registerDefaultNetworkCallback(callback) }.isSuccess) {
            networkCallback = callback
        }
    }

    private fun unregisterNetworkCallback() {
        val callback = networkCallback
        networkCallback = null
        if (callback != null) {
            runCatching { connectivity.unregisterNetworkCallback(callback) }
        }
    }

    private fun isNetworkAvailable(): Boolean {
        val network = connectivity.activeNetwork ?: return false
        val caps = connectivity.getNetworkCapabilities(network) ?: return false
        return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) ||
            caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_LOCAL_NETWORK)
    }

    private fun refreshNetworkState() {
        if (!running) return
        val available = isNetworkAvailable()
        emitNetwork(available)
        if (available) {
            if (hasPermission() && !browsing && discoveryListener == null) startNsd()
        } else {
            stopNsd()
        }
    }

    private fun emitNetwork(available: Boolean) {
        if (lastNetworkAvailable == available) return
        lastNetworkAvailable = available
        emit(mapOf("type" to "network", "available" to available))
    }

    private fun acquireMulticastLock() {
        if (multicastLock != null) return
        val w = wifi ?: return
        runCatching {
            val lock = w.createMulticastLock("xgrass-nsd")
            lock.setReferenceCounted(false)
            lock.acquire()
            multicastLock = lock
        }
    }

    private fun releaseMulticastLock() {
        val lock = multicastLock
        multicastLock = null
        if (lock != null) {
            runCatching {
                if (lock.isHeld) lock.release()
            }
        }
    }

    private fun matchesServiceType(raw: String?): Boolean {
        val normalized = raw?.trim()?.lowercase()?.trimEnd('.') ?: return false
        return normalized == "_xgrass-harness._tcp" ||
            normalized == "_xgrass-harness._tcp.local"
    }

    companion object {
        private const val SERVICE_TYPE = "_xgrass-harness._tcp."
        private const val REQUEST_NEARBY_WIFI = 4302

        fun parseUsableLanIpv4(raw: String?): String? {
            val trimmed = raw?.trim().orEmpty()
            val parts = trimmed.split('.')
            if (parts.size != 4) return null
            val octets = IntArray(4)
            for (index in 0..3) {
                val part = parts[index]
                if (part.isEmpty() || part.length > 3 || part.any { !it.isDigit() }) return null
                if (part.length > 1 && part.startsWith('0')) return null
                val value = part.toIntOrNull() ?: return null
                if (value !in 0..255) return null
                octets[index] = value
            }
            val first = octets[0]
            val second = octets[1]
            if (first == 0 || first == 127 || first >= 224) return null
            if (first == 169 && second == 254) return null
            if (first == 100 && second in 64..127) return null
            if (octets[3] == 0 || octets[3] == 255) return null
            return octets.joinToString(".")
        }
    }
}
