package com.xgrass.chat.data

import android.content.Context
import android.content.SharedPreferences
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.google.gson.JsonObject
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.util.UUID

/** One remembered address for a harness device (no credentials copied). */
data class NodeRoute(
    val scheme: String = "https",
    val host: String,
    val port: Int,
    val manual: Boolean = false,
    val lan: Boolean = !manual,
    val manualPath: String = "",
) {
    val origin: String get() = lanOrigin(if (':' in host && !host.startsWith('[')) "[$host]" else host, port, scheme.ifBlank { "https" })
    val manualOrigin: String get() = origin + manualPath

    fun sameEndpoint(other: NodeRoute): Boolean =
        scheme.equals(other.scheme, ignoreCase = true) &&
            host.equals(other.host, ignoreCase = true) &&
            port == other.port

    fun key(): String = "${scheme.ifBlank { "https" }.lowercase()}://${host.lowercase()}:$port"

    fun toJson(): JsonObject = Json.obj(
        "scheme" to scheme.ifBlank { "https" },
        "host" to host,
        "port" to port,
        "manual" to manual,
        "lan" to lan,
        "manualPath" to manualPath,
    )

    companion object {
        fun fromJson(o: JsonObject): NodeRoute? {
            val host = o.str("host").trim()
            val port = o.int("port")
            if (host.isEmpty() || port <= 0 || port > 65535) return null
            return NodeRoute(
                scheme = o.str("scheme").trim().ifBlank { "https" }.lowercase(),
                host = host,
                port = port,
                manual = o.bool("manual"),
                lan = o.bool("lan", !o.bool("manual")),
                manualPath = o.str("manualPath"),
            )
        }

        fun fromOrigin(raw: String, manual: Boolean): NodeRoute? {
            val trimmed = raw.trim().trimEnd('/')
            val parsed = trimmed.toHttpUrlOrNull() ?: return null
            return NodeRoute(
                scheme = parsed.scheme,
                host = parsed.host,
                port = parsed.port,
                manual = manual,
            )
        }
    }
}

/** Stable key used for comparing routes; ignores case and default scheme spelling differences. */
internal fun routeKeyForOrigin(raw: String): String? {
    val trimmed = raw.trim().trimEnd('/')
    val parsed = trimmed.toHttpUrlOrNull() ?: return null
    return "${parsed.scheme.lowercase()}://${parsed.host.lowercase()}:${parsed.port}"
}

/**
 * One local device binding keyed by `harness_id`. It owns display name,
 * credential (+ version), authorization state, trusted certificate identity and
 * route references (latest verified address plus manual addresses). Routes
 * never copy the key. Legacy LAN records decode directly through defaults.
 */
data class LanBinding(
    val harnessId: String,
    val name: String,
    val host: String,
    val port: Int,
    val certPem: String? = null,
    val token: String? = null,
    val needsReentry: Boolean = false,
    val scheme: String = "https",
    val credentialVersion: Long = 1,
    val certHost: String? = null,
    val routes: List<NodeRoute> = emptyList(),
) {
    val origin: String get() = lanOrigin(host, port, scheme.ifBlank { "https" })

    /** Host that the pinned certificate identity belongs to. */
    val effectiveCertHost: String
        get() = certHost?.takeIf { it.isNotBlank() } ?: host

    /** Automatic reuse is allowed until 401 sets [needsReentry]. Empty token means remembered open LAN. */
    val isUsableCredential: Boolean
        get() = !needsReentry

    fun primaryRoute(): NodeRoute {
        val primary = NodeRoute(scheme.ifBlank { "https" }, host, port)
        return routes.firstOrNull { it.sameEndpoint(primary) } ?: primary
    }

    /** Latest verified address + remembered manual/previous routes, one entry per endpoint. */
    fun allRoutes(): List<NodeRoute> = normalizedRoutes(routes, primaryRoute())

    fun matchesTarget(host: String, port: Int, certPem: String?): Boolean =
        this.host.equals(host, ignoreCase = true) && this.port == port && this.certPem == certPem

    /** Same host + same trusted certificate may reuse the saved key across ports. */
    fun canReuseKeyOn(host: String, certPem: String?): Boolean =
        isUsableCredential &&
            this.host.equals(host.trim(), ignoreCase = true) &&
            effectiveCertHost.equals(host.trim(), ignoreCase = true) &&
            !certPem.isNullOrBlank() &&
            this.certPem?.trim() == certPem.trim()

    /** A different host or a missing pinned certificate always requires trust confirmation first. */
    fun hasTrustedIdentityFor(host: String): Boolean =
        !certPem.isNullOrBlank() && effectiveCertHost.equals(host.trim(), ignoreCase = true)

    fun normalized(): LanBinding {
        val safeScheme = scheme.ifBlank { "https" }.lowercase()
        val primary = primaryRoute().copy(scheme = safeScheme)
        return copy(
            scheme = safeScheme,
            credentialVersion = credentialVersion.coerceAtLeast(1),
            certHost = certHost?.takeIf { it.isNotBlank() }
                ?: if (!certPem.isNullOrBlank()) host else null,
            routes = normalizedRoutes(routes, primary),
        )
    }

    /**
     * Record a fully verified address/key identity: keeps custom name, merges
     * routes and bumps credentialVersion only when the key or identity changes.
     */
    fun withVerifiedRoute(
        scheme: String,
        host: String,
        port: Int,
        verifiedCertPem: String,
        displayName: String,
        newToken: String? = null,
        asManualRoute: Boolean = false,
        bumpCredentialVersion: Boolean = false,
        manualPath: String = "",
    ): LanBinding {
        val safeScheme = scheme.ifBlank { "https" }.lowercase()
        val oldPrimary = primaryRoute()
        val newRoute = NodeRoute(safeScheme, host, port, manual = asManualRoute, manualPath = manualPath)
        val tokenValue = newToken?.trim()?.takeIf { it.isNotEmpty() }
        val nextToken = tokenValue ?: token
        val tokenChanged = tokenValue != null && tokenValue != token
        val nextVersion = when {
            tokenChanged || bumpCredentialVersion || needsReentry -> credentialVersion.coerceAtLeast(1) + 1
            else -> credentialVersion.coerceAtLeast(1)
        }
        return copy(
            // An existing non-empty custom name always wins over discovery/label updates.
            name = if (name.isNotBlank()) name else displayName.trim(),
            host = host,
            port = port,
            scheme = safeScheme,
            certPem = verifiedCertPem.ifBlank { certPem },
            certHost = if (verifiedCertPem.isNotBlank()) host else certHost,
            token = nextToken,
            needsReentry = false,
            credentialVersion = nextVersion,
            routes = normalizedRoutes(routes + oldPrimary + newRoute, newRoute),
        ).normalized()
    }

    fun toJson(): JsonObject = Json.obj(
        "harnessId" to harnessId,
        "name" to name,
        "host" to host,
        "port" to port,
        "certPem" to certPem,
        "token" to token,
        "needsReentry" to needsReentry,
        "scheme" to scheme,
        "credentialVersion" to credentialVersion,
        "certHost" to certHost,
        "routes" to allRoutes().map { it.toJson() },
    )

    companion object {
        fun fromJson(o: JsonObject): LanBinding {
            val host = o.str("host")
            val port = o.int("port")
            val scheme = o.str("scheme").trim().ifBlank { "https" }.lowercase()
            val routes = o.arr("routes").mapNotNull { element ->
                element.takeIf { it.isJsonObject }?.asJsonObject?.let { NodeRoute.fromJson(it) }
            }
            val binding = LanBinding(
                harnessId = o.str("harnessId"),
                name = o.str("name"),
                host = host,
                port = port,
                certPem = o.strOrNull("certPem"),
                token = o.strOrNull("token"),
                needsReentry = o.bool("needsReentry"),
                scheme = scheme,
                credentialVersion = o.long("credentialVersion", 1L).coerceAtLeast(1L),
                certHost = o.strOrNull("certHost"),
                routes = routes,
            )
            return if (host.isBlank() || port <= 0) binding else binding.normalized()
        }

        private fun normalizedRoutes(extra: List<NodeRoute>, primary: NodeRoute): List<NodeRoute> {
            val merged = ArrayList<NodeRoute>()
            fun add(route: NodeRoute) {
                if (route.host.isBlank() || route.port <= 0) return
                val index = merged.indexOfFirst { it.sameEndpoint(route) }
                if (index < 0) {
                    merged.add(route)
                } else {
                    val previous = merged[index]
                    merged[index] = previous.copy(
                        manual = previous.manual || route.manual,
                        lan = previous.lan || route.lan,
                        manualPath = if (route.manual) route.manualPath else previous.manualPath,
                    )
                }
            }
            extra.forEach(::add)
            add(primary)
            return merged
        }
    }
}

data class ManualNode(
    val id: String,
    val name: String,
    val origin: String,
    val token: String,
    val harnessId: String? = null,
) {
    fun toJson(): JsonObject = Json.obj(
        "id" to id, "name" to name, "origin" to origin, "token" to token, "harnessId" to harnessId,
    )

    companion object {
        fun fromJson(o: JsonObject) = ManualNode(
            id = o.str("id"),
            name = o.str("name"),
            origin = o.str("origin"),
            token = o.str("token"),
            harnessId = o.strOrNull("harnessId"),
        )
    }
}

data class LastConnection(val source: String, val harnessId: String, val manualId: String? = null)

internal const val KEY_LAST_CONNECTION = "last_connection"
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

    fun lastConnection(): LastConnection? {
        val obj = Json.parseObject(getPref(KEY_LAST_CONNECTION)) ?: return null
        val source = obj.str("source")
        val id = obj.str("harnessId").trim()
        if (id.isEmpty() || source !in setOf("lan", "manual", "claimed")) return null
        return LastConnection(source, id, obj.strOrNull("manualId"))
    }

    fun setLastConnection(last: LastConnection?) {
        setPref(KEY_LAST_CONNECTION, last?.let {
            Json.obj("source" to it.source, "harnessId" to it.harnessId, "manualId" to it.manualId).toString()
        }.orEmpty())
    }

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

    /** Unified binding for one harness_id (shared by LAN, manual and account-LAN entry points). */
    fun lanBinding(harnessId: String): LanBinding?
    fun listLanBindings(): List<LanBinding>
    fun saveLanBinding(binding: LanBinding): Boolean

    /**
     * Conditionally suspend the saved credential (keeps encrypted record, device
     * and routes). Returns true only when the current binding still matches the
     * expected token/version.
     */
    fun markLanBindingInvalid(harnessId: String, expectedToken: String? = null, expectedVersion: Long? = null): Boolean

    /** Forget the device binding and any migrated manual leftovers; never touches account credentials. */
    fun forgetLanBinding(harnessId: String): Boolean

    /**
     * Atomically check the binding still matches the expected token/version
     * (`mustExist` also rejects forgotten devices) before writing the update.
     */
    fun saveLanBindingIfCurrent(
        binding: LanBinding,
        expectedToken: String?,
        expectedVersion: Long?,
        mustExist: Boolean,
    ): Boolean {
        val current = lanBinding(binding.harnessId)
        if (mustExist) {
            if (current == null) return false
            if (expectedVersion != null && current.credentialVersion != expectedVersion) return false
            if (expectedToken != null && current.token != expectedToken) return false
        } else if (current != null) {
            if (expectedVersion == null && expectedToken == null) return false
            if (expectedVersion != null && current.credentialVersion != expectedVersion) return false
            if (expectedToken != null && current.token != expectedToken) return false
        }
        return saveLanBinding(binding)
    }

    /** Legacy/unmigrated manual records. Migrated routes live on the unified binding. */
    fun manualNodes(): List<ManualNode>
    fun saveManualNodes(nodes: List<ManualNode>): Boolean

    fun trustedCert(origin: String): String?
    fun setTrustedCert(origin: String, pem: String?)
}

class AndroidSecureStore(context: Context) : SecureStore {
    private val storageLock = Any()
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

    override fun deviceId(): String = synchronized(storageLock) {
        val existing = prefs.getString(KEY_DEVICE_ID, null)
        if (!existing.isNullOrBlank()) return@synchronized existing
        val created = "android-" + UUID.randomUUID()
        prefs.edit().putString(KEY_DEVICE_ID, created).commit()
        created
    }

    override fun lanBinding(harnessId: String): LanBinding? = synchronized(storageLock) {
        readBindingLocked(harnessId)
    }

    private fun readBindingLocked(harnessId: String): LanBinding? {
        if (harnessId.isBlank()) return null
        val raw = prefs.getString(bindingKey(harnessId), null) ?: return null
        val obj = Json.parseObject(raw) ?: return null
        val parsed = runCatching { LanBinding.fromJson(obj) }.getOrNull() ?: return null
        if (parsed.harnessId.isBlank()) return null
        // Legacy records had no harnessId inside JSON? Keep the index key as authority.
        return if (parsed.harnessId == harnessId) parsed else parsed.copy(harnessId = harnessId)
    }

    override fun listLanBindings(): List<LanBinding> = synchronized(storageLock) {
        val ids = LinkedHashSet<String>()
        ids.addAll(decodeStringList(prefs.getString(KEY_LAN_INDEX, null)))
        // Recover bindings if an interrupted legacy update left an orphan record.
        prefs.all.keys.filter { it.startsWith(BINDING_PREFIX) }.forEach { key ->
            ids.add(key.removePrefix(BINDING_PREFIX))
        }
        ids.mapNotNull { id -> readBindingLocked(id) }
            .filter { it.harnessId.isNotBlank() }
            .distinctBy { it.harnessId }
    }

    override fun saveLanBinding(binding: LanBinding): Boolean = synchronized(storageLock) {
        saveLanBindingLocked(binding)
    }

    private fun saveLanBindingLocked(binding: LanBinding, extraRoutesForManualKeys: Set<String> = emptySet()): Boolean {
        val normalized = binding.normalized()
        if (normalized.harnessId.isBlank()) return false
        val ids = LinkedHashSet(decodeStringList(prefs.getString(KEY_LAN_INDEX, null)))
        ids.add(normalized.harnessId)
        val edit = prefs.edit()
            .putString(bindingKey(normalized.harnessId), normalized.toJson().toString())
            .putString(KEY_LAN_INDEX, encodeStringList(ids.toList()))
        val routeKeys = (normalized.allRoutes().map { it.key() } + extraRoutesForManualKeys).toSet()
        val manuals = readManualNodesLocked()
        if (routeKeys.isNotEmpty()) {
            val remaining = manuals.filterNot { manual ->
                val key = routeKeyForOrigin(manual.origin)
                key != null && key in routeKeys
            }
            if (remaining.size != manuals.size) {
                edit.putString(KEY_MANUAL_NODES, encodeManualNodes(remaining))
            }
        }
        // Single atomic commit persists binding + index (+ removed migrated manual copy).
        return edit.commit()
    }

    override fun saveLanBindingIfCurrent(
        binding: LanBinding,
        expectedToken: String?,
        expectedVersion: Long?,
        mustExist: Boolean,
    ): Boolean = synchronized(storageLock) {
        val current = readBindingLocked(binding.harnessId)
        if (mustExist) {
            if (current == null) return@synchronized false
            if (expectedVersion != null && current.credentialVersion != expectedVersion) return@synchronized false
            if (expectedToken != null && current.token != expectedToken) return@synchronized false
        } else if (current != null) {
            if (expectedVersion == null && expectedToken == null) return@synchronized false
            if (expectedVersion != null && current.credentialVersion != expectedVersion) return@synchronized false
            if (expectedToken != null && current.token != expectedToken) return@synchronized false
        }
        saveLanBindingLocked(binding)
    }

    override fun markLanBindingInvalid(harnessId: String, expectedToken: String?, expectedVersion: Long?): Boolean =
        synchronized(storageLock) {
            val existing = readBindingLocked(harnessId) ?: return@synchronized false
            if (expectedVersion != null && existing.credentialVersion != expectedVersion) return@synchronized false
            if (expectedToken != null && existing.token != expectedToken) return@synchronized false
            if (existing.needsReentry) return@synchronized true
            // Keep the encrypted token record but stop automatic reuse and bump
            // the credential version so stale async results cannot match again.
            val updated = existing.copy(
                needsReentry = true,
                credentialVersion = existing.credentialVersion + 1,
            )
            saveLanBindingLocked(updated)
        }

    override fun forgetLanBinding(harnessId: String): Boolean = synchronized(storageLock) {
        val existing = readBindingLocked(harnessId)
        val ids = LinkedHashSet(decodeStringList(prefs.getString(KEY_LAN_INDEX, null)))
        ids.remove(harnessId)
        val edit = prefs.edit()
            .remove(bindingKey(harnessId))
            .putString(KEY_LAN_INDEX, encodeStringList(ids.toList()))
        val routeKeys = existing?.allRoutes()?.map { it.key() }?.toSet().orEmpty()
        val manuals = readManualNodesLocked()
        if (routeKeys.isNotEmpty()) {
            val remaining = manuals.filterNot { manual ->
                val key = routeKeyForOrigin(manual.origin)
                key != null && key in routeKeys
            }
            if (remaining.size != manuals.size) {
                edit.putString(KEY_MANUAL_NODES, encodeManualNodes(remaining))
            }
            existing?.allRoutes()?.forEach { route ->
                for (origin in setOf(route.origin, route.manualOrigin)) {
                    edit.remove(TRUSTED_CERT_PREFIX + origin)
                    origin.toHttpUrlOrNull()?.let { edit.remove(TRUSTED_CERT_PREFIX + it.toString().trimEnd('/')) }
                }
            }
        }
        val last = lastConnection()
        if (last?.harnessId == harnessId && last.source != "claimed") edit.remove(KEY_LAST_CONNECTION)
        edit.commit()
    }

    override fun manualNodes(): List<ManualNode> = synchronized(storageLock) {
        val manuals = readManualNodesLocked()
        val migratedKeys = listLanBindings()
            .flatMap { it.allRoutes() }
            .map { it.key() }
            .toSet()
        if (migratedKeys.isEmpty()) return@synchronized manuals
        manuals.filterNot { manual ->
            val key = routeKeyForOrigin(manual.origin)
            key != null && key in migratedKeys
        }
    }

    private fun readManualNodesLocked(): List<ManualNode> {
        val raw = prefs.getString(KEY_MANUAL_NODES, null) ?: return emptyList()
        return Json.parse(raw)?.takeIf { it.isJsonArray }?.asJsonArray
            ?.mapNotNull { el -> el.takeIf { it.isJsonObject }?.asJsonObject?.let { ManualNode.fromJson(it) } }
            ?.filter { it.id.isNotBlank() && it.origin.isNotBlank() && it.token.isNotBlank() }
            ?: emptyList()
    }

    private fun encodeManualNodes(nodes: List<ManualNode>): String =
        Json.valueOf(nodes.map { it.toJson() }).toString()

    override fun saveManualNodes(nodes: List<ManualNode>): Boolean = synchronized(storageLock) {
        prefs.edit().putString(KEY_MANUAL_NODES, encodeManualNodes(nodes)).commit()
    }

    override fun trustedCert(origin: String): String? =
        prefs.getString(TRUSTED_CERT_PREFIX + origin, null)

    override fun setTrustedCert(origin: String, pem: String?) {
        val edit = prefs.edit()
        if (pem.isNullOrBlank()) edit.remove(TRUSTED_CERT_PREFIX + origin)
        else edit.putString(TRUSTED_CERT_PREFIX + origin, pem)
        edit.commit()
    }

    private fun bindingKey(harnessId: String): String = BINDING_PREFIX + harnessId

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
        private const val BINDING_PREFIX = "lan_binding:"
        private const val TRUSTED_CERT_PREFIX = "trusted_cert:"
    }
}
