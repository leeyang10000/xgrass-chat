package com.xgrass.chat.data

import android.content.Context
import android.content.SharedPreferences
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.google.gson.JsonObject
import java.util.UUID

data class LanBinding(
    val harnessId: String,
    val name: String,
    val host: String,
    val port: Int,
    val certPem: String? = null,
    val token: String? = null,
    val needsReentry: Boolean = false,
) {
    val origin: String get() = "https://$host:$port"
    fun matchesTarget(host: String, port: Int, certPem: String?): Boolean =
        this.host.equals(host, ignoreCase = true) && this.port == port && this.certPem == certPem

    fun toJson(): JsonObject = Json.obj(
        "harnessId" to harnessId,
        "name" to name,
        "host" to host,
        "port" to port,
        "certPem" to certPem,
        "token" to token,
        "needsReentry" to needsReentry,
    )

    companion object {
        fun fromJson(o: JsonObject) = LanBinding(
            harnessId = o.str("harnessId"),
            name = o.str("name"),
            host = o.str("host"),
            port = o.int("port"),
            certPem = o.strOrNull("certPem"),
            token = o.strOrNull("token"),
            needsReentry = o.bool("needsReentry"),
        )
    }
}

data class ManualNode(
    val id: String,
    val name: String,
    val origin: String,
    val token: String,
) {
    fun toJson(): JsonObject = Json.obj(
        "id" to id, "name" to name, "origin" to origin, "token" to token,
    )

    companion object {
        fun fromJson(o: JsonObject) = ManualNode(
            id = o.str("id"),
            name = o.str("name"),
            origin = o.str("origin"),
            token = o.str("token"),
        )
    }
}

internal const val KEY_LAST_DEVICES_PREF = "server_last_devices"

internal fun lastDeviceKey(serverUrl: String, userId: String): String =
    java.net.URLEncoder.encode(serverUrl, "UTF-8") + "|" +
        java.net.URLEncoder.encode(userId, "UTF-8")

internal fun parseLastDeviceMap(raw: String?): Map<String, String> {
    val obj = Json.parseObject(raw) ?: return emptyMap()
    val out = LinkedHashMap<String, String>()
    for ((key, value) in obj.entrySet()) {
        if (value != null && value.isJsonPrimitive && value.asJsonPrimitive.isString) {
            val id = value.asString.trim()
            if (id.isNotEmpty()) out[key] = id
        }
    }
    return out
}

internal fun withLastDevice(raw: String?, serverUrl: String, userId: String, harnessId: String): String {
    val next = parseLastDeviceMap(raw).toMutableMap()
    val id = harnessId.trim()
    if (id.isNotEmpty() && serverUrl.isNotBlank() && userId.isNotBlank()) {
        next[lastDeviceKey(serverUrl, userId)] = id
    }
    return Json.valueOf(next).toString()
}

interface SecureStore {
    fun getPref(key: String, default: String = ""): String
    fun setPref(key: String, value: String)

    /** Last successfully connected device harness_id, scoped by Server + account. */
    fun lastDevice(serverUrl: String, userId: String): String? {
        if (serverUrl.isBlank() || userId.isBlank()) return null
        return parseLastDeviceMap(getPref(KEY_LAST_DEVICES_PREF))[lastDeviceKey(serverUrl, userId)]
    }

    fun setLastDevice(serverUrl: String, userId: String, harnessId: String) {
        if (serverUrl.isBlank() || userId.isBlank() || harnessId.isBlank()) return
        val raw = getPref(KEY_LAST_DEVICES_PREF)
        setPref(KEY_LAST_DEVICES_PREF, withLastDevice(raw, serverUrl, userId, harnessId))
    }

    fun getAccountToken(): String?
    fun getAccountServerUrl(): String
    fun getAccountUserJson(): String
    fun setAccount(token: String, serverUrl: String, userJson: String)
    fun clearAccount()

    fun deviceId(): String

    fun lanBinding(harnessId: String): LanBinding?
    fun listLanBindings(): List<LanBinding>
    fun saveLanBinding(binding: LanBinding): Boolean
    fun markLanBindingInvalid(harnessId: String)
    fun forgetLanBinding(harnessId: String)

    fun manualNodes(): List<ManualNode>
    fun saveManualNodes(nodes: List<ManualNode>)

    fun trustedCert(origin: String): String?
    fun setTrustedCert(origin: String, pem: String?)
}

class AndroidSecureStore(context: Context) : SecureStore {
    private val prefs: SharedPreferences = run {
        val masterKey = MasterKey.Builder(context)
            .setKeyScheme(MasterKey.KeyScheme.AES256_GCM)
            .build()
        EncryptedSharedPreferences.create(
            context,
            "xgrass_secure",
            masterKey,
            EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
            EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
        )
    }

    override fun getPref(key: String, default: String): String = prefs.getString(key, default) ?: default
    override fun setPref(key: String, value: String) {
        prefs.edit().putString(key, value).apply()
    }

    override fun getAccountToken(): String? = prefs.getString(KEY_ACCOUNT_TOKEN, null)
    override fun getAccountServerUrl(): String = prefs.getString(KEY_ACCOUNT_SERVER, "") ?: ""
    override fun getAccountUserJson(): String = prefs.getString(KEY_ACCOUNT_USER, "") ?: ""

    override fun setAccount(token: String, serverUrl: String, userJson: String) {
        prefs.edit()
            .putString(KEY_ACCOUNT_TOKEN, token)
            .putString(KEY_ACCOUNT_SERVER, serverUrl)
            .putString(KEY_ACCOUNT_USER, userJson)
            .commit()
    }

    override fun clearAccount() {
        prefs.edit().remove(KEY_ACCOUNT_TOKEN).remove(KEY_ACCOUNT_SERVER).remove(KEY_ACCOUNT_USER).commit()
    }

    override fun deviceId(): String {
        val existing = prefs.getString(KEY_DEVICE_ID, null)
        if (!existing.isNullOrBlank()) return existing
        val created = "android-" + UUID.randomUUID()
        prefs.edit().putString(KEY_DEVICE_ID, created).commit()
        return created
    }

    override fun lanBinding(harnessId: String): LanBinding? {
        val raw = prefs.getString("lan_binding:$harnessId", null) ?: return null
        return Json.parseObject(raw)?.let { LanBinding.fromJson(it) }
    }

    override fun listLanBindings(): List<LanBinding> =
        decodeStringList(prefs.getString(KEY_LAN_INDEX, null))
            .mapNotNull { lanBinding(it) }

    override fun saveLanBinding(binding: LanBinding): Boolean {
        val ids = decodeStringList(prefs.getString(KEY_LAN_INDEX, null)).toMutableList()
        if (!ids.contains(binding.harnessId)) ids.add(binding.harnessId)
        return prefs.edit()
            .putString("lan_binding:${binding.harnessId}", binding.toJson().toString())
            .putString(KEY_LAN_INDEX, encodeStringList(ids))
            .commit()
    }

    override fun markLanBindingInvalid(harnessId: String) {
        val existing = lanBinding(harnessId) ?: return
        saveLanBinding(existing.copy(token = null, needsReentry = true))
    }

    override fun forgetLanBinding(harnessId: String) {
        val ids = decodeStringList(prefs.getString(KEY_LAN_INDEX, null)).filter { it != harnessId }
        prefs.edit()
            .remove("lan_binding:$harnessId")
            .putString(KEY_LAN_INDEX, encodeStringList(ids))
            .commit()
    }

    override fun manualNodes(): List<ManualNode> {
        val raw = prefs.getString(KEY_MANUAL_NODES, null) ?: return emptyList()
        return Json.parse(raw)?.takeIf { it.isJsonArray }?.asJsonArray
            ?.mapNotNull { el -> el.takeIf { it.isJsonObject }?.asJsonObject?.let { ManualNode.fromJson(it) } }
            ?.filter { it.id.isNotBlank() && it.origin.isNotBlank() && it.token.isNotBlank() }
            ?: emptyList()
    }

    override fun saveManualNodes(nodes: List<ManualNode>) {
        prefs.edit().putString(KEY_MANUAL_NODES, Json.valueOf(nodes.map { it.toJson() }).toString()).commit()
    }

    override fun trustedCert(origin: String): String? =
        prefs.getString("trusted_cert:$origin", null)

    override fun setTrustedCert(origin: String, pem: String?) {
        val edit = prefs.edit()
        if (pem.isNullOrBlank()) edit.remove("trusted_cert:$origin") else edit.putString("trusted_cert:$origin", pem)
        edit.commit()
    }

    private fun encodeStringList(values: List<String>): String =
        Json.valueOf(values.map { Json.valueOf(it) }).toString()

    private fun decodeStringList(raw: String?): List<String> {
        if (raw.isNullOrBlank()) return emptyList()
        return Json.parse(raw)?.takeIf { it.isJsonArray }?.asJsonArray?.mapNotNull {
            if (it.isJsonPrimitive) it.asString else null
        } ?: emptyList()
    }

    companion object {
        private const val KEY_ACCOUNT_TOKEN = "account_token"
        private const val KEY_ACCOUNT_SERVER = "account_server"
        private const val KEY_ACCOUNT_USER = "account_user"
        private const val KEY_DEVICE_ID = "device_id"
        private const val KEY_LAN_INDEX = "lan_index"
        private const val KEY_MANUAL_NODES = "manual_nodes"
    }
}
