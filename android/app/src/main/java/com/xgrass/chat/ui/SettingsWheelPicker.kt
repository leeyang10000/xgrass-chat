package com.xgrass.chat.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs

private val WheelItemHeight = 44.dp
private const val WheelVisibleCount = 5

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SettingsWheelPickerSheet(
    options: List<Pair<String, String>>,
    value: String,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val startIndex = options.indexOfFirst { it.first == value }.coerceAtLeast(0)
    var draftIndex by remember { mutableStateOf(startIndex) }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = c.surface,
        contentColor = c.text,
        dragHandle = null,
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                if (en) "Cancel" else "取消",
                color = c.secondary,
                fontSize = 16.sp,
                modifier = Modifier
                    .clickable(role = Role.Button, onClick = onDismiss)
                    .padding(horizontal = 12.dp, vertical = 12.dp),
            )
            Box(Modifier.weight(1f))
            Text(
                if (en) "Done" else "确定",
                color = c.blue,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier
                    .clickable(role = Role.Button) {
                        options.getOrNull(draftIndex)?.first?.let(onConfirm)
                    }
                    .padding(horizontal = 12.dp, vertical = 12.dp),
            )
        }
        SettingsWheel(
            labels = options.map { it.second },
            selectedIndex = startIndex,
            onSelectedIndex = { draftIndex = it },
        )
        Box(Modifier.navigationBarsPadding().height(8.dp))
    }
}

@Composable
private fun SettingsWheel(
    labels: List<String>,
    selectedIndex: Int,
    onSelectedIndex: (Int) -> Unit,
) {
    val c = LocalXColors.current
    val density = LocalDensity.current
    val itemPx = with(density) { WheelItemHeight.toPx() }
    val listState = rememberLazyListState(initialFirstVisibleItemIndex = selectedIndex)
    val fling = rememberSnapFlingBehavior(lazyListState = listState)
    val centered by remember {
        derivedStateOf {
            val offset = listState.firstVisibleItemScrollOffset
            val index = listState.firstVisibleItemIndex + if (offset > itemPx / 2f) 1 else 0
            index.coerceIn(0, (labels.size - 1).coerceAtLeast(0))
        }
    }
    LaunchedEffect(centered) { onSelectedIndex(centered) }
    Box(
        Modifier
            .fillMaxWidth()
            .height(WheelItemHeight * WheelVisibleCount)
            .background(c.surface),
    ) {
        LazyColumn(
            state = listState,
            flingBehavior = fling,
            contentPadding = PaddingValues(vertical = WheelItemHeight * 2),
            modifier = Modifier.fillMaxWidth(),
        ) {
            itemsIndexed(labels) { index, label ->
                val distance = abs(index - centered)
                Box(
                    Modifier.fillMaxWidth().height(WheelItemHeight),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        label,
                        color = c.text,
                        fontSize = if (distance == 0) 18.sp else 16.sp,
                        fontWeight = if (distance == 0) FontWeight.Medium else FontWeight.Normal,
                        textAlign = TextAlign.Center,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier
                            .padding(horizontal = 24.dp)
                            .alpha(
                                when (distance) {
                                    0 -> 1f
                                    1 -> 0.38f
                                    else -> 0.18f
                                },
                            ),
                    )
                }
            }
        }
        Box(
            Modifier
                .align(Alignment.Center)
                .fillMaxWidth()
                .height(WheelItemHeight),
        ) {
            Box(Modifier.align(Alignment.TopCenter).fillMaxWidth().height(0.5.dp).background(c.border))
            Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(0.5.dp).background(c.border))
        }
    }
}
