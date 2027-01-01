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
import android.os.SystemClock
import android.util.Log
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
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import java.net.ConnectException
import java.net.SocketTimeoutException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/**
 * Continuous Android NSD/mDNS discovery for the Host's _xgrass-harness._tcp.local. service.
 * All network, NSD, resolve and timer callbacks are serialized on the main looper.
 * The session is shared by panel/account callers; the last caller releases all resources.
 */
class LanDiscoveryManager(
    context: Context,
) {
    private val appContext = context.applicationContext
    private val nsd = appContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val connectivity = appContext.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    private val wifi = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    private val mainHandler = Handler(Looper.getMainLooper())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private val registry = LanRegistry()
    private val owners = HashSet<String>()
    private val resolveQueue = LanResolveQueue<NsdServiceInfo>()
    private data class ResolvedService(
        val harnessId: String,
        val host: String,
        val port: Int,
        val seq: Long,
    )
    private val serviceToHarness = HashMap<String, ResolvedService>()
    private var resolveSeq = 0L
    private val generation = AtomicLong(0)
    private val graceRunnables = ArrayList<Runnable>()

    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private var listenerState = LanListenerPhase.IDLE
    private var currentBrowseClear = false
    private var pendingRestart = false
    private var pendingRestartClear = false
    private var pendingRestartTrigger = ""
    private var currentResolveListener: NsdManager.ResolveListener? = null
    private var currentResolveRequestId = 0L
    private var startWatchdogRunnable: Runnable? = null
    private var stopWatchdogRunnable: Runnable? = null
    private var retryRunnable: Runnable? = null
    private var lostReconfirmRunnable: Runnable? = null
    private var resolveTimeoutRunnable: Runnable? = null
    private var resolveWakeRunnable: Runnable? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var currentNetworkId: String? = null
    private var currentNetworkAvailable = false
    private var hostProbeJob: Job? = null
    @Volatile private var activeProbeCall: Call? = null
    @Volatile private var probeJobToken = 0L
    private var emulatorHostRow: LanRow? = null
    @Volatile private var localHarnessId: String? = null
    private var retryAttempt = 0
    private var alreadyActiveRetries = 0
    private var startRecoveryAttempts = 0
    private var stopRecoveryAttempts = 0
    private var foregroundOwner: String? = null
    private var waitingSinceMs: Long? = null
    private var logSessionId = 0L
    private var sessionStartedAt = 0L

    private val hostProbeClient = OkHttpClient.Builder()
        .followRedirects(false)
        .followSslRedirects(false)
        .retryOnConnectionFailure(false)
        .connectTimeout(1500, TimeUnit.MILLISECONDS)
        .readTimeout(1500, TimeUnit.MILLISECONDS)
        .callTimeout(2500, TimeUnit.MILLISECONDS)
        .build()

    private val _state = MutableStateFlow(LanDiscoveryState())
    val state: StateFlow<LanDiscoveryState> = _state

    private data class EmulatorProbeResult(
        val status: EmulatorProbeStatus,
        val row: LanRow? = null,
        val originKind: String? = null,
        val httpStatus: Int? = null,
    )

    // ------------------------------------------------------------- public API

    /** Start (or join) the shared discovery session for a caller (panel/account picker). */
    fun start(owner: String, foreground: Boolean = false) = runOnMain {
        owners.add(owner)
        if (foreground) foregroundOwner = owner
        ensureSessionStarted(if (foreground) "foreground_start" else "start")
    }

    fun stop(owner: String) = runOnMain {
        if (foregroundOwner == owner) foregroundOwner = null
        if (owners.remove(owner) && owners.isEmpty()) stopInternal("stop_last_owner")
    }

    /** Foreground/background transitions: panel close/background stops scanning and callbacks. */
    fun setForeground(owner: String, foreground: Boolean) = runOnMain {
        if (foreground) {
            val wasStarted = _state.value.started
            owners.add(owner)
            foregroundOwner = owner
            ensureSessionStarted("foreground")
            val current = _state.value
            // Never refresh while a start is still in flight; only recover an explicit error.
            if (wasStarted && current.started && !current.starting && !current.permissionDenied &&
                current.error != null && current.networkAvailable && !current.emulatorNetwork
            ) {
                requestRefreshInternal("foreground_retry")
            }
        } else {
            if (foregroundOwner == owner) foregroundOwner = null
            if (owners.remove(owner) && owners.isEmpty()) stopInternal("foreground_stop")
        }
    }

    /** Manual refresh/retry: coalesces repeated requests and never stacks listeners. */
    fun requestRefresh() = runOnMain { requestRefreshInternal("manual_refresh") }

    fun dispose() = runOnMain {
        owners.clear()
        stopInternal("dispose")
        scope.cancel()
    }

    // -------------------------------------------------------------- lifecycle

    private fun ensureSessionStarted(trigger: String) {
        val emulator = isDebugEmulator()
        if (!_state.value.started) {
            beginLogSession(trigger)
            if (!hasNearbyWifiPermission() && !emulator) {
                reportPermissionDenied(trigger)
                return
            }
            _state.value = LanDiscoveryState(
                started = true,
                scanning = false,
                starting = false,
                networkAvailable = false,
                networkLabel = "",
                emulatorNetwork = emulator,
                emulatorProbeStatus = EmulatorProbeStatus.UNKNOWN,
            )
            currentNetworkId = null
            currentNetworkAvailable = false
            registerNetworkCallback()
            acquireMulticastLock()
            refreshNetworkState(trigger)
            logLan("session_start", trigger, "permission=${hasNearbyWifiPermission()} emulator=$emulator")
            ensureNsdRunning(trigger)
            return
        }
        if (!hasNearbyWifiPermission() && !emulator) {
            if (!_state.value.permissionDenied) reportPermissionDenied(trigger)
            return
        }
        if (_state.value.permissionDenied && hasNearbyWifiPermission()) {
            _state.value = _state.value.copy(permissionDenied = false, error = null, autoRetryPending = false)
        }
        if (networkCallback == null) registerNetworkCallback()
        acquireMulticastLock()
        if (emulator) startHostProbeIfNeeded(trigger)
        refreshNetworkState(trigger)
        ensureNsdRunning(trigger)
    }

    private fun ensureNsdRunning(trigger: String) {
        if (!_state.value.started || owners.isEmpty()) return
        val emulator = isDebugEmulator()
        if (!hasNearbyWifiPermission()) {
            if (!emulator) reportPermissionDenied(trigger)
            return
        }
        if (!currentNetworkAvailable) return
        if (!shouldStartLanBrowse(
                hasOwners = owners.isNotEmpty(),
                hasPermission = true,
                networkAvailable = currentNetworkAvailable,
                phase = listenerState,
                hasRetryPending = retryRunnable != null,
                hasError = _state.value.error != null || _state.value.permissionDenied,
                hasPendingRestart = pendingRestart,
            )
        ) return
        if (waitingSinceMs == null) waitingSinceMs = nowMs()
        startNewListener(clear = false, trigger = trigger)
    }

    private fun requestRefreshInternal(trigger: String) {
        if (!_state.value.started || owners.isEmpty()) return
        val emulator = isDebugEmulator()
        if (!hasNearbyWifiPermission() && !emulator) {
            reportPermissionDenied(trigger)
            return
        }
        if (_state.value.permissionDenied && hasNearbyWifiPermission()) {
            _state.value = _state.value.copy(permissionDenied = false, error = null, autoRetryPending = false)
        }
        if (networkCallback == null) registerNetworkCallback()
        acquireMulticastLock()
        if (emulator) restartHostProbe(trigger)
        cancelRetry()
        retryAttempt = 0
        startRecoveryAttempts = 0
        stopRecoveryAttempts = 0
        alreadyActiveRetries = 0
        val hadNetwork = currentNetworkAvailable
        refreshNetworkState(trigger)
        if (!_state.value.started || !currentNetworkAvailable) return
        if (!hadNetwork) {
            // BECAME_AVAILABLE already reset the wait/evidence and queued a fresh browse.
            return
        }
        waitingSinceMs = nowMs()
        resetEvidenceInState()
        requestBrowseRestart(
            clear = false,
            resetWait = false,
            resetEvidence = false,
            trigger = trigger,
        )
    }

    private fun stopInternal(trigger: String) {
        logLan("session_stop", trigger, "onlineRows=${_state.value.rows.count { it.present }}")
        cancelAllTimers()
        cancelRetry()
        cancelResolveWork()
        cancelHostProbe()
        emulatorHostRow = null
        pendingRestart = false
        startRecoveryAttempts = 0
        stopRecoveryAttempts = 0
        alreadyActiveRetries = 0
        retryAttempt = 0
        waitingSinceMs = null
        generation.incrementAndGet()
        val listener = discoveryListener
        discoveryListener = null
        listenerState = LanListenerPhase.IDLE
        if (listener != null) {
            runCatching { nsd.stopServiceDiscovery(listener) }.onFailure {
                logLan("browse_stop_sync_error", trigger, "error=${it.javaClass.simpleName}")
            }
        }
        unregisterNetworkCallback()
        releaseMulticastLock()
        registry.clear()
        serviceToHarness.clear()
        resolveQueue.invalidateSession()
        currentNetworkId = null
        currentNetworkAvailable = false
        foregroundOwner = null
        _state.value = LanDiscoveryState(started = false)
    }

    private fun beginLogSession(trigger: String) {
        logSessionId += 1
        sessionStartedAt = SystemClock.elapsedRealtime()
        logLan("session_begin", trigger, "session=$logSessionId")
    }

    private fun reportPermissionDenied(trigger: String) {
        logLan("permission_denied", trigger)
        cancelRetry()
        pendingRestart = false
        cancelWatchdogs()
        cancelResolveWork()
        resetGraceRunnables()
        if (!isDebugEmulator()) cancelHostProbe()
        generation.incrementAndGet()
        registry.clear()
        serviceToHarness.clear()
        waitingSinceMs = null
        _state.value = _state.value.copy(
            started = true,
            scanning = false,
            starting = false,
            discoveryConfirmed = false,
            error = null,
            permissionDenied = true,
            autoRetryPending = false,
            rows = mergedRows(),
            waitingSinceMs = null,
            everResolved = false,
            emulatorNetwork = isDebugEmulator(),
            resolvePendingCount = 0,
            resolveFailureCount = 0,
            rawServiceCallbacks = 0,
            matchedServiceCallbacks = 0,
            typeMismatchCallbacks = 0,
            missingIdCount = 0,
            invalidPortCount = 0,
            noAddressCount = 0,
            conflictCount = 0,
        )
        if (discoveryListener != null) stopCurrentListener(trigger) else listenerState = LanListenerPhase.IDLE
        if (isDebugEmulator()) startHostProbeIfNeeded(trigger)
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

    // --------------------------------------------------------------- network

    private fun registerNetworkCallback() {
        if (networkCallback != null) return
        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = postOnMain {
                refreshNetworkState("network_available_callback")
            }
            override fun onLost(network: Network) = postOnMain {
                refreshNetworkState("network_lost_callback")
            }
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) = postOnMain {
                refreshNetworkState("network_caps_callback")
            }
        }
        val registered = runCatching { connectivity.registerDefaultNetworkCallback(cb) }.isSuccess
        if (registered) {
            networkCallback = cb
        } else {
            logLan("network_callback_failed", "register_network_callback")
        }
    }

    private fun unregisterNetworkCallback() {
        networkCallback?.let { runCatching { connectivity.unregisterNetworkCallback(it) } }
        networkCallback = null
    }

    private fun refreshNetworkState(trigger: String) {
        if (!_state.value.started) return
        val emulator = isDebugEmulator()
        val network = connectivity.activeNetwork
        val caps = if (network != null) connectivity.getNetworkCapabilities(network) else null
        val hasInternet = caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
        val wifiTransport = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        val ethernetTransport = caps?.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) == true
        val isLan = wifiTransport || ethernetTransport
        val label = when {
            emulator && !isLan -> "模拟器网络"
            wifiTransport -> "Wi-Fi"
            ethernetTransport -> "以太网"
            caps?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true -> "移动网络"
            else -> ""
        }
        val available = lanDiscoveryNetworkAvailable(hasInternet, isLan, emulator)
        val networkId = network?.networkHandle?.toString()
        val previousAvailable = currentNetworkAvailable
        val previousNetworkId = currentNetworkId
        val transition = decideLanNetworkTransition(previousAvailable, previousNetworkId, available, networkId)
        currentNetworkAvailable = available
        currentNetworkId = networkId
        _state.value = _state.value.copy(
            networkAvailable = available,
            networkLabel = label,
            emulatorNetwork = emulator,
        )
        logLan(
            "network_state",
            trigger,
            "transition=${transition.name} available=$available label=$label netId=${networkId ?: "-"}",
        )
        when (transition) {
            LanNetworkTransition.BECAME_UNAVAILABLE -> handleNetworkUnavailable(trigger, label, emulator)
            LanNetworkTransition.SWITCHED -> handleNetworkChanged(trigger, label, emulator, switched = true)
            LanNetworkTransition.BECAME_AVAILABLE -> handleNetworkChanged(trigger, label, emulator, switched = false)
            LanNetworkTransition.NONE -> {
                if (emulator) startHostProbeIfNeeded(trigger)
            }
        }
    }

    private fun handleNetworkUnavailable(trigger: String, label: String, emulator: Boolean) {
        logLan("network_unavailable", trigger)
        generation.incrementAndGet()
        pendingRestart = false
        cancelRetry()
        cancelWatchdogs()
        cancelResolveWork()
        resetGraceRunnables()
        if (emulator) cancelHostProbe()
        emulatorHostRow = null
        registry.clear()
        serviceToHarness.clear()
        waitingSinceMs = null
        _state.value = _state.value.copy(
            rows = mergedRows(),
            scanning = false,
            starting = false,
            discoveryConfirmed = false,
            networkAvailable = false,
            networkLabel = label,
            emulatorNetwork = emulator,
            error = null,
            permissionDenied = false,
            autoRetryPending = false,
            waitingSinceMs = null,
            everResolved = false,
            resolvePendingCount = 0,
            resolveFailureCount = 0,
            rawServiceCallbacks = 0,
            matchedServiceCallbacks = 0,
            typeMismatchCallbacks = 0,
            missingIdCount = 0,
            invalidPortCount = 0,
            noAddressCount = 0,
            conflictCount = 0,
        )
        if (discoveryListener != null) stopCurrentListener(trigger) else listenerState = LanListenerPhase.IDLE
    }

    private fun handleNetworkChanged(trigger: String, label: String, emulator: Boolean, switched: Boolean) {
        logLan(if (switched) "network_switched" else "network_restored", trigger)
        cancelRetry()
        cancelWatchdogs()
        cancelResolveWork()
        resetGraceRunnables()
        generation.incrementAndGet()
        startRecoveryAttempts = 0
        stopRecoveryAttempts = 0
        alreadyActiveRetries = 0
        retryAttempt = 0
        registry.clear()
        serviceToHarness.clear()
        emulatorHostRow = null
        waitingSinceMs = nowMs()
        resetEvidenceInState()
        _state.value = _state.value.copy(
            rows = mergedRows(),
            networkAvailable = true,
            networkLabel = label,
            emulatorNetwork = emulator,
            scanning = false,
            starting = false,
            discoveryConfirmed = false,
            error = null,
            permissionDenied = false,
            autoRetryPending = false,
            waitingSinceMs = waitingSinceMs,
            everResolved = false,
        )
        if (emulator) restartHostProbe(trigger)
        if (!hasNearbyWifiPermission() && !emulator) {
            reportPermissionDenied(trigger)
            return
        }
        requestBrowseRestart(
            clear = true,
            resetWait = false,
            resetEvidence = false,
            trigger = trigger,
        )
    }

    // ------------------------------------------------------------------ NSD

    private fun requestBrowseRestart(
        clear: Boolean,
        resetWait: Boolean,
        resetEvidence: Boolean,
        trigger: String,
    ) {
        if (!_state.value.started || owners.isEmpty()) return
        val emulator = isDebugEmulator()
        if (!hasNearbyWifiPermission()) {
            if (!emulator) reportPermissionDenied(trigger)
            return
        }
        if (!currentNetworkAvailable) return
        if (_state.value.permissionDenied) {
            _state.value = _state.value.copy(permissionDenied = false, error = null, autoRetryPending = false)
        }
        cancelRetry()
        if (resetWait || waitingSinceMs == null) waitingSinceMs = nowMs()
        if (resetEvidence) resetEvidenceInState()
        generation.incrementAndGet()
        cancelResolveWork()
        resolveQueue.invalidateSession()
        if (clear) {
            registry.clear()
            serviceToHarness.clear()
            resetGraceRunnables()
            _state.value = _state.value.copy(everResolved = false)
        }
        _state.value = _state.value.copy(
            scanning = false,
            starting = false,
            discoveryConfirmed = false,
            error = null,
            permissionDenied = false,
            autoRetryPending = false,
            networkAvailable = true,
            emulatorNetwork = emulator,
            waitingSinceMs = waitingSinceMs,
            rows = mergedRows(),
        )
        pendingRestart = true
        pendingRestartClear = clear
        pendingRestartTrigger = trigger
        if (discoveryListener != null) {
            if (listenerState == LanListenerPhase.STOPPING) {
                logLan("browse_restart_queued", trigger)
            } else {
                stopCurrentListener(trigger)
            }
        } else {
            listenerState = LanListenerPhase.IDLE
            launchPendingRestartIfNeeded()
        }
    }

    private fun launchPendingRestartIfNeeded() {
        if (!pendingRestart) return
        if (!_state.value.started || owners.isEmpty() || !currentNetworkAvailable) {
            pendingRestart = false
            return
        }
        val emulator = isDebugEmulator()
        if (!hasNearbyWifiPermission()) {
            pendingRestart = false
            if (!emulator) reportPermissionDenied(pendingRestartTrigger)
            return
        }
        if (discoveryListener != null || listenerState != LanListenerPhase.IDLE) return
        val clear = pendingRestartClear
        val trigger = pendingRestartTrigger.ifEmpty { "pending_restart" }
        pendingRestart = false
        pendingRestartClear = false
        pendingRestartTrigger = ""
        startNewListener(clear, trigger)
    }

    private fun startNewListener(clear: Boolean, trigger: String) {
        if (!_state.value.started || owners.isEmpty()) return
        if (!hasNearbyWifiPermission()) {
            if (!isDebugEmulator()) reportPermissionDenied(trigger)
            return
        }
        if (!currentNetworkAvailable) return
        if (discoveryListener != null) return
        cancelRetry()
        cancelWatchdogs()
        cancelResolveWork()
        resolveQueue.invalidateSession()
        val gen = generation.incrementAndGet()
        currentBrowseClear = clear
        if (clear) {
            registry.clear()
            serviceToHarness.clear()
            resetGraceRunnables()
            _state.value = _state.value.copy(everResolved = false)
        }
        if (waitingSinceMs == null) waitingSinceMs = nowMs()
        _state.value = _state.value.copy(
            scanning = false,
            starting = true,
            discoveryConfirmed = false,
            error = null,
            permissionDenied = false,
            autoRetryPending = false,
            networkAvailable = true,
            emulatorNetwork = isDebugEmulator(),
            waitingSinceMs = waitingSinceMs,
            rows = mergedRows(),
        )
        listenerState = LanListenerPhase.STARTING
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) = postOnMain {
                if (discoveryListener !== this || generation.get() != gen ||
                    listenerState != LanListenerPhase.STARTING
                ) return@postOnMain
                cancelStartWatchdog()
                listenerState = LanListenerPhase.STARTED
                retryAttempt = 0
                startRecoveryAttempts = 0
                alreadyActiveRetries = 0
                _state.value = _state.value.copy(
                    scanning = true,
                    starting = false,
                    discoveryConfirmed = true,
                    error = null,
                    permissionDenied = false,
                    autoRetryPending = false,
                    rows = mergedRows(),
                )
                logLan("discovery_started", "nsd_callback", "rawType=$regType confirmed=true")
            }

            override fun onServiceFound(serviceInfo: NsdServiceInfo) = postOnMain {
                if (discoveryListener !== this || generation.get() != gen ||
                    listenerState != LanListenerPhase.STARTED
                ) return@postOnMain
                val rawType = serviceInfo.serviceType
                val matched = matchesNsdServiceType(rawType)
                val current = _state.value
                val rawCount = current.rawServiceCallbacks + 1
                val matchedCount = current.matchedServiceCallbacks + if (matched) 1 else 0
                val mismatchCount = current.typeMismatchCallbacks + if (matched) 0 else 1
                _state.value = current.copy(
                    rawServiceCallbacks = rawCount,
                    matchedServiceCallbacks = matchedCount,
                    typeMismatchCallbacks = mismatchCount,
                )
                logLan(
                    "service_found",
                    "nsd_found",
                    "rawType=${rawType.orEmpty()} matched=$matched rawCount=$rawCount matchedCount=$matchedCount",
                )
                if (!matched) return@postOnMain
                val enqueued = resolveQueue.enqueue(
                    session = gen,
                    networkId = currentNetworkId,
                    serviceName = serviceInfo.serviceName.orEmpty(),
                    payload = serviceInfo,
                    now = nowMs(),
                )
                if (enqueued) {
                    logLan(
                        "resolve_queued",
                        "nsd_found",
                        "pending=${resolveQueue.pendingCount} inflight=${resolveQueue.hasInFlight}",
                    )
                } else {
                    logLan("resolve_duplicate_ignored", "nsd_found")
                }
                updateResolvePendingCount()
                runNextResolve(gen)
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) = postOnMain {
                if (discoveryListener !== this || generation.get() != gen ||
                    listenerState != LanListenerPhase.STARTED
                ) return@postOnMain
                val serviceName = serviceInfo.serviceName.orEmpty()
                val cancel = resolveQueue.cancelServiceLost(gen, currentNetworkId, serviceName)
                if (cancel.cancelledInFlight) {
                    clearActiveResolveTransport()
                }
                updateResolvePendingCount()
                val resolved = serviceToHarness.remove(serviceName)
                logLan(
                    "service_lost",
                    "nsd_lost",
                    "hadId=${resolved != null} cancelledInflight=${cancel.cancelledInFlight} removedPending=${cancel.removedPending}",
                )
                if (resolved != null) {
                    val now = System.currentTimeMillis()
                    val rowConflict = registry.snapshot().firstOrNull { it.harnessId == resolved.harnessId }?.conflict == true
                    // Same-name loss is ambiguous after a port change/rebuild: mark the
                    // mapped endpoint lost but keep it through the 5s grace for rediscovery.
                    if (rowConflict) {
                        registry.onLost(resolved.harnessId, now)
                    } else {
                        registry.onLost(
                            resolved.harnessId, now,
                            host = resolved.host, port = resolved.port, expectedSeq = resolved.seq,
                        )
                    }
                    publishRows()
                    scheduleGraceTick(gen)
                    scheduleLostReconfirm(trigger = "service_lost_reconfirm")
                }
                if (cancel.cancelledInFlight || cancel.removedPending > 0) {
                    runNextResolve(gen)
                }
            }

            override fun onDiscoveryStopped(serviceType: String) = postOnMain {
                if (discoveryListener !== this) return@postOnMain
                discoveryListener = null
                listenerState = LanListenerPhase.IDLE
                cancelStopWatchdog()
                logLan(
                    "discovery_stopped",
                    "nsd_callback",
                    "rawType=$serviceType pendingRestart=$pendingRestart",
                )
                if (pendingRestart) {
                    launchPendingRestartIfNeeded()
                } else {
                    _state.value = _state.value.copy(
                        scanning = false,
                        starting = false,
                        discoveryConfirmed = false,
                        rows = mergedRows(),
                    )
                }
            }

            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) = postOnMain {
                if (discoveryListener !== this) return@postOnMain
                discoveryListener = null
                listenerState = LanListenerPhase.IDLE
                cancelStartWatchdog()
                logLan(
                    "discovery_start_failed",
                    "nsd_callback",
                    "rawType=$serviceType errorCode=$errorCode",
                )
                if (generation.get() != gen) {
                    if (pendingRestart) launchPendingRestartIfNeeded()
                    return@postOnMain
                }
                if (errorCode == NsdManager.FAILURE_ALREADY_ACTIVE) {
                    runCatching { nsd.stopServiceDiscovery(this) }
                    if (alreadyActiveRetries < MAX_CALLBACK_RECOVERY) {
                        alreadyActiveRetries += 1
                        scheduleAlreadyActiveRetry(gen, serviceType)
                    } else {
                        pendingRestart = false
                        handleDiscoveryFailure(gen, discoveryErrorText(errorCode), trigger = "nsd_start_failed")
                    }
                    return@postOnMain
                }
                if (pendingRestart) {
                    if (startRecoveryAttempts < MAX_CALLBACK_RECOVERY) {
                        startRecoveryAttempts += 1
                        launchPendingRestartIfNeeded()
                    } else {
                        pendingRestart = false
                        handleDiscoveryFailure(gen, discoveryErrorText(errorCode), trigger = "nsd_start_failed")
                    }
                    return@postOnMain
                }
                handleDiscoveryFailure(gen, discoveryErrorText(errorCode), trigger = "nsd_start_failed")
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = postOnMain {
                if (discoveryListener !== this) return@postOnMain
                discoveryListener = null
                listenerState = LanListenerPhase.IDLE
                cancelStopWatchdog()
                logLan(
                    "discovery_stop_failed",
                    "nsd_callback",
                    "rawType=$serviceType errorCode=$errorCode",
                )
                if (pendingRestart && stopRecoveryAttempts < MAX_CALLBACK_RECOVERY) {
                    stopRecoveryAttempts += 1
                    _state.value = _state.value.copy(
                        error = "无法停止旧的局域网发现，正在重试",
                        autoRetryPending = true,
                    )
                    launchPendingRestartIfNeeded()
                } else {
                    pendingRestart = false
                    _state.value = _state.value.copy(
                        scanning = false,
                        starting = false,
                        discoveryConfirmed = false,
                        error = "无法停止局域网发现（错误 $errorCode），请刷新重试",
                        autoRetryPending = false,
                    )
                }
            }
        }
        discoveryListener = listener
        logLan("browse_requested", trigger, "rawType=$SERVICE_TYPE clear=$clear")
        try {
            nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
            scheduleStartWatchdog(gen, listener)
        } catch (e: SecurityException) {
            discoveryListener = null
            listenerState = LanListenerPhase.IDLE
            pendingRestart = false
            handleDiscoveryFailure(gen, "缺少局域网发现权限", permissionDenied = true, trigger = trigger)
        } catch (e: Throwable) {
            discoveryListener = null
            listenerState = LanListenerPhase.IDLE
            pendingRestart = false
            handleDiscoveryFailure(
                gen,
                "局域网发现异常：${e.message ?: e.javaClass.simpleName}",
                trigger = trigger,
            )
        }
    }

    private fun stopCurrentListener(trigger: String) {
        val listener = discoveryListener
        if (listener == null) {
            listenerState = LanListenerPhase.IDLE
            return
        }
        if (listenerState == LanListenerPhase.STOPPING) return
        cancelStartWatchdog()
        listenerState = LanListenerPhase.STOPPING
        _state.value = _state.value.copy(
            scanning = false,
            starting = false,
            discoveryConfirmed = false,
            rows = mergedRows(),
        )
        logLan("browse_stop_requested", trigger)
        try {
            nsd.stopServiceDiscovery(listener)
        } catch (e: Throwable) {
            logLan("browse_stop_sync_error", trigger, "error=${e.javaClass.simpleName}")
            discoveryListener = null
            listenerState = LanListenerPhase.IDLE
            if (pendingRestart) {
                launchPendingRestartIfNeeded()
            } else if (!_state.value.permissionDenied) {
                _state.value = _state.value.copy(
                    error = "无法停止局域网发现，请刷新重试",
                    autoRetryPending = false,
                )
            }
            return
        }
        scheduleStopWatchdog(listener)
    }

    private fun scheduleStartWatchdog(gen: Long, listener: NsdManager.DiscoveryListener) {
        cancelStartWatchdog()
        val runnable = Runnable {
            startWatchdogRunnable = null
            if (discoveryListener !== listener || generation.get() != gen ||
                listenerState != LanListenerPhase.STARTING
            ) return@Runnable
            logLan("start_callback_timeout", "watchdog")
            if (startRecoveryAttempts < MAX_CALLBACK_RECOVERY) {
                startRecoveryAttempts += 1
                pendingRestart = true
                pendingRestartClear = currentBrowseClear
                pendingRestartTrigger = "start_timeout_recovery"
                _state.value = _state.value.copy(
                    scanning = false,
                    starting = false,
                    discoveryConfirmed = false,
                    error = "系统尚未确认局域网发现启动，正在重试",
                    autoRetryPending = false,
                )
                stopCurrentListener("start_timeout")
            } else {
                pendingRestart = false
                _state.value = _state.value.copy(
                    scanning = false,
                    starting = false,
                    discoveryConfirmed = false,
                    error = "系统尚未确认局域网发现启动，请刷新重试",
                    autoRetryPending = false,
                )
                stopCurrentListener("start_timeout_exhausted")
            }
        }
        startWatchdogRunnable = runnable
        mainHandler.postDelayed(runnable, START_CALLBACK_TIMEOUT_MS)
    }

    private fun scheduleStopWatchdog(listener: NsdManager.DiscoveryListener) {
        cancelStopWatchdog()
        val runnable = Runnable {
            stopWatchdogRunnable = null
            if (discoveryListener !== listener || listenerState != LanListenerPhase.STOPPING) return@Runnable
            logLan("stop_callback_timeout", "watchdog")
            discoveryListener = null
            listenerState = LanListenerPhase.IDLE
            _state.value = _state.value.copy(
                scanning = false,
                starting = false,
                discoveryConfirmed = false,
            )
            if (pendingRestart && stopRecoveryAttempts < MAX_CALLBACK_RECOVERY) {
                stopRecoveryAttempts += 1
                launchPendingRestartIfNeeded()
            } else if (pendingRestart) {
                pendingRestart = false
                _state.value = _state.value.copy(
                    error = "系统未确认局域网发现停止，请刷新重试",
                    autoRetryPending = false,
                )
            }
        }
        stopWatchdogRunnable = runnable
        mainHandler.postDelayed(runnable, STOP_CALLBACK_TIMEOUT_MS)
    }

    private fun handleDiscoveryFailure(
        gen: Long,
        message: String,
        permissionDenied: Boolean = false,
        trigger: String,
    ) {
        if (generation.get() != gen) return
        discoveryListener = null
        listenerState = LanListenerPhase.IDLE
        cancelStartWatchdog()
        cancelStopWatchdog()
        pendingRestart = false
        logLan("discovery_failed", trigger, "message=$message permissionDenied=$permissionDenied")
        if (permissionDenied) {
            cancelRetry()
            retryAttempt = 0
            _state.value = _state.value.copy(
                started = true,
                scanning = false,
                starting = false,
                discoveryConfirmed = false,
                error = null,
                permissionDenied = true,
                autoRetryPending = false,
                rows = mergedRows(),
                waitingSinceMs = null,
            )
            return
        }
        _state.value = _state.value.copy(
            scanning = false,
            starting = false,
            discoveryConfirmed = false,
            error = message,
            permissionDenied = false,
            autoRetryPending = true,
            rows = mergedRows(),
        )
        if (owners.isEmpty() || !currentNetworkAvailable || !hasNearbyWifiPermission()) {
            _state.value = _state.value.copy(autoRetryPending = false)
            return
        }
        val delayMs = minOf(30_000L, 1000L shl minOf(retryAttempt, 5))
        retryAttempt += 1
        scheduleDiscoveryRetry(delayMs, gen, trigger)
    }

    private fun scheduleDiscoveryRetry(delayMs: Long, gen: Long, trigger: String) {
        cancelRetry()
        val runnable = Runnable {
            retryRunnable = null
            if (generation.get() != gen) return@Runnable
            if (!_state.value.started || owners.isEmpty() || !currentNetworkAvailable ||
                !hasNearbyWifiPermission()
            ) {
                _state.value = _state.value.copy(autoRetryPending = false)
                return@Runnable
            }
            if (discoveryListener != null || listenerState != LanListenerPhase.IDLE) return@Runnable
            _state.value = _state.value.copy(autoRetryPending = false)
            startNewListener(clear = false, trigger = "auto_retry")
        }
        retryRunnable = runnable
        mainHandler.postDelayed(runnable, delayMs)
        logLan("retry_scheduled", trigger, "delayMs=$delayMs")
    }

    private fun scheduleAlreadyActiveRetry(gen: Long, rawType: String) {
        cancelRetry()
        pendingRestart = true
        pendingRestartClear = currentBrowseClear
        pendingRestartTrigger = "already_active_retry"
        _state.value = _state.value.copy(
            scanning = false,
            starting = false,
            discoveryConfirmed = false,
            error = "局域网发现已在运行，正在重试",
            autoRetryPending = true,
        )
        val runnable = Runnable {
            retryRunnable = null
            if (generation.get() != gen) return@Runnable
            if (!_state.value.started || owners.isEmpty() || !currentNetworkAvailable ||
                !hasNearbyWifiPermission()
            ) {
                pendingRestart = false
                _state.value = _state.value.copy(autoRetryPending = false)
                return@Runnable
            }
            launchPendingRestartIfNeeded()
        }
        retryRunnable = runnable
        mainHandler.postDelayed(runnable, ALREADY_ACTIVE_RETRY_MS)
        logLan(
            "retry_scheduled",
            "already_active_retry",
            "delayMs=$ALREADY_ACTIVE_RETRY_MS rawType=$rawType retries=$alreadyActiveRetries",
        )
    }

    private fun discoveryErrorText(errorCode: Int): String = when (errorCode) {
        0 -> "系统局域网发现服务不可用（错误 0）"
        1 -> "局域网发现请求被拒绝（错误 1）"
        3 -> "局域网发现已在运行（错误 3）"
        else -> "无法启动局域网发现（错误 $errorCode）"
    }

    // -------------------------------------------------------------- resolve

    private fun updateResolvePendingCount() {
        _state.value = _state.value.copy(
            resolvePendingCount = resolveQueue.pendingCount + if (resolveQueue.hasInFlight) 1 else 0,
        )
    }

    private fun runNextResolve(gen: Long) {
        if (gen != generation.get() || !_state.value.started) return
        if (resolveQueue.hasInFlight) return
        val entry = resolveQueue.takeNext(gen, nowMs())
        if (entry == null) {
            updateResolvePendingCount()
            scheduleResolveWake(gen)
            return
        }
        updateResolvePendingCount()
        val requestId = entry.requestId
        val listener = object : NsdManager.ResolveListener {
            override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) = postOnMain {
                if (gen != generation.get() || currentResolveRequestId != requestId) {
                    logLan(
                        "resolve_late_ignored",
                        "nsd_resolve_failed",
                        "requestId=$requestId errorCode=$errorCode",
                    )
                    return@postOnMain
                }
                finishResolve(
                    gen,
                    requestId,
                    LanResolveOutcome.TRANSIENT_FAILURE,
                    errorCode = errorCode,
                    trigger = "nsd_resolve_failed",
                )
            }

            override fun onServiceResolved(serviceInfo: NsdServiceInfo) = postOnMain {
                if (gen != generation.get() || currentResolveRequestId != requestId) {
                    logLan("resolve_late_ignored", "nsd_resolved", "requestId=$requestId")
                    return@postOnMain
                }
                val outcome = handleResolved(gen, serviceInfo)
                finishResolve(
                    gen,
                    requestId,
                    outcome,
                    errorCode = null,
                    trigger = "nsd_resolved",
                    alreadyHandled = true,
                )
            }
        }
        currentResolveListener = listener
        currentResolveRequestId = requestId
        val timeout = Runnable {
            resolveTimeoutRunnable = null
            if (gen != generation.get() || currentResolveRequestId != requestId) return@Runnable
            logLan("resolve_timeout", "timeout", "requestId=$requestId attempt=${entry.attempt}")
            clearActiveResolveTransport()
            finishResolve(
                gen,
                requestId,
                LanResolveOutcome.TIMEOUT,
                errorCode = -1,
                trigger = "timeout",
            )
        }
        resolveTimeoutRunnable = timeout
        mainHandler.postDelayed(timeout, LAN_RESOLVE_TIMEOUT_MS)
        try {
            logLan("resolve_request", "nsd_resolve", "requestId=$requestId attempt=${entry.attempt}")
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                @Suppress("DEPRECATION")
                nsd.resolveService(entry.payload, { runnable -> mainHandler.post(runnable) }, listener)
            } else {
                @Suppress("DEPRECATION")
                nsd.resolveService(entry.payload, listener)
            }
        } catch (e: Throwable) {
            logLan(
                "resolve_sync_error",
                "nsd_resolve",
                "requestId=$requestId error=${e.javaClass.simpleName}",
            )
            finishResolve(
                gen,
                requestId,
                LanResolveOutcome.TRANSIENT_FAILURE,
                errorCode = -2,
                trigger = "resolve_sync_error",
            )
        }
    }

    private fun finishResolve(
        gen: Long,
        requestId: Long,
        outcome: LanResolveOutcome,
        errorCode: Int?,
        trigger: String,
        alreadyHandled: Boolean = false,
    ) {
        if (gen != generation.get()) return
        if (currentResolveRequestId == requestId) {
            resolveTimeoutRunnable?.let { mainHandler.removeCallbacks(it) }
            resolveTimeoutRunnable = null
            currentResolveListener = null
            currentResolveRequestId = 0L
        }
        val completion = resolveQueue.complete(requestId, outcome, nowMs())
        if (completion == null) {
            logLan("resolve_late_ignored", trigger, "requestId=$requestId outcome=${outcome.name}")
            updateResolvePendingCount()
            return
        }
        updateResolvePendingCount()
        if (completion.retryScheduled) {
            logLan(
                "resolve_retry_scheduled",
                trigger,
                "requestId=$requestId outcome=${outcome.name} errorCode=${errorCode ?: "-"} " +
                    "attempt=${completion.entry.attempt} retryAtMs=${completion.retryAtMs}",
            )
        } else if (outcome != LanResolveOutcome.SUCCESS) {
            _state.value = _state.value.copy(
                resolveFailureCount = _state.value.resolveFailureCount + 1,
            )
            logLan(
                "resolve_failed",
                trigger,
                "requestId=$requestId outcome=${outcome.name} errorCode=${errorCode ?: "-"} " +
                    "alreadyHandled=$alreadyHandled pending=${resolveQueue.pendingCount}",
            )
        } else {
            logLan("resolve_success", trigger, "requestId=$requestId")
        }
        runNextResolve(gen)
    }

    private fun handleResolved(gen: Long, info: NsdServiceInfo): LanResolveOutcome {
        val attrs = info.attributes ?: emptyMap()
        val id = attrs["id"]?.toString(Charsets.UTF_8)?.trim().orEmpty()
        val name = attrs["name"]?.toString(Charsets.UTF_8)?.trim().orEmpty()
        val ver = attrs["ver"]?.toString(Charsets.UTF_8)?.trim().orEmpty()
        val addresses = collectAddressCandidates(info)
        val validation = validateLanResolvedService(id, info.port, name, ver, addresses)
        return when (validation) {
            is LanResolveValidation.Rejected -> {
                val current = _state.value
                _state.value = when (validation.reason) {
                    LanRejectReason.MISSING_ID -> current.copy(missingIdCount = current.missingIdCount + 1)
                    LanRejectReason.INVALID_PORT -> current.copy(invalidPortCount = current.invalidPortCount + 1)
                    LanRejectReason.NO_USABLE_ADDRESS -> current.copy(noAddressCount = current.noAddressCount + 1)
                    LanRejectReason.ID_CONFLICT -> current.copy(conflictCount = current.conflictCount + 1)
                }
                logLan(
                    "resolve_rejected",
                    "validate",
                    "reason=${validation.reason.logName} port=${info.port} addrCandidates=${addresses.size}",
                )
                LanResolveOutcome.INVALID
            }
            is LanResolveValidation.Valid -> {
                val candidate = validation.candidate
                val seq = ++resolveSeq
                val accepted = registry.onResolved(
                    candidate.harnessId,
                    candidate.name,
                    candidate.version,
                    candidate.host,
                    candidate.port,
                    scheme = "https",
                    skipIdentityCheck = false,
                    serviceName = info.serviceName.orEmpty(),
                    seq = seq,
                    now = System.currentTimeMillis(),
                )
                if (!accepted) {
                    _state.value = _state.value.copy(
                        conflictCount = _state.value.conflictCount + 1,
                    )
                    logLan(
                        "resolve_rejected",
                        "registry",
                        "reason=${LanRejectReason.ID_CONFLICT.logName} port=${candidate.port}",
                    )
                    return LanResolveOutcome.INVALID
                }
                serviceToHarness[info.serviceName.orEmpty()] = ResolvedService(
                    harnessId = candidate.harnessId,
                    host = candidate.host,
                    port = candidate.port,
                    seq = seq,
                )
                if (!_state.value.everResolved) {
                    _state.value = _state.value.copy(everResolved = true)
                }
                publishRows()
                scheduleGraceTick(gen)
                logLan(
                    "resolve_accepted",
                    "registry",
                    "port=${candidate.port} onlineRows=${registry.snapshot().count { it.present }} " +
                        "totalRows=${mergedRows().size}",
                )
                LanResolveOutcome.SUCCESS
            }
        }
    }

    private fun collectAddressCandidates(info: NsdServiceInfo): List<String?> {
        val candidates = ArrayList<String?>()
        fun addAddress(address: java.net.InetAddress?) {
            if (address == null) return
            when (address) {
                is java.net.Inet4Address -> candidates.add(address.hostAddress)
                is java.net.Inet6Address -> candidates.add(address.hostAddress?.substringBefore('%'))
                else -> candidates.add(address.hostAddress)
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            info.hostAddresses?.forEach(::addAddress)
        }
        @Suppress("DEPRECATION")
        addAddress(info.host)
        val ipv4 = candidates.filter { parseUsableLanIpv4(it) != null }
        val rest = candidates.filter { parseUsableLanIpv4(it) == null }
        return ipv4 + rest
    }

    private fun scheduleResolveWake(gen: Long) {
        if (gen != generation.get()) return
        val nextAt = resolveQueue.nextReadyAt(gen) ?: return
        val delayMs = (nextAt - nowMs()).coerceAtLeast(0L)
        if (delayMs == 0L) {
            runNextResolve(gen)
            return
        }
        cancelResolveWake()
        val runnable = Runnable {
            resolveWakeRunnable = null
            if (gen != generation.get()) return@Runnable
            runNextResolve(gen)
        }
        resolveWakeRunnable = runnable
        mainHandler.postDelayed(runnable, delayMs)
    }

    private fun clearActiveResolveTransport() {
        resolveTimeoutRunnable?.let { mainHandler.removeCallbacks(it) }
        resolveTimeoutRunnable = null
        val listener = currentResolveListener
        if (listener != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            runCatching { nsd.stopServiceResolution(listener) }.onFailure {
                logLan("resolve_cancel_failed", "cancel", "error=${it.javaClass.simpleName}")
            }
        }
        currentResolveListener = null
        currentResolveRequestId = 0L
    }

    private fun cancelResolveWork() {
        clearActiveResolveTransport()
        cancelResolveWake()
        resolveQueue.invalidateSession()
        _state.value = _state.value.copy(resolvePendingCount = 0)
    }

    // --------------------------------------------------------------- rows

    /** Hide this phone's own embedded node from its LAN discovery list. */
    fun setLocalHarnessId(id: String?) = runOnMain {
        if (localHarnessId == id) return@runOnMain
        localHarnessId = id
        if (_state.value.started) publishRows()
    }

    private fun mergedRows(): List<LanRow> {
        val local = localHarnessId
        return mergeLanDiscoveryRows(registry.snapshot(), emulatorHostRow)
            .filter { local.isNullOrBlank() || it.harnessId != local }
    }

    private fun publishRows() {
        _state.value = _state.value.copy(
            rows = mergedRows(),
            emulatorNetwork = isDebugEmulator(),
        )
    }

    private fun scheduleGraceTick(gen: Long) {
        val runnable = object : Runnable {
            override fun run() {
                graceRunnables.remove(this)
                if (!_state.value.started) return
                val removed = registry.tick(System.currentTimeMillis(), 5000L)
                if (removed.isNotEmpty()) {
                    logLan("grace_expired", "grace_tick", "gen=$gen removed=${removed.size}")
                }
                publishRows()
            }
        }
        graceRunnables.add(runnable)
        mainHandler.postDelayed(runnable, 5000L)
    }

    // ------------------------------------------------------------- emulator

    private fun startHostProbeIfNeeded(trigger: String) {
        if (!isDebugEmulator()) return
        if (!_state.value.started) return
        if (hostProbeJob?.isActive == true) return
        restartHostProbe(trigger)
    }

    private fun restartHostProbe(trigger: String) {
        if (!isDebugEmulator()) return
        cancelHostProbe()
        // Never let a pooled connection from the previous mapping/port answer a new probe.
        hostProbeClient.connectionPool.evictAll()
        emulatorHostRow = null
        val token = probeJobToken
        if (_state.value.started) {
            _state.value = _state.value.copy(
                emulatorProbeStatus = EmulatorProbeStatus.UNKNOWN,
                emulatorNetwork = true,
                rows = mergedRows(),
            )
        }
        hostProbeJob = scope.launch {
            while (isActive && _state.value.started && token == probeJobToken) {
                val result = withContext(Dispatchers.IO) { probeEmulatorHost(token) }
                if (!isActive || token != probeJobToken) return@launch
                if (!_state.value.started || token != probeJobToken) return@launch
                val previousRow = emulatorHostRow
                val previousStatus = _state.value.emulatorProbeStatus
                emulatorHostRow = result.row
                _state.value = _state.value.copy(
                    emulatorProbeStatus = result.status,
                    emulatorNetwork = isDebugEmulator(),
                    rows = mergedRows(),
                )
                if (result.status != previousStatus || result.row != previousRow) {
                    logLan(
                        "emulator_probe",
                        trigger,
                        "originKind=${result.originKind ?: "-"} status=${result.status.name} " +
                            "httpStatus=${result.httpStatus ?: "-"} onlineRows=${_state.value.rows.count { it.present }}",
                    )
                }
                delay(EMULATOR_PROBE_INTERVAL_MS)
            }
        }
    }

    private fun cancelHostProbe() {
        probeJobToken += 1
        hostProbeJob?.cancel()
        hostProbeJob = null
        activeProbeCall?.cancel()
        activeProbeCall = null
    }

    private fun probeEmulatorHost(token: Long): EmulatorProbeResult {
        val attempts = ArrayList<EmulatorProbeAttempt>()
        var lastStatus: Int? = null
        for (origin in emulatorHostProbeOrigins()) {
            if (token != probeJobToken) break
            val request = Request.Builder()
                .url("$origin/api/meta")
                .header("Connection", "close")
                .get()
                .build()
            val call = hostProbeClient.newCall(request)
            activeProbeCall = call
            try {
                call.execute().use { response ->
                    lastStatus = response.code
                    val challenge = response.header("WWW-Authenticate")
                    val kind = if (looksLikeHarnessProbeResponse(response.code, challenge)) {
                        EmulatorAttemptKind.SUCCESS
                    } else {
                        EmulatorAttemptKind.RESPONSE_MISMATCH
                    }
                    attempts.add(EmulatorProbeAttempt(origin, kind, response.code))
                }
            } catch (e: ConnectException) {
                attempts.add(EmulatorProbeAttempt(origin, EmulatorAttemptKind.CONNECTION_REFUSED))
            } catch (e: SocketTimeoutException) {
                attempts.add(EmulatorProbeAttempt(origin, EmulatorAttemptKind.TIMEOUT))
            } catch (e: Throwable) {
                attempts.add(EmulatorProbeAttempt(origin, EmulatorAttemptKind.IO_ERROR))
            } finally {
                if (activeProbeCall === call) activeProbeCall = null
            }
        }
        val decision = classifyEmulatorProbe(attempts)
        val row = if (decision.status == EmulatorProbeStatus.CONNECTED && decision.origin != null) {
            emulatorHostLanRow(decision.origin)
        } else {
            null
        }
        val success = attempts.firstOrNull { it.kind == EmulatorAttemptKind.SUCCESS }
        return EmulatorProbeResult(
            status = decision.status,
            row = row,
            originKind = decision.origin?.let { emulatorProbeOriginKind(it) },
            httpStatus = success?.httpStatus ?: lastStatus,
        )
    }

    // ------------------------------------------------------------ resources

    private fun acquireMulticastLock() {
        if (multicastLock?.isHeld == true) return
        val manager = wifi
        if (manager == null) {
            logLan("multicast_lock", "acquire", "held=false reason=no_wifi_manager")
            return
        }
        runCatching {
            val lock = manager.createMulticastLock("xgrass-mdns")
            lock.setReferenceCounted(false)
            lock.acquire()
            multicastLock = lock
            logLan("multicast_lock", "acquire", "held=true")
        }.onFailure {
            logLan("multicast_lock", "acquire", "held=false error=${it.javaClass.simpleName}")
        }
    }

    private fun releaseMulticastLock() {
        runCatching { multicastLock?.let { if (it.isHeld) it.release() } }
        multicastLock = null
    }

    // --------------------------------------------------------------- timers

    private fun cancelStartWatchdog() {
        startWatchdogRunnable?.let { mainHandler.removeCallbacks(it) }
        startWatchdogRunnable = null
    }

    private fun cancelStopWatchdog() {
        stopWatchdogRunnable?.let { mainHandler.removeCallbacks(it) }
        stopWatchdogRunnable = null
    }

    private fun cancelWatchdogs() {
        cancelStartWatchdog()
        cancelStopWatchdog()
    }

    private fun cancelRetry() {
        retryRunnable?.let { mainHandler.removeCallbacks(it) }
        retryRunnable = null
    }

    /** Same-name mDNS loss is ambiguous; re-browse inside the 5s grace to confirm still-online instances. */
    private fun scheduleLostReconfirm(trigger: String) {
        lostReconfirmRunnable?.let { mainHandler.removeCallbacks(it) }
        val runnable = Runnable {
            lostReconfirmRunnable = null
            if (!_state.value.started || owners.isEmpty() || !currentNetworkAvailable) return@Runnable
            if (!hasNearbyWifiPermission() && !isDebugEmulator()) return@Runnable
            if (listenerState != LanListenerPhase.STARTED && listenerState != LanListenerPhase.STARTING) return@Runnable
            requestBrowseRestart(
                clear = false,
                resetWait = false,
                resetEvidence = false,
                trigger = trigger,
            )
        }
        lostReconfirmRunnable = runnable
        mainHandler.postDelayed(runnable, LOST_RECONFIRM_DELAY_MS)
    }

    private fun cancelResolveWake() {
        resolveWakeRunnable?.let { mainHandler.removeCallbacks(it) }
        resolveWakeRunnable = null
    }

    private fun resetGraceRunnables() {
        for (runnable in graceRunnables) mainHandler.removeCallbacks(runnable)
        graceRunnables.clear()
    }

    private fun cancelAllTimers() {
        cancelWatchdogs()
        cancelRetry()
        lostReconfirmRunnable?.let { mainHandler.removeCallbacks(it) }
        lostReconfirmRunnable = null
        cancelResolveWake()
        resolveTimeoutRunnable?.let { mainHandler.removeCallbacks(it) }
        resolveTimeoutRunnable = null
        resetGraceRunnables()
    }

    private fun resetEvidenceInState() {
        _state.value = _state.value.copy(
            rawServiceCallbacks = 0,
            matchedServiceCallbacks = 0,
            typeMismatchCallbacks = 0,
            resolvePendingCount = 0,
            resolveFailureCount = 0,
            missingIdCount = 0,
            invalidPortCount = 0,
            noAddressCount = 0,
            conflictCount = 0,
        )
    }

    private fun nowMs(): Long = SystemClock.elapsedRealtime()

    private fun runOnMain(action: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) action() else mainHandler.post(action)
    }

    private fun postOnMain(action: () -> Unit) {
        mainHandler.post(action)
    }

    private fun logLan(event: String, trigger: String? = null, extra: String = "") {
        if (!BuildConfig.DEBUG) return
        val current = _state.value
        val elapsed = if (sessionStartedAt == 0L) 0L else SystemClock.elapsedRealtime() - sessionStartedAt
        val builder = StringBuilder()
            .append("session=").append(logSessionId)
            .append(" gen=").append(generation.get())
            .append(" t=").append(elapsed).append("ms")
            .append(" event=").append(event)
        if (!trigger.isNullOrBlank()) builder.append(" trigger=").append(trigger)
        builder
            .append(" net=").append(current.networkAvailable).append('/')
            .append(current.networkLabel.ifEmpty { "-" })
            .append(" lock=").append(multicastLock?.isHeld == true)
            .append(" confirmed=").append(current.discoveryConfirmed)
            .append(" onlineRows=").append(current.rows.count { it.present })
        if (extra.isNotEmpty()) builder.append(' ').append(extra)
        Log.d("XgrassLan", builder.toString())
    }

    companion object {
        /** Android NSD browse type (no `.local.`); Host still advertises [XGRASS_SERVICE_TYPE]. */
        const val SERVICE_TYPE = XGRASS_NSD_BROWSE_TYPE
        /** Emulator host probe is an active probe and refreshes every 30 seconds. */
        const val EMULATOR_PROBE_INTERVAL_MS = 30_000L
        const val START_CALLBACK_TIMEOUT_MS = 5_000L
        const val STOP_CALLBACK_TIMEOUT_MS = 3_000L
        const val MAX_CALLBACK_RECOVERY = 2
        const val ALREADY_ACTIVE_RETRY_MS = 250L
        const val LOST_RECONFIRM_DELAY_MS = 800L
    }
}

private fun CoroutineScope.cancel() {
    (coroutineContext[Job])?.cancel()
}
