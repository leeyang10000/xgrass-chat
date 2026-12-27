package com.xgrass.chat.data

import com.xgrass.chat.notify.LocalNotificationManager
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

private val localKeys = mapOf(
    "chat_done" to LocalNotificationManager.KEY_DONE,
    "schedule_reminder" to LocalNotificationManager.KEY_REMINDER,
    "approval_ask" to LocalNotificationManager.KEY_APPROVAL,
)

internal data class DeviceNotificationState(
    val preferences: Map<String, Boolean>,
    val rowId: String? = null,
    val provider: String = "none",
    val busy: Boolean = false,
    val error: String? = null,
)

internal class DeviceNotifications(private val store: SecureStore) {
    private val lock = Mutex()
    private fun readLocal() = localKeys.mapValues { (_, key) -> store.getPref(key, "1") != "0" }
    private val current = MutableStateFlow(DeviceNotificationState(readLocal()))
    val state: StateFlow<DeviceNotificationState> = current

    fun reset() {
        current.value = DeviceNotificationState(readLocal())
    }

    private fun save(prefs: Map<String, Boolean>) {
        for ((kind, key) in localKeys) store.setPref(key, if (prefs.getValue(kind)) "1" else "0")
    }

    suspend fun register(api: ServerApi, authorized: Boolean, active: () -> Boolean) = lock.withLock {
        if (!active()) return@withLock
        val before = current.value
        current.value = before.copy(busy = true, error = null)
        var next = before
        try {
            val token = if (authorized && store.getPref("push_provider") == "fcm") {
                store.getPref("push_token").takeIf { it.isNotBlank() }
            } else null
            val row = api.registerDevice(store.deviceId(), if (token == null) "none" else "fcm", token)
            val id = row?.str("id")?.takeIf { it.isNotBlank() } ?: error("设备注册响应无效")
            if (!active()) return@withLock
            next = before.copy(rowId = id, provider = row.str("push_provider", "none"), error = null)
            val local = before.preferences.takeIf { localKeys.values.any { key -> store.getPref(key).isNotBlank() } }
            val synced = api.deviceNotifications(id, local)
            if (!active()) return@withLock
            save(synced)
            current.value = next.copy(preferences = synced)
        } catch (e: CancellationException) {
            if (active()) current.value = next
            throw e
        } catch (e: Exception) {
            val message = if (e is ServerError && e.status == 409) "该设备 ID 已属于其他账号，未接管其他账号的设备"
                else if (next.rowId == null) "登记推送设备失败，请重试" else "同步通知偏好失败，本机设置仍然有效"
            if (active()) current.value = next.copy(error = message)
        }
    }

    suspend fun setEnabled(kind: String, enabled: Boolean, api: ServerApi?, active: () -> Boolean) = lock.withLock {
        if (!active() || kind !in localKeys) return@withLock
        val before = current.value
        val selected = before.preferences + (kind to enabled)
        val id = before.rowId
        val remote = id != null && api != null
        current.value = before.copy(preferences = selected, busy = remote, error = null)
        store.setPref(localKeys.getValue(kind), if (enabled) "1" else "0")
        if (id == null || api == null) return@withLock
        try {
            val synced = api.deviceNotifications(id, selected)
            if (!active()) return@withLock
            save(synced)
            current.value = before.copy(preferences = synced, error = null)
        } catch (e: Exception) {
            if (active()) {
                save(before.preferences)
                current.value = before.copy(error = "保存通知偏好失败，已恢复之前的设置")
            }
            if (e is CancellationException) throw e
        }
    }
}
