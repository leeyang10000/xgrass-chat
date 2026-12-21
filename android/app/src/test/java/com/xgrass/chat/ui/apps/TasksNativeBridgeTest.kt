package com.xgrass.chat.ui.apps

import com.xgrass.chat.data.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TasksNativeBridgeTest {
    @Test
    fun positiveIntegerRejectsStringsFloatsNegativesAndOverflow() {
        assertEquals(7L, TasksNativeBridge.positiveInteger(Json.obj("taskId" to 7), "taskId", Int.MAX_VALUE.toLong()))
        assertEquals(Int.MAX_VALUE.toLong(), TasksNativeBridge.positiveInteger(Json.obj("taskId" to Int.MAX_VALUE), "taskId", Int.MAX_VALUE.toLong()))
        assertNull(TasksNativeBridge.positiveInteger(Json.obj("taskId" to (Int.MAX_VALUE.toLong() + 1)), "taskId", Int.MAX_VALUE.toLong()))
        for (bad in listOf<Any?>("7", 0, -1, 1.5, true, null, 9_007_199_254_740_992L)) {
            assertNull("expected reject: $bad", TasksNativeBridge.positiveInteger(Json.obj("taskId" to bad), "taskId", 9_007_199_254_740_991L))
        }
        val raw = Json.parseObject("""{"taskId":1.0}""")!!
        assertNull(TasksNativeBridge.positiveInteger(raw, "taskId", Int.MAX_VALUE.toLong()))
        val rawString = Json.parseObject("""{"taskId":"7"}""")!!
        assertNull(TasksNativeBridge.positiveInteger(rawString, "taskId", Int.MAX_VALUE.toLong()))
    }
}
