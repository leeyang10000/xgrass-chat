package com.xgrass.chat.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.data.PreparedPreview
import com.xgrass.chat.domain.DocxBlock
import com.xgrass.chat.domain.OfficeParsers
import com.xgrass.chat.domain.OoxmlException
import com.xgrass.chat.domain.ParsedDocx
import com.xgrass.chat.domain.ParsedPptx
import com.xgrass.chat.domain.ParsedXlsx
import com.xgrass.chat.domain.SheetData
import com.xgrass.chat.domain.SlideData
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import kotlin.math.max
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
fun OfficePreview(prepared: PreparedPreview) {
    val c = LocalXColors.current
    var loading by remember(prepared) { mutableStateOf(true) }
    var error by remember(prepared) { mutableStateOf<String?>(null) }
    var docx by remember(prepared) { mutableStateOf<ParsedDocx?>(null) }
    var xlsx by remember(prepared) { mutableStateOf<ParsedXlsx?>(null) }
    var pptx by remember(prepared) { mutableStateOf<ParsedPptx?>(null) }

    LaunchedEffect(prepared) {
        loading = true; error = null
        try {
            val file = prepared.file ?: throw OoxmlException("文件不可用")
            val result = withContext(Dispatchers.IO) {
                val bytes = file.inputStream().use { input ->
                    val out = java.io.ByteArrayOutputStream()
                    val buffer = ByteArray(32 * 1024)
                    var total = 0
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        total += read
                        if (total > 64 * 1024 * 1024) throw OoxmlException("文件过大")
                        out.write(buffer, 0, read)
                    }
                    out.toByteArray()
                }
                when (prepared.kind) {
                    "docx" -> Triple(OfficeParsers.parseDocx(bytes), null, null)
                    "xlsx" -> Triple(null, OfficeParsers.parseXlsx(bytes), null)
                    "pptx" -> Triple(null, null, OfficeParsers.parsePptx(bytes))
                    else -> throw OoxmlException("不支持的 Office 格式")
                }
            }
            docx = result.first
            xlsx = result.second
            pptx = result.third
        } catch (e: Throwable) {
            error = when (e) {
                is OoxmlException -> e.message ?: "文件已损坏或格式不受支持"
                else -> e.message ?: "解析文档失败"
            }
        } finally {
            loading = false
        }
    }

    Box(Modifier.fillMaxSize()) {
        when {
            loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("正在解析 Office 文档…", color = c.muted)
            }
            error != null -> Column(
                Modifier.fillMaxSize().padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                ErrorBanner(error)
                Spacer(Modifier.height(8.dp))
                Text("解析在本机应用内完成，不依赖 Office 安装、云端转换或浏览器跳转。", color = c.muted, fontSize = 11.sp, textAlign = TextAlign.Center)
            }
            docx != null -> DocxContentView(docx!!)
            xlsx != null -> XlsxContentView(xlsx!!)
            pptx != null -> PptxContentView(pptx!!)
        }
    }
}

@Composable
private fun DocxContentView(doc: ParsedDocx) {
    val c = LocalXColors.current
    if (doc.blocks.isEmpty()) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text(if (LocalAppLocale.current == "en") "Empty document" else "文档为空", color = c.muted)
        }
        return
    }
    val numbers = remember(doc) {
        var number = 0
        doc.blocks.map { block ->
            number = if (block is DocxBlock.ListItem && block.ordered) number + 1 else 0
            number
        }
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        itemsIndexed(doc.blocks) { index, block ->
            when (block) {
                is DocxBlock.Heading -> {
                    val size = when (block.level) {
                        1 -> 22.sp
                        2 -> 19.sp
                        3 -> 17.sp
                        else -> 15.sp
                    }
                    Text(
                        block.text, fontSize = size, fontWeight = FontWeight.Bold, color = c.text,
                        modifier = Modifier.padding(top = 8.dp),
                    )
                }
                is DocxBlock.Paragraph -> {
                    if (block.text.isNotBlank()) Text(block.text, style = MaterialTheme.typography.bodyMedium)
                }
                is DocxBlock.ListItem -> {
                    val orderedCount = numbers[index]
                    val indent = (block.level.coerceIn(0, 4) * 16)
                    Row(Modifier.padding(start = indent.dp)) {
                        Text(
                            if (block.ordered) "${orderedCount}." else "•",
                            color = c.muted, modifier = Modifier.width(24.dp), style = MaterialTheme.typography.bodyMedium,
                        )
                        Text(block.text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                    }
                }
                is DocxBlock.Table -> {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.sm)),
                    ) {
                        for ((rowIndex, row) in block.rows.withIndex()) {
                            Row(Modifier.fillMaxWidth().background(if (rowIndex % 2 == 0) c.surface else c.bgSoft)) {
                                if (row.isEmpty()) {
                                    Text(" ", modifier = Modifier.padding(6.dp))
                                }
                                for (cell in row) {
                                    Text(
                                        cell,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = c.text,
                                        modifier = Modifier.weight(1f).border(0.5.dp, c.border).padding(6.dp),
                                    )
                                }
                            }
                        }
                    }
                }
                is DocxBlock.Image -> {
                    OfficeImage(bytes = block.bytes, modifier = Modifier.fillMaxWidth().heightIn(min = 80.dp, max = 360.dp))
                }
            }
        }
    }
}

@Composable
private fun OfficeImage(bytes: ByteArray, modifier: Modifier = Modifier, height: androidx.compose.ui.unit.Dp? = null) {
    val bitmap by produceState<Bitmap?>(initialValue = null, key1 = bytes) {
        value = withContext(Dispatchers.IO) { decodeSampled(bytes, 1600) }
    }
    val bmp = bitmap
    if (bmp != null) {
        Image(
            bitmap = bmp.asImageBitmap(),
            contentDescription = null,
            contentScale = ContentScale.Fit,
            modifier = if (height != null) modifier.height(height) else modifier,
        )
    } else {
        Box(modifier.height(height ?: 80.dp).fillMaxWidth().background(bgPlaceholder()), contentAlignment = Alignment.Center) {
            Text("图片无法解码", color = androidx.compose.ui.graphics.Color.Gray, fontSize = 11.sp)
        }
    }
}

@Composable
private fun bgPlaceholder(): androidx.compose.ui.graphics.Color {
    val c = LocalXColors.current
    return c.bubble
}

private fun decodeSampled(bytes: ByteArray, maxDim: Int): Bitmap? {
    return runCatching {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        var sample = 1
        while (max(bounds.outWidth, bounds.outHeight) / sample > maxDim) sample *= 2
        val options = BitmapFactory.Options().apply { inSampleSize = sample }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    }.getOrNull()
}

@Composable
private fun XlsxContentView(parsed: ParsedXlsx) {
    val c = LocalXColors.current
    if (parsed.sheets.isEmpty()) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("工作簿中没有工作表", color = c.muted) }
        return
    }
    var selected by remember(parsed) { mutableStateOf(0) }
    val sheet = parsed.sheets.getOrElse(selected) { parsed.sheets.first() }
    Column(Modifier.fillMaxSize()) {
        if (sheet.truncatedRows || sheet.truncatedCols) {
            NoticeBanner(
                "仅显示每个工作表最多 ${OfficeParsers.MAX_XLSX_ROWS} 行 × ${OfficeParsers.MAX_XLSX_COLS} 列" +
                    (sheet.totalRowsHint?.let { "（原表约 $it 行）" } ?: "") + "；超出部分已截断。不执行公式或外部数据连接。",
                Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
            )
        }
        SheetGrid(sheet, Modifier.weight(1f))
        DividerLine()
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            for ((index, item) in parsed.sheets.withIndex()) {
                val active = index == selected
                Box(
                    Modifier
                        .padding(horizontal = 4.dp)
                        .heightIn(min = 48.dp)
                        .background(if (active) c.blueSoft else c.surface, RoundedCornerShape(UiRadius.sm))
                        .border(UiRadius.hairline, if (active) c.blue else c.border, RoundedCornerShape(UiRadius.sm))
                        .clickable { selected = index }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        item.name.ifBlank { "Sheet${index + 1}" },
                        color = if (active) c.blue else c.text,
                        style = XType.base(13f, 1.4f),
                    )
                }
            }
        }
    }
}

@Composable
private fun SheetGrid(sheet: SheetData, modifier: Modifier) {
    val c = LocalXColors.current
    val cols = max(1, sheet.rows.maxOfOrNull { it.size } ?: 1)
    val rowHeight = 32.dp
    val cellWidth = 112.dp
    val rowNumWidth = 48.dp
    val tableWidth = rowNumWidth + cellWidth * cols
    val hScroll = rememberScrollState()
    if (sheet.rows.isEmpty()) {
        Box(modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            Text("空白工作表", color = c.muted, style = MaterialTheme.typography.bodySmall)
        }
        return
    }
    Box(modifier.fillMaxSize().horizontalScroll(hScroll)) {
        LazyColumn(Modifier.width(tableWidth).fillMaxHeight()) {
            item(key = "header") {
                Row(Modifier.height(rowHeight).background(c.bubble)) {
                    TableCell("", rowNumWidth, header = true)
                    for (col in 0 until cols) {
                        TableCell(columnLetter(col), cellWidth, header = true)
                    }
                }
            }
            itemsIndexed(sheet.rows) { rowIndex, row ->
                Row(Modifier.height(rowHeight).background(if (rowIndex % 2 == 0) c.surface else c.codeBg)) {
                    TableCell((rowIndex + 1).toString(), rowNumWidth, header = true)
                    for (col in 0 until cols) {
                        val value = row.getOrNull(col).orEmpty()
                        val isNumeric = value.toDoubleOrNull() != null
                        TableCell(value, cellWidth, numeric = isNumeric)
                    }
                }
            }
        }
    }
}

@Composable
private fun TableCell(
    text: String,
    width: androidx.compose.ui.unit.Dp,
    header: Boolean = false,
    numeric: Boolean = false,
) {
    val c = LocalXColors.current
    Box(
        Modifier
            .width(width)
            .height(32.dp)
            .border(0.5.dp, c.border)
            .background(if (header) c.bubble else androidx.compose.ui.graphics.Color.Transparent)
            .padding(horizontal = 6.dp),
        contentAlignment = if (numeric) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Text(
            text,
            color = if (header) c.muted else c.text,
            fontSize = 12.sp,
            fontWeight = if (header) FontWeight.Medium else FontWeight.Normal,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = if (numeric) TextAlign.End else TextAlign.Start,
        )
    }
}

private fun columnLetter(index: Int): String {
    var n = index
    val sb = StringBuilder()
    while (true) {
        sb.insert(0, ('A' + (n % 26)))
        n = n / 26 - 1
        if (n < 0) break
    }
    return sb.toString()
}

@Composable
private fun PptxContentView(parsed: ParsedPptx) {
    val c = LocalXColors.current
    if (parsed.slides.isEmpty()) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("演示文稿中没有幻灯片", color = c.muted) }
        return
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (parsed.slides.size >= OfficeParsers.MAX_PPTX_SLIDES) {
            item(key = "limit") {
                NoticeBanner("仅显示前 ${OfficeParsers.MAX_PPTX_SLIDES} 页幻灯片。")
            }
        }
        items(parsed.slides, key = { it.index }) { slide ->
            SlideCard(slide)
        }
    }
}

@Composable
private fun SlideCard(slide: SlideData) {
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("第 ${slide.index} 页", color = c.muted, fontSize = 11.sp, modifier = Modifier.weight(1f))
            if (slide.empty) Text("空页", color = c.muted, fontSize = 11.sp)
        }
        Spacer(Modifier.height(4.dp))
        if (slide.title.isNotBlank()) {
            Text(slide.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        }
        if (slide.paragraphs.isNotEmpty()) {
            Spacer(Modifier.height(4.dp))
            for ((i, paragraph) in slide.paragraphs.withIndex()) {
                if (i == 0 && paragraph == slide.title) continue
                Text(paragraph, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(vertical = 2.dp))
            }
        }
        if (slide.images.isNotEmpty()) {
            Spacer(Modifier.height(8.dp))
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (image in slide.images) {
                    OfficeImage(bytes = image, modifier = Modifier.fillMaxWidth(), height = 190.dp)
                }
            }
        }
        if (slide.empty) {
            Spacer(Modifier.height(4.dp))
            Text("（此页没有可显示的文字或图片）", color = c.muted, style = MaterialTheme.typography.bodySmall)
        }
    }
}
