package com.xgrass.chat.ui.components

import android.net.Uri
import com.xgrass.chat.data.MarkdownImageLoader
import com.xgrass.chat.data.NodeSessionManager
import com.xgrass.chat.domain.MarkdownImageSrc
import io.noties.markwon.AbstractMarkwonPlugin
import io.noties.markwon.MarkwonConfiguration
import io.noties.markwon.MarkwonPlugin
import io.noties.markwon.image.ImageItem
import io.noties.markwon.image.ImagesPlugin
import io.noties.markwon.image.SchemeHandler
import io.noties.markwon.image.destination.ImageDestinationProcessor
import io.noties.markwon.image.svg.SvgMediaDecoder
import java.io.ByteArrayInputStream

internal object MarkdownImages {
    fun plugins(nodeManager: NodeSessionManager): List<MarkwonPlugin> {
        val loader = MarkdownImageLoader(nodeManager)
        val images = ImagesPlugin.create { plugin ->
            plugin.addSchemeHandler(MarkdownImageSchemeHandler(loader))
            plugin.errorHandler { _, _ -> null }
            runCatching { plugin.addMediaDecoder(SvgMediaDecoder.create()) }
        }
        val destinations = object : AbstractMarkwonPlugin() {
            override fun configureConfiguration(builder: MarkwonConfiguration.Builder) {
                builder.imageDestinationProcessor(MarkdownImageDestinationProcessor())
            }
        }
        return listOf(images, destinations)
    }
}

internal class MarkdownImageDestinationProcessor : ImageDestinationProcessor() {
    override fun process(destination: String): String =
        MarkdownImageSrc.loaderDestination(destination).orEmpty()
}

internal class MarkdownImageSchemeHandler(
    private val loader: MarkdownImageLoader,
) : SchemeHandler() {
    override fun handle(raw: String, uri: Uri): ImageItem {
        val result = when (uri.scheme) {
            MarkdownImageSrc.SCHEME -> {
                val path = uri.getQueryParameter("path") ?: throw java.io.IOException("missing path")
                loader.loadLocal(path)
            }
            "http", "https" -> loader.loadRemote(raw)
            else -> throw java.io.IOException("unsupported image scheme")
        }
        return ImageItem.withDecodingNeeded(
            result.contentType,
            ByteArrayInputStream(result.bytes),
        )
    }

    override fun supportedSchemes(): Collection<String> =
        listOf(MarkdownImageSrc.SCHEME, "http", "https")
}
