package com.xgrass.chat.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.xgrass.chat.data.AppearanceState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class KeyboardRulesUiTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun singleLineDoneInvokesBusinessActionOnce() {
        var actions = 0
        compose.setContent {
            XgrassTheme(AppearanceState()) {
                XTextField(
                    value = "hello",
                    onValueChange = {},
                    imeAction = ImeAction.Done,
                    onImeAction = { actions += 1 },
                )
            }
        }
        compose.onNode(hasSetTextAction()).performClick()
        compose.onNode(hasSetTextAction()).assertIsFocused()
        compose.onNode(hasSetTextAction()).performImeAction()
        compose.runOnIdle { assertEquals(1, actions) }
    }

    @Test
    fun singleLineDoneWithoutCallbackClearsFocus() {
        var focused by mutableStateOf(false)
        compose.setContent {
            XgrassTheme(AppearanceState()) {
                XTextField(
                    value = "hello",
                    onValueChange = {},
                    onFocusChanged = { focused = it },
                )
            }
        }
        compose.onNode(hasSetTextAction()).performClick()
        compose.runOnIdle { assertTrue(focused) }
        compose.onNode(hasSetTextAction()).performImeAction()
        compose.runOnIdle { assertFalse(focused) }
    }

    @Test
    fun multilineFieldKeepsFocusAndNeverSubmitsOnOpen() {
        var submitted = 0
        var focused by mutableStateOf(false)
        compose.setContent {
            XgrassTheme(AppearanceState()) {
                XTextField(
                    value = "line 1\nline 2",
                    onValueChange = {},
                    singleLine = false,
                    onImeAction = { submitted += 1 },
                    onFocusChanged = { focused = it },
                )
            }
        }
        compose.onNode(hasSetTextAction()).performClick()
        compose.runOnIdle {
            assertTrue(focused)
            assertEquals(0, submitted)
        }
    }

    @Test
    fun tappingOutsideFieldClearsFocus() {
        var focused by mutableStateOf(false)
        compose.setContent {
            XgrassTheme(AppearanceState()) {
                Column(Modifier.dismissKeyboardOnTap()) {
                    XTextField(
                        value = "hello",
                        onValueChange = {},
                        onFocusChanged = { focused = it },
                    )
                    Box(Modifier.size(80.dp).testTag("outside"))
                }
            }
        }
        compose.onNode(hasSetTextAction()).performClick()
        compose.runOnIdle { assertTrue(focused) }
        compose.onNodeWithTag("outside").performClick()
        compose.runOnIdle { assertFalse(focused) }
    }

    @Test
    fun nextMovesFocusToFollowingFieldWithoutSubmitting() {
        val second = FocusRequester()
        var submitted = 0
        compose.setContent {
            XgrassTheme(AppearanceState()) {
                Column {
                    XTextField(
                        value = "email",
                        onValueChange = {},
                        imeAction = ImeAction.Next,
                        onImeAction = { second.requestFocus() },
                    )
                    XTextField(
                        value = "secret",
                        onValueChange = {},
                        imeAction = ImeAction.Done,
                        onImeAction = { submitted += 1 },
                        focusRequester = second,
                    )
                }
            }
        }
        val fields = compose.onAllNodes(hasSetTextAction())
        fields[0].performClick()
        fields[0].assertIsFocused()
        fields[0].performImeAction()
        fields[1].assertIsFocused()
        compose.runOnIdle { assertEquals(0, submitted) }
    }
}
