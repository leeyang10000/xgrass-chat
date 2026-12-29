package com.xgrass.chat.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LanDiscoveryCoreTest {
    @Test
    fun networkTransitionUsesNetworkIdentityNotDisplayLabel() {
        assertEquals(
            LanNetworkTransition.NONE,
            decideLanNetworkTransition(true, "net-a", true, "net-a"),
        )
        assertEquals(
            LanNetworkTransition.SWITCHED,
            decideLanNetworkTransition(true, "net-a", true, "net-b"),
        )
        assertEquals(
            LanNetworkTransition.BECAME_UNAVAILABLE,
            decideLanNetworkTransition(true, "net-a", false, null),
        )
        assertEquals(
            LanNetworkTransition.BECAME_AVAILABLE,
            decideLanNetworkTransition(false, null, true, "net-b"),
        )
        assertEquals(
            LanNetworkTransition.NONE,
            decideLanNetworkTransition(false, null, false, null),
        )
    }

    @Test
    fun startGateRequiresCallerPermissionNetworkAndNoEquivalentRequest() {
        assertTrue(
            shouldStartLanBrowse(
                hasOwners = true,
                hasPermission = true,
                networkAvailable = true,
                phase = LanListenerPhase.IDLE,
                hasRetryPending = false,
                hasError = false,
            ),
        )
        assertFalse(
            shouldStartLanBrowse(
                hasOwners = false,
                hasPermission = true,
                networkAvailable = true,
                phase = LanListenerPhase.IDLE,
                hasRetryPending = false,
                hasError = false,
            ),
        )
        assertFalse(
            shouldStartLanBrowse(
                hasOwners = true,
                hasPermission = false,
                networkAvailable = true,
                phase = LanListenerPhase.IDLE,
                hasRetryPending = false,
                hasError = false,
            ),
        )
        assertFalse(
            shouldStartLanBrowse(
                hasOwners = true,
                hasPermission = true,
                networkAvailable = false,
                phase = LanListenerPhase.IDLE,
                hasRetryPending = false,
                hasError = false,
            ),
        )
        for (phase in listOf(LanListenerPhase.STARTING, LanListenerPhase.STARTED, LanListenerPhase.STOPPING)) {
            assertFalse(
                shouldStartLanBrowse(
                    hasOwners = true,
                    hasPermission = true,
                    networkAvailable = true,
                    phase = phase,
                    hasRetryPending = false,
                    hasError = false,
                ),
            )
        }
        assertFalse(
            shouldStartLanBrowse(
                hasOwners = true,
                hasPermission = true,
                networkAvailable = true,
                phase = LanListenerPhase.IDLE,
                hasRetryPending = true,
                hasError = false,
            ),
        )
        assertFalse(
            shouldStartLanBrowse(
                hasOwners = true,
                hasPermission = true,
                networkAvailable = true,
                phase = LanListenerPhase.IDLE,
                hasRetryPending = false,
                hasError = true,
            ),
        )
        assertFalse(
            shouldStartLanBrowse(
                hasOwners = true,
                hasPermission = true,
                networkAvailable = true,
                phase = LanListenerPhase.IDLE,
                hasRetryPending = false,
                hasError = false,
                hasPendingRestart = true,
            ),
        )
    }

    @Test
    fun resolveQueueDedupesByNetworkAndServiceInstance() {
        val queue = LanResolveQueue<String>()
        assertTrue(queue.enqueue(1L, "net-a", "svc-1", "p1", now = 0L))
        assertFalse(queue.enqueue(1L, "net-a", "svc-1", "p1-duplicate", now = 0L))
        assertTrue(queue.enqueue(1L, "net-b", "svc-1", "p2", now = 0L))
        assertTrue(queue.enqueue(2L, "net-a", "svc-1", "p3", now = 0L))
        assertFalse(queue.enqueue(1L, "net-a", "   ", "blank", now = 0L))
        assertEquals(3, queue.pendingCount)
    }

    @Test
    fun resolveQueueRetriesTransientOnceAfterDelayWithOtherServicesFirst() {
        val queue = LanResolveQueue<String>(maxAttempts = 2, retryDelayMs = 500L)
        assertTrue(queue.enqueue(1L, "net", "svc-1", "first", now = 0L))
        assertTrue(queue.enqueue(1L, "net", "svc-2", "second", now = 0L))

        val first = queue.takeNext(1L, 0L)!!
        assertEquals("first", first.payload)
        assertEquals(0, first.attempt)
        assertNull(queue.takeNext(1L, 0L))

        // Wrong/stale request id cannot complete the active request.
        assertNull(queue.complete(requestId = first.requestId + 99, outcome = LanResolveOutcome.SUCCESS, now = 100L))

        val retried = queue.complete(first.requestId, LanResolveOutcome.TIMEOUT, now = 4000L)!!
        assertTrue(retried.retryScheduled)
        assertFalse(retried.finalAttempt)
        assertEquals(4500L, retried.retryAtMs)

        // The other service is ready immediately and runs before the delayed retry.
        val second = queue.takeNext(1L, 4000L)!!
        assertEquals("second", second.payload)
        val secondDone = queue.complete(second.requestId, LanResolveOutcome.SUCCESS, now = 4100L)!!
        assertFalse(secondDone.retryScheduled)

        // Retry is not eligible before 500ms.
        assertNull(queue.takeNext(1L, 4499L))
        assertEquals(4500L, queue.nextReadyAt(1L))
        val retry = queue.takeNext(1L, 4500L)!!
        assertEquals("first", retry.payload)
        assertEquals(1, retry.attempt)
        val retryDone = queue.complete(retry.requestId, LanResolveOutcome.TIMEOUT, now = 8500L)!!
        assertFalse(retryDone.retryScheduled)
        assertTrue(retryDone.finalAttempt)
        assertNull(queue.nextReadyAt(1L))
        assertEquals(0, queue.pendingCount)
        assertFalse(queue.hasInFlight)

        // Old timeout/late result after completion is ignored.
        assertNull(queue.complete(first.requestId, LanResolveOutcome.SUCCESS, now = 8600L))
        assertNull(queue.complete(retry.requestId, LanResolveOutcome.SUCCESS, now = 8600L))
    }

    @Test
    fun invalidResolveDoesNotRetry() {
        val queue = LanResolveQueue<String>()
        assertTrue(queue.enqueue(1L, "net", "svc", "payload", now = 0L))
        val entry = queue.takeNext(1L, 0L)!!
        val done = queue.complete(entry.requestId, LanResolveOutcome.INVALID, now = 10L)!!
        assertFalse(done.retryScheduled)
        assertTrue(done.finalAttempt)
        assertEquals(0, queue.pendingCount)
    }

    @Test
    fun serviceLostCancelsPendingAndInFlightAndLateResultIsIgnored() {
        val queue = LanResolveQueue<String>()
        assertTrue(queue.enqueue(1L, "net", "svc-1", "p1", now = 0L))
        assertTrue(queue.enqueue(1L, "net", "svc-2", "p2", now = 0L))
        val inflight = queue.takeNext(1L, 0L)!!
        assertEquals("svc-1", inflight.serviceName)

        val cancelPending = queue.cancelServiceLost(1L, "net", "svc-2")
        assertFalse(cancelPending.cancelledInFlight)
        assertEquals(1, cancelPending.removedPending)
        assertEquals(0, queue.pendingCount)

        val cancelInflight = queue.cancelServiceLost(1L, "net", "svc-1")
        assertTrue(cancelInflight.cancelledInFlight)
        assertFalse(queue.hasInFlight)
        // A late system callback after loss cannot revive the node.
        assertNull(queue.complete(inflight.requestId, LanResolveOutcome.SUCCESS, now = 100L))
    }

    @Test
    fun invalidateSessionDropsPendingInFlightAndLateCompletions() {
        val queue = LanResolveQueue<String>()
        assertTrue(queue.enqueue(1L, "net", "svc-1", "p1", now = 0L))
        assertTrue(queue.enqueue(1L, "net", "svc-2", "p2", now = 0L))
        val inflight = queue.takeNext(1L, 0L)!!
        queue.invalidateSession()
        assertEquals(0, queue.pendingCount)
        assertFalse(queue.hasInFlight)
        assertNull(queue.complete(inflight.requestId, LanResolveOutcome.SUCCESS, now = 50L))
        assertTrue(queue.enqueue(2L, "net", "svc-1", "fresh", now = 60L))
        val next = queue.takeNext(2L, 60L)!!
        assertEquals("fresh", next.payload)
        assertEquals(2L, next.session)
    }

    @Test
    fun takeNextDropsStaleSessionEntriesAndKeepsCurrent() {
        val queue = LanResolveQueue<String>()
        assertTrue(queue.enqueue(1L, "net", "old", "stale", now = 0L))
        assertTrue(queue.enqueue(2L, "net", "new", "fresh", now = 0L))
        val next = queue.takeNext(2L, 0L)!!
        assertEquals("fresh", next.payload)
        assertEquals(0, queue.pendingCount)
        assertNull(queue.takeNext(2L, 0L))
        assertNull(queue.nextReadyAt(2L))
    }

    @Test
    fun resolveValidationReportsSpecificRejectReasons() {
        assertEquals(
            LanRejectReason.MISSING_ID,
            (validateLanResolvedService("", 3443, "n", "1", listOf("192.168.1.8")) as LanResolveValidation.Rejected).reason,
        )
        assertEquals(
            LanRejectReason.INVALID_PORT,
            (validateLanResolvedService("h", 0, "n", "1", listOf("192.168.1.8")) as LanResolveValidation.Rejected).reason,
        )
        assertEquals(
            LanRejectReason.INVALID_PORT,
            (validateLanResolvedService("h", 70000, "n", "1", listOf("192.168.1.8")) as LanResolveValidation.Rejected).reason,
        )
        assertEquals(
            LanRejectReason.NO_USABLE_ADDRESS,
            (
                validateLanResolvedService(
                    "h",
                    3443,
                    "n",
                    "1",
                    listOf("127.0.0.1", "0.0.0.0", "169.254.1.1", "224.0.0.1", "255.255.255.255", "node.local", null),
                ) as LanResolveValidation.Rejected
                ).reason,
        )

        val valid = validateLanResolvedService(
            harnessId = "h_1",
            port = 3443,
            name = " ",
            version = "1.2.3",
            addressCandidates = listOf("::1", "10.0.0.5", "192.168.1.8"),
        ) as LanResolveValidation.Valid
        assertEquals("h_1", valid.candidate.harnessId)
        assertEquals("Xgrass Node", valid.candidate.name)
        assertEquals("10.0.0.5", valid.candidate.host)
        assertEquals(3443, valid.candidate.port)
        assertEquals("1.2.3", valid.candidate.version)
    }

    @Test
    fun mdnsTxtIdMatchesMetaHarnessIdContract() {
        val txtId = "h_01JTEST"
        val discovered = validateLanResolvedService(
            harnessId = txtId,
            port = 3443,
            name = "Office",
            version = "1.0",
            addressCandidates = listOf("192.168.1.8"),
        ) as LanResolveValidation.Valid
        val meta = HarnessApi.validateMeta(
            Json.parseObject("""{"harness_id":"$txtId","protocol_version":1,"capabilities":{}}""")!!,
        )
        assertEquals(txtId, discovered.candidate.harnessId)
        assertEquals(txtId, meta.harnessId)
        assertEquals(discovered.candidate.harnessId, meta.harnessId)
    }

    @Test
    fun usableIpv4RejectsLoopbackWildcardHostnamesAndBroadcast() {
        assertEquals("192.168.1.8", parseUsableLanIpv4("192.168.1.8"))
        assertEquals("10.0.2.15", parseUsableLanIpv4(" 10.0.2.15 "))
        assertNull(parseUsableLanIpv4("127.0.0.1"))
        assertNull(parseUsableLanIpv4("0.0.0.0"))
        assertNull(parseUsableLanIpv4("255.255.255.255"))
        assertNull(parseUsableLanIpv4("192.168.1.255"))
        assertNull(parseUsableLanIpv4("169.254.10.2"))
        assertNull(parseUsableLanIpv4("224.0.0.251"))
        assertNull(parseUsableLanIpv4("xgrass.local"))
        assertNull(parseUsableLanIpv4("192.168.1"))
        assertNull(parseUsableLanIpv4("192.168.01.8"))
        assertNull(parseUsableLanIpv4("192.168.1.256"))
        assertEquals("192.168.1.2", parseUsableLanIpv4("/192.168.1.2"))
        assertEquals("192.168.1.2", parseUsableLanIpv4("::ffff:192.168.1.2"))
        assertEquals("10.0.0.5", parseUsableLanIpv4("::FFFF:10.0.0.5%wlan0"))
    }

    @Test
    fun noticeExplainsStageBeforeEightSecondsThenUsesEvidence() {
        val base = LanDiscoveryState(
            started = true,
            networkAvailable = true,
            starting = true,
            discoveryConfirmed = false,
            waitingSinceMs = 1_000L,
        )
        assertEquals(
            LanNoticeKind.STARTING,
            resolveLanDiscoveryNotice(base, 2_000L, hasOnlineRows = false, hasRememberedRows = false)!!.kind,
        )
        assertEquals(
            LanNoticeKind.STARTING,
            resolveLanDiscoveryNotice(base, 8_999L, hasOnlineRows = false, hasRememberedRows = false)!!.kind,
        )
        assertEquals(
            LanNoticeKind.WAITING_SYSTEM_CONFIRM,
            resolveLanDiscoveryNotice(base, 9_000L, hasOnlineRows = false, hasRememberedRows = false)!!.kind,
        )
        // Auto retry keeps the original waitingSince, so it does not reset the 8s timer.
        val retrying = base.copy(starting = true, error = null)
        assertEquals(
            LanNoticeKind.WAITING_SYSTEM_CONFIRM,
            resolveLanDiscoveryNotice(retrying, 12_000L, hasOnlineRows = false, hasRememberedRows = false)!!.kind,
        )

        val confirmed = LanDiscoveryState(
            started = true,
            networkAvailable = true,
            discoveryConfirmed = true,
            scanning = true,
            waitingSinceMs = 1_000L,
        )
        assertEquals(
            LanNoticeKind.DISCOVERING,
            resolveLanDiscoveryNotice(confirmed, 5_000L, hasOnlineRows = false, hasRememberedRows = false)!!.kind,
        )
        assertNull(
            resolveLanDiscoveryNotice(confirmed, 5_000L, hasOnlineRows = false, hasRememberedRows = true),
        )
        assertEquals(
            LanNoticeKind.NO_BROADCAST,
            resolveLanDiscoveryNotice(confirmed, 9_000L, hasOnlineRows = false, hasRememberedRows = false)!!.kind,
        )
        assertEquals(
            LanNoticeKind.SERVICE_TYPE_MISMATCH,
            resolveLanDiscoveryNotice(
                confirmed.copy(rawServiceCallbacks = 2, matchedServiceCallbacks = 0, typeMismatchCallbacks = 2),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = false,
            )!!.kind,
        )
        assertEquals(
            LanNoticeKind.RESOLVING_NODES,
            resolveLanDiscoveryNotice(
                confirmed.copy(rawServiceCallbacks = 2, matchedServiceCallbacks = 2, resolvePendingCount = 1),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = false,
            )!!.kind,
        )
        assertEquals(
            LanNoticeKind.RESOLVE_FAILED,
            resolveLanDiscoveryNotice(
                confirmed.copy(
                    rawServiceCallbacks = 2,
                    matchedServiceCallbacks = 2,
                    resolveFailureCount = 1,
                ),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = false,
            )!!.kind,
        )
        val rememberedResolve = resolveLanDiscoveryNotice(
            confirmed.copy(
                rawServiceCallbacks = 2,
                matchedServiceCallbacks = 2,
                resolveFailureCount = 1,
            ),
            9_000L,
            hasOnlineRows = false,
            hasRememberedRows = true,
        )!!
        assertEquals(LanNoticeKind.RESOLVE_FAILED, rememberedResolve.kind)
        assertTrue(rememberedResolve.text.contains("刷新"))
        assertEquals(
            LanNoticeKind.REMEMBERED_ONLY,
            resolveLanDiscoveryNotice(
                confirmed.copy(rawServiceCallbacks = 1, matchedServiceCallbacks = 1),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = true,
            )!!.kind,
        )
        assertNull(
            resolveLanDiscoveryNotice(confirmed, 9_000L, hasOnlineRows = true, hasRememberedRows = true),
        )
    }

    @Test
    fun noticePrioritizesPermissionNetworkAndErrorAndEmulatorState() {
        val denied = LanDiscoveryState(started = true, permissionDenied = true, networkAvailable = false)
        assertEquals(
            LanNoticeKind.PERMISSION_DENIED,
            resolveLanDiscoveryNotice(denied, 0L, hasOnlineRows = false, hasRememberedRows = false)!!.kind,
        )
        val offline = LanDiscoveryState(started = true, networkAvailable = false, networkLabel = "移动网络")
        assertEquals(
            LanNoticeKind.NETWORK_UNAVAILABLE,
            resolveLanDiscoveryNotice(offline, 0L, hasOnlineRows = false, hasRememberedRows = false)!!.kind,
        )
        val error = LanDiscoveryState(
            started = true,
            networkAvailable = true,
            error = "无法启动局域网发现（错误 1）",
            autoRetryPending = true,
        )
        val errorNotice = resolveLanDiscoveryNotice(error, 0L, hasOnlineRows = false, hasRememberedRows = false)!!
        assertEquals(LanNoticeKind.DISCOVERY_ERROR, errorNotice.kind)
        assertTrue(errorNotice.text.contains("自动重试"))
        assertTrue(errorNotice.isError)

        val emulatorBase = LanDiscoveryState(
            started = true,
            emulatorNetwork = true,
            networkAvailable = true,
            waitingSinceMs = 0L,
        )
        assertEquals(
            LanNoticeKind.EMULATOR_MAPPING_MISSING,
            resolveLanDiscoveryNotice(
                emulatorBase.copy(emulatorProbeStatus = EmulatorProbeStatus.MAPPING_MISSING),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = false,
            )!!.kind,
        )
        assertEquals(
            LanNoticeKind.EMULATOR_SERVICE_UNAVAILABLE,
            resolveLanDiscoveryNotice(
                emulatorBase.copy(emulatorProbeStatus = EmulatorProbeStatus.SERVICE_UNAVAILABLE),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = false,
            )!!.kind,
        )
        assertEquals(
            LanNoticeKind.EMULATOR_RESPONSE_MISMATCH,
            resolveLanDiscoveryNotice(
                emulatorBase.copy(emulatorProbeStatus = EmulatorProbeStatus.RESPONSE_MISMATCH),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = false,
            )!!.kind,
        )
        assertEquals(
            LanNoticeKind.EMULATOR_PROBING,
            resolveLanDiscoveryNotice(
                emulatorBase.copy(emulatorProbeStatus = EmulatorProbeStatus.UNKNOWN),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = false,
            )!!.kind,
        )
        assertNull(
            resolveLanDiscoveryNotice(
                emulatorBase.copy(emulatorProbeStatus = EmulatorProbeStatus.CONNECTED),
                9_000L,
                hasOnlineRows = true,
                hasRememberedRows = false,
            ),
        )
        assertNotNull(
            resolveLanDiscoveryNotice(
                emulatorBase.copy(emulatorProbeStatus = EmulatorProbeStatus.MAPPING_MISSING),
                9_000L,
                hasOnlineRows = false,
                hasRememberedRows = true,
            ),
        )
    }

    @Test
    fun mergeKeepsEmulatorHostWhenNsdSnapshotIsEmpty() {
        val probe = emulatorHostLanRow("http://127.0.0.1:3000")!!
        val merged = mergeLanDiscoveryRows(emptyList(), probe)
        assertEquals(listOf(probe), merged)
        val confirmed = LanDiscoveryState(
            started = true,
            scanning = true,
            discoveryConfirmed = true,
            rows = emptyList(),
            emulatorNetwork = true,
            emulatorProbeStatus = EmulatorProbeStatus.CONNECTED,
        )
        // An NSD started callback that republishes mergedRows must not drop the probe.
        val afterStarted = mergeLanDiscoveryRows(confirmed.rows, probe)
        assertEquals(1, afterStarted.size)
        assertEquals(probe.host, afterStarted.single().host)
        assertEquals(probe.port, afterStarted.single().port)
        assertNull(
            resolveLanDiscoveryNotice(
                confirmed.copy(rows = afterStarted, emulatorProbeStatus = EmulatorProbeStatus.CONNECTED),
                1_000L,
                hasOnlineRows = afterStarted.any { it.present },
                hasRememberedRows = false,
            ),
        )
    }

    @Test
    fun mergeDoesNotDuplicateSameHostPortAndPrefersNsdRow() {
        val probe = emulatorHostLanRow("http://10.0.2.2:3000")!!
        val nsd = LanRow(
            harnessId = "h_1",
            name = "Xgrass Node",
            version = "1",
            host = "10.0.2.2",
            port = 3000,
        )
        val merged = mergeLanDiscoveryRows(listOf(nsd), probe)
        assertEquals(listOf(nsd), merged)
        val other = probe.copy(host = "127.0.0.1")
        val both = mergeLanDiscoveryRows(listOf(nsd), other)
        assertEquals(listOf(other, nsd), both)
    }
}
