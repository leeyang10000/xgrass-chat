import Foundation

/// Port of ui/src/preview.ts extension and MIME classification.
enum PreviewKindClassifier {
    static let imageExtensions: Set<String> = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif", "ico", "heic", "heif"]
    static let audioExtensions: Set<String> = ["mp3", "wav", "ogg", "oga", "m4a", "aac", "flac", "opus", "weba", "mid", "midi"]
    static let videoExtensions: Set<String> = ["mp4", "m4v", "webm", "mkv", "mov", "avi", "ogv", "wmv", "flv", "3gp"]
    static let htmlExtensions: Set<String> = ["html", "htm"]
    static let svgExtensions: Set<String> = ["svg"]
    static let textExtensions: Set<String> = [
        "txt", "text", "md", "markdown", "json", "jsonc", "toml", "yaml", "yml", "xml",
        "csv", "tsv", "log", "ini", "conf", "cfg", "env", "html", "htm", "css",
        "scss", "less", "js", "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte",
        "py", "rs", "go", "java", "kt", "kts", "c", "cc", "cpp", "h", "hpp",
        "cs", "rb", "php", "swift", "sh", "bash", "zsh", "ps1", "bat", "sql",
        "r", "lua", "pl", "pm", "dart", "scala", "clj", "ex", "exs", "hs", "fs",
        "vb", "graphql", "gql", "proto", "hcl", "tf", "nix", "gradle", "makefile", "mk",
    ]

    private static let mimeTypes: [String: String] = [
        "png": "image/png", "jpg": "image/jpeg", "jpeg": "image/jpeg",
        "gif": "image/gif", "webp": "image/webp", "bmp": "image/bmp",
        "svg": "image/svg+xml", "avif": "image/avif", "ico": "image/x-icon",
        "heic": "image/heic", "heif": "image/heif",
        "mp3": "audio/mpeg", "wav": "audio/wav", "ogg": "audio/ogg",
        "oga": "audio/ogg", "m4a": "audio/mp4", "aac": "audio/aac",
        "flac": "audio/flac", "opus": "audio/ogg", "weba": "audio/webm",
        "mid": "audio/midi", "midi": "audio/midi", "mp4": "video/mp4",
        "m4v": "video/mp4", "webm": "video/webm", "mkv": "video/x-matroska",
        "mov": "video/quicktime", "avi": "video/x-msvideo", "ogv": "video/ogg",
        "wmv": "video/x-ms-wmv", "flv": "video/x-flv", "3gp": "video/3gpp",
        "pdf": "application/pdf",
    ]

    static func extensionOf(_ name: String) -> String {
        let clean = name.split(separator: "?", maxSplits: 1).first.map(String.init) ?? name
        let basePart = clean.split(separator: "#", maxSplits: 1).first.map(String.init) ?? clean
        let base = basePart.split(separator: "/").last.map(String.init) ?? basePart
        guard let dot = base.lastIndex(of: "."), dot != base.startIndex, base.index(after: dot) != base.endIndex else { return "" }
        return String(base[base.index(after: dot)...]).lowercased()
    }

    static func hasImageExtension(_ name: String) -> Bool { imageExtensions.contains(extensionOf(name)) }
    static func hasVideoExtension(_ name: String) -> Bool { videoExtensions.contains(extensionOf(name)) }
    static func mimeForExtension(_ name: String) -> String { mimeTypes[extensionOf(name)] ?? "" }

    static func archiveFormat(_ name: String) -> String? {
        let clean = name.split(separator: "?").first.map(String.init)?.lowercased() ?? name.lowercased()
        if clean.hasSuffix(".tar.gz") || clean.hasSuffix(".tgz") { return "tgz" }
        if clean.hasSuffix(".tar") { return "tar" }
        if clean.hasSuffix(".zip") { return "zip" }
        if clean.hasSuffix(".rar") { return "rar" }
        if clean.hasSuffix(".7z") { return "7z" }
        if clean.hasSuffix(".tar.xz") { return "tar.xz" }
        if clean.hasSuffix(".tar.bz2") { return "tar.bz2" }
        if clean.range(of: #"\.(zip|tar|tgz|tar\.gz)\.\d{3,}$"#, options: .regularExpression) != nil { return "split" }
        if clean.range(of: #"\.r\d{2,}$"#, options: .regularExpression) != nil { return "split" }
        return nil
    }

    static func isSupportedArchive(_ format: String?) -> Bool { format == "zip" || format == "tar" || format == "tgz" }
    static func isUnsupportedArchive(_ name: String) -> Bool {
        guard let format = archiveFormat(name) else { return false }
        return !isSupportedArchive(format)
    }

    static func previewKind(_ name: String, mime: String = "") -> String {
        let ext = extensionOf(name)
        let m = mime.lowercased()
        if isSupportedArchive(archiveFormat(name)) { return "archive" }
        if imageExtensions.contains(ext) || m.hasPrefix("image/") { return "image" }
        if audioExtensions.contains(ext) || m.hasPrefix("audio/") { return "audio" }
        if videoExtensions.contains(ext) || m.hasPrefix("video/") { return "video" }
        if ext == "pdf" || m == "application/pdf" { return "pdf" }
        if ext == "docx" || m == "application/vnd.openxmlformats-officedocument.wordprocessingml.document" { return "docx" }
        if ext == "xlsx" || m == "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" { return "xlsx" }
        if ext == "pptx" || m == "application/vnd.openxmlformats-officedocument.presentationml.presentation" { return "pptx" }
        if textExtensions.contains(ext) || m.hasPrefix("text/") || m.contains("json") || m.contains("xml") { return "text" }
        return "file"
    }

    static func isMarkdown(_ name: String) -> Bool {
        let ext = extensionOf(name); return ext == "md" || ext == "markdown"
    }
    static func isHTML(_ name: String) -> Bool { htmlExtensions.contains(extensionOf(name)) }
    static func isSVG(_ name: String) -> Bool { svgExtensions.contains(extensionOf(name)) }
    static func isHTMLPreviewLang(_ lang: String?) -> Bool {
        guard let lang else { return false }
        return htmlExtensions.contains(lang.trimmingCharacters(in: .whitespaces).lowercased())
    }

    static let fenceLangToExt: [String: String] = [
        "javascript": "js", "typescript": "ts", "python": "py", "ruby": "rb",
        "rust": "rs", "csharp": "cs", "c++": "cpp", "markdown": "md",
        "shell": "sh", "shellscript": "sh", "bash": "sh", "zsh": "sh",
        "powershell": "ps1", "ps": "ps1", "batch": "bat", "make": "makefile",
        "makefile": "makefile", "kotlin": "kt", "plaintext": "txt",
        "text": "txt", "console": "txt", "output": "txt", "svg": "svg",
    ]

    static func fencePreviewName(_ lang: String?) -> String {
        let key = (lang ?? "").trimmingCharacters(in: .whitespaces).lowercased()
        if key.isEmpty { return "preview.txt" }
        if let ext = fenceLangToExt[key] { return "preview.\(ext)" }
        if textExtensions.contains(key) || svgExtensions.contains(key) || htmlExtensions.contains(key) {
            return "preview.\(key)"
        }
        return "preview.txt"
    }
}
