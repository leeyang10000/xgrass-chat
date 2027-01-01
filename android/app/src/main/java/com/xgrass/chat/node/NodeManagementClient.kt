package com.xgrass.chat.node

import com.google.gson.JsonObject
import com.xgrass.chat.data.CreatedNodeKey
import com.xgrass.chat.data.HarnessApi
import com.xgrass.chat.data.NodeKeyMeta

/**
 * Private local management client for the embedded node. It lives only in
 * memory, uses the random per-start management credential (never persisted)
 * and is pinned to the Ready origin + local TLS certificate.
 */
internal class NodeManagementClient(
    private val origin: String,
    manageToken: String,
    trustedCertPem: String,
) {
    private val api = HarnessApi(
        origin = origin,
        token = manageToken,
        pinnedCertPem = trustedCertPem,
        allowLoopbackHttp = false,
    )

    init {
        require(origin.startsWith("https://127.0.0.1:")) { "embedded origin must be local HTTPS" }
    }

    suspend fun status(): JsonObject = api.fetchNodeStatus()
    suspend fun lanStatus(): JsonObject = api.fetchNodeLanStatus()
    suspend fun setLan(enabled: Boolean): JsonObject = api.setNodeLanEnabled(enabled)
    suspend fun relayStatus(): JsonObject = api.fetchNodeRelayStatus()
    suspend fun setRelay(enabled: Boolean): JsonObject = api.setNodeRelayEnabled(enabled)
    suspend fun listKeys(): List<NodeKeyMeta> = api.listNodeKeys()
    suspend fun createKey(name: String): CreatedNodeKey = api.createNodeManagedKey(name)
    suspend fun revokeKey(id: String) = api.revokeNodeKey(id)
    suspend fun loginServer(serverUrl: String, sessionToken: String, name: String?): JsonObject =
        api.loginServerForNode(serverUrl, sessionToken, name)
}
