package com.xgrass.chat.cua

/** Result of resolving the single backend authorized by the current projection. */
sealed interface BackendResolution {
    data class Ready(
        val backend: String,
        val route: String,
        val platform: ControlPlatform,
    ) : BackendResolution

    data class Unavailable(val code: String, val message: String) : BackendResolution
}

/**
 * Resolves exactly the backend and screen route authorized by the current
 * grant. It never probes another backend as a fallback, and a privileged
 * backend is only reachable with an explicit matching authorization.
 */
class ControlBackendRegistry {
    private data class Slot(
        val ready: () -> Boolean,
        val platform: () -> ControlPlatform?,
        val epoch: (() -> Long)? = null,
    )

    private val lock = Any()
    private val slots = LinkedHashMap<Pair<String, String>, Slot>()

    fun register(
        backend: String,
        route: String = ControlProjection.ROUTE_MAIN,
        epoch: (() -> Long)? = null,
        ready: () -> Boolean,
        platform: () -> ControlPlatform?,
    ) {
        val normalizedBackend = backend.trim().lowercase()
        val normalizedRoute = route.trim().lowercase()
        if (normalizedBackend !in ControlProjection.BACKENDS) return
        if (normalizedRoute != ControlProjection.ROUTE_MAIN &&
            normalizedRoute != ControlProjection.ROUTE_BACKGROUND
        ) return
        synchronized(lock) {
            slots[normalizedBackend to normalizedRoute] = Slot(ready, platform, epoch)
        }
    }

    fun clear() {
        synchronized(lock) { slots.clear() }
    }

    /**
     * Caller must already have verified grant epoch, task identity, backend
     * epoch and route against the authoritative projection. This method only
     * checks the exact selected backend/route pair and its readiness.
     */
    fun resolve(projection: ControlProjection): BackendResolution {
        val backend = projection.backend.trim().lowercase()
        val route = projection.route.trim().lowercase()
        if (backend !in ControlProjection.BACKENDS) {
            return BackendResolution.Unavailable(
                "BACKEND_UNAVAILABLE",
                "所选控制后端无效，不会改用其他后端。",
            )
        }
        if (route != ControlProjection.ROUTE_MAIN && route != ControlProjection.ROUTE_BACKGROUND) {
            return BackendResolution.Unavailable("ROUTE_MISMATCH", "目标屏幕路由无效")
        }
        if (!projection.ready) {
            return BackendResolution.Unavailable(
                if (route == ControlProjection.ROUTE_BACKGROUND) "ROUTE_UNAVAILABLE" else "BACKEND_UNAVAILABLE",
                "所选控制后端未就绪，不会改用其他后端。",
            )
        }
        val slot = synchronized(lock) { slots[backend to route] }
        if (slot == null) {
            return BackendResolution.Unavailable(
                if (route == ControlProjection.ROUTE_BACKGROUND) "ROUTE_UNAVAILABLE" else "BACKEND_UNAVAILABLE",
                "所选控制后端未提供该屏幕的受控通道，不会改用其他后端。",
            )
        }
        val platform = runCatching { slot.platform() }.getOrNull()
        val slotReady = runCatching { slot.ready() }.getOrDefault(false)
        val epochMatches = slot.epoch?.let { provider ->
            runCatching { provider() == projection.backendEpoch }.getOrDefault(false)
        } ?: true
        if (platform == null || !slotReady || !platform.ready() || !epochMatches) {
            return BackendResolution.Unavailable(
                if (route == ControlProjection.ROUTE_BACKGROUND) "ROUTE_UNAVAILABLE" else "BACKEND_UNAVAILABLE",
                "所选控制后端当前不可用，不会改用其他后端。",
            )
        }
        return BackendResolution.Ready(backend, route, platform)
    }

    /** Preview/UI helper: never queries a non-selected backend. */
    fun platformFor(projection: ControlProjection): ControlPlatform? {
        return when (val resolved = resolve(projection)) {
            is BackendResolution.Ready -> resolved.platform
            is BackendResolution.Unavailable -> null
        }
    }

    fun isReady(projection: ControlProjection): Boolean = resolve(projection) is BackendResolution.Ready
}
