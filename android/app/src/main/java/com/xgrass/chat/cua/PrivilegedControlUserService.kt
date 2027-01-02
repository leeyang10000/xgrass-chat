package com.xgrass.chat.cua

import android.content.Context

/**
 * Shizuku UserService. Runs as the privileged helper UID and never shares a
 * process with the main UI. The constructor taking [Context] is required by
 * Shizuku; the no-arg constructor exists for AIDL stubs.
 */
class PrivilegedControlUserService : IPrivilegedControl.Stub {
    private val core = PrivilegedUiCore(ControlProjection.BACKEND_SHIZUKU)

    @Suppress("unused")
    constructor()

    @Suppress("unused")
    constructor(context: Context) : this()

    override fun execute(requestJson: String?): String {
        val raw = requestJson?.trim().orEmpty()
        if (raw.isEmpty()) return PrivilegedUiProtocol.encodeError("INVALID_ARGUMENTS", "empty request")
        if (!core.isReady()) core.connect()
        if (!core.isReady()) {
            return PrivilegedUiProtocol.encodeError(
                "BACKEND_UNAVAILABLE",
                "UiAutomation is not available in this helper process",
            )
        }
        return core.execute(raw)
    }

    override fun disconnect() {
        core.disconnect()
    }
}
