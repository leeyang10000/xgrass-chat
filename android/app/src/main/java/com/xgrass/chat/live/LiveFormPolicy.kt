package com.xgrass.chat.live

/** Desensitized element view used by the Live form policy. */
data class LiveElementView(
    val role: String,
    val label: String,
    val editable: Boolean = false,
    val clickable: Boolean = false,
    val password: Boolean = false,
    val enabled: Boolean = true,
    val actions: List<String> = emptyList(),
    val isMultiLine: Boolean = false,
)

sealed interface LiveElementDecision {
    data class AllowedTextInput(val multiLine: Boolean) : LiveElementDecision
    data class AllowedOption(val kind: String) : LiveElementDecision
    data object AllowedExpand : LiveElementDecision
    data class SafeNavigation(val reason: String) : LiveElementDecision
    data class ManualOnly(val reason: String) : LiveElementDecision
}

sealed interface LiveOpDecision {
    data object Allowed : LiveOpDecision
    data class Rejected(val code: String, val message: String) : LiveOpDecision
}

/**
 * Conservative form/action policy for Live 代填. Rules cannot be relaxed by
 * model prompts or page instructions: any unknown/submit-like control goes to
 * the phone holder, and writes are rejected unless explicitly authorized.
 */
object LiveFormPolicy {
    const val OP_OBSERVE = "observe"
    const val OP_CLICK = "click"
    const val OP_TYPE_TEXT = "type_text"
    const val OP_SCROLL = "scroll"
    const val OP_ASK_USER = "ask_user"
    const val OP_FINISH_REVIEW = "finish_review"

    val LIVE_OPS = setOf(OP_OBSERVE, OP_CLICK, OP_TYPE_TEXT, OP_SCROLL, OP_ASK_USER, OP_FINISH_REVIEW)

    private val OP_ARGS = mapOf(
        OP_OBSERVE to emptySet(),
        OP_CLICK to setOf("element_token"),
        OP_TYPE_TEXT to setOf("element_token", "text"),
        OP_SCROLL to setOf("element_token", "direction"),
        OP_ASK_USER to setOf("question"),
        OP_FINISH_REVIEW to setOf("summary"),
    )

    private val FORBIDDEN_ARG_KEYS = setOf(
        "package", "package_name", "packageName", "coordinate", "x", "y", "bounds",
        "route", "surface_epoch", "surfaceEpoch", "grant_id", "grantId", "owner",
        "backend", "backend_epoch", "backendEpoch", "task_id", "taskId",
        "request_id", "requestId", "include_screenshot", "includeScreenshot",
        "command", "shell", "intent", "uri", "clipboard", "host",
    )

    private val TEXT_ROLES = setOf(
        "edittext", "textfield", "textarea", "input", "textinput", "searchfield",
        "autocompletetextview", "multilinetextfield", "textbox",
    )

    private val OPTION_ROLES = setOf(
        "checkbox", "radiobutton", "switch", "toggle", "spinner", "dropdown",
        "combobox", "listbox", "select", "option", "menuitemcheckbox", "menuitemradio",
    )

    private val BLOCKED_LABEL_FRAGMENTS = listOf(
        "submit", "send", "publish", "post", "pay", "payment", "checkout", "buy",
        "purchase", "order", "sign", "signature", "agree", "accept", "consent",
        "upload", "attach", "login", "log in", "sign in", "register", "sign up",
        "reset password", "verify", "verification", "otp", "one-time", "captcha",
        "delete", "remove", "authorize", "permission", "install", "uninstall",
        "提交", "发送", "发布", "支付", "付款", "购买", "下单", "结算", "签署",
        "签名", "同意", "协议", "上传", "附件", "登录", "登陆", "注册", "验证",
        "验证码", "密码", "删除", "移除", "授权", "权限", "安装", "卸载",
    )

    private val EXPAND_LABEL_FRAGMENTS = listOf(
        "expand", "more", "dropdown", "select", "options", "choose", "show",
        "展开", "更多", "下拉", "选择", "选项",
    )

    private val NEXT_LABEL_FRAGMENTS = listOf(
        "next", "continue", "下一步", "继续", "下一页",
    )

    fun normalizeLabel(label: String): String =
        label.trim().lowercase().replace(Regex("\\s+"), " ")

    fun isBlockedLabel(label: String): Boolean {
        val normalized = normalizeLabel(label)
        if (normalized.isEmpty()) return false
        return BLOCKED_LABEL_FRAGMENTS.any { normalized.contains(it) }
    }

    fun isNextLikeLabel(label: String): Boolean {
        val normalized = normalizeLabel(label)
        if (normalized.isEmpty()) return false
        return NEXT_LABEL_FRAGMENTS.any { normalized == it || normalized.contains(it) }
    }

    /**
     * Classify one element before exposing it as a usable token. Unknown
     * buttons and all submit-like/credential/payment controls stay manual.
     */
    fun classify(element: LiveElementView, navigationVerified: Boolean = false): LiveElementDecision {
        val label = normalizeLabel(element.label)
        if (!element.enabled) return LiveElementDecision.ManualOnly("disabled")
        if (element.password) return LiveElementDecision.ManualOnly("password_field")
        if (isBlockedLabel(label)) return LiveElementDecision.ManualOnly("blocked_control")
        val role = element.role.trim().lowercase()
        val actions = element.actions.map { it.trim().lowercase() }.toSet()
        if (element.editable || "settext" in actions) {
            if (role in TEXT_ROLES || element.editable) {
                return LiveElementDecision.AllowedTextInput(
                    multiLine = element.isMultiLine || role == "textarea" || role == "multilinetextfield",
                )
            }
            return LiveElementDecision.ManualOnly("unknown_editable")
        }
        if (role in OPTION_ROLES) {
            return if (element.clickable || "click" in actions) {
                LiveElementDecision.AllowedOption(role)
            } else {
                LiveElementDecision.ManualOnly("option_not_actionable")
            }
        }
        if (isNextLikeLabel(label)) {
            // A "next" button may validate or submit on the final page; it is
            // only allowed when explicitly verified as side-effect free.
            return if (navigationVerified) {
                LiveElementDecision.SafeNavigation("verified_next")
            } else {
                LiveElementDecision.ManualOnly("next_requires_user")
            }
        }
        if (element.clickable && "click" in actions) {
            if (label.isNotEmpty() && EXPAND_LABEL_FRAGMENTS.any { label.contains(it) }) {
                return LiveElementDecision.AllowedExpand
            }
            if (navigationVerified) {
                return LiveElementDecision.SafeNavigation("verified_navigation")
            }
            return LiveElementDecision.ManualOnly("unknown_button")
        }
        return LiveElementDecision.ManualOnly("not_actionable")
    }

    fun elementUsable(decision: LiveElementDecision): Boolean = when (decision) {
        is LiveElementDecision.AllowedTextInput,
        is LiveElementDecision.AllowedOption,
        LiveElementDecision.AllowedExpand,
        is LiveElementDecision.SafeNavigation -> true
        is LiveElementDecision.ManualOnly -> false
    }

    /**
     * Validate a Live tool call before dispatch. Observe/ask/finish never touch
     * the system; click/type_text/scroll require write authorization. No call
     * may smuggle package/coordinates/route/grant/owner/backend fields.
     */
    fun validateOp(
        op: String,
        argKeys: Set<String>,
        writeMode: Boolean,
        turnCurrent: Boolean,
        duplicateCall: Boolean = false,
        text: String? = null,
        targetMultiline: Boolean = false,
    ): LiveOpDecision {
        if (!turnCurrent) return LiveOpDecision.Rejected("STALE_TURN", "旧回合的结果不能执行")
        if (duplicateCall) return LiveOpDecision.Rejected("DUPLICATE_CALL", "重复调用不会重复写入")
        if (op !in LIVE_OPS) return LiveOpDecision.Rejected("TOOL_NOT_ALLOWED", "该工具不在实时协助白名单内")
        val allowed = OP_ARGS[op].orEmpty()
        if (argKeys.any { it in FORBIDDEN_ARG_KEYS }) {
            return LiveOpDecision.Rejected("INVALID_ARGUMENTS", "实时协助不接受包名、坐标、路由、授权或截图参数")
        }
        if (argKeys.any { it !in allowed }) {
            return LiveOpDecision.Rejected("INVALID_ARGUMENTS", "存在不支持的参数")
        }
        val needsWrite = op == OP_CLICK || op == OP_TYPE_TEXT || op == OP_SCROLL
        if (needsWrite && !writeMode) {
            return LiveOpDecision.Rejected("READ_ONLY", "当前为仅看和听模式，不能执行写入或控制动作")
        }
        if (op == OP_TYPE_TEXT && text != null) {
            if (text.length > 10_000) return LiveOpDecision.Rejected("TEXT_TOO_LONG", "输入内容过长")
            if (!targetMultiline && (text.contains('\n') || text.contains('\r'))) {
                // Avoid implicit Enter/submit on single-line or web fields.
                return LiveOpDecision.Rejected("IMPLICIT_SUBMIT_RISK", "单行字段不允许换行提交，请拆分内容或由用户操作")
            }
        }
        return LiveOpDecision.Allowed
    }

    /** Browser source policy: same package + different origin pauses, missing origin pauses. */
    fun browserNavigationAllowed(
        grantedPackage: String,
        grantedOrigin: String?,
        currentPackage: String,
        currentOrigin: String?,
    ): Boolean {
        if (grantedPackage != currentPackage) return false
        return LiveGrant.browserSourceMatches(grantedOrigin, currentOrigin)
    }

    /** Detect a no-progress loop: same observation fingerprint repeated repeatedly. */
    fun isNoProgressLoop(fingerprints: List<String>, threshold: Int = 3): Boolean {
        if (threshold < 2 || fingerprints.size < threshold) return false
        val tail = fingerprints.takeLast(threshold)
        return tail.all { it == tail.first() && it.isNotEmpty() }
    }

    /** After any write the element token is invalid; callers must observe again. */
    fun invalidatesTokensAfter(op: String): Boolean =
        op == OP_CLICK || op == OP_TYPE_TEXT || op == OP_SCROLL
}
