package com.xgrass.chat.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Public
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xgrass.chat.data.Citation
import com.xgrass.chat.data.KbPage
import com.xgrass.chat.domain.CitationAnswerScope
import com.xgrass.chat.domain.CitationSheetRequest
import com.xgrass.chat.domain.snippetRange
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.XType
import kotlinx.coroutines.launch

private fun sourceIcon(citation: Citation) =
    if (citation.kind == "kb") Icons.Outlined.Description else Icons.Outlined.Public

private fun citationSite(citation: Citation): String {
    if (citation.kind == "kb") return (citation.filename ?: citation.title ?: "").trim()
    val siteName = (citation.siteName ?: "").trim()
    if (siteName.isNotEmpty()) return siteName
    val host = (citation.host ?: "").trim().removePrefix("www.")
    if (host.isNotEmpty()) return host
    val url = (citation.url ?: "").trim()
    return runCatching { java.net.URI(url).host?.removePrefix("www.").orEmpty() }.getOrDefault("")
}

private fun citationTitle(citation: Citation): String {
    if (citation.kind == "kb") {
        val leaf = citation.titlePath?.lastOrNull { it.isNotBlank() }?.trim().orEmpty()
        if (leaf.isNotEmpty()) return leaf
        val title = (citation.title ?: "").trim()
        if (title.isNotEmpty() && !title.startsWith("http", true)) return title
        return (citation.filename ?: "").trim()
    }
    val title = (citation.title ?: "").trim()
    if (title.isNotEmpty() && !title.startsWith("http://", true) && !title.startsWith("https://", true) && !title.startsWith("www.", true)) return title
    return citationSite(citation)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CitationSourcesRow(
    visibleNumbers: List<Int>,
    scope: CitationAnswerScope,
    answerId: String,
    onOpen: (CitationSheetRequest) -> Unit,
) {
    if (visibleNumbers.isEmpty() || scope.isEmpty) return
    val kinds = LinkedHashSet<String>()
    for (number in visibleNumbers) {
        val citation = scope.byNumber[number] ?: continue
        kinds.add(if (citation.kind == "kb") "kb" else "web")
    }
    val showWeb = "web" in kinds && scope.web.isNotEmpty()
    val showKb = "kb" in kinds && scope.kb.isNotEmpty()
    if (!showWeb && !showKb) return
    FlowRow(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(0.dp),
    ) {
        if (showWeb) {
            SourceEntryPill("web", scope.web, onOpen = { onOpen(CitationSheetRequest.All(answerId, "web", scope)) })
        }
        if (showKb) {
            SourceEntryPill("kb", scope.kb, onOpen = { onOpen(CitationSheetRequest.All(answerId, "kb", scope)) })
        }
    }
}

@Composable
private fun SourceEntryPill(kind: String, list: List<Citation>, onOpen: () -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val count = list.size
    val label = if (kind == "kb") {
        if (en) if (count == 1) "1 knowledge base page" else "$count knowledge base pages"
        else "$count 个知识库页面"
    } else {
        if (en) if (count == 1) "1 web page" else "$count web pages"
        else "$count 个网页"
    }
    val icons = list.take(3)
    Box(
        Modifier
            .heightIn(min = 48.dp)
            .clickable(role = Role.Button, onClick = onOpen)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Row(
            Modifier
                .heightIn(min = 32.dp)
                .background(c.surface, RoundedCornerShape(UiRadius.pill))
                .border(UiRadius.hairline, c.borderStrong, RoundedCornerShape(UiRadius.pill))
                .padding(start = 8.dp, end = 12.dp, top = 5.dp, bottom = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(Modifier.width(if (icons.isEmpty()) 0.dp else (20 + (icons.size - 1) * 13).dp).heightIn(min = 20.dp)) {
                icons.forEachIndexed { index, citation ->
                    Box(
                        Modifier
                            .offset(x = (index * 13).dp)
                            .size(20.dp)
                            .clip(CircleShape)
                            .background(c.bgSoft)
                            .border(UiRadius.hairline, c.border, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(sourceIcon(citation), null, tint = c.secondary, modifier = Modifier.size(12.dp))
                    }
                }
            }
            Text(label, color = c.secondary, style = XType.base(12f * chatFontScale(), 1.35f, FontWeight.Medium), maxLines = 1)
        }
    }
}

@Composable
private fun SheetHeader(title: String, onClose: () -> Unit, onBack: (() -> Unit)? = null) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    Box(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp, vertical = 4.dp)
            .heightIn(min = 48.dp),
        contentAlignment = Alignment.Center,
    ) {
        if (onBack != null) {
            XInlineIconButton(
                icon = Icons.Outlined.ArrowBack,
                contentDescription = if (en) "Back" else "返回",
                onClick = onBack,
                modifier = Modifier.align(Alignment.CenterStart),
                tint = c.secondary,
            )
        }
        Text(
            title,
            color = c.text,
            style = XType.base(15f * chatFontScale(), 1.35f, FontWeight.SemiBold),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier
                .padding(horizontal = 52.dp)
                .semantics { heading() },
        )
        XInlineIconButton(
            icon = Icons.Outlined.Close,
            contentDescription = if (en) "Close" else "关闭",
            onClick = onClose,
            modifier = Modifier.align(Alignment.CenterEnd),
            tint = c.secondary,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CitationBottomSheet(
    request: CitationSheetRequest,
    onDismiss: () -> Unit,
    loadKbPage: suspend (docId: String, pageNo: Int) -> KbPage,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    var reader by remember(request.answerId, request.javaClass, (request as? CitationSheetRequest.All)?.kind, (request as? CitationSheetRequest.Single)?.number) {
        mutableStateOf<Citation?>(null)
    }
    val listState = rememberLazyListState()
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = c.bg,
        contentColor = c.text,
        dragHandle = { BottomSheetDefaults.DragHandle(color = c.borderStrong) },
    ) {
        val currentReader = reader
        if (currentReader != null) {
            KbReaderContent(
                citation = currentReader,
                loadKbPage = loadKbPage,
                onBack = { reader = null },
                onClose = onDismiss,
            )
        } else when (request) {
            is CitationSheetRequest.Single -> {
                val citation = request.scope.byNumber[request.number]
                if (citation == null) {
                    LaunchedEffect(request) { onDismiss() }
                } else {
                    SingleCitationSheetContent(
                        citation = citation,
                        onClose = onDismiss,
                        onOpenKb = { reader = it },
                    )
                }
            }
            is CitationSheetRequest.All -> {
                AllCitationsSheetContent(
                    request = request,
                    listState = listState,
                    onClose = onDismiss,
                    onOpenKb = { reader = it },
                )
            }
        }
    }
}

@Composable
private fun SingleCitationSheetContent(
    citation: Citation,
    onClose: () -> Unit,
    onOpenKb: (Citation) -> Unit,
) {
    val en = LocalAppLocale.current == "en"
    val maxHeight = (LocalConfiguration.current.screenHeightDp * 0.72f).dp
    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(max = maxHeight)
            .navigationBarsPadding(),
    ) {
        SheetHeader(
            title = if (en) "Source ${citation.index}" else "来源 ${citation.index}",
            onClose = onClose,
        )
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 16.dp, end = 16.dp, bottom = 20.dp),
        ) {
            CitationSourceCard(
                citation = citation,
                number = citation.index,
                snippetLines = 6,
                onOpenKb = onOpenKb,
            )
        }
    }
}

@Composable
private fun AllCitationsSheetContent(
    request: CitationSheetRequest.All,
    listState: LazyListState,
    onClose: () -> Unit,
    onOpenKb: (Citation) -> Unit,
) {
    val en = LocalAppLocale.current == "en"
    val isKb = request.kind == "kb"
    val items = (if (isKb) request.scope.kb else request.scope.web).sortedBy { it.index }
    val title = if (isKb) {
        if (en) "Knowledge base search results" else "知识库搜索结果"
    } else {
        if (en) "Search results" else "搜索结果"
    }
    Column(
        Modifier
            .fillMaxWidth()
            .fillMaxHeight(0.92f)
            .statusBarsPadding()
            .navigationBarsPadding(),
    ) {
        SheetHeader(title = title, onClose = onClose)
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxWidth().weight(1f),
            contentPadding = androidx.compose.foundation.layout.PaddingValues(start = 12.dp, end = 12.dp, bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            items(items, key = { "${it.kind}:${it.index}" }) { citation ->
                CitationSourceCard(
                    citation = citation,
                    number = citation.index,
                    snippetLines = 2,
                    onOpenKb = onOpenKb,
                )
            }
        }
    }
}

@Composable
private fun CitationSourceCard(
    citation: Citation,
    number: Int,
    snippetLines: Int,
    onOpenKb: (Citation) -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val clipboard = LocalClipboardManager.current
    val uriHandler = LocalUriHandler.current
    val isKb = citation.kind == "kb"
    val site = citationSite(citation)
    val title = citationTitle(citation)
    val rawTitle = (citation.title ?: "").trim()
    val showTitle = title.isNotEmpty() && title != site &&
        (isKb && (citation.titlePath?.isNotEmpty() == true || rawTitle.isNotEmpty()) || !isKb && rawTitle.isNotEmpty())
    val snippet = (citation.snippet ?: "").trim()
    val published = (citation.published ?: "").trim()
    val section = (citation.titlePath ?: emptyList()).joinToString(" / ").trim()
    val pageNo = citation.pageNo
    val shape = RoundedCornerShape(UiRadius.md)
    val open = {
        if (isKb) {
            onOpenKb(citation)
        } else {
            val url = (citation.url ?: "").trim()
            if (url.startsWith("http://", true) || url.startsWith("https://", true)) {
                runCatching { uriHandler.openUri(url) }
            }
        }
    }
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, shape)
            .border(UiRadius.hairline, c.border, shape),
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .clickable(role = Role.Button, onClick = open)
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Box(
                    Modifier.size(18.dp).clip(CircleShape).background(c.bgSoft),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(sourceIcon(citation), null, tint = c.tertiary, modifier = Modifier.size(12.dp))
                }
                Text(
                    site.ifEmpty { if (en) "Source" else "来源" },
                    color = c.secondary,
                    style = XType.base(12f * chatFontScale(), 1.35f, FontWeight.Medium),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (!isKb && published.isNotEmpty()) {
                    Text(
                        "· $published",
                        color = c.tertiary,
                        style = XType.base(11f * chatFontScale(), 1.35f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.widthIn(max = 110.dp),
                    )
                }
                Text(
                    number.toString(),
                    color = c.tertiary,
                    style = XType.base(11f * chatFontScale(), 1.35f, FontWeight.Medium),
                    modifier = Modifier
                        .background(c.bgSoft, RoundedCornerShape(4.dp))
                        .padding(horizontal = 5.dp, vertical = 1.dp),
                )
            }
            if (isKb) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (pageNo != null) {
                        Text(
                            if (en) "p. $pageNo" else "第 $pageNo 页",
                            color = c.secondary,
                            style = XType.base(11f * chatFontScale(), 1.35f, FontWeight.Medium),
                            modifier = Modifier.background(c.bgSoft, RoundedCornerShape(UiRadius.pill)).padding(horizontal = 6.dp, vertical = 1.dp),
                        )
                    }
                    if (section.isNotEmpty()) {
                        Text(
                            section,
                            color = c.tertiary,
                            style = XType.base(11f * chatFontScale(), 1.35f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            if (showTitle) {
                Text(
                    title,
                    color = c.text,
                    style = XType.base(14f * chatFontScale(), 1.35f, FontWeight.SemiBold),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (snippet.isNotEmpty()) {
                Text(
                    snippet,
                    color = c.secondary,
                    style = XType.base(12f * chatFontScale(), 1.45f),
                    maxLines = snippetLines,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Row(
            Modifier.fillMaxWidth().padding(start = 12.dp, end = 8.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val copyValue = if (isKb) snippet else (citation.url ?: "").trim()
            if (copyValue.isNotEmpty()) {
                Row(
                    Modifier
                        .heightIn(min = 48.dp)
                        .clickable(role = Role.Button) {
                            clipboard.setText(AnnotatedString(copyValue))
                        }
                        .padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    Icon(Icons.Outlined.ContentCopy, null, tint = c.tertiary, modifier = Modifier.size(13.dp))
                    Text(
                        if (isKb) (if (en) "Copy excerpt" else "复制摘录") else (if (en) "Copy link" else "复制链接"),
                        color = c.tertiary,
                        style = XType.base(11f * chatFontScale(), 1.35f),
                    )
                }
            }
        }
    }
}

@Composable
private fun KbReaderContent(
    citation: Citation,
    loadKbPage: suspend (docId: String, pageNo: Int) -> KbPage,
    onBack: () -> Unit,
    onClose: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    BackHandler(enabled = true) { onBack() }
    val docId = citation.docId.orEmpty()
    val pageNo = citation.pageNo ?: 0
    var attempt by remember(docId, pageNo) { mutableStateOf(0) }
    var page by remember(docId, pageNo, attempt) { mutableStateOf<KbPage?>(null) }
    var error by remember(docId, pageNo, attempt) { mutableStateOf<String?>(null) }
    var loading by remember(docId, pageNo, attempt) { mutableStateOf(true) }
    val scroll = rememberScrollState()
    val scope = rememberCoroutineScope()
    LaunchedEffect(docId, pageNo, attempt) {
        loading = true
        error = null
        page = null
        runCatching { loadKbPage(docId, pageNo) }
            .onSuccess { loading = false; page = it }
            .onFailure { loading = false; error = it.message ?: (if (en) "Could not load this page" else "无法加载此页面") }
    }
    val range = remember(page, citation.snippet) {
        page?.let { snippetRange(it.text, citation.snippet) }
    }
    val annotated = remember(page, range) {
        val text = page?.text.orEmpty()
        buildAnnotatedString {
            if (range != null && range.last < text.length) {
                append(text.substring(0, range.first))
                pushStyle(SpanStyle(background = c.amber.copy(alpha = 0.25f)))
                append(text.substring(range.first, range.last + 1))
                pop()
                append(text.substring(range.last + 1))
            } else append(text)
        }
    }
    LaunchedEffect(page, range, scroll.maxValue) {
        val loaded = page
        if (loaded != null && range != null && loaded.text.isNotEmpty() && scroll.maxValue > 0) {
            val target = ((range.first.toFloat() / loaded.text.length) * scroll.maxValue).toInt()
            scroll.scrollTo(target.coerceIn(0, scroll.maxValue))
        }
    }
    val title = page?.filename?.takeIf { it.isNotBlank() } ?: citation.filename ?: docId
    Column(
        Modifier
            .fillMaxWidth()
            .fillMaxHeight(0.92f)
            .statusBarsPadding()
            .navigationBarsPadding(),
    ) {
        SheetHeader(
            title = title,
            onClose = onClose,
            onBack = onBack,
        )
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            val pageLabel = page?.page?.takeIf { it > 0 } ?: pageNo
            Text(
                if (en) "p. $pageLabel" else "第 $pageLabel 页",
                color = c.secondary,
                style = XType.base(12f * chatFontScale(), 1.35f, FontWeight.Medium),
                modifier = Modifier.background(c.bgSoft, RoundedCornerShape(UiRadius.pill)).padding(horizontal = 7.dp, vertical = 2.dp),
            )
            page?.pageCount?.let { total ->
                Text("/ $total", color = c.tertiary, style = XType.base(11f * chatFontScale(), 1.35f))
            }
            val path = (page?.titlePath?.takeIf { it.isNotEmpty() } ?: citation.titlePath.orEmpty()).joinToString(" / ")
            if (path.isNotEmpty()) {
                Text(
                    path,
                    color = c.tertiary,
                    style = XType.base(11f * chatFontScale(), 1.35f),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
        }
        Box(Modifier.fillMaxWidth().weight(1f).padding(horizontal = 16.dp, vertical = 8.dp)) {
            when {
                loading -> Text(if (en) "Loading page…" else "正在加载页面…", color = c.secondary)
                error != null -> Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(error.orEmpty(), color = c.red)
                    XButton(
                        text = if (en) "Retry" else "重试",
                        onClick = { scope.launch { attempt += 1 } },
                        primary = false,
                    )
                }
                page != null -> SelectionContainer {
                    Text(
                        annotated,
                        color = c.text,
                        style = XType.base(14f * chatFontScale(), 1.65f),
                        modifier = Modifier.fillMaxWidth().verticalScroll(scroll),
                    )
                }
            }
        }
    }
}
