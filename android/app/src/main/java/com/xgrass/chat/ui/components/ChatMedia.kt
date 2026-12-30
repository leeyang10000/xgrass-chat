package com.xgrass.chat.ui.components

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Movie
import androidx.compose.material.icons.outlined.Photo
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.xgrass.chat.XgrassApplication
import com.xgrass.chat.data.AttachmentRef
import com.xgrass.chat.data.MarkdownImageLoader
import com.xgrass.chat.data.PendingAttachment
import com.xgrass.chat.domain.PreviewKindClassifier
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

private val nodeThumbnails = object : LruCache<String, Bitmap>(8 * 1024 * 1024) {
    override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
}
private val thumbnailSlots = Semaphore(2)

internal fun thumbnailSampleSize(width: Int, height: Int, target: Int): Int {
    var sample = 1
    val longestSide = maxOf(width, height)
    while (longestSide / sample / 2 >= target.coerceAtLeast(1)) sample *= 2
    return sample
}

private fun decodeThumbnail(bytes: ByteArray, target: Int): Bitmap? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    if (options.outWidth <= 0 || options.outHeight <= 0) return null
    options.inSampleSize = thumbnailSampleSize(options.outWidth, options.outHeight, target)
    options.inJustDecodeBounds = false
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
}

@Composable
private fun ImageThumb(
    name: String,
    size: Dp,
    cacheKey: String?,
    bytes: ByteArray?,
    onOpen: (() -> Unit)?,
    load: () -> ByteArray = { requireNotNull(bytes) },
) {
    val c = LocalXColors.current
    val target = with(LocalDensity.current) { size.roundToPx().coerceIn(1, 512) }
    val id = cacheKey?.let { "$it:$target" }
    key(id, bytes, target) {
        val result by produceState<Result<Bitmap?>?>(null) {
            try {
                val thumb = id?.let { nodeThumbnails.get(it) } ?: withContext(Dispatchers.IO) {
                    thumbnailSlots.withPermit { decodeThumbnail(load(), target) }
                }
                if (thumb != null && id != null) nodeThumbnails.put(id, thumb)
                value = Result.success(thumb)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                value = Result.failure(error)
            }
        }
        Box(
            Modifier.size(size).clip(RoundedCornerShape(if (bytes != null) 12.dp else UiRadius.md))
                .background(c.bgSoft).semantics { contentDescription = name }
                .then(if (onOpen != null) Modifier.clickable(role = Role.Button, onClick = onOpen) else Modifier),
            contentAlignment = Alignment.Center,
        ) {
            val bitmap = result?.getOrNull()
            when {
                bitmap != null -> Image(bitmap.asImageBitmap(), null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
                result == null -> CircularProgressIndicator(Modifier.size(20.dp), color = c.tertiary, strokeWidth = 2.dp)
                else -> Icon(Icons.Outlined.Photo, null, tint = c.tertiary, modifier = Modifier.size(22.dp))
            }
        }
    }
}

@Composable
internal fun UserAttachment(attachment: AttachmentRef, onOpen: () -> Unit) {
    val name = attachment.name.ifBlank { attachment.path.substringAfterLast('/').substringAfterLast('\\') }
    val manager = (LocalContext.current.applicationContext as? XgrassApplication)?.container?.nodeManager
    if (manager != null && attachment.path.isNotBlank() &&
        PreviewKindClassifier.hasImageExtension(name) && !PreviewKindClassifier.isSvg(name)
    ) {
        val session by manager.info.collectAsState()
        val generation = session?.generation
        val loader = remember(manager) { MarkdownImageLoader(manager) }
        ImageThumb(name, 132.dp, "$generation:${attachment.path}", null, onOpen) {
            check(generation != null && manager.isCurrent(generation))
            loader.loadLocal(attachment.path).bytes
        }
    } else {
        AttachmentChip(attachment, onOpen)
    }
}

@Composable
internal fun DraftAttachment(file: PendingAttachment, onRemove: () -> Unit, onOpen: () -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val name = file.name.ifBlank { if (en) "Attachment" else "附件" }
    val kind = PreviewKindClassifier.previewKind(name, file.mime.orEmpty())
    val removeLabel = if (en) "Remove $name" else "移除附件 $name"
    if (kind == "image" && !PreviewKindClassifier.isSvg(name)) {
        Box {
            ImageThumb(name, UiMetrics.composerAttachmentHeight.dp, null, file.bytes, onOpen.takeIf { file.uri != null })
            Box(
                Modifier.align(Alignment.TopEnd).size(28.dp).clip(CircleShape)
                    .clickable(role = Role.Button, onClick = onRemove),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Outlined.Close, removeLabel, tint = c.bg,
                    modifier = Modifier.size(18.dp).background(c.text.copy(alpha = 0.8f), CircleShape).padding(2.dp))
            }
        }
    } else {
        Row(
            Modifier.widthIn(max = UiMetrics.composerAttachmentMaxWidth.dp).clip(RoundedCornerShape(12.dp)).background(c.bgSoft),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                Modifier.weight(1f, fill = false).heightIn(min = 48.dp)
                    .clickable(enabled = file.uri != null, role = Role.Button, onClick = onOpen).padding(start = 10.dp, top = 6.dp, bottom = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(if (kind == "video") Icons.Outlined.Movie else Icons.Outlined.Description, null, tint = c.text, modifier = Modifier.size(16.dp))
                Column {
                    Text(name, color = c.text, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Medium,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(formatSize(file.bytes.size.toLong()), color = c.tertiary, style = XType.micro())
                }
            }
            XInlineIconButton(Icons.Outlined.Close, removeLabel, onRemove, iconSize = 16.dp, tint = c.tertiary)
        }
    }
}
