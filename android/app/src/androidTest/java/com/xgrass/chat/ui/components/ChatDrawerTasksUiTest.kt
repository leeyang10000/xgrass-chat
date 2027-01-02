package com.xgrass.chat.ui.components

import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.xgrass.chat.data.AppearanceState
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.ui.XgrassTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ChatDrawerTasksUiTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun delayedTaskPageDoesNotBlockOpenCloseAndBecomesSearchable() {
        val loading = mutableStateOf(true)
        val tasks = mutableStateOf<List<TaskCard>>(emptyList())
        var opened = 0
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "en")) {
                DrawerTaskListBody(
                    tasks = tasks.value,
                    loading = loading.value,
                    query = "",
                    en = true,
                    listState = rememberLazyListState(),
                    onOpenTask = { opened = it },
                )
            }
        }
        compose.onNodeWithContentDescription("Loading more tasks").assertIsDisplayed()
        compose.onNodeWithText("#42 Fix lint").assertDoesNotExist()
        compose.runOnIdle {
            tasks.value = listOf(TaskCard(taskId = 42, title = "Fix lint", task = "Fix lint", status = "running"))
            loading.value = false
        }
        compose.onNodeWithText("#42 Fix lint").assertIsDisplayed().performClick()
        compose.runOnIdle { assertEquals(42, opened) }
    }

    @Test
    fun emptySearchStillAllowsClosingTheDrawerChrome() {
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "zh")) {
                DrawerTaskListBody(
                    tasks = emptyList(),
                    loading = false,
                    query = "missing",
                    en = false,
                    listState = rememberLazyListState(),
                    onOpenTask = {},
                )
            }
        }
        compose.onNodeWithText("没有匹配的任务").assertIsDisplayed()
    }

    @Test
    fun newTaskButtonIsDisabledWhileCreating() {
        val creating = mutableStateOf(false)
        var clicks = 0
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "zh")) {
                DrawerNewTaskButton(en = false, creating = creating.value, onClick = {
                    clicks++
                    creating.value = true
                })
            }
        }
        compose.onNodeWithText("新建任务").assertIsEnabled().performClick()
        compose.onNodeWithText("新建任务").assertIsNotEnabled().performClick()
        compose.runOnIdle { assertEquals(1, clicks) }
    }

    @Test
    fun draftRowShowsPlaceholderTitleAndIdleStatus() {
        compose.setContent {
            XgrassTheme(AppearanceState(locale = "en")) {
                DrawerTaskListBody(
                    tasks = listOf(TaskCard(taskId = 17, title = "New task", status = "draft")),
                    loading = false,
                    query = "",
                    en = true,
                    listState = rememberLazyListState(),
                    onOpenTask = {},
                )
            }
        }
        compose.onNodeWithText("#17 New task").assertIsDisplayed()
        compose.onNodeWithText("Not started").assertIsDisplayed()
    }
}
