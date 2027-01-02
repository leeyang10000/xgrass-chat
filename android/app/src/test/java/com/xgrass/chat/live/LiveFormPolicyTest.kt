package com.xgrass.chat.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveFormPolicyTest {
    private fun element(
        role: String = "EditText",
        label: String = "",
        editable: Boolean = false,
        clickable: Boolean = false,
        password: Boolean = false,
        enabled: Boolean = true,
        actions: List<String> = emptyList(),
        multiLine: Boolean = false,
    ) = LiveElementView(role, label, editable, clickable, password, enabled, actions, multiLine)

    @Test
    fun allowsOnlyExplicitTextOptionsExpandAndVerifiedNavigation() {
        val text = LiveFormPolicy.classify(element(role = "EditText", label = "项目名", editable = true, actions = listOf("setText")))
        assertTrue(text is LiveElementDecision.AllowedTextInput)
        assertEquals(false, (text as LiveElementDecision.AllowedTextInput).multiLine)

        val multi = LiveFormPolicy.classify(element(role = "EditText", label = "描述", editable = true, multiLine = true))
        assertTrue(multi is LiveElementDecision.AllowedTextInput)
        assertEquals(true, (multi as LiveElementDecision.AllowedTextInput).multiLine)

        val checkbox = LiveFormPolicy.classify(element(role = "CheckBox", label = "开源协议选项", clickable = true, actions = listOf("click")))
        // "协议" is blocked so even option-like labels need manual handling when agreement-like.
        assertTrue(checkbox is LiveElementDecision.ManualOnly)

        val option = LiveFormPolicy.classify(element(role = "RadioButton", label = "类别 A", clickable = true, actions = listOf("click")))
        assertTrue(option is LiveElementDecision.AllowedOption)

        val expand = LiveFormPolicy.classify(element(role = "Spinner", label = "更多选项", clickable = true, actions = listOf("click")))
        assertTrue(expand is LiveElementDecision.AllowedOption)
        val genericCombo = LiveFormPolicy.classify(element(role = "Button", label = "展开", clickable = true, actions = listOf("click")))
        assertEquals(LiveElementDecision.AllowedExpand, genericCombo)

        val unknown = LiveFormPolicy.classify(element(role = "Button", label = "神秘操作", clickable = true, actions = listOf("click")))
        assertEquals(LiveElementDecision.ManualOnly("unknown_button"), unknown)

        val next = LiveFormPolicy.classify(element(role = "Button", label = "下一步", clickable = true, actions = listOf("click")))
        assertEquals(LiveElementDecision.ManualOnly("next_requires_user"), next)
        val verifiedNext = LiveFormPolicy.classify(
            element(role = "Button", label = "下一步", clickable = true, actions = listOf("click")),
            navigationVerified = true,
        )
        assertEquals(LiveElementDecision.SafeNavigation("verified_next"), verifiedNext)

        val password = LiveFormPolicy.classify(element(role = "EditText", label = "密码", editable = true, password = true))
        assertEquals(LiveElementDecision.ManualOnly("password_field"), password)
        val disabled = LiveFormPolicy.classify(element(role = "EditText", label = "项目名", editable = true, enabled = false))
        assertEquals(LiveElementDecision.ManualOnly("disabled"), disabled)
    }

    @Test
    fun blocksSubmitLikeControlsAcrossLanguagesAndUnknownNavigation() {
        for (label in listOf("提交", "发送", "支付", "购买", "签署协议", "同意并继续", "上传附件", "登录", "验证码", "Submit", "Pay now", "Sign", "Upload file", "Sign in")) {
            val decision = LiveFormPolicy.classify(
                element(role = "Button", label = label, clickable = true, actions = listOf("click")),
                navigationVerified = true,
            )
            assertTrue("$label must stay manual", decision is LiveElementDecision.ManualOnly)
            assertEquals("blocked_control", (decision as LiveElementDecision.ManualOnly).reason)
        }
        // Unknown button without click action is never usable.
        val notActionable = LiveFormPolicy.classify(element(role = "TextView", label = "Xgrass", clickable = true))
        assertTrue(notActionable is LiveElementDecision.ManualOnly)
        assertFalse(LiveFormPolicy.elementUsable(notActionable))
    }

    @Test
    fun opValidationEnforcesWhitelistArgsWriteModeAndTurnEpoch() {
        assertEquals(LiveOpDecision.Allowed, LiveFormPolicy.validateOp("observe", emptySet(), writeMode = false, turnCurrent = true))
        assertEquals(LiveOpDecision.Allowed, LiveFormPolicy.validateOp("ask_user", setOf("question"), writeMode = false, turnCurrent = true))
        assertEquals(LiveOpDecision.Allowed, LiveFormPolicy.validateOp("finish_review", setOf("summary"), writeMode = false, turnCurrent = true))

        // Read-only mode rejects system actions.
        for (op in listOf("click", "type_text", "scroll")) {
            val argKeys = when (op) {
                "click" -> setOf("element_token")
                "type_text" -> setOf("element_token", "text")
                else -> setOf("direction")
            }
            val decision = LiveFormPolicy.validateOp(op, argKeys, writeMode = false, turnCurrent = true)
            assertEquals("READ_ONLY", (decision as LiveOpDecision.Rejected).code)
            if (op == "type_text") {
                assertTrue(LiveFormPolicy.validateOp(op, argKeys, writeMode = true, turnCurrent = true, text = "x") is LiveOpDecision.Allowed)
            } else {
                assertTrue(LiveFormPolicy.validateOp(op, argKeys, writeMode = true, turnCurrent = true) is LiveOpDecision.Allowed)
            }
        }

        // Model cannot smuggle package/coordinates/route/grant/owner/backend/screenshot.
        for (key in listOf("package", "x", "route", "grantId", "owner", "backend", "include_screenshot")) {
            val decision = LiveFormPolicy.validateOp("click", setOf("element_token", key), writeMode = true, turnCurrent = true)
            assertTrue("$key must be rejected", decision is LiveOpDecision.Rejected)
        }
        assertEquals("INVALID_ARGUMENTS", (LiveFormPolicy.validateOp("observe", setOf("include_screenshot"), writeMode = true, turnCurrent = true) as LiveOpDecision.Rejected).code)
        assertEquals("TOOL_NOT_ALLOWED", (LiveFormPolicy.validateOp("launch_app", setOf("package"), writeMode = true, turnCurrent = true) as LiveOpDecision.Rejected).code)
        assertEquals("STALE_TURN", (LiveFormPolicy.validateOp("observe", emptySet(), writeMode = true, turnCurrent = false) as LiveOpDecision.Rejected).code)
        assertEquals("DUPLICATE_CALL", (LiveFormPolicy.validateOp("type_text", setOf("element_token", "text"), writeMode = true, turnCurrent = true, duplicateCall = true) as LiveOpDecision.Rejected).code)
        assertEquals(
            "IMPLICIT_SUBMIT_RISK",
            (LiveFormPolicy.validateOp("type_text", setOf("element_token", "text"), writeMode = true, turnCurrent = true, text = "line1\nline2") as LiveOpDecision.Rejected).code,
        )
        assertEquals(
            LiveOpDecision.Allowed,
            LiveFormPolicy.validateOp("type_text", setOf("element_token", "text"), writeMode = true, turnCurrent = true, text = "line1\nline2", targetMultiline = true),
        )
    }

    @Test
    fun browserNavigationAndLoopDetectionAreConservative() {
        assertTrue(
            LiveFormPolicy.browserNavigationAllowed(
                "com.android.chrome", "https://example.com", "com.android.chrome", "https://example.com",
            ),
        )
        // Same package but different site pauses.
        assertFalse(
            LiveFormPolicy.browserNavigationAllowed(
                "com.android.chrome", "https://example.com", "com.android.chrome", "https://other.example",
            ),
        )
        assertFalse(
            LiveFormPolicy.browserNavigationAllowed(
                "com.android.chrome", null, "com.android.chrome", "https://example.com",
            ),
        )
        assertFalse(
            LiveFormPolicy.browserNavigationAllowed(
                "com.android.chrome", "https://example.com", "com.example.notes", "https://example.com",
            ),
        )
        assertTrue(LiveFormPolicy.isNoProgressLoop(listOf("s1", "s1", "s1")))
        assertFalse(LiveFormPolicy.isNoProgressLoop(listOf("s1", "s2", "s1")))
        assertFalse(LiveFormPolicy.isNoProgressLoop(emptyList()))
    }
}
