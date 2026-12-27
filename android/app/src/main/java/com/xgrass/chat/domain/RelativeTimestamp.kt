package com.xgrass.chat.domain

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale

fun replyTimestamp(
    milliseconds: Long,
    locale: String,
    exact: Boolean,
    now: Long = System.currentTimeMillis(),
    zone: ZoneId = ZoneId.systemDefault(),
): String {
    if (milliseconds <= 0) return ""
    val en = locale == "en"
    if (!exact && now - milliseconds in -15000L until 60000L) return if (en) "Just now" else "刚刚"
    val date = Instant.ofEpochMilli(milliseconds).atZone(zone)
    val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
    val days = ChronoUnit.DAYS.between(date.toLocalDate(), today)
    val full = if (en) "yyyy-MM-dd" else "yyyy年M月d日"
    val prefix = when {
        exact -> full
        days == 0L -> if (en) "'Today'" else "今天"
        days == 1L -> if (en) "'Yesterday'" else "昨天"
        days in 2L..6L -> "EEEE"
        date.year == today.year -> if (en) "MMM d" else "M月d日"
        else -> full
    }
    val pattern = prefix + if (exact) " HH:mm:ss" else " HH:mm"
    return date.format(DateTimeFormatter.ofPattern(pattern, if (en) Locale.US else Locale.CHINA))
}
