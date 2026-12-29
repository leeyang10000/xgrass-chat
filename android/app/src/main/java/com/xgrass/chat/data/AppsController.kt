package com.xgrass.chat.data

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * UI-owned WebView/cookie operations used by [AppsController]. Implementations
 * live in the Compose/WebView layer; the controller itself never references an
 * Activity or WebView so it stays JVM-testable.
 */
interface AppViewHost {
    /** Stop and destroy the current WebView; wait until done on the main thread. */
    suspend fun destroyCurrentView()

    /** Wait for removeAllCookies and clear history/cache/site storage/SSL state. */
    suspend fun clearWebStorage(origin: String?)

    /**
     * Write every raw Set-Cookie value via CookieManager for the node app URL
     * (without query/fragment). Returns true only after all callbacks succeed.
     */
    suspend fun writeCookies(contextUrl: String, setCookies: List<String>): Boolean
}

data class AppsListState(
    val loading: Boolean = false,
    val loaded: Boolean = false,
    val apps: List<AppSummary> = emptyList(),
    val diagnostics: List<AppDiagnostic> = emptyList(),
    val error: String? = null,
    val busyKey: String? = null,
    val actionError: String? = null,
    val notice: String? = null,
)

sealed interface AppViewerState {
    data object Closed : AppViewerState

    data class Opening(
        val appKey: String,
        val appName: String?,
        val openId: Long,
    ) : AppViewerState

    data class Showing(
        val appKey: String,
        val appName: String,
        val openId: Long,
        val generation: Long,
        val origin: String,
        val entry: AppEntry,
        val builtin: Boolean,
    ) : AppViewerState

    data class Failed(
        val appKey: String?,
        val appName: String?,
        val message: String,
        val openId: Long,
        val retryable: Boolean = true,
    ) : AppViewerState

    data class Closing(
        val appKey: String,
        val appName: String?,
        val openId: Long,
    ) : AppViewerState
}

private val knowledgeArtifactId = Regex("[A-Za-z0-9._:-]{1,160}")
internal fun validKnowledgeArtifactId(raw: String): Boolean = knowledgeArtifactId.matches(raw.trim())

private enum class OpenSource { Manual, Worker }

private sealed interface OpenMode {
    val key: String

    data class Manual(
        override val key: String,
        val libraryTask: Int? = null,
        val knowledgeArtifact: String? = null,
    ) : OpenMode
    data class WorkerRecord(override val key: String, val record: AppOpenRecord) : OpenMode
    data class WorkerKey(override val key: String) : OpenMode
}

private data class PreviousView(
    val key: String?,
    val session: NodeSession?,
)

private data class PendingWorkerOpen(val generation: Long, val key: String)

/**
 * Single active app view state machine with serialized open/close, generation
 * and openId fencing, cookie/storage cleanup and worker app-open consumption.
 */
class AppsController(
    private val nodeManager: NodeSessionManager,
    private val repository: AppsDataSource,
    private val host: AppViewHost,
    scopeDispatcher: CoroutineDispatcher = Dispatchers.Main.immediate,
    private val closeTimeoutMs: Long = 2500L,
    private val nowMs: () -> Long = { System.currentTimeMillis() },
) {
    private val scope = CoroutineScope(SupervisorJob() + scopeDispatcher)
    private val stateLock = Any()
    private val hostMutex = Mutex()
    private val operationMutex = Mutex()

    private val _listState = MutableStateFlow(AppsListState())
    val listState: StateFlow<AppsListState> = _listState
    private val _viewerState = MutableStateFlow<AppViewerState>(AppViewerState.Closed)
    val viewerState: StateFlow<AppViewerState> = _viewerState

    private var openCounter = 0L
    private var listSeq = 0L
    private var operationJob: Job? = null
    private var activeKey: String? = null
    private var activeSession: NodeSession? = null
    private var displayedKey: String? = null
    private var displayedSession: NodeSession? = null
    private var activeSource: OpenSource = OpenSource.Manual
    private var uiVisible = false
    private var pendingWorker: PendingWorkerOpen? = null
    private val seenWorkerEvents = LinkedHashSet<String>()
    private var pendingLibraryTaskId: Int? = null
    private var pendingKnowledgeArtifactId: String? = null

    fun refreshList() {
        val session = nodeManager.current() ?: return
        val generation = session.generation
        val seq = synchronized(stateLock) {
            listSeq += 1
            listSeq
        }
        synchronized(stateLock) {
            _listState.value = _listState.value.copy(loading = true, error = null)
        }
        scope.launch {
            try {
                val payload = repository.listApps(session)
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    if (seq != listSeq) return@launch
                    _listState.value = _listState.value.copy(
                        loading = false,
                        loaded = true,
                        apps = payload.apps,
                        diagnostics = payload.diagnostics,
                        error = null,
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: HarnessError) {
                if (!isCurrentGeneration(generation)) return@launch
                if (e.isNodeAuthRejected) {
                    nodeManager.reportAuthFailure(generation, e)
                    return@launch
                }
                synchronized(stateLock) {
                    if (seq != listSeq) return@launch
                    _listState.value = _listState.value.copy(loading = false, error = friendlyMessage(e))
                }
            } catch (e: AppFailure) {
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    if (seq != listSeq) return@launch
                    _listState.value = _listState.value.copy(loading = false, error = e.message ?: "加载应用失败")
                }
            } catch (e: Throwable) {
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    if (seq != listSeq) return@launch
                    _listState.value = _listState.value.copy(loading = false, error = friendlyMessage(e))
                }
            }
        }
    }

    fun clearActionError() {
        synchronized(stateLock) {
            _listState.value = _listState.value.copy(actionError = null)
        }
    }

    fun dismissNotice() {
        synchronized(stateLock) {
            _listState.value = _listState.value.copy(notice = null)
        }
    }

    /** Toggle start/stop for one app; ignores repeats while another action is busy. */
    fun toggleApp(key: String) {
        val session = nodeManager.current() ?: return
        val generation = session.generation
        val summary = synchronized(stateLock) {
            if (_listState.value.busyKey != null) return
            _listState.value = _listState.value.copy(busyKey = key, actionError = null)
            _listState.value.apps.firstOrNull { it.key == key }
        }
        val stopping = summary?.status == "running"
        scope.launch {
            try {
                val updated = if (stopping) {
                    // Stopping the currently displayed app must exit the view first.
                    val showingKey = synchronized(stateLock) {
                        when (val state = _viewerState.value) {
                            is AppViewerState.Showing -> state.appKey
                            is AppViewerState.Opening -> state.appKey
                            is AppViewerState.Failed -> state.appKey
                            else -> null
                        }
                    }
                    if (showingKey == key) {
                        closeViewInternal(clearPending = false, closeRemote = false)
                        // Wait for view destruction/cookie cleanup before stopping.
                        operationJob?.join()
                    }
                    repository.stopApp(session, key)
                } else {
                    repository.startApp(session, key)
                }
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    if (_listState.value.busyKey == key) {
                        val current = _listState.value
                        _listState.value = current.copy(
                            busyKey = null,
                            apps = current.apps.map { if (it.key == key && updated.key == key) updated else it },
                            notice = if (stopping) "已停止应用" else "已启动应用",
                        )
                    }
                }
                refreshList()
            } catch (e: CancellationException) {
                throw e
            } catch (e: HarnessError) {
                if (!isCurrentGeneration(generation)) return@launch
                if (e.isNodeAuthRejected) {
                    nodeManager.reportAuthFailure(generation, e)
                    return@launch
                }
                synchronized(stateLock) {
                    if (_listState.value.busyKey == key) {
                        _listState.value = _listState.value.copy(busyKey = null, actionError = friendlyMessage(e))
                    }
                }
            } catch (e: Throwable) {
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    if (_listState.value.busyKey == key) {
                        _listState.value = _listState.value.copy(
                            busyKey = null,
                            actionError = e.message ?: "应用操作失败",
                        )
                    }
                }
            }
        }
    }

    fun installZip(bytes: ByteArray, fileName: String) {
        val session = nodeManager.current() ?: return
        val generation = session.generation
        synchronized(stateLock) {
            if (_listState.value.busyKey != null) return
            if (bytes.size > AppsRepository.MAX_APP_ZIP_UPLOAD_BYTES) {
                _listState.value = _listState.value.copy(actionError = "应用压缩包超过 48 MB 上限（中继 64 MB base64 限制）")
                return
            }
            _listState.value = _listState.value.copy(busyKey = "zip:install", actionError = null, notice = null)
        }
        scope.launch {
            try {
                val summary = repository.installZip(session, bytes)
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    _listState.value = _listState.value.copy(
                        busyKey = null,
                        notice = "已安装 ${summary.name.ifBlank { fileName }}",
                    )
                }
                refreshList()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    _listState.value = _listState.value.copy(
                        busyKey = null,
                        actionError = friendlyMessage(e),
                    )
                }
            }
        }
    }

    fun uninstallApp(key: String, purgeData: Boolean) {
        val session = nodeManager.current() ?: return
        val generation = session.generation
        synchronized(stateLock) {
            if (_listState.value.busyKey != null) return
            _listState.value = _listState.value.copy(busyKey = key, actionError = null, notice = null)
        }
        scope.launch {
            try {
                repository.uninstallApp(session, key, purgeData)
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    _listState.value = _listState.value.copy(busyKey = null, notice = "已卸载应用")
                }
                refreshList()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                if (!isCurrentGeneration(generation)) return@launch
                synchronized(stateLock) {
                    _listState.value = _listState.value.copy(busyKey = null, actionError = friendlyMessage(e))
                }
            }
        }
    }

    /** Fetch zip bytes; [onReady] runs on the controller dispatcher (Main by default). */
    fun exportZip(key: String, onReady: (Result<AppExportZip>) -> Unit) {
        val session = nodeManager.current() ?: return
        val generation = session.generation
        synchronized(stateLock) {
            if (_listState.value.busyKey != null) return
            _listState.value = _listState.value.copy(busyKey = key, actionError = null, notice = null)
        }
        scope.launch {
            val result = try {
                Result.success(repository.exportZip(session, key))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                Result.failure(e)
            }
            if (!isCurrentGeneration(generation)) return@launch
            synchronized(stateLock) {
                _listState.value = _listState.value.copy(
                    busyKey = null,
                    actionError = result.exceptionOrNull()?.let(::friendlyMessage),
                )
            }
            if (result.isSuccess) onReady(result)
        }
    }

    fun openLibraryForTask(taskId: Int) {
        if (taskId <= 0) return
        val session = nodeManager.current() ?: return
        beginOpen(session, OpenMode.Manual("release:library", libraryTask = taskId), OpenSource.Manual)
    }

    fun consumePendingLibraryTask(): Int? = synchronized(stateLock) {
        pendingLibraryTaskId.also { pendingLibraryTaskId = null }
    }

    fun openKnowledgeForArtifact(artifactId: String) {
        val id = artifactId.trim()
        if (!validKnowledgeArtifactId(id)) return
        val session = nodeManager.current() ?: return
        beginOpen(session, OpenMode.Manual("release:knowledge", knowledgeArtifact = id), OpenSource.Manual)
    }

    fun consumePendingKnowledgeArtifact(): String? = synchronized(stateLock) {
        pendingKnowledgeArtifactId.also { pendingKnowledgeArtifactId = null }
    }

    private fun reopenMode(key: String) = synchronized(stateLock) {
        OpenMode.Manual(key, pendingLibraryTaskId, pendingKnowledgeArtifactId)
    }

    /** Manual Launchpad open. Multi-instance re-opens replace the current phone view. */
    fun openApp(key: String) {
        if (AppKeys.parse(key) == null) return
        val session = nodeManager.current() ?: return
        val summary = synchronized(stateLock) {
            _listState.value.apps.firstOrNull { it.key == key }
        }
        val multiInstance = summary?.multiInstance ?: true
        val existingShowingSame = synchronized(stateLock) {
            val state = _viewerState.value
            state is AppViewerState.Showing && state.appKey == key && state.generation == session.generation
        }
        if (existingShowingSame && !multiInstance) return
        val openingSame = synchronized(stateLock) {
            val state = _viewerState.value
            state is AppViewerState.Opening && state.appKey == key
        }
        if (openingSame) return
        beginOpen(session, OpenMode.Manual(key), OpenSource.Manual)
    }

    fun refreshActiveApp() {
        val state = synchronized(stateLock) { _viewerState.value }
        val key = when (state) {
            is AppViewerState.Showing -> state.appKey
            is AppViewerState.Failed -> state.appKey
            else -> null
        } ?: return
        val session = synchronized(stateLock) { activeSession } ?: return
        if (!nodeManager.isCurrent(session.generation)) return
        beginOpen(session, reopenMode(key), activeSource)
    }

    fun retryFailed() {
        val state = synchronized(stateLock) { _viewerState.value } as? AppViewerState.Failed ?: return
        val key = state.appKey ?: return
        val session = synchronized(stateLock) { activeSession } ?: nodeManager.current() ?: return
        if (!nodeManager.isCurrent(session.generation)) return
        beginOpen(session, reopenMode(key), activeSource)
    }

    /** Close only releases the phone view (never stops the node runtime). */
    fun closeView() {
        closeViewInternal(clearPending = true, closeRemote = true)
    }

    private fun closeViewInternal(clearPending: Boolean, closeRemote: Boolean) {
        val state = synchronized(stateLock) { _viewerState.value }
        if (state is AppViewerState.Closed || state is AppViewerState.Closing) {
            if (clearPending) synchronized(stateLock) { pendingWorker = null }
            return
        }
        var closingId = 0L
        val previous = synchronized(stateLock) {
            if (clearPending) pendingWorker = null
            pendingLibraryTaskId = null
            pendingKnowledgeArtifactId = null
            openCounter += 1
            closingId = openCounter
            val key = when (state) {
                is AppViewerState.Showing -> state.appKey
                is AppViewerState.Opening -> state.appKey
                is AppViewerState.Failed -> state.appKey
                else -> activeKey
            }
            val name = when (state) {
                is AppViewerState.Showing -> state.appName
                is AppViewerState.Opening -> state.appName
                is AppViewerState.Failed -> state.appName
                else -> null
            }
            if (key != null) {
                _viewerState.value = AppViewerState.Closing(key, name, closingId)
            } else {
                _viewerState.value = AppViewerState.Closed
            }
            PreviousView(activeKey, activeSession)
        }
        if (previous.key == null) return
        operationJob?.cancel()
        operationJob = scope.launch {
            operationMutex.withLock {
                val session = previous.session
                val generation = session?.generation
                hostMutex.withLock {
                    withContext(NonCancellable) { host.destroyCurrentView() }
                }
                if (closeRemote) {
                    attemptRemoteClose(previous.key, session, generation)
                }
                hostMutex.withLock {
                    withContext(NonCancellable) { host.clearWebStorage(session?.origin) }
                }
                synchronized(stateLock) {
                    if (activeKey == previous.key && activeSession === previous.session) {
                        activeKey = null
                        activeSession = null
                    }
                    if (displayedKey == previous.key && displayedSession === previous.session) {
                        displayedKey = null
                        displayedSession = null
                    }
                    val current = _viewerState.value
                    if (current is AppViewerState.Closing && current.openId == closingId) {
                        _viewerState.value = AppViewerState.Closed
                    }
                }
            }
        }
    }

    private fun beginOpen(session: NodeSession, mode: OpenMode, source: OpenSource) {
        val generation = session.generation
        val key = mode.key
        val appName = synchronized(stateLock) {
            _listState.value.apps.firstOrNull { it.key == key }?.name
        }
        val previous = synchronized(stateLock) {
            val prev = PreviousView(displayedKey, displayedSession)
            pendingLibraryTaskId = (mode as? OpenMode.Manual)?.libraryTask
            pendingKnowledgeArtifactId = (mode as? OpenMode.Manual)?.knowledgeArtifact
            openCounter += 1
            val openId = openCounter
            _viewerState.value = AppViewerState.Opening(key, appName, openId)
            activeKey = key
            activeSession = session
            activeSource = source
            prev
        }
        operationJob?.cancel()
        operationJob = scope.launch {
            operationMutex.withLock {
                performOpen(session, generation, mode, source, previous)
            }
        }
    }

    private suspend fun performOpen(
        session: NodeSession,
        generation: Long,
        mode: OpenMode,
        source: OpenSource,
        previous: PreviousView,
    ) {
        val key = mode.key
        val openId = synchronized(stateLock) {
            when (val state = _viewerState.value) {
                is AppViewerState.Opening -> state.openId
                else -> -1L
            }
        }
        if (openId < 0 || !isCurrentGeneration(generation)) return
        var appName = synchronized(stateLock) { (_viewerState.value as? AppViewerState.Opening)?.appName }
        try {
            // 1. Invalidate old callbacks, stop/destroy old view, timed close
            // with the original session, then wait for cookie/storage cleanup.
            hostMutex.withLock {
                withContext(NonCancellable) { host.destroyCurrentView() }
            }
            if (!isCurrentOpen(generation, openId)) return
            if (previous.key != null) {
                attemptRemoteClose(previous.key, previous.session, previous.session?.generation)
            }
            synchronized(stateLock) {
                if (displayedKey == previous.key && displayedSession === previous.session) {
                    displayedKey = null
                    displayedSession = null
                }
            }
            hostMutex.withLock {
                withContext(NonCancellable) {
                    host.clearWebStorage(previous.session?.origin ?: session.origin)
                }
            }
            if (!isCurrentOpen(generation, openId)) return

            // 2. Obtain a valid open record for the selected path.
            val record = when (mode) {
                is OpenMode.Manual, is OpenMode.WorkerKey -> repository.openApp(session, key)
                is OpenMode.WorkerRecord -> {
                    if (session.relayAccess != null) {
                        // Relay: never exchange the SSE-embedded ticket; call
                        // POST /api/apps/open once to get the RPC-bound ticket.
                        repository.openApp(session, key)
                    } else if (AppLaunchPolicy.ticketUsable(mode.record, nowMs())) {
                        mode.record
                    } else {
                        // Direct missing/expired ticket: at most one fallback open.
                        repository.openApp(session, key)
                    }
                }
            }
            if (!isCurrentOpen(generation, openId)) return
            appName = record.app.name.ifBlank { appName ?: key }
            synchronized(stateLock) {
                val current = _viewerState.value
                if (current is AppViewerState.Opening && current.openId == openId) {
                    _viewerState.value = current.copy(appName = appName)
                }
            }

            // 3. Exchange ticket and write the returned app cookies.
            val exchange = repository.launchFromRecord(session, record, key)
            if (!isCurrentOpen(generation, openId)) return
            val contextUrl = AppLaunchPolicy.cookieContextUrl(session.origin, exchange.entry)
            val cookiesWritten = hostMutex.withLock {
                withContext(NonCancellable) { host.writeCookies(contextUrl, exchange.cookies) }
            }
            if (!isCurrentOpen(generation, openId)) return
            if (!cookiesWritten) {
                throw AppFailure("写入应用会话 Cookie 失败，请重新打开应用", "cookie_write_failed")
            }

            // 4. Do not create a WebView while backgrounded/modal-blocked.
            val visible = synchronized(stateLock) { uiVisible }
            if (!visible) {
                hostMutex.withLock {
                    withContext(NonCancellable) { host.clearWebStorage(session.origin) }
                }
                synchronized(stateLock) {
                    if (source == OpenSource.Worker && isCurrentOpen(generation, openId)) {
                        pendingWorker = PendingWorkerOpen(generation, key)
                    }
                    if (isCurrentOpen(generation, openId)) {
                        _viewerState.value = AppViewerState.Closed
                        if (activeKey == key) activeKey = null
                        if (activeSession === session) activeSession = null
                    }
                }
                return
            }

            synchronized(stateLock) {
                if (!isCurrentOpen(generation, openId)) return
                displayedKey = key
                displayedSession = session
                _viewerState.value = AppViewerState.Showing(
                    appKey = key,
                    appName = appName ?: key,
                    openId = openId,
                    generation = generation,
                    origin = session.origin,
                    entry = exchange.entry,
                    builtin = record.app.builtin,
                )
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: HarnessError) {
            if (!isCurrentOpen(generation, openId)) return
            if (e.isNodeAuthRejected) {
                nodeManager.reportAuthFailure(generation, e)
                return
            }
            failOpen(session, generation, openId, key, appName, friendlyMessage(e), retryable = true)
        } catch (e: AppFailure) {
            if (!isCurrentOpen(generation, openId)) return
            failOpen(session, generation, openId, key, appName, e.message ?: "打开应用失败", retryable = true)
        } catch (e: Throwable) {
            if (!isCurrentOpen(generation, openId)) return
            failOpen(session, generation, openId, key, appName, friendlyMessage(e), retryable = true)
        }
    }

    private suspend fun failOpen(
        session: NodeSession,
        generation: Long,
        openId: Long,
        key: String,
        appName: String?,
        message: String,
        retryable: Boolean,
    ) {
        if (!isCurrentOpen(generation, openId)) return
        synchronized(stateLock) {
            if (!isCurrentOpen(generation, openId)) return
            openCounter += 1
            val failedId = openCounter
            _viewerState.value = AppViewerState.Failed(
                appKey = key,
                appName = appName,
                message = message,
                openId = failedId,
                retryable = retryable,
            )
        }
        hostMutex.withLock {
            withContext(NonCancellable) { host.clearWebStorage(session.origin) }
        }
    }

    private suspend fun attemptRemoteClose(
        key: String?,
        session: NodeSession?,
        generation: Long?,
    ) {
        if (key == null || session == null || generation == null) return
        // Never borrow a new session after a node switch: only close with the
        // exact original session while its generation is still current.
        if (!nodeManager.isCurrent(generation) || nodeManager.current() !== session) return
        try {
            val result = withTimeoutOrNull(closeTimeoutMs) {
                repository.closeApp(session, key)
            }
            if (result == null) {
                setCloseUnconfirmed()
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: HarnessError) {
            if (e.status == 401 || e.status == 403) {
                // Local close still succeeded; do not misreport as node logout.
                setCloseUnconfirmed()
            } else {
                setCloseUnconfirmed()
            }
        } catch (_: Throwable) {
            setCloseUnconfirmed()
        }
    }

    private fun setCloseUnconfirmed() {
        synchronized(stateLock) {
            _listState.value = _listState.value.copy(notice = "本地视图已关闭，远端应用会话未确认")
        }
    }

    /** Called by the WebView layer for main-document load failures. */
    fun onWebLoadFailed(openId: Long, message: String) {
        failShowing(openId, message)
    }

    /** SSL errors are cancelled unless the session pin matches; surface a specific reason. */
    fun onWebSslError(openId: Long, message: String? = null) {
        failShowing(
            openId,
            message ?: "无法验证该应用页面的 TLS 证书。请确认节点证书与当前会话钉扎一致，或为节点配置系统受信证书。",
        )
    }

    fun onRenderProcessGone(openId: Long) {
        failShowing(openId, "应用渲染进程已退出，请重新打开应用")
    }

    private fun failShowing(openId: Long, message: String) {
        val state = synchronized(stateLock) { _viewerState.value }
        if (state !is AppViewerState.Showing || state.openId != openId) return
        val session = synchronized(stateLock) { activeSession }
        val generation = state.generation
        if (!isCurrentGeneration(generation)) return
        synchronized(stateLock) {
            if (_viewerState.value !== state) return
            openCounter += 1
            displayedKey = null
            displayedSession = null
            _viewerState.value = AppViewerState.Failed(
                appKey = state.appKey,
                appName = state.appName,
                message = message,
                openId = openCounter,
                retryable = true,
            )
        }
        operationJob?.cancel()
        operationJob = scope.launch {
            operationMutex.withLock {
                hostMutex.withLock {
                    withContext(NonCancellable) { host.destroyCurrentView() }
                }
                attemptRemoteClose(state.appKey, session, generation)
                hostMutex.withLock {
                    withContext(NonCancellable) { host.clearWebStorage(session?.origin) }
                }
            }
        }
    }

    // ------------------------------------------------------- worker events

    /** Worker `app-open` is a show request. User/Launchpad opens stay local. */
    fun onChatEvent(generation: Long, event: ChatEvent) {
        if (event.type != "app-open") return
        val session = nodeManager.current() ?: return
        if (session.generation != generation || !isCurrentGeneration(generation)) return
        val record = AppsParser.parseWorkerOpenEvent(event.raw) ?: return
        val key = record.app.key
        if (AppKeys.parse(key) == null) return
        val signature = "$generation:${event.raw.toString().hashCode()}:$key"
        var visible = false
        synchronized(stateLock) {
            if (!seenWorkerEvents.add(signature)) return
            if (seenWorkerEvents.size > 64) {
                val first = seenWorkerEvents.firstOrNull()
                if (first != null) seenWorkerEvents.remove(first)
            }
            val state = _viewerState.value
            val sameOpening = state is AppViewerState.Opening && state.appKey == key
            val sameShowing = state is AppViewerState.Showing && state.appKey == key && state.generation == generation
            if (sameOpening || sameShowing) {
                // Same key already opening/showing: focus existing view only.
                return
            }
            visible = uiVisible
            if (!visible) {
                pendingWorker = PendingWorkerOpen(generation, key)
                return
            }
        }
        if (visible) {
            beginOpen(session, OpenMode.WorkerRecord(key, record), OpenSource.Worker)
        }
    }

    /** True when the activity is resumed and no modal overlay occupies the screen. */
    fun setUiVisible(visible: Boolean) {
        var pending: PendingWorkerOpen? = null
        synchronized(stateLock) {
            uiVisible = visible
            if (visible) {
                val candidate = pendingWorker
                pendingWorker = null
                if (candidate != null && isCurrentGeneration(candidate.generation)) {
                    pending = candidate
                }
            }
        }
        val item = pending ?: return
        val session = nodeManager.current() ?: return
        if (session.generation != item.generation || !isCurrentGeneration(item.generation)) return
        val state = synchronized(stateLock) { _viewerState.value }
        if (state is AppViewerState.Opening && state.appKey == item.key) return
        if (state is AppViewerState.Showing && state.appKey == item.key && state.generation == item.generation) return
        beginOpen(session, OpenMode.WorkerKey(item.key), OpenSource.Worker)
    }

    /** Node switch/disconnect/auth loss: local cleanup only, never close via new session. */
    fun onSessionReset(generation: Long) {
        val oldSession = synchronized(stateLock) {
            val previousSession = activeSession
            pendingWorker = null
            pendingLibraryTaskId = null
            pendingKnowledgeArtifactId = null
            listSeq += 1
            openCounter += 1
            operationJob?.cancel()
            operationJob = null
            activeKey = null
            activeSession = null
            displayedKey = null
            displayedSession = null
            _viewerState.value = AppViewerState.Closed
            _listState.value = AppsListState()
            seenWorkerEvents.clear()
            previousSession
        }
        val origin = oldSession?.origin
        scope.launch {
            operationMutex.withLock {
                hostMutex.withLock {
                    withContext(NonCancellable) {
                        host.destroyCurrentView()
                        host.clearWebStorage(origin)
                    }
                }
            }
        }
    }

    /** Called when the Activity is recreated (for example after process/config rebuild). */
    fun onHostRecreated() {
        val state = synchronized(stateLock) { _viewerState.value }
        if (state is AppViewerState.Showing || state is AppViewerState.Opening) {
            refreshActiveApp()
        }
    }

    private fun isCurrentGeneration(generation: Long): Boolean =
        generation == nodeManager.currentGeneration() && nodeManager.isCurrent(generation)

    private fun isCurrentOpen(generation: Long, openId: Long): Boolean {
        if (!isCurrentGeneration(generation)) return false
        return synchronized(stateLock) {
            val state = _viewerState.value
            state is AppViewerState.Opening && state.openId == openId
        }
    }

    private fun friendlyMessage(e: Throwable): String = when (e) {
        is HarnessError -> when {
            e.certificate -> "节点证书不受信任"
            e.status == 401 -> "节点凭据被拒绝（401），请重新鉴权"
            e.status == 403 -> "权限不足（403）"
            e.network -> e.message ?: "网络错误"
            else -> e.message ?: "操作失败"
        }
        else -> e.message ?: "操作失败"
    }

    fun dispose() {
        scope.cancel()
    }
}
