package com.xgrass.chat.domain

import com.xgrass.chat.node.NodePhase
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalNodeRowTest {
    @Test
    fun tapStartsWhenStoppedOrFailed() {
        assertTrue(shouldStartLocalNode(NodePhase.STOPPED))
        assertTrue(shouldStartLocalNode(NodePhase.FAILED))
        assertFalse(shouldStartLocalNode(NodePhase.STARTING))
        assertFalse(shouldStartLocalNode(NodePhase.RUNNING))
        assertFalse(shouldStartLocalNode(NodePhase.STOPPING))
    }

    @Test
    fun peerGroupLooksLikeWebThisComputer() {
        val idle = localNodeRowStatus(NodePhase.STOPPED, connected = false, connecting = false)
        assertEquals("本机", idle.title)
        assertEquals("连接", idle.status)
        assertFalse(idle.connected)
        assertFalse(idle.busy)

        val starting = localNodeRowStatus(NodePhase.STARTING, connected = false, connecting = true)
        assertEquals("启动中…", starting.status)
        assertTrue(starting.busy)

        val connecting = localNodeRowStatus(NodePhase.RUNNING, connected = false, connecting = true)
        assertEquals("正在连接…", connecting.status)

        val live = localNodeRowStatus(NodePhase.RUNNING, connected = true, connecting = false)
        assertEquals("已连接", live.status)
        assertTrue(live.connected)
        assertFalse(live.busy)

        val failed = localNodeRowStatus(NodePhase.FAILED, connected = false, connecting = false)
        assertEquals("重试", failed.status)
    }
}
