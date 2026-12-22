package com.xgrass.chat.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.AccountDeviceSelector
import com.xgrass.chat.data.ClaimedKey
import com.xgrass.chat.data.LanBinding
import com.xgrass.chat.data.ManualNode
import com.xgrass.chat.ui.components.showAppToast
import kotlinx.coroutines.launch

private fun claimedKeyStatusText(key: ClaimedKey): String = when {
    !key.relayEndpoint.isNullOrBlank() -> "中继 · ${key.relayEndpoint.removePrefix("https://")}"
    key.relayStatus == "disabled" || key.relayStatus == "unsupported" -> "仅局域网（远程访问未开启）"
    key.relayStatus == "connecting" -> "中继连接中"
    key.relayStatus == "offline" || key.relayStatus == "revoked" -> "中继离线"
    else -> key.harnessId.takeLast(12)
}

/**
 * Authentication/credential management shared by the pre-login Auth screen and
 * Settings → Auth. It never calls node-dependent settings endpoints.
 */
@Composable
fun AuthContent(
    container: AppContainer,
    modifier: Modifier = Modifier,
    onRequireLogin: (() -> Unit)? = null,
) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val account by container.connections.account.collectAsState()
    val bindings by container.connections.lanBindings.collectAsState()
    val manualNodes by container.connections.manualNodes.collectAsState()
    val session by container.nodeManager.info.collectAsState()

    var claimInput by remember { mutableStateOf("") }
    var showClaim by remember { mutableStateOf(false) }
    var claimBusy by remember { mutableStateOf(false) }
    var forgetLan by remember { mutableStateOf<LanBinding?>(null) }
    var deleteManual by remember { mutableStateOf<ManualNode?>(null) }

    // Clear sensitive inputs/results on account, Server or node changes.
    LaunchedEffect(account.user?.id, account.serverUrl, session?.generation) {
        claimInput = ""
        showClaim = false
        claimBusy = false
    }

    Column(modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        Spacer(Modifier.height(8.dp))
        Text("Server 认领", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.height(6.dp))
        if (account.user == null) {
            Text(
                "请先登录 Server 账号，再认领节点 Key。",
                color = c.muted,
                style = MaterialTheme.typography.bodySmall,
            )
            if (onRequireLogin != null) {
                Spacer(Modifier.height(8.dp))
                XButton("前往登录", onClick = onRequireLogin, primary = false)
            }
        } else {
            Text(account.user!!.email, color = c.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (account.serverReachable != null) {
                Spacer(Modifier.height(4.dp))
                Text(
                    if (account.serverReachable == true) "Server 可达" else "无法连接 Server",
                    color = if (account.serverReachable == true) c.muted else c.danger,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            Spacer(Modifier.height(8.dp))
            Text("节点 API Key", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            XTextField(
                value = claimInput,
                onValueChange = { claimInput = it },
                placeholder = "xg_…",
                password = true,
                showPassword = showClaim,
                enabled = !claimBusy,
                modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Password,
                trailing = {
                    Box(
                        Modifier.size(36.dp).clickable(enabled = !claimBusy) { showClaim = !showClaim },
                        contentAlignment = Alignment.Center,
                    ) { Text(if (showClaim) "◉" else "○", color = c.muted, fontSize = 18.sp) }
                },
            )
            Spacer(Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                XButton(
                    text = if (claimBusy) "认领中…" else "认领",
                    onClick = {
                        if (claimBusy || claimInput.trim().isEmpty()) return@XButton
                        claimBusy = true
                        scope.launch {
                            val err = container.connections.claimKey(claimInput)
                            claimBusy = false
                            if (err == null) {
                                claimInput = ""
                                showAppToast(context, "认领成功，账号设备列表已刷新；当前聊天连接不会被自动切换。")
                            } else {
                                showAppToast(context, err)
                            }
                        }
                    },
                    enabled = !claimBusy && claimInput.isNotBlank(),
                )
                Spacer(Modifier.width(8.dp))
                XButton(
                    text = if (account.keysLoading) "刷新中…" else "刷新设备",
                    onClick = { container.connections.refreshKeys() },
                    primary = false,
                    enabled = !account.keysLoading,
                )
            }
            if (account.keysError != null) {
                LaunchedEffect(account.keysError) {
                    showAppToast(context, "获取节点失败：${account.keysError}")
                }
                Spacer(Modifier.height(6.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "获取节点失败",
                        color = c.muted,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        "重试",
                        color = c.blue,
                        fontSize = 13.sp,
                        modifier = Modifier.clickable { container.connections.refreshKeys() }.padding(8.dp),
                    )
                }
            }
            Spacer(Modifier.height(8.dp))
            Text("已认领节点", style = MaterialTheme.typography.bodySmall, color = c.muted)
            Spacer(Modifier.height(4.dp))
            if (account.keysLoading && account.keys.isEmpty()) {
                Text("正在加载已认领节点…", color = c.muted, style = MaterialTheme.typography.bodySmall)
            } else if (account.keys.isEmpty()) {
                Text("暂无已认领节点", color = c.muted, style = MaterialTheme.typography.bodySmall)
            } else {
                Column(Modifier.fillMaxWidth()) {
                    for (key in AccountDeviceSelector.dedupe(account.keys)) {
                        Row(
                            Modifier.fillMaxWidth().padding(vertical = 5.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(key.displayName, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(claimedKeyStatusText(key), color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
            }
        }

        Spacer(Modifier.height(18.dp))
        Text("已保存直连凭据", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.height(4.dp))
        Text(
            "仅保存在本机（Android Keystore 加密）；这里不展示原始 Key。忘记/删除只清除本机记录，不会撤销远端节点 Key。",
            color = c.muted,
            style = MaterialTheme.typography.bodySmall,
        )
        Spacer(Modifier.height(8.dp))
        if (bindings.isEmpty() && manualNodes.isEmpty()) {
            Text("暂未保存直连设备", color = c.muted, style = MaterialTheme.typography.bodySmall)
        } else {
            for (binding in bindings) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp)
                        .background(c.surface, RoundedCornerShape(10.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(binding.name.ifBlank { binding.harnessId }, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            "${binding.host}:${binding.port} · " +
                                if (binding.token.isNullOrBlank() || binding.needsReentry) "需重新输入 Key" else "已保存 Key",
                            color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        "忘记",
                        color = c.danger,
                        fontSize = 13.sp,
                        modifier = Modifier.clickable { forgetLan = binding }.padding(8.dp),
                    )
                }
            }
            for (node in manualNodes) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp)
                        .background(c.surface, RoundedCornerShape(10.dp))
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(node.name, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            node.origin.removePrefix("https://").removePrefix("http://"),
                            color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        "删除",
                        color = c.danger,
                        fontSize = 13.sp,
                        modifier = Modifier.clickable { deleteManual = node }.padding(8.dp),
                    )
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }

    forgetLan?.let { binding ->
        AlertDialog(
            onDismissRequest = { forgetLan = null },
            title = { Text("忘记「${binding.name.ifBlank { binding.harnessId }}」？") },
            text = { Text("只删除本机保存的局域网绑定与 Key，不会撤销远端节点 Key，也不影响手填直连与 Server 账号。") },
            confirmButton = {
                Text(
                    "忘记此设备", color = c.danger, fontWeight = FontWeight.Medium,
                    modifier = Modifier.clickable {
                        container.connections.forgetLanDevice(binding.harnessId)
                        forgetLan = null
                    }.padding(12.dp),
                )
            },
            dismissButton = {
                Text("取消", color = c.muted, modifier = Modifier.clickable { forgetLan = null }.padding(12.dp))
            },
        )
    }
    deleteManual?.let { node ->
        AlertDialog(
            onDismissRequest = { deleteManual = null },
            title = { Text("删除「${node.name}」？") },
            text = { Text("只删除本机保存的手填节点记录，不会撤销远端节点 Key。") },
            confirmButton = {
                Text(
                    "删除", color = c.danger, fontWeight = FontWeight.Medium,
                    modifier = Modifier.clickable {
                        scope.launch { container.connections.forgetManualNode(node) }
                        deleteManual = null
                    }.padding(12.dp),
                )
            },
            dismissButton = {
                Text("取消", color = c.muted, modifier = Modifier.clickable { deleteManual = null }.padding(12.dp))
            },
        )
    }
}

@Composable
fun AuthScreen(container: AppContainer, onBack: () -> Unit, onRequireLogin: (() -> Unit)? = null) {
    val c = LocalXColors.current
    BackHandler { onBack() }
    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        TopBar(title = "鉴权", onBack = onBack)
        DividerLine()
        Box(Modifier.fillMaxSize()) {
            AuthContent(container, onRequireLogin = onRequireLogin ?: onBack)
        }
    }
}
