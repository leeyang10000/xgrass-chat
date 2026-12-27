package com.xgrass.chat.ui.components

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.data.ApprovalAsk
import com.xgrass.chat.data.PlanReviewAsk
import com.xgrass.chat.data.QuestionAnswer
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.QuestionOption
import com.xgrass.chat.data.QuestionSpec
import com.xgrass.chat.ui.XgrassTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ChatPromptUiTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun rememberableApprovalHasSeparateExplicitAlwaysAction() {
        val ask = ApprovalAsk("1", "read", "files", "Read report", rememberable = true)
        var decision: Pair<Boolean, Boolean>? = null
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "en")) {
                ApprovalCardView(ask, { allowed, always -> decision = allowed to always }, false)
            }
        }
        compose.onNodeWithText("Always allow").performScrollTo().performClick()
        compose.onNodeWithText("Allow").assertIsNotEnabled()
        compose.runOnIdle { assertEquals(true to true, decision) }
    }

    @Test
    fun eachQuestionNeedsASelectionOrTextBeforeSubmitting() {
        val ask = QuestionAsk("1", listOf(
            QuestionSpec("first", "Which?", options = listOf(QuestionOption("alpha"), QuestionOption("beta")), multiSelect = true),
            QuestionSpec("second", "Why?"),
        ))
        var answers = emptyList<QuestionAnswer>()
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "en")) {
                QuestionCardView(ask, { answers = it }, {}, false)
            }
        }
        compose.onNodeWithText("Submit").assertIsNotEnabled()
        compose.onNodeWithText("alpha").performScrollTo().performClick().assertIsOn()
        compose.onNodeWithText("beta").performScrollTo().performClick().assertIsOn()
        compose.onNodeWithText("Submit").assertIsNotEnabled()
        compose.onAllNodes(hasSetTextAction())[1].performScrollTo().performTextInput("detail")
        compose.onNodeWithText("Submit").performScrollTo().assertIsEnabled().performClick()
        compose.runOnIdle {
            assertEquals(listOf(QuestionAnswer("first", listOf("alpha", "beta")), QuestionAnswer("second", listOf("detail"))), answers)
        }
    }

    @Test
    fun approvalIncludesOptionalPlanFeedback() {
        var decision: Pair<Boolean, String?>? = null
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "en")) {
                PlanReviewCardView(PlanReviewAsk("1", "# Proposal", "Proposal"), {},
                    { approved, feedback -> decision = approved to feedback }, false)
            }
        }
        compose.onNode(hasSetTextAction()).performScrollTo().performTextInput("include tests")
        compose.onNodeWithText("Approve").performScrollTo().performClick()
        compose.runOnIdle { assertEquals(true to "include tests", decision) }
    }
}
