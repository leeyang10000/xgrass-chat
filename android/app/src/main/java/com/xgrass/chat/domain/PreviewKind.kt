package com.xgrass.chat.domain

/** Port of ui/src/preview.ts extension and MIME classification. */
object PreviewKindClassifier {
    val IMAGE_EXTENSIONS = setOf("png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif", "ico", "heic", "heif")
    val AUDIO_EXTENSIONS = setOf("mp3", "wav", "ogg", "oga", "m4a", "aac", "flac", "opus", "weba", "mid", "midi")
    val VIDEO_EXTENSIONS = setOf("mp4", "m4v", "webm", "mkv", "mov", "avi", "ogv", "wmv", "flv", "3gp")
    val HTML_PREVIEW_EXTENSIONS = setOf("html", "htm")
    val SVG_PREVIEW_EXTENSIONS = setOf("svg")
    val TEXT_EXTENSIONS = setOf(
        "txt", "text", "md", "markdown", "json", "jsonc", "toml", "yaml", "yml", "xml",
        "csv", "tsv", "log", "ini", "conf", "cfg", "env", "html", "htm", "css",
        "scss", "less", "js", "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte",
        "py", "rs", "go", "java", "kt", "kts", "c", "cc", "cpp", "h", "hpp",
        "cs", "rb", "php", "swift", "sh", "bash", "zsh", "ps1", "bat", "sql",
        "r", "lua", "pl", "pm", "dart", "scala", "clj", "ex", "exs", "hs", "fs",
        "vb", "graphql", "gql", "proto", "hcl", "tf", "nix", "gradle", "makefile", "mk",
    )

    private val MIME_TYPES = mapOf(
        "png" to "image/png", "jpg" to "image/jpeg", "jpeg" to "image/jpeg",
        "gif" to "image/gif", "webp" to "image/webp", "bmp" to "image/bmp",
        "svg" to "image/svg+xml", "avif" to "image/avif", "ico" to "image/x-icon",
        "heic" to "image/heic", "heif" to "image/heif",
        "mp3" to "audio/mpeg", "wav" to "audio/wav", "ogg" to "audio/ogg",
        "oga" to "audio/ogg", "m4a" to "audio/mp4", "aac" to "audio/aac",
        "flac" to "audio/flac", "opus" to "audio/ogg", "weba" to "audio/webm",
        "mid" to "audio/midi", "midi" to "audio/midi", "mp4" to "video/mp4",
        "m4v" to "video/mp4", "webm" to "video/webm", "mkv" to "video/x-matroska",
        "mov" to "video/quicktime", "avi" to "video/x-msvideo", "ogv" to "video/ogg",
        "wmv" to "video/x-ms-wmv", "flv" to "video/x-flv", "3gp" to "video/3gpp",
        "pdf" to "application/pdf",
    )

    fun extensionOf(name: String): String {
        val clean = name.substringBefore('?').substringBefore('#')
        val slash = clean.lastIndexOf('/').let { if (it >= 0) it + 1 else 0 }
        val base = clean.substring(slash)
        val dot = base.lastIndexOf('.')
        if (dot <= 0 || dot == base.length - 1) return ""
        return base.substring(dot + 1).lowercase()
    }

    fun hasImageExtension(name: String): Boolean = IMAGE_EXTENSIONS.contains(extensionOf(name))

    fun hasVideoExtension(name: String): Boolean = VIDEO_EXTENSIONS.contains(extensionOf(name))

    fun mimeForExtension(name: String): String = MIME_TYPES[extensionOf(name)] ?: ""

    /** Compound archive suffixes; `notes.tar.gz` is checked before `.tar`. */
    fun archiveFormat(name: String): String? {
        val clean = name.substringBefore('?').substringBefore('#').lowercase()
        return when {
            clean.endsWith(".tar.gz") || clean.endsWith(".tgz") -> "tgz"
            clean.endsWith(".tar") -> "tar"
            clean.endsWith(".zip") -> "zip"
            clean.endsWith(".rar") -> "rar"
            clean.endsWith(".7z") -> "7z"
            clean.endsWith(".tar.xz") -> "tar.xz"
            clean.endsWith(".tar.bz2") -> "tar.bz2"
            Regex("""\.(?:zip|tar|tgz|tar\.gz)\.\d{3,}$""").containsMatchIn(clean) -> "split"
            Regex("""\.r\d{2,}$""").containsMatchIn(clean) -> "split"
            else -> null
        }
    }

    fun isSupportedArchive(format: String?): Boolean = format == "zip" || format == "tar" || format == "tgz"

    fun isUnsupportedArchive(name: String): Boolean {
        val format = archiveFormat(name) ?: return false
        return !isSupportedArchive(format)
    }

    fun previewKind(name: String, mime: String = ""): String {
        val ext = extensionOf(name)
        val m = mime.substringBefore(';').trim().lowercase()
        if (isSupportedArchive(archiveFormat(name))) return "archive"
        if (IMAGE_EXTENSIONS.contains(ext) || m.startsWith("image/")) return "image"
        if (AUDIO_EXTENSIONS.contains(ext) || m.startsWith("audio/")) return "audio"
        if (VIDEO_EXTENSIONS.contains(ext) || m.startsWith("video/")) return "video"
        if (ext == "pdf" || m == "application/pdf") return "pdf"
        if (ext == "docx" || m == "application/vnd.openxmlformats-officedocument.wordprocessingml.document") return "docx"
        if (ext == "xlsx" || m == "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet") return "xlsx"
        if (ext == "pptx" || m == "application/vnd.openxmlformats-officedocument.presentationml.presentation") return "pptx"
        if (TEXT_EXTENSIONS.contains(ext) || m.startsWith("text/") || m.contains("json") || m.contains("xml")) return "text"
        return "file"
    }

    fun isMarkdown(name: String): Boolean = extensionOf(name).let { it == "md" || it == "markdown" }
    fun isHtml(name: String): Boolean = extensionOf(name).let { it == "html" || it == "htm" }
    fun isSvg(name: String): Boolean = extensionOf(name) == "svg"

    /** Fence labels that are not themselves a text / SVG / HTML extension. */
    val FENCE_LANG_TO_EXT: Map<String, String> = mapOf(
        "javascript" to "js",
        "typescript" to "ts",
        "python" to "py",
        "ruby" to "rb",
        "rust" to "rs",
        "csharp" to "cs",
        "c++" to "cpp",
        "markdown" to "md",
        "shell" to "sh",
        "shellscript" to "sh",
        "bash" to "sh",
        "zsh" to "sh",
        "powershell" to "ps1",
        "ps" to "ps1",
        "batch" to "bat",
        "make" to "makefile",
        "makefile" to "makefile",
        "kotlin" to "kt",
        "plaintext" to "txt",
        "text" to "txt",
        "console" to "txt",
        "output" to "txt",
        "svg" to "svg",
    )

    /** Whether a fence info string denotes an HTML page that can be previewed. */
    fun isHtmlPreviewLang(lang: String?): Boolean =
        lang != null && HTML_PREVIEW_EXTENSIONS.contains(lang.trim().lowercase())

    /**
     * Filename shown by the code-block preview for a markdown fence. Always a
     * text (or SVG) extension so embedded content is not classified as binary.
     */
    fun fencePreviewName(lang: String?): String {
        val key = lang?.trim()?.lowercase().orEmpty()
        if (key.isEmpty()) return "preview.txt"
        FENCE_LANG_TO_EXT[key]?.let { return "preview.$it" }
        if (TEXT_EXTENSIONS.contains(key) || SVG_PREVIEW_EXTENSIONS.contains(key) || HTML_PREVIEW_EXTENSIONS.contains(key)) {
            return "preview.$key"
        }
        return "preview.txt"
    }
}
