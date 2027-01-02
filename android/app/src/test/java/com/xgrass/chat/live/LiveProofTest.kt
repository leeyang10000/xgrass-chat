package com.xgrass.chat.live

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveProofTest {
    @Test
    fun secondImageMustBeSeenInAReplyNotJustConnected() {
        val secret = "TAG-9f2a"
        val events = listOf(
            """{"type":"conversation.item.create","item":{"content":[{"type":"input_image","image_url":"data:image/jpeg;base64,aaa"}]}}""",
            """{"type":"conversation.item.create","item":{"content":[{"type":"input_image","image_url":"data:image/jpeg;base64,bbb"}]}}""",
            """{"type":"response.output_audio_transcript.done","transcript":"I see $secret on the second image"}""",
        )
        assertTrue(LiveProof.secondImageSeen(events, secret))
        assertFalse(LiveProof.secondImageSeen(events.take(2), secret))
        assertFalse(LiveProof.secondImageSeen(events.take(1) + events.takeLast(1), secret))
    }

    @Test
    fun toolRoundTripRequiresMatchingCallIdOutput() {
        val events = listOf(
            """{"type":"response.function_call_arguments.done","call_id":"c1","name":"observe"}""",
            """{"type":"conversation.item.create","item":{"type":"function_call_output","call_id":"c1","output":"ok-no-side-effect"}}""",
        )
        assertTrue(LiveProof.toolRoundTrip(events, "c1", "ok-no-side-effect"))
        assertFalse(LiveProof.toolRoundTrip(events, "c2", "ok-no-side-effect"))
    }

    @Test
    fun chineseRoundTripRejectsAsciiOnly() {
        assertTrue(LiveProof.chineseRoundTrip("项目名", "项目名"))
        assertFalse(LiveProof.chineseRoundTrip("项目名", "xiangmu"))
        assertFalse(LiveProof.chineseRoundTrip("Xgrass", "Xgrass"))
    }

    @Test
    fun frameIdentityRejectsFullscreenOverlayAndProtected() {
        assertTrue(LiveProof.frameIdentityMatches("com.android.chrome", "com.android.chrome", false, false, false))
        assertFalse(LiveProof.frameIdentityMatches("com.android.chrome", "com.android.chrome", true, false, false))
        assertFalse(LiveProof.frameIdentityMatches("com.android.chrome", "com.other", false, false, false))
        assertFalse(LiveProof.frameIdentityMatches("com.android.chrome", "com.android.chrome", false, true, false))
        assertFalse(LiveProof.frameIdentityMatches("com.android.chrome", "com.android.chrome", false, false, true))
    }
}
