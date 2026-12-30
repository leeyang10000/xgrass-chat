package com.xgrass.chat.domain

/**
 * Pure helpers for the isolated HTML/SVG preview sandbox and Markdown preview
 * post-processing. Kept free of Android WebView types so they can be unit
 * tested on the JVM.
 */
object PreviewSandbox {
    /** Fixed, non-resolvable origin so preview pages never share the node origin. */
    const val BASE_URL = "https://xgrass-html-preview.invalid/"

    /**
     * Only `about:`, `data:`, and the exact [BASE_URL] document are allowed.
     * Other `https://xgrass-html-preview.invalid/...` paths, network schemes,
     * `file:`, `content:`, and `javascript:` are rejected so relative
     * subresources cannot hit the network.
     */
    fun isAllowedUrl(url: String?): Boolean {
        val value = url?.trim().orEmpty()
        if (value.isEmpty()) return false
        val lower = value.lowercase()
        if (lower.startsWith("about:") || lower.startsWith("data:") || lower.startsWith("blob:")) return true
        val withoutHash = value.substringBefore('#').trimEnd('/')
        return withoutHash.equals(BASE_URL.trimEnd('/'), ignoreCase = true)
    }

    fun isBlockedUrl(url: String?): Boolean = !isAllowedUrl(url)

    /**
     * Port of FilePreview.tsx's `withStorageShim`: opaque-origin pages throw on
     * `localStorage` / `sessionStorage`, so back both with in-memory storage
     * before the page's own scripts run.
     */
    fun withStorageShim(html: String): String {
        val head = HEAD_TAG.find(html)
        if (head != null) {
            val at = head.range.last + 1
            return html.substring(0, at) + STORAGE_SHIM + html.substring(at)
        }
        return STORAGE_SHIM + html
    }

    private fun policy(scripts: String) =
        """<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src $scripts; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'">"""

    fun htmlDocument(source: String): String {
        val prefix = policy("'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval' blob:; worker-src blob:") + STORAGE_SHIM
        // Install policy before any supplied markup, even for malformed or headless documents.
        val header = HTML_HEADER.find(source)
        if (header != null) {
            val end = header.range.last + 1
            val head = if (header.groups[1] == null) "<head>$prefix</head>" else prefix
            return source.substring(0, end) + head + source.substring(end)
        }
        return """<!doctype html><html><head>$prefix<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body>$source</body></html>"""
    }

    fun svgDocument(source: String): String {
        // SVG is an image resource, never active markup in the preview document.
        val image = java.util.Base64.getEncoder().encodeToString(source.toByteArray())
        return """<!doctype html><html><head>${policy("'none'")}<meta name="viewport" content="width=device-width,initial-scale=1"><style>body{margin:0}img{width:100%;height:100vh;object-fit:contain}</style></head><body><img alt="SVG" src="data:image/svg+xml;base64,$image"></body></html>"""
    }

    private val HTML_HEADER = Regex("""(?i)^\uFEFF?\s*(?:<!doctype\s+html\s*>\s*)?<html\b[^>]*>\s*(<head\b[^>]*>)?""")

    /** Hide a leading YAML frontmatter block; plan files store metadata there. */
    fun stripFrontmatter(text: String): String {
        if (!text.startsWith("---")) return text
        val match = FRONTMATTER.find(text) ?: return text
        return text.substring(match.range.last + 1)
    }

    internal const val STORAGE_SHIM =
        "<style>:where(html,body){margin:0}</style><script>(function(){function make(){var d={};return{getItem:function(k){return Object.prototype.hasOwnProperty.call(d,k)?d[k]:null},setItem:function(k,v){d[k]=String(v)},removeItem:function(k){delete d[k]},clear:function(){d={}},key:function(i){return Object.keys(d)[i]||null},get length(){return Object.keys(d).length}}}['localStorage','sessionStorage'].forEach(function(n){try{void window[n].getItem('x')}catch(e){try{Object.defineProperty(window,n,{value:make(),configurable:true})}catch(_){}}})})();</script>"

    private val HEAD_TAG = Regex("<head[^>]*>", RegexOption.IGNORE_CASE)
    private val FRONTMATTER = Regex("^---\\r?\\n[\\s\\S]*?\\r?\\n---\\r?\\n?")
}

fun stripFrontmatter(text: String): String = PreviewSandbox.stripFrontmatter(text)

fun withStorageShim(html: String): String = PreviewSandbox.withStorageShim(html)

fun isAllowedPreviewUrl(url: String?): Boolean = PreviewSandbox.isAllowedUrl(url)

fun isBlockedPreviewUrl(url: String?): Boolean = PreviewSandbox.isBlockedUrl(url)
