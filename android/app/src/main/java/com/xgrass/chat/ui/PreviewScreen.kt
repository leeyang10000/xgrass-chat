package com.xgrass.chat.ui

import android.annotation.SuppressLint
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.graphics.Color as AndroidColor
import android.graphics.Matrix
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import android.graphics.pdf.PdfRenderer
import android.net.Uri
import android.os.Build
import android.os.Message
import android.os.ParcelFileDescriptor
import android.util.Base64
import android.webkit.GeolocationPermissions
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.ImageView
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.MusicNote
import androidx.compose.material3.IconButton
import androidx.compose.material3.TextButton
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.geometry.Size
import com.xgrass.chat.ui.components.ChatCodeBlockState
import com.xgrass.chat.ui.components.ChatMarkdownText
import com.xgrass.chat.ui.components.LocalChatCodeBlockState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ChevronLeft
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.FileProvider
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.ui.PlayerView
import com.caverock.androidsvg.SVG
import com.google.gson.JsonObject
import com.tom_roush.pdfbox.android.PDFBoxResourceLoader
import com.tom_roush.pdfbox.pdmodel.PDDocument
import com.tom_roush.pdfbox.pdmodel.interactive.documentnavigation.destination.PDPageDestination
import com.tom_roush.pdfbox.pdmodel.interactive.documentnavigation.outline.PDOutlineItem
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.PreparedPreview
import com.xgrass.chat.data.PreviewRepository
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.domain.PreviewKindClassifier
import com.xgrass.chat.domain.PreviewSandbox
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.formatSize
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.ByteArrayInputStream
import java.io.File
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

data class PreviewRequest(
    val source: PreviewSource,
    val fallbackMarkdown: String? = null,
) {
    val lightbox: Boolean get() = source !is PreviewSource.InlineText &&
        PreviewKindClassifier.hasImageExtension(source.displayName) && !PreviewKindClassifier.isSvg(source.displayName)
}

@Composable
fun PreviewScreen(
    container: AppContainer,
    request: PreviewRequest,
    session: SessionInfo?,
    onBack: () -> Unit,
) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var attempt by remember(request) { mutableStateOf(0) }
    var loading by remember(request) { mutableStateOf(true) }
    var error by remember(request) { mutableStateOf<String?>(null) }
    var prepared by remember(request) { mutableStateOf<PreparedPreview?>(null) }
    var fallbackNotice by remember(request) { mutableStateOf<String?>(null) }
    val en = LocalAppLocale.current == "en"
    var chromeVisible by remember(request) { mutableStateOf(!request.lightbox) }
    var showSource by remember(request) { mutableStateOf(false) }
    var videoFullscreen by remember(request) { mutableStateOf(false) }
    var menuOpen by remember(request) { mutableStateOf(false) }
    var preparedForSave by remember(request, session?.generation) { mutableStateOf<PreparedPreview?>(null) }
    val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current

    LaunchedEffect(request.source, session?.generation, attempt) {
        loading = true; error = null; prepared = null; fallbackNotice = null
        try {
            val result = container.previewRepository.prepare(request.source)
            prepared = result
        } catch (e: HarnessError) {
            if (request.fallbackMarkdown != null && e.status == 404) {
                try {
                    prepared = container.previewRepository.prepare(
                        PreviewSource.InlineText(
                            request.source.displayName.substringBeforeLast('.').ifBlank { "计划" } + ".md",
                            request.fallbackMarkdown,
                            "text/markdown",
                        ),
                    )
                    fallbackNotice = "计划文件已不可用，已回退到内嵌 Markdown 正文。"
                } catch (fallbackError: Throwable) {
                    error = describePreviewError(fallbackError)
                }
            } else {
                error = describePreviewError(e)
            }
        } catch (e: Throwable) {
            error = describePreviewError(e)
        } finally {
            loading = false
        }
    }

    val saveLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        val item = preparedForSave
        preparedForSave = null
        if (uri != null && item != null) {
            scope.launch {
                val ok = runCatching {
                    withContext(Dispatchers.IO) { copyPreparedToUri(context, item, uri) }
                }.isSuccess
                android.widget.Toast.makeText(context, if (ok) "已另存为" else "保存失败", android.widget.Toast.LENGTH_SHORT).show()
            }
        }
    }

    fun saveAs() {
        val item = prepared ?: return
        val original = (request.source as? PreviewSource.InlineText)?.text ?: request.fallbackMarkdown
        preparedForSave = if (item.file == null && item.truncatedText && original != null) item.copy(inlineText = original) else item
        runCatching { saveLauncher.launch(item.displayName.ifBlank { "file" }) }.onFailure {
            preparedForSave = null
            android.widget.Toast.makeText(context, "无法打开系统保存界面", android.widget.Toast.LENGTH_SHORT).show()
        }
    }

    fun openWithOtherApp(share: Boolean = false) {
        val item = prepared ?: return
        scope.launch {
            try {
                val intent = withContext(Dispatchers.IO) { previewFileIntent(context, item, share) }
                context.startActivity(Intent.createChooser(intent, null))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                android.widget.Toast.makeText(context, e.message ?: "无法打开文件", android.widget.Toast.LENGTH_SHORT).show()
            }
        }
    }

    val title = prepared?.displayName ?: request.source.displayName
    val isImage = prepared?.kind == "image"
    val exportable = prepared?.let { it.kind != "archive" && (it.file != null || it.contentUri != null) } == true
    BackHandler { if (videoFullscreen) videoFullscreen = false else onBack() }

    val header: @Composable () -> Unit = {
        Column(Modifier.fillMaxWidth().background(c.bg.copy(alpha = if (isImage) 0.94f else 1f))) {
            TopBar(
                title = title.ifBlank { if (en) "File preview" else "文件预览" },
                subtitle = prepared?.let { item ->
                    buildList {
                        add(item.kind.uppercase())
                        if (item.size > 0) add(formatSize(item.size))
                        if (item.truncatedText) add(if (en) "Source limited to 40k" else "源码限 4 万字符")
                    }.joinToString(" · ")
                },
                onBack = onBack,
                actions = {
                    if (prepared?.kind == "text") {
                        TextButton(onClick = { showSource = !showSource }) {
                            Text(if (showSource) (if (en) "Preview" else "预览") else (if (en) "Source" else "源码"))
                        }
                    }
                    if (exportable) {
                        IconButton(onClick = { openWithOtherApp(share = true) }) {
                            Icon(Icons.Outlined.Share, if (en) "Share" else "分享", tint = c.text)
                        }
                    }
                    if (prepared != null && (exportable || prepared?.inlineText != null || request.source is PreviewSource.NodeFile)) {
                        Box {
                            com.xgrass.chat.ui.components.XInlineIconButton(
                                icon = Icons.Outlined.MoreVert,
                                contentDescription = "更多操作",
                                onClick = { menuOpen = true },
                                visualSize = 40.dp,
                                iconSize = 20.dp,
                                tint = c.secondary,
                            )
                            DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                                if (request.source is PreviewSource.NodeFile) {
                                    DropdownMenuItem(
                                        text = { Text("复制节点路径") },
                                        onClick = {
                                            menuOpen = false
                                            clipboard.setText(AnnotatedString((request.source as PreviewSource.NodeFile).path))
                                            android.widget.Toast.makeText(context, "已复制节点路径（仅文字，不在手机执行）", android.widget.Toast.LENGTH_SHORT).show()
                                        },
                                    )
                                }
                                prepared?.inlineText?.takeIf { it.isNotEmpty() }?.let { text ->
                                    DropdownMenuItem(
                                        text = { Text(if (en) "Copy visible source" else "复制预览源码") },
                                        onClick = {
                                            menuOpen = false
                                            clipboard.setText(AnnotatedString(text.take(PreviewRepository.MAX_TEXT_CHARS)))
                                        },
                                    )
                                }
                                if (exportable || prepared?.inlineText != null) {
                                    DropdownMenuItem(
                                        text = { Text(if (en) "Save as" else "另存为") },
                                        onClick = { menuOpen = false; saveAs() },
                                    )
                                }
                                if (exportable) {
                                    DropdownMenuItem(
                                        text = { Text(if (en) "Open with" else "用其他应用打开") },
                                        onClick = { menuOpen = false; openWithOtherApp() },
                                    )
                                }
                            }
                        }
                    }
                },
            )
            DividerLine()
        }
    }
    if (request.lightbox && loading) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.7f)).clickable(onClick = onBack),
            contentAlignment = Alignment.Center) {
            androidx.compose.material3.CircularProgressIndicator(color = Color.White)
        }
        return
    }
    if (isImage && prepared != null) {
        Box(Modifier.fillMaxSize()) {
            ImagePreview(prepared!!, chromeVisible, { chromeVisible = !chromeVisible }, onBack)
            if (chromeVisible) header() else {
                IconButton(
                    onClick = onBack,
                    modifier = Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(12.dp)
                        .background(c.surface, RoundedCornerShape(24.dp)),
                ) {
                    Icon(Icons.Outlined.Close, if (en) "Close" else "关闭", tint = c.text)
                }
            }
        }
        return
    }
    Column(Modifier.fillMaxSize().background(c.bg)) {
        if (!videoFullscreen) header()
        Box(Modifier.weight(1f).fillMaxWidth().navigationBarsPadding()) {
            when {
                loading -> Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                    Text("正在加载文件…", color = c.muted, style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(6.dp))
                    Text("返回可取消下载与渲染", color = c.muted, fontSize = 11.sp)
                }
                error != null -> Column(
                    Modifier.fillMaxSize().padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    ErrorBanner(error)
                    Spacer(Modifier.height(12.dp))
                    Row {
                        XButton("重试", onClick = { attempt += 1 }, primary = false)
                        Spacer(Modifier.width(8.dp))
                        XButton("返回", onClick = onBack, primary = false)
                    }
                }
                prepared != null -> {
                    val item = prepared!!
                    Column(Modifier.fillMaxSize()) {
                        if (fallbackNotice != null) {
                            NoticeBanner(fallbackNotice, Modifier.padding(horizontal = 12.dp, vertical = 4.dp))
                        }
                        Box(Modifier.weight(1f).fillMaxWidth()) {
                            when (item.kind) {
                                "audio", "video" -> MediaPreview(container, request, item, videoFullscreen) { videoFullscreen = it }
                                "pdf" -> PdfPreview(prepared = item)
                                "docx", "xlsx", "pptx" -> OfficePreview(prepared = item)
                                "text" -> TextPreview(item, showSource)
                                "archive" -> ArchivePreview(prepared = item)
                                else -> UnsupportedPreview(
                                    prepared = item,
                                    onSave = { saveAs() },
                                    onOpenOther = { openWithOtherApp() },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun describePreviewError(e: Throwable): String = when (e) {
    is HarnessError -> when {
        e.status == 404 -> "文件已删除或不存在（404）"
        e.status == 401 -> "节点凭据被拒绝（401），请重新鉴权"
        e.status == 403 -> "权限不足（403）"
        e.code == "unsupported_archive" -> "此压缩格式暂不支持列出内容"
        e.code == "encrypted_archive" -> "压缩包已加密，无法列出目录"
        e.code == "invalid_archive" -> "压缩包已损坏或格式无效"
        e.code == "too_large" -> e.message ?: "文件超过预览大小限制"
        e.certificate -> "节点 TLS 证书不受信任"
        e.network -> "无法下载文件：${e.message ?: "网络错误"}"
        else -> e.message ?: "加载文件失败"
    }
    else -> e.message ?: "加载文件失败"
}

private fun copyPreparedToUri(context: Context, prepared: PreparedPreview, uri: Uri) {
    val resolver = context.contentResolver
    resolver.openOutputStream(uri)?.use { out ->
        when {
            prepared.file != null -> prepared.file.inputStream().use { it.copyTo(out) }
            prepared.contentUri != null -> resolver.openInputStream(Uri.parse(prepared.contentUri))?.use { it.copyTo(out) }
                ?: throw IllegalStateException("无法读取附件")
            prepared.inlineText != null -> out.write(prepared.inlineText.toByteArray())
            else -> throw IllegalStateException("没有可保存的内容")
        }
    } ?: throw IllegalStateException("无法写入目标文件")
}

private fun previewFileIntent(context: Context, prepared: PreparedPreview, share: Boolean): Intent {
    val root = File(context.cacheDir, "preview").canonicalFile
    val target = prepared.file?.canonicalFile?.takeIf { it.startsWith(root) } ?: run {
        val safeName = prepared.displayName.substringAfterLast('/').substringAfterLast('\\')
            .replace(Regex("[\\\\/:*?\"<>|\\x00-\\x1f]"), "_").trim('.', ' ').take(120).ifBlank { "file" }
        val dir = File(root, "share/${java.util.UUID.randomUUID()}").apply { mkdirs() }
        val file = File(dir, safeName)
        try {
            val input = prepared.file?.inputStream() ?: prepared.contentUri?.let { context.contentResolver.openInputStream(Uri.parse(it)) }
                ?: error("无法读取附件")
            input.use { source -> file.outputStream().use { source.copyTo(it) } }
            file
        } catch (e: Exception) {
            dir.deleteRecursively()
            throw e
        }
    }
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", target)
    val mime = prepared.mime.substringBefore(';').ifBlank { context.contentResolver.getType(uri) ?: "application/octet-stream" }
    return Intent(if (share) Intent.ACTION_SEND else Intent.ACTION_VIEW).apply {
        if (share) {
            type = mime
            putExtra(Intent.EXTRA_STREAM, uri)
            clipData = android.content.ClipData.newRawUri(prepared.displayName, uri)
        } else setDataAndType(uri, mime)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
}

// ------------------------------------------------------------------- image

private sealed interface DecodedImage {
    data class Static(val bitmap: Bitmap) : DecodedImage
    data class Animated(val drawable: Drawable) : DecodedImage
}

@Composable
private fun ImagePreview(prepared: PreparedPreview, toolsVisible: Boolean, onToggleChrome: () -> Unit, onClose: () -> Unit) {
    val context = LocalContext.current
    val en = LocalAppLocale.current == "en"
    var decoded by remember(prepared) { mutableStateOf<DecodedImage?>(null) }
    var decodeError by remember(prepared) { mutableStateOf<String?>(null) }
    LaunchedEffect(prepared) {
        runCatching { withContext(Dispatchers.IO) { decodeImage(context, prepared) } }
            .onSuccess { decoded = it }
            .onFailure { decodeError = it.message ?: "无法解码此图片" }
    }
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.72f)).clipToBounds(), contentAlignment = Alignment.Center) {
        val image = decoded
        if (decodeError != null) {
            Column(Modifier.padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                ErrorBanner(decodeError)
                Spacer(Modifier.height(8.dp))
                Text(if (en) "Unsupported encoding or damaged file." else "设备可能不支持该编码或文件已损坏。", color = Color.White)
            }
        } else if (image == null) {
            Text(if (en) "Decoding image…" else "正在解码图片…", color = Color.White)
        } else {
            val size = when (image) {
                is DecodedImage.Static -> Size(image.bitmap.width.toFloat(), image.bitmap.height.toFloat())
                is DecodedImage.Animated -> Size(image.drawable.intrinsicWidth.toFloat(), image.drawable.intrinsicHeight.toFloat())
            }
            PreviewImageStage(size, toolsVisible, onToggleChrome, onClose) { modifier ->
                when (image) {
                    is DecodedImage.Static -> Image(
                        bitmap = image.bitmap.asImageBitmap(),
                        contentDescription = prepared.displayName,
                        contentScale = androidx.compose.ui.layout.ContentScale.Fit,
                        modifier = modifier,
                    )
                    is DecodedImage.Animated -> {
                        AndroidView(modifier = modifier, factory = { ctx ->
                            ImageView(ctx).apply {
                                contentDescription = prepared.displayName
                                scaleType = ImageView.ScaleType.FIT_CENTER
                                setImageDrawable(image.drawable)
                            }
                        })
                        DisposableEffect(image) {
                            val animated = image.drawable as android.graphics.drawable.Animatable
                            if (Build.VERSION.SDK_INT >= 28 && animated is android.graphics.drawable.AnimatedImageDrawable) {
                                animated.repeatCount = android.graphics.drawable.AnimatedImageDrawable.REPEAT_INFINITE
                            }
                            animated.start()
                            onDispose { animated.stop() }
                        }
                    }
                }
            }
        }
    }
}

private fun decodeImage(context: Context, prepared: PreparedPreview): DecodedImage {
    val lowRam = (context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager)?.isLowRamDevice == true
    val maxDim = if (lowRam) 1200 else 2048
    val isSvg = PreviewKindClassifier.isSvg(prepared.displayName) || prepared.mime.substringBefore(';').equals("image/svg+xml", ignoreCase = true)
    if (isSvg) {
        val stream = prepared.file?.inputStream() ?: prepared.contentUri?.let { context.contentResolver.openInputStream(Uri.parse(it)) }
            ?: throw IllegalStateException("无法读取 SVG 文件")
        stream.use { input ->
            val svg = SVG.getFromInputStream(input)
            val picture = svg.renderToPicture()
            val w = picture.width.coerceAtLeast(1)
            val h = picture.height.coerceAtLeast(1)
            val factor = min(1f, maxDim.toFloat() / max(w, h))
            val outW = max(1, (w * factor).toInt())
            val outH = max(1, (h * factor).toInt())
            val bitmap = Bitmap.createBitmap(outW, outH, Bitmap.Config.ARGB_8888)
            val canvas = Canvas(bitmap)
            canvas.drawColor(AndroidColor.WHITE)
            canvas.save()
            canvas.scale(outW.toFloat() / w, outH.toFloat() / h)
            canvas.drawPicture(picture)
            canvas.restore()
            return DecodedImage.Static(bitmap)
        }
    }
    if (Build.VERSION.SDK_INT >= 28) {
        val source = when {
            prepared.contentUri != null -> ImageDecoder.createSource(context.contentResolver, Uri.parse(prepared.contentUri))
            prepared.file != null -> ImageDecoder.createSource(prepared.file)
            else -> throw IllegalStateException("没有图片数据")
        }
        var wasAnimated = false
        val drawable = ImageDecoder.decodeDrawable(source) { decoder, info, _ ->
            val w = info.size.width
            val h = info.size.height
            val longest = max(w, h)
            if (longest > maxDim) {
                val factor = maxDim.toFloat() / longest
                decoder.setTargetSize(max(1, (w * factor).toInt()), max(1, (h * factor).toInt()))
            }
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        if (drawable is android.graphics.drawable.AnimatedImageDrawable) {
            wasAnimated = true
            return DecodedImage.Animated(drawable)
        }
        if (drawable is BitmapDrawable) return DecodedImage.Static(drawable.bitmap)
        if (wasAnimated) throw IllegalStateException("动画图片无法在此设备播放")
    }
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    when {
        prepared.contentUri != null -> context.contentResolver.openInputStream(Uri.parse(prepared.contentUri))?.use {
            BitmapFactory.decodeStream(it, null, options)
        }
        prepared.file != null -> BitmapFactory.decodeFile(prepared.file.absolutePath, options)
        else -> throw IllegalStateException("没有图片数据")
    }
    if (options.outWidth <= 0 || options.outHeight <= 0) {
        throw IllegalStateException("不支持的图片编码或文件已损坏")
    }
    var sample = 1
    while (max(options.outWidth, options.outHeight) / sample > maxDim * 2) sample *= 2
    val decodeOptions = BitmapFactory.Options().apply { inSampleSize = sample }
    val bitmap = when {
        prepared.contentUri != null -> context.contentResolver.openInputStream(Uri.parse(prepared.contentUri))?.use {
            BitmapFactory.decodeStream(it, null, decodeOptions)
        }
        else -> BitmapFactory.decodeFile(prepared.file?.absolutePath, decodeOptions)
    } ?: throw IllegalStateException("不支持的图片编码或文件已损坏")
    val oriented = bitmap
    return DecodedImage.Static(oriented)
}

// ------------------------------------------------------------------- media

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable
private fun MediaPreview(
    container: AppContainer,
    request: PreviewRequest,
    prepared: PreparedPreview,
    fullscreen: Boolean,
    setFullscreen: (Boolean) -> Unit,
) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val isVideo = prepared.kind == "video"
    val stream = remember(prepared) { container.previewRepository.mediaStream(request.source) }
    var errorText by remember(prepared) { mutableStateOf<String?>(null) }
    var position by remember(prepared) { mutableStateOf(0L) }
    var duration by remember(prepared) { mutableStateOf(0L) }
    var playing by remember(prepared) { mutableStateOf(false) }
    var ended by remember(prepared) { mutableStateOf(false) }
    val en = LocalAppLocale.current == "en"

    if (stream == null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            ErrorBanner("无法获取媒体地址或节点连接已断开")
        }
        return
    }

    val player = remember(prepared) {
        ExoPlayer.Builder(context).build().apply {
            repeatMode = Player.REPEAT_MODE_OFF
        }
    }
    DisposableEffect(player) {
        onDispose { runCatching { player.release() } }
    }
    LaunchedEffect(player, stream) {
        runCatching {
            val factory = ProgressiveMediaSource.Factory(stream.dataSourceFactory)
            val mediaSource = factory.createMediaSource(MediaItem.fromUri(stream.url))
            player.setMediaSource(mediaSource)
            player.prepare()
            player.playWhenReady = false
        }.onFailure { errorText = it.message ?: "无法准备播放器" }
    }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onPlayerError(error: PlaybackException) {
                errorText = describePlaybackError(error)
            }
            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_ENDED) ended = true
                if (state == Player.STATE_READY) {
                    errorText = null
                    duration = player.duration.coerceAtLeast(0)
                }
            }
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                playing = isPlaying
            }
        }
        player.addListener(listener)
        onDispose { player.removeListener(listener) }
    }
    LaunchedEffect(player) {
        while (isActive) {
            position = player.currentPosition.coerceAtLeast(0)
            val d = player.duration
            if (d > 0) duration = d
            delay(250)
        }
    }

    val videoView: @Composable (Modifier) -> Unit = { modifier ->
        AndroidView(
            modifier = modifier,
            factory = { ctx ->
                PlayerView(ctx).apply {
                    useController = false
                    setShutterBackgroundColor(AndroidColor.BLACK)
                    setBackgroundColor(AndroidColor.BLACK)
                    this.player = player
                }
            },
            update = { it.player = player },
        )
    }
    val controls: @Composable () -> Unit = {
        Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(formatTime(position), color = c.muted, fontSize = 11.sp, modifier = Modifier.width(44.dp))
                Slider(
                    value = if (duration > 0) position.coerceIn(0, duration).toFloat() else 0f,
                    onValueChange = { value ->
                        player.seekTo(value.toLong())
                        position = value.toLong()
                        ended = false
                    },
                    valueRange = 0f..max(1L, duration).toFloat(),
                    enabled = duration > 0,
                    modifier = Modifier.weight(1f),
                )
                Text(formatTime(duration), color = c.muted, fontSize = 11.sp, modifier = Modifier.width(44.dp), textAlign = TextAlign.End)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
                XButton(
                    text = if (playing) "暂停" else if (ended) "重播" else "播放",
                    onClick = {
                        if (ended) {
                            player.seekTo(0); ended = false
                        }
                        if (player.isPlaying) player.pause() else player.play()
                    },
                    primary = false,
                )
                if (isVideo) {
                    Spacer(Modifier.width(8.dp))
                    val label = if (fullscreen) (if (en) "Exit full screen" else "退出全屏") else (if (en) "Full screen" else "全屏")
                    XButton(label, onClick = { setFullscreen(!fullscreen) }, primary = false)
                }
            }
            if (errorText != null) {
                Spacer(Modifier.height(6.dp))
                ErrorBanner(errorText)
            }
        }
    }

    if (fullscreen && isVideo) {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            videoView(Modifier.fillMaxSize())
            Column(Modifier.align(Alignment.BottomCenter).background(c.surface.copy(alpha = 0.95f), RoundedCornerShape(16.dp))) {
                controls()
            }
            IconButton(
                onClick = { setFullscreen(false) },
                modifier = Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(12.dp)
                    .background(c.surface, RoundedCornerShape(24.dp)),
            ) { Icon(Icons.Outlined.Close, if (en) "Exit full screen" else "退出全屏", tint = c.text) }
        }
    } else {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            if (isVideo) {
                videoView(Modifier.fillMaxWidth().height(260.dp).background(Color.Black))
            } else {
                Column(
                    Modifier.fillMaxWidth().padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Icon(Icons.Outlined.MusicNote, null, tint = c.blue, modifier = Modifier.size(44.dp))
                    Spacer(Modifier.height(8.dp))
                    Text(prepared.displayName, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
                    Spacer(Modifier.height(4.dp))
                    Text(
                        listOf(prepared.kind.uppercase(), formatSize(prepared.size), prepared.mime).filter { it.isNotBlank() }.joinToString(" · "),
                        color = c.muted, style = MaterialTheme.typography.bodySmall,
                    )
                    Spacer(Modifier.height(10.dp))
                    if (request.source is PreviewSource.NodeFile) {
                        NoticeBanner(if (en) "Audio streams from the connected node." else "音频通过节点鉴权流式播放。")
                    }
                }
            }
            controls()
            Spacer(Modifier.weight(1f))
        }
    }
}

private fun describePlaybackError(error: PlaybackException): String {
    val name = error.errorCodeName
    return when {
        error.errorCode == PlaybackException.ERROR_CODE_DECODER_INIT_FAILED ||
            error.errorCode == PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED ||
            error.errorCode == PlaybackException.ERROR_CODE_DECODING_FAILED ->
            "设备不支持该音视频编码（$name），请使用系统兼容的编码。"
        error.errorCode == PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS ->
            "节点返回 HTTP 错误，无法读取媒体流（$name）。"
        error.errorCode == PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED ||
            error.errorCode == PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT ->
            "无法连接节点读取媒体流（$name）。"
        else -> "播放失败：${error.message ?: name}"
    }
}

private fun formatTime(ms: Long): String {
    val total = (ms / 1000).coerceAtLeast(0)
    val m = total / 60
    val s = total % 60
    return "%02d:%02d".format(m, s)
}

// --------------------------------------------------------------------- PDF

private class PdfHolder(
    val pfd: ParcelFileDescriptor,
    val renderer: PdfRenderer,
    val totalPages: Int,
    val outline: List<Pair<String, Int>>,
) {
    val mutex = Mutex()
    val shownPages = min(totalPages, 300)
    fun close() {
        runCatching { renderer.close() }
        runCatching { pfd.close() }
    }
}

@Composable
private fun PdfPreview(prepared: PreparedPreview) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val density = LocalDensity.current
    var holderRef by remember(prepared) { mutableStateOf<PdfHolder?>(null) }
    var error by remember(prepared) { mutableStateOf<String?>(null) }
    var loading by remember(prepared) { mutableStateOf(true) }
    val listState = rememberLazyListState()
    var zoom by remember(prepared) { mutableStateOf(1f) }
    var panelOpen by remember(prepared) { mutableStateOf(false) }
    var panelTab by remember(prepared) { mutableStateOf("thumbs") }
    var jumpOpen by remember(prepared) { mutableStateOf(false) }
    var jumpText by remember { mutableStateOf("") }
    var jumpError by remember(prepared) { mutableStateOf<String?>(null) }
    val jumpFocus = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val screenWidthPx = with(density) { 390.dp.toPx() }.toInt().coerceAtLeast(720)
    val currentPage by remember {
        androidx.compose.runtime.derivedStateOf { listState.firstVisibleItemIndex + 1 }
    }

    LaunchedEffect(prepared.file) {
        loading = true; error = null
        val file = prepared.file ?: run { error = "PDF 文件不可用"; loading = false; return@LaunchedEffect }
        runCatching { withContext(Dispatchers.IO) { openPdfHolder(context, file) } }
            .onSuccess { holderRef = it }
            .onFailure { error = it.message ?: "无法打开 PDF" }
        loading = false
    }
    DisposableEffect(prepared) {
        onDispose {
            holderRef?.close()
            holderRef = null
        }
    }

    val holder = holderRef
    if (loading) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("正在加载 PDF…", color = c.muted) }
        return
    }
    if (error != null || holder == null) {
        Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
            ErrorBanner(error ?: "无法打开 PDF")
        }
        return
    }
    Column(Modifier.fillMaxSize()) {
        if (holder.totalPages > holder.shownPages) {
            NoticeBanner("文档共 ${holder.totalPages} 页，仅按需渲染前 ${holder.shownPages} 页。", Modifier.padding(horizontal = 12.dp, vertical = 4.dp))
        }
        val renderWidth = (screenWidthPx * zoom).toInt().coerceIn(360, 4096)
        LazyColumn(
            state = listState,
            modifier = Modifier.weight(1f).fillMaxWidth(),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(10.dp),
            contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 8.dp),
        ) {
            items(holder.shownPages) { index ->
                val bitmap by produceState<Bitmap?>(initialValue = null, key1 = index, key2 = renderWidth) {
                    value = withContext(Dispatchers.IO) {
                        runCatching { renderPdfPage(holder, index, renderWidth, isLowRam(context)) }.getOrNull()
                    }
                }
                val bmp = bitmap
                if (bmp != null) {
                    Image(
                        bitmap = bmp.asImageBitmap(),
                        contentDescription = "第 ${index + 1} 页",
                        contentScale = androidx.compose.ui.layout.ContentScale.FillWidth,
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp),
                    )
                } else {
                    Box(
                        Modifier.fillMaxWidth().height(420.dp).padding(horizontal = 12.dp)
                            .background(c.surface, RoundedCornerShape(UiRadius.md))
                            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md)),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text("第 ${index + 1} 页 · 正在渲染…", color = c.muted, fontSize = 12.sp)
                    }
                }
            }
        }
        DividerLine()
        Row(
            Modifier.fillMaxWidth().height(46.dp).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                if (panelOpen) "缩略图" else "缩略图",
                color = if (panelOpen && panelTab == "thumbs") c.blue else c.muted,
                fontSize = 13.sp,
                modifier = Modifier.clickable { panelOpen = true; panelTab = "thumbs" }.padding(horizontal = 8.dp, vertical = 8.dp),
            )
            Text(
                "目录",
                color = if (panelOpen && panelTab == "outline") c.blue else c.muted,
                fontSize = 13.sp,
                modifier = Modifier.clickable { panelOpen = true; panelTab = "outline" }.padding(horizontal = 8.dp, vertical = 8.dp),
            )
            Spacer(Modifier.weight(1f))
            Icon(
                Icons.Outlined.Remove,
                contentDescription = "缩小",
                tint = c.secondary,
                modifier = Modifier.size(36.dp).clickable {
                    zoom = (zoom - 0.15f).coerceAtLeast(0.75f)
                }.padding(8.dp),
            )
            Text("${(zoom * 100).toInt()}%", color = c.tertiary, fontSize = 12.sp)
            Icon(
                Icons.Outlined.Add,
                contentDescription = "放大",
                tint = c.secondary,
                modifier = Modifier.size(36.dp).clickable {
                    zoom = (zoom + 0.15f).coerceAtMost(2.5f)
                }.padding(8.dp),
            )
            Icon(
                Icons.Outlined.ChevronLeft,
                contentDescription = "上一页",
                tint = if (currentPage > 1) c.secondary else c.caption,
                modifier = Modifier.size(36.dp).clickable(enabled = currentPage > 1) {
                    val target = (currentPage - 2).coerceAtLeast(0)
                    kotlinx.coroutines.CoroutineScope(Dispatchers.Main).launch { listState.animateScrollToItem(target) }
                }.padding(8.dp),
            )
            Text(
                "$currentPage/${holder.shownPages}",
                color = c.text, fontSize = 12.sp,
                modifier = Modifier.clickable {
                    jumpText = currentPage.toString()
                    jumpError = null
                    jumpOpen = true
                }.padding(horizontal = 4.dp, vertical = 8.dp),
            )
            Icon(
                Icons.Outlined.ChevronRight,
                contentDescription = "下一页",
                tint = if (currentPage < holder.shownPages) c.secondary else c.caption,
                modifier = Modifier.size(36.dp).clickable(enabled = currentPage < holder.shownPages) {
                    val target = (currentPage).coerceAtMost(holder.shownPages - 1)
                    kotlinx.coroutines.CoroutineScope(Dispatchers.Main).launch { listState.animateScrollToItem(target) }
                }.padding(8.dp),
            )
        }
        if (panelOpen) {
            DividerLine()
            if (panelTab == "thumbs") {
                LazyRow(
                    Modifier.fillMaxWidth().height(140.dp).padding(horizontal = 8.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    items(holder.shownPages) { index ->
                        val thumb by produceState<Bitmap?>(initialValue = null, key1 = index, key2 = holder) {
                            value = withContext(Dispatchers.IO) {
                                runCatching { renderPdfPage(holder, index, 180, isLowRam(context)) }.getOrNull()
                            }
                        }
                        Column(
                            Modifier.clickable {
                                kotlinx.coroutines.CoroutineScope(Dispatchers.Main).launch { listState.animateScrollToItem(index) }
                            },
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Box(
                                Modifier.width(90.dp).height(110.dp).background(c.bubble, RoundedCornerShape(4.dp)),
                                contentAlignment = Alignment.Center,
                            ) {
                                if (thumb != null) {
                                    Image(bitmap = thumb!!.asImageBitmap(), contentDescription = "缩略图 ${index + 1}", contentScale = androidx.compose.ui.layout.ContentScale.Fit, modifier = Modifier.width(90.dp).height(110.dp))
                                }
                            }
                            Text("${index + 1}", color = if (index + 1 == currentPage) c.blue else c.muted, fontSize = 11.sp)
                        }
                    }
                }
            } else {
                if (holder.outline.isEmpty()) {
                    Box(Modifier.fillMaxWidth().height(120.dp), contentAlignment = Alignment.Center) {
                        Text("此 PDF 没有目录书签", color = c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                } else {
                    LazyColumn(Modifier.fillMaxWidth().height(150.dp)) {
                        items(holder.outline) { (title, page) ->
                            Row(
                                Modifier.fillMaxWidth().clickable {
                                    val target = page.coerceIn(0, holder.shownPages - 1)
                                    kotlinx.coroutines.CoroutineScope(Dispatchers.Main).launch { listState.animateScrollToItem(target) }
                                }.padding(horizontal = 16.dp, vertical = 9.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(title, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text("${page + 1}", color = c.muted, fontSize = 12.sp)
                            }
                        }
                    }
                }
            }
        }
    }

    fun submitJump() {
        val page = jumpText.toIntOrNull()
        if (page == null || page !in 1..holder.shownPages) {
            jumpError = "请输入 1–${holder.shownPages} 之间的页码"
            return
        }
        jumpError = null
        jumpOpen = false
        focusManager.clearFocus()
        keyboard?.hide()
        kotlinx.coroutines.CoroutineScope(Dispatchers.Main).launch { listState.animateScrollToItem(page - 1) }
    }
    if (jumpOpen) {
        LaunchedEffect(Unit) {
            kotlinx.coroutines.delay(120)
            runCatching { jumpFocus.requestFocus() }
        }
        com.xgrass.chat.ui.components.XDialogShell(
            title = "跳转到页码",
            onDismiss = { jumpOpen = false },
            onClose = { jumpOpen = false },
            actions = {
                com.xgrass.chat.ui.components.XDialogActionButton("取消", onClick = { jumpOpen = false })
                com.xgrass.chat.ui.components.XDialogActionButton(
                    "跳转",
                    primary = true,
                    onClick = { submitJump() },
                )
            },
        ) {
            Text("1–${holder.shownPages}", color = c.tertiary, style = XType.caption())
            XTextField(
                value = jumpText,
                onValueChange = { jumpText = it.filter { ch -> ch.isDigit() }.take(5); jumpError = null },
                modifier = Modifier.fillMaxWidth(),
                keyboardType = KeyboardType.Number,
                imeAction = ImeAction.Go,
                onImeAction = { submitJump() },
                focusRequester = jumpFocus,
                error = jumpError != null,
            )
            if (jumpError != null) {
                Text(jumpError!!, color = c.red, style = XType.caption())
            }
        }
    }
}

private fun openPdfHolder(context: Context, file: File): PdfHolder {
    PDFBoxResourceLoader.init(context)
    val pfd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    val renderer = try {
        PdfRenderer(pfd)
    } catch (e: SecurityException) {
        pfd.close()
        throw IllegalStateException("PDF 已加密（受密码保护），暂不支持预览。")
    } catch (e: Throwable) {
        pfd.close()
        throw IllegalStateException("PDF 文件已损坏或格式不受支持。")
    }
    val total = try { renderer.pageCount } catch (e: Throwable) {
        runCatching { renderer.close() }; pfd.close()
        throw IllegalStateException("PDF 文件已损坏或格式不受支持。")
    }
    if (total <= 0) {
        runCatching { renderer.close() }; pfd.close()
        throw IllegalStateException("PDF 没有可显示的页面。")
    }
    val outline = runCatching { readPdfOutline(file) }.getOrDefault(emptyList())
    return PdfHolder(pfd, renderer, total, outline)
}

private fun readPdfOutline(file: File): List<Pair<String, Int>> {
    val out = ArrayList<Pair<String, Int>>()
    PDDocument.load(file).use { doc ->
        val root = doc.documentCatalog?.documentOutline ?: return emptyList()
        val visited = HashSet<Any>()
        fun walk(item: PDOutlineItem, depth: Int) {
            if (depth > 8) return
            val title = runCatching { item.title }.getOrNull()?.trim().orEmpty()
            var pageIndex: Int? = null
            runCatching {
                val destination = item.destination
                if (destination is PDPageDestination) {
                    val page = destination.page
                    pageIndex = if (page != null) {
                        val idx = doc.pages.indexOf(page)
                        if (idx >= 0) idx else destination.retrievePageNumber() - 1
                    } else destination.retrievePageNumber() - 1
                }
            }
            if (title.isNotEmpty() && pageIndex != null && pageIndex!! >= 0) {
                val indent = "  ".repeat(depth)
                out.add("$indent$title" to pageIndex!!)
            }
            val children = runCatching { item.children() }.getOrNull()
            if (children != null) {
                for (child in children) {
                    if (child == null) continue
                    if (visited.add(child)) walk(child, depth + 1)
                }
            }
        }
        val top = runCatching { root.children() }.getOrNull()
        if (top != null) {
            for (item in top) {
                if (item != null && visited.add(item)) walk(item, 0)
            }
        }
    }
    return out
}

private fun isLowRam(context: Context): Boolean =
    (context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager)?.isLowRamDevice == true

private fun renderPdfPage(holder: PdfHolder, index: Int, targetWidth: Int, lowRam: Boolean): Bitmap? {
    synchronized(holder.mutex) {
        // PdfRenderer is not thread-safe; Mutex-like synchronized guard per holder suffices.
    }
    return kotlinx.coroutines.runBlocking {
        holder.mutex.withLock {
            val page = holder.renderer.openPage(index)
            try {
                val pageW = page.width.coerceAtLeast(1)
                val pageH = page.height.coerceAtLeast(1)
                val maxPixels = when {
                    targetWidth <= 200 -> if (lowRam) 1_000_000L else 2_000_000L
                    lowRam -> 4_000_000L
                    else -> 16_000_000L
                }
                val width = targetWidth.coerceAtLeast(64)
                var scale = width.toDouble() / pageW
                var outW = width
                var outH = max(1, (pageH * scale).toInt())
                val pixels = outW.toLong() * outH.toLong()
                if (pixels > maxPixels) {
                    val shrink = sqrt(maxPixels.toDouble() / pixels.toDouble())
                    outW = max(1, (outW * shrink).toInt())
                    outH = max(1, (outH * shrink).toInt())
                }
                val bitmap = Bitmap.createBitmap(outW, outH, Bitmap.Config.ARGB_8888)
                Canvas(bitmap).drawColor(AndroidColor.WHITE)
                page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                bitmap
            } finally {
                runCatching { page.close() }
            }
        }
    }
}

// -------------------------------------------------------------------- text

@Composable
private fun TextPreview(prepared: PreparedPreview, showSource: Boolean) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val name = prepared.displayName
    val fullContent = prepared.inlineText.orEmpty()
    val markdown = PreviewKindClassifier.isMarkdown(name)
    val html = PreviewKindClassifier.isHtml(name)
    val svg = PreviewKindClassifier.isSvg(name)
    val previewScroll = rememberScrollState()
    val sourceScroll = rememberScrollState()
    val horizontal = rememberScrollState()
    val codeState = remember(prepared) { ChatCodeBlockState().apply { defaultCollapsed = false } }
    Column(Modifier.fillMaxSize()) {
        if (prepared.truncatedText && (showSource || !(html || svg))) {
            NoticeBanner(if (en) "Showing the first 40,000 characters." else "内容过长，仅展示前 40,000 个字符。",
                Modifier.padding(horizontal = 12.dp, vertical = 4.dp))
        }
        when {
            !showSource && markdown -> CompositionLocalProvider(LocalChatCodeBlockState provides codeState) {
                ChatMarkdownText(
                    remember(fullContent) { PreviewSandbox.stripFrontmatter(fullContent) },
                    messageKey = name,
                    modifier = Modifier.fillMaxSize().verticalScroll(previewScroll).padding(16.dp),
                )
            }
            !showSource && (html || svg) -> SandboxHtmlPreview(fullContent, allowScripts = html)
            else -> {
                val highlighted = remember(fullContent, name, c, showSource) {
                    val text = fullContent.take(PreviewRepository.MAX_TEXT_CHARS)
                    if (showSource) AnnotatedString(text) else highlightCode(text, PreviewKindClassifier.extensionOf(name), c)
                }
                SelectionContainer {
                    val scroll = if (showSource) Modifier.verticalScroll(sourceScroll).horizontalScroll(horizontal)
                        else Modifier.verticalScroll(previewScroll)
                    Box(Modifier.fillMaxSize().then(scroll).padding(14.dp)) {
                        Text(highlighted, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall,
                            color = c.text, softWrap = !showSource)
                    }
                }
            }
        }
    }
}

/**
 * Isolated WebView used for HTML documents (scripts on) and embedded SVG
 * fences (scripts off). It is never attached to AndroidAppViewHost, uses the
 * fixed invalid origin, blocks all network navigation/requests, and clears
 * the document with `about:blank` before destruction.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun SandboxHtmlPreview(html: String, allowScripts: Boolean) {
    val document by produceState<String?>(null, html, allowScripts) {
        value = withContext(Dispatchers.Default) {
            if (allowScripts) PreviewSandbox.htmlDocument(html) else PreviewSandbox.svgDocument(html)
        }
    }
    val processed = document ?: return
    val holder = remember { SandboxWebViewHolder() }
    DisposableEffect(holder) {
        onDispose { holder.destroy() }
    }
    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = { ctx ->
            val webView = SandboxWebView(ctx).apply {
                settings.javaScriptEnabled = allowScripts
                settings.domStorageEnabled = false
                @Suppress("DEPRECATION")
                settings.databaseEnabled = false
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.javaScriptCanOpenWindowsAutomatically = false
                settings.setSupportMultipleWindows(true)
                settings.setGeolocationEnabled(false)
                settings.blockNetworkLoads = true
                settings.cacheMode = WebSettings.LOAD_NO_CACHE
                settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
                settings.mediaPlaybackRequiresUserGesture = true
                webViewClient = object : WebViewClient() {
                    override fun shouldInterceptRequest(
                        view: WebView,
                        request: WebResourceRequest,
                    ): WebResourceResponse? {
                        val url = request.url?.toString().orEmpty()
                        return if (PreviewSandbox.isAllowedUrl(url)) null else blockedResourceResponse()
                    }

                    override fun shouldOverrideUrlLoading(
                        view: WebView,
                        request: WebResourceRequest,
                    ): Boolean = PreviewSandbox.isBlockedUrl(request.url?.toString())
                }
                webChromeClient = object : WebChromeClient() {
                    override fun onCreateWindow(
                        view: WebView,
                        isDialog: Boolean,
                        isUserGesture: Boolean,
                        resultMsg: Message,
                    ): Boolean = false

                    override fun onGeolocationPermissionsShowPrompt(
                        origin: String,
                        callback: GeolocationPermissions.Callback,
                    ) {
                        callback.invoke(origin, false, false)
                    }

                    override fun onShowFileChooser(
                        webView: WebView,
                        filePathCallback: ValueCallback<Array<Uri>>,
                        fileChooserParams: FileChooserParams,
                    ): Boolean {
                        filePathCallback.onReceiveValue(null)
                        return true
                    }
                }
                setDownloadListener { _, _, _, _, _ -> }
            }
            holder.view = webView
            webView
        },
        update = { webView ->
            webView.settings.javaScriptEnabled = allowScripts
            if (webView.loadedKey != processed) {
                webView.loadedKey = processed
                webView.loadDataWithBaseURL(
                    PreviewSandbox.BASE_URL,
                    processed,
                    "text/html",
                    "utf-8",
                    null,
                )
            }
        },
    )
}

private class SandboxWebView(context: Context) : WebView(context) {
    var loadedKey: String? = null
}

private class SandboxWebViewHolder {
    var view: WebView? = null

    fun destroy() {
        val webView = view ?: return
        view = null
        runCatching { webView.stopLoading() }
        runCatching { webView.loadUrl("about:blank") }
        runCatching { webView.removeAllViews() }
        runCatching { (webView.parent as? android.view.ViewGroup)?.removeView(webView) }
        runCatching { webView.destroy() }
    }
}

private fun blockedResourceResponse(): WebResourceResponse =
    WebResourceResponse(
        "text/plain",
        "utf-8",
        403,
        "Blocked",
        emptyMap<String, String>(),
        ByteArrayInputStream(ByteArray(0)),
    )

private val KEYWORDS = mapOf(
    "kotlin" to setOf("package", "import", "fun", "val", "var", "class", "object", "interface", "data", "sealed", "enum", "when", "if", "else", "for", "while", "return", "null", "true", "false", "is", "in", "as", "override", "private", "public", "internal", "suspend", "try", "catch", "finally", "throw", "this", "super", "companion"),
    "java" to setOf("package", "import", "class", "interface", "enum", "public", "private", "protected", "static", "final", "void", "int", "long", "double", "float", "boolean", "char", "new", "return", "if", "else", "for", "while", "try", "catch", "throw", "this", "super", "null", "true", "false"),
    "python" to setOf("def", "class", "import", "from", "as", "return", "if", "elif", "else", "for", "while", "in", "not", "and", "or", "None", "True", "False", "try", "except", "finally", "with", "lambda", "yield", "async", "await", "pass", "raise"),
    "js" to setOf("function", "const", "let", "var", "class", "import", "export", "from", "default", "return", "if", "else", "for", "while", "try", "catch", "throw", "new", "this", "null", "undefined", "true", "false", "async", "await", "interface", "type"),
    "rust" to setOf("fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "use", "mod", "match", "if", "else", "for", "while", "loop", "return", "self", "Self", "crate", "super", "true", "false", "async", "await", "move", "where", "const"),
    "go" to setOf("package", "import", "func", "type", "struct", "interface", "var", "const", "return", "if", "else", "for", "range", "go", "defer", "map", "chan", "select", "switch", "case", "nil", "true", "false"),
    "json" to setOf("true", "false", "null"),
    "sql" to setOf("SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "JOIN", "ON", "AND", "OR", "ORDER", "BY", "LIMIT"),
    "c" to setOf("int", "long", "double", "float", "char", "void", "struct", "union", "enum", "typedef", "static", "const", "return", "if", "else", "for", "while", "switch", "case", "break", "continue", "sizeof"),
)

private fun languageFor(ext: String): String = when (ext) {
    "kt", "kts" -> "kotlin"
    "java" -> "java"
    "py" -> "python"
    "js", "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte" -> "js"
    "rs" -> "rust"
    "go" -> "go"
    "json", "jsonc" -> "json"
    "sql" -> "sql"
    "c", "cc", "cpp", "h", "hpp", "cs" -> "c"
    else -> ""
}

private fun highlightCode(content: String, ext: String, colors: XColors): AnnotatedString {
    val lang = languageFor(ext)
    val keywords = KEYWORDS[lang] ?: emptySet()
    if (lang.isEmpty()) return AnnotatedString(content)
    val keywordColor = colors.blue
    val stringColor = colors.green
    val commentColor = colors.tertiary
    val numberColor = colors.amber
    return buildAnnotatedString {
        var i = 0
        val n = content.length
        while (i < n) {
            val ch = content[i]
            if (ch == '/' && i + 1 < n && content[i + 1] == '/' || ch == '#') {
                val end = content.indexOf('\n', i).let { if (it < 0) n else it }
                withStyle(SpanStyle(color = commentColor, fontStyle = FontStyle.Italic)) { append(content.substring(i, end)) }
                i = end
                continue
            }
            if (ch == '/' && i + 1 < n && content[i + 1] == '*') {
                val end = content.indexOf("*/", i + 2).let { if (it < 0) n else it + 2 }
                withStyle(SpanStyle(color = commentColor, fontStyle = FontStyle.Italic)) { append(content.substring(i, end)) }
                i = end
                continue
            }
            if (ch == '"' || ch == '\'' || ch == '`') {
                val quote = ch
                var j = i + 1
                while (j < n) {
                    if (content[j] == '\\' && quote != '`') { j += 2; continue }
                    if (content[j] == quote) { j += 1; break }
                    if (content[j] == '\n' && quote != '`') break
                    j += 1
                }
                j = j.coerceAtMost(n)
                withStyle(SpanStyle(color = stringColor)) { append(content.substring(i, j)) }
                i = j
                continue
            }
            if (ch.isDigit() && (i == 0 || !content[i - 1].isLetterOrDigit())) {
                var j = i + 1
                while (j < n && (content[j].isLetterOrDigit() || content[j] == '.' || content[j] == '_')) j += 1
                withStyle(SpanStyle(color = numberColor)) { append(content.substring(i, j)) }
                i = j
                continue
            }
            if (ch.isLetter() || ch == '_') {
                var j = i + 1
                while (j < n && (content[j].isLetterOrDigit() || content[j] == '_')) j += 1
                val word = content.substring(i, j)
                if (word in keywords) {
                    withStyle(SpanStyle(color = keywordColor, fontWeight = FontWeight.Medium)) { append(word) }
                } else {
                    append(word)
                }
                i = j
                continue
            }
            append(ch)
            i += 1
        }
    }
}

// ---------------------------------------------------------------- archive

@Composable
private fun ArchivePreview(prepared: PreparedPreview) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val listing = prepared.archive
    if (listing == null) {
        Box(Modifier.fillMaxSize().padding(28.dp), contentAlignment = Alignment.Center) {
            Text(if (en) "Send the archive to view its contents" else "发送后可查看目录", color = c.muted)
        }
        return
    }
    val count = listing.entries.size
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        item {
            Column(Modifier.padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (listing.encrypted) Text(if (en) "Encrypted archive. Listing may be incomplete." else "压缩包已加密，列表可能不完整。", color = c.amber)
                if (listing.truncated) Text(if (en) "Showing only the first $count entries." else "条目过多，仅显示前 $count 项。", color = c.amber)
                val info = if (en) "archive · $count entries" else "压缩包 · $count 个条目"
                Text("${listing.format.uppercase()} $info", color = c.secondary, style = MaterialTheme.typography.labelMedium)
                if (count == 0 && !listing.encrypted && !listing.truncated) Text(if (en) "Empty archive" else "压缩包为空", color = c.muted)
            }
        }
        itemsIndexed(listing.entries) { index, entry ->
            if (index > 0) DividerLine()
            Row(Modifier.fillMaxWidth().background(c.surface).padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val icon = when {
                    entry.symlink -> Icons.Outlined.Link
                    entry.directory -> Icons.Outlined.Folder
                    else -> Icons.Outlined.Description
                }
                Icon(icon, null, tint = c.tertiary, modifier = Modifier.size(18.dp))
                Column(Modifier.weight(1f)) {
                    Text(entry.name, color = if (entry.unsafe) c.red else c.text, fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    if (entry.unsafe) Text(if (en) "Unsafe path" else "不安全路径", color = c.red, style = MaterialTheme.typography.bodySmall)
                    if (entry.symlink) Text(if (en) "Symbolic link" else "符号链接", color = c.secondary, style = MaterialTheme.typography.bodySmall)
                }
                if (!entry.directory) Text(formatSize(entry.size), color = c.secondary, style = MaterialTheme.typography.bodySmall)
            }
        }
        item {
            Text(if (en) "Metadata only. Files are not extracted or executed." else "仅列出目录元数据，不会自动解压或执行文件。",
                color = c.tertiary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(vertical = 12.dp))
        }
    }
}

// ------------------------------------------------------------- unsupported

@Composable
private fun UnsupportedPreview(prepared: PreparedPreview, onSave: () -> Unit, onOpenOther: () -> Unit) {
    val c = LocalXColors.current
    val ext = PreviewKindClassifier.extensionOf(prepared.displayName).uppercase().ifEmpty { "未知格式" }
    val unsupportedArchive = PreviewKindClassifier.isUnsupportedArchive(prepared.displayName)
    Column(
        Modifier.fillMaxSize().padding(28.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(Icons.Outlined.Description, null, modifier = Modifier.size(36.dp), tint = c.tertiary)
        Spacer(Modifier.height(10.dp))
        Text(prepared.displayName, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        Spacer(Modifier.height(4.dp))
        Text(
            listOf(ext, if (prepared.size > 0) formatSize(prepared.size) else "").filter { it.isNotBlank() }.joinToString(" · "),
            color = c.muted, style = MaterialTheme.typography.bodySmall,
        )
        Spacer(Modifier.height(10.dp))
        Text(
            if (unsupportedArchive) "此压缩格式暂不支持列出内容" else "暂不支持应用内预览",
            style = MaterialTheme.typography.bodyMedium,
            color = c.muted,
        )
        if (prepared.file != null || prepared.contentUri != null) {
            Spacer(Modifier.height(18.dp))
            Row {
                XButton("另存为", onClick = onSave, primary = false)
                Spacer(Modifier.width(10.dp))
                XButton("用其他应用打开", onClick = onOpenOther, primary = false)
            }
        }
        Spacer(Modifier.height(12.dp))
        Text("不会自动打开、安装或执行该文件；仅在你明确操作后通过系统选择器另存或以临时只读副本打开。", color = c.muted, fontSize = 11.sp, textAlign = TextAlign.Center)
    }
}
