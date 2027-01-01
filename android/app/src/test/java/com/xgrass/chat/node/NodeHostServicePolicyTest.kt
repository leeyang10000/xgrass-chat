package com.xgrass.chat.node

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NodeHostServicePolicyTest {
    @Test
    fun idleStoppedMustNotStopService() {
        assertFalse(shouldStopNodeHostService(NodePhase.STOPPED, seenLive = false))
        assertFalse(shouldStopNodeHostService(NodePhase.STARTING, seenLive = false))
        assertFalse(shouldStopNodeHostService(NodePhase.RUNNING, seenLive = true))
        assertFalse(shouldStopNodeHostService(NodePhase.STOPPING, seenLive = true))
    }

    @Test
    fun stopAfterLiveOrFailed() {
        assertTrue(shouldStopNodeHostService(NodePhase.STOPPED, seenLive = true))
        assertTrue(shouldStopNodeHostService(NodePhase.FAILED, seenLive = false))
        assertTrue(shouldStopNodeHostService(NodePhase.FAILED, seenLive = true))
    }

    @Test
    fun livePhases() {
        assertTrue(isLiveNodeHostPhase(NodePhase.STARTING))
        assertTrue(isLiveNodeHostPhase(NodePhase.RUNNING))
        assertTrue(isLiveNodeHostPhase(NodePhase.STOPPING))
        assertFalse(isLiveNodeHostPhase(NodePhase.STOPPED))
        assertFalse(isLiveNodeHostPhase(NodePhase.FAILED))
    }
}
