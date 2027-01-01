package com.xgrass.chat.domain

import com.xgrass.chat.node.NodePhase

/** Status copy for the “本机” group, a peer of 局域网. Connecting starts the phone node. */
data class LocalNodeRowStatus(
    val title: String,
    val status: String,
    val connected: Boolean,
    val busy: Boolean,
)

fun localNodeRowStatus(
    phase: NodePhase,
    connected: Boolean,
    connecting: Boolean,
): LocalNodeRowStatus {
    val busy = connecting || phase == NodePhase.STARTING || phase == NodePhase.STOPPING
    val status = when {
        connected -> "已连接"
        connecting && phase == NodePhase.STARTING -> "启动中…"
        connecting -> "正在连接…"
        phase == NodePhase.STARTING -> "启动中…"
        phase == NodePhase.STOPPING -> "正在停止…"
        phase == NodePhase.FAILED -> "重试"
        else -> "连接"
    }
    return LocalNodeRowStatus(
        title = "本机",
        status = status,
        connected = connected,
        busy = busy,
    )
}

fun shouldStartLocalNode(phase: NodePhase): Boolean =
    phase == NodePhase.STOPPED || phase == NodePhase.FAILED
