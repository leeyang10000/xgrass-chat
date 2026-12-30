package com.xgrass.chat.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PresentationTest {
    @Test
    fun compactFoldsProcessAndHidesSettledReasoningPreview() {
        val compact = presentationPolicyFor("compact")
        assertTrue(compact.foldCompletedTurns)
        assertFalse(compact.liveProcessDetail)
        assertFalse(compact.settledReasoningPreview)
        assertFalse(compact.programCallsOpen)
        assertFalse(defaultProcessExpanded(compact, live = false, isLatest = true))
        assertTrue(defaultProcessExpanded(compact, live = true, isLatest = true))
    }

    @Test
    fun completionFoldsImmediatelyAndNextInputKeepsLatestOpen() {
        val completion = presentationPolicyFor("standard", "completion", "all")
        assertFalse(defaultProcessExpanded(completion, live = false, isLatest = true))
        val nextInput = presentationPolicyFor("standard", "next-input", "all")
        assertTrue(defaultProcessExpanded(nextInput, live = false, isLatest = true))
        assertFalse(defaultProcessExpanded(nextInput, live = false, isLatest = false))
    }

    @Test
    fun verboseKeepsProcessOpen() {
        val verbose = presentationPolicyFor("verbose")
        assertFalse(verbose.foldCompletedTurns)
        assertTrue(verbose.programCallsOpen)
        assertTrue(defaultProcessExpanded(verbose, live = false, isLatest = false))
    }

    @Test
    fun reopeningLiveDropsStaleInterruptedStopReason() {
        val paused = AssistantEntry("a", 1, text = "mid", live = false, finalized = true, stopReason = "interrupted")
        val reopened = reopenLiveAssistant(paused)
        assertTrue(reopened.live)
        assertFalse(reopened.finalized)
        assertEquals("stop", reopened.stopReason)
        val alreadyLive = paused.copy(live = true, finalized = false)
        assertEquals("stop", reopenLiveAssistant(alreadyLive).stopReason)
    }

    @Test
    fun foldedFinalKeepsEarlierRepliesInsideProcess() {
        val policy = presentationPolicyFor("compact", "completion", "final")
        val entry = AssistantEntry("a", 1, text = "draft\nfinal", replyParts = listOf("draft", "final"))
        assertEquals("final", visibleReplyText(entry, policy, processExpanded = false))
        assertEquals("final", visibleReplyText(entry, policy, processExpanded = true))
        val live = entry.copy(live = true, thinkingRunning = true)
        assertEquals("", visibleReplyText(live, policy, processExpanded = true))
        val all = presentationPolicyFor("compact", "completion", "all")
        assertEquals("draft\nfinal", visibleReplyText(entry, all, processExpanded = false))
        assertEquals("draft\nfinal", visibleReplyText(live, all, processExpanded = true))
    }

    @Test
    fun unknownPersistedValuesMatchTauriDefaults() {
        assertEquals(TRANSCRIPT_VIEW_COMPACT, normalizeTranscriptView("nonsense"))
        assertEquals(TRANSCRIPT_VIEW_DETAILED, normalizeTranscriptView("detailed"))
        assertEquals(TRANSCRIPT_VIEW_DETAILED, normalizeTranscriptView("normal"))
        assertEquals(COLLAPSE_TIMING_COMPLETION, normalizeCollapseTiming("later"))
        assertEquals(FOLDED_REPLIES_ALL, normalizeFoldedReplies("all"))
        assertEquals(FOLDED_REPLIES_FINAL, normalizeFoldedReplies("none"))
        assertEquals(TRANSCRIPT_VIEW_COMPACT, normalizeTranscriptView("compact"))
    }
}
