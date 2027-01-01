package com.xgrass.chat.node

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Handler
import android.os.Looper
import com.xgrass.chat.BuildConfig
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

data class LanPublishState(
    val published: Boolean = false,
    val instanceName: String = "",
    val reason: String? = null,
)

/**
 * Publishes the single `_xgrass-harness._tcp` mDNS/NSD service for the phone
 * node. Rust skips its own mDNS publisher in embedded mode so the service is
 * never published twice.
 */
class LanPublisher(context: Context) {
    private val appContext = context.applicationContext
    private val nsd = appContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val main = Handler(Looper.getMainLooper())
    private val _state = MutableStateFlow(LanPublishState())
    val state: StateFlow<LanPublishState> = _state

    private var currentKey: String? = null
    private var generation = 0L
    private var listener: NsdManager.RegistrationListener? = null
    private var registeredInfo: NsdServiceInfo? = null

    fun sync(enabled: Boolean, harnessId: String, nodeName: String, port: Int, addresses: List<String>) {
        val key = if (enabled && harnessId.isNotBlank() && port > 0) {
            "$harnessId|$nodeName|$port|${addresses.sorted().joinToString(",")}"
        } else null
        if (key == currentKey) return
        currentKey = key
        stopRegistration(clearState = false)
        if (key == null) {
            _state.value = LanPublishState()
            return
        }
        val short = harnessId.removePrefix("h_").take(12)
        val instance = "xgrass-$short"
        val info = NsdServiceInfo().apply {
            serviceType = SERVICE_TYPE
            serviceName = instance
            setPort(port)
            setAttribute("id", harnessId)
            setAttribute("name", nodeName.ifBlank { "Xgrass Phone" })
            setAttribute("ver", BuildConfig.VERSION_NAME)
        }
        val gen = ++generation
        val registration = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(serviceInfo: NsdServiceInfo) {
                if (gen != generation) return
                registeredInfo = serviceInfo
                _state.value = LanPublishState(
                    published = true,
                    instanceName = serviceInfo.serviceName,
                )
            }

            override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                if (gen != generation) return
                listener = null
                _state.value = LanPublishState(
                    published = false,
                    instanceName = serviceInfo.serviceName,
                    reason = "nsd_register_failed_$errorCode",
                )
            }

            override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) {
                if (gen != generation) return
                registeredInfo = null
            }

            override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                if (gen != generation) return
                _state.value = LanPublishState(
                    published = false,
                    instanceName = serviceInfo.serviceName,
                    reason = "nsd_unregister_failed_$errorCode",
                )
            }
        }
        listener = registration
        _state.value = LanPublishState(published = false, instanceName = instance)
        main.post {
            if (gen != generation) return@post
            runCatching { nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, registration) }.onFailure { error ->
                listener = null
                _state.value = LanPublishState(
                    published = false,
                    instanceName = instance,
                    reason = "nsd_register_error_${error.javaClass.simpleName}",
                )
            }
        }
    }

    fun stop() {
        currentKey = null
        stopRegistration(clearState = true)
    }

    private fun stopRegistration(clearState: Boolean) {
        generation += 1
        val current = listener
        listener = null
        registeredInfo = null
        if (current != null) {
            runCatching { nsd.unregisterService(current) }
        }
        if (clearState) _state.value = LanPublishState()
    }

    companion object {
        const val SERVICE_TYPE = "_xgrass-harness._tcp."
    }
}
