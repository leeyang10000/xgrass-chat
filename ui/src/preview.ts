/**
 * Shared attachment classification. Previews, transcript thumbnails, markdown
 * images, and presented-file labels all read the same extension sets so a
 * format supported in one place is supported everywhere.
 */

export const IMAGE_EXTENSIONS = new Set([
  "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif", "ico",
]);
export const AUDIO_EXTENSIONS = new Set([
  "mp3", "wav", "ogg", "oga", "m4a", "aac", "flac", "opus", "weba", "mid", "midi",
]);
export const VIDEO_EXTENSIONS = new Set([
  "mp4", "m4v", "webm", "mkv", "mov", "avi", "ogv", "wmv", "flv", "3gp",
]);
export const HTML_PREVIEW_EXTENSIONS = new Set(["html", "htm"]);
export const SVG_PREVIEW_EXTENSIONS = new Set(["svg"]);
const TEXT_EXTENSIONS = new Set([
  "txt", "text", "md", "markdown", "json", "jsonc", "toml", "yaml", "yml", "xml",
  "csv", "tsv", "log", "ini", "conf", "cfg", "env", "html", "htm", "css",
  "scss", "less", "js", "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte",
  "py", "rs", "go", "java", "kt", "kts", "c", "cc", "cpp", "h", "hpp",
  "cs", "rb", "php", "swift", "sh", "bash", "zsh", "ps1", "bat", "sql",
  "r", "lua", "pl", "pm", "dart", "scala", "clj", "ex", "exs", "hs", "fs",
  "vb", "graphql", "gql", "proto", "hcl", "tf", "nix", "gradle", "makefile", "mk",
]);

/** Whether a fence info string denotes an HTML page that can be previewed. */
export function isHtmlPreviewLang(lang: string | undefined): boolean {
  return lang !== undefined && HTML_PREVIEW_EXTENSIONS.has(lang.trim().toLowerCase());
}

/**
 * Fence labels that are not themselves a {@link TEXT_EXTENSIONS} / SVG
 * extension FilePreview can open. Unmapped labels fall through to the
 * extension set, then `txt`.
 */
const FENCE_LANG_TO_EXT: Record<string, string> = {
  javascript: "js",
  typescript: "ts",
  python: "py",
  ruby: "rb",
  rust: "rs",
  csharp: "cs",
  "c++": "cpp",
  markdown: "md",
  shell: "sh",
  shellscript: "sh",
  bash: "sh",
  zsh: "sh",
  powershell: "ps1",
  ps: "ps1",
  batch: "bat",
  make: "makefile",
  makefile: "makefile",
  kotlin: "kt",
  plaintext: "txt",
  text: "txt",
  console: "txt",
  output: "txt",
  svg: "svg",
};

/**
 * Filename FilePreview should open for a markdown fence. Always a text (or
 * SVG) extension so embedded `content` is not classified as a binary file.
 */
export function fencePreviewName(lang: string | undefined): string {
  const key = lang?.trim().toLowerCase() ?? "";
  if (key === "") return "preview.txt";
  const mapped = FENCE_LANG_TO_EXT[key];
  if (mapped !== undefined) return `preview.${mapped}`;
  if (TEXT_EXTENSIONS.has(key) || SVG_PREVIEW_EXTENSIONS.has(key) || HTML_PREVIEW_EXTENSIONS.has(key)) {
    return `preview.${key}`;
  }
  return "preview.txt";
}

export type PreviewKind =
  | "audio"
  | "video"
  | "pdf"
  | "docx"
  | "xlsx"
  | "pptx"
  | "text"
  | "image"
  | "archive"
  | "file";

/** Archive suffixes we can list, or recognizable ones we explicitly reject. */
export type ArchiveFormat =
  | "zip"
  | "tar"
  | "tgz"
  | "rar"
  | "7z"
  | "tar.xz"
  | "tar.bz2"
  | "split";

export function archiveFormat(name: string): ArchiveFormat | null {
  const clean = (name.split(/[?#]/u)[0] ?? "").toLowerCase();
  if (clean.endsWith(".tar.gz") || clean.endsWith(".tgz")) return "tgz";
  if (clean.endsWith(".tar")) return "tar";
  if (clean.endsWith(".zip")) return "zip";
  if (clean.endsWith(".rar")) return "rar";
  if (clean.endsWith(".7z")) return "7z";
  if (clean.endsWith(".tar.xz")) return "tar.xz";
  if (clean.endsWith(".tar.bz2")) return "tar.bz2";
  if (/\.(?:zip|tar|tgz|tar\.gz)\.\d{3,}$/u.test(clean) || /\.r\d{2,}$/u.test(clean)) {
    return "split";
  }
  return null;
}

export function isSupportedArchive(format: ArchiveFormat | null): format is "zip" | "tar" | "tgz" {
  return format === "zip" || format === "tar" || format === "tgz";
}

export function extensionOf(name: string): string {
  const index = name.lastIndexOf(".");
  if (index <= 0 || index === name.length - 1) return "";
  return name.slice(index + 1).toLowerCase();
}

/** Whether a path or URL name ends in a supported image extension (query/hash ignored). */
export function hasImageExtension(name: string): boolean {
  const clean = name.split(/[?#]/u)[0] ?? "";
  return IMAGE_EXTENSIONS.has(extensionOf(clean));
}

export function isImageFile(file: File): boolean {
  return file.type.startsWith("image/") || IMAGE_EXTENSIONS.has(extensionOf(file.name));
}

export function isVideoName(name: string, mime = ""): boolean {
  return previewKind(name, mime) === "video";
}

export function isVideoFile(file: File): boolean {
  return isVideoName(file.name, file.type);
}

export function isAudioName(name: string, mime = ""): boolean {
  return previewKind(name, mime) === "audio";
}

export function isAudioFile(file: File): boolean {
  return isAudioName(file.name, file.type);
}

/** Desktop path-copy + HLS preview: audio and video skip the 50 MiB blob cap. */
export function isStreamMediaName(name: string, mime = ""): boolean {
  const kind = previewKind(name, mime);
  return kind === "video" || kind === "audio";
}

export function isStreamMediaFile(file: File): boolean {
  return isStreamMediaName(file.name, file.type);
}

/** Resolve the preview renderer from the extension, falling back to MIME. */
export function previewKind(name: string, mime = ""): PreviewKind {
  const extension = extensionOf(name);
  if (isSupportedArchive(archiveFormat(name))) return "archive";
  if (IMAGE_EXTENSIONS.has(extension) || mime.startsWith("image/")) return "image";
  if (AUDIO_EXTENSIONS.has(extension) || mime.startsWith("audio/")) return "audio";
  if (VIDEO_EXTENSIONS.has(extension) || mime.startsWith("video/")) return "video";
  if (extension === "pdf" || mime === "application/pdf") return "pdf";
  if (
    extension === "docx" ||
    mime === "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
  ) {
    return "docx";
  }
  if (
    extension === "xlsx" ||
    mime === "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
  ) {
    return "xlsx";
  }
  if (
    extension === "pptx" ||
    mime === "application/vnd.openxmlformats-officedocument.presentationml.presentation"
  ) {
    return "pptx";
  }
  if (
    TEXT_EXTENSIONS.has(extension) ||
    mime.startsWith("text/") ||
    mime.includes("json") ||
    mime.includes("xml")
  ) {
    return "text";
  }
  return "file";
}

/** MIME type for a media blob rebuilt from attachment bytes. */
const MEDIA_MIME_TYPES: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  bmp: "image/bmp",
  svg: "image/svg+xml",
  avif: "image/avif",
  ico: "image/x-icon",
  mp3: "audio/mpeg",
  wav: "audio/wav",
  ogg: "audio/ogg",
  oga: "audio/ogg",
  m4a: "audio/mp4",
  aac: "audio/aac",
  flac: "audio/flac",
  opus: "audio/ogg",
  weba: "audio/webm",
  mid: "audio/midi",
  midi: "audio/midi",
  mp4: "video/mp4",
  m4v: "video/mp4",
  webm: "video/webm",
  mkv: "video/x-matroska",
  mov: "video/quicktime",
  avi: "video/x-msvideo",
  ogv: "video/ogg",
  wmv: "video/x-ms-wmv",
  flv: "video/x-flv",
  "3gp": "video/3gpp",
};

/** Best-effort MIME type from the extension; empty when unknown. */
export function mimeForExtension(name: string): string {
  return MEDIA_MIME_TYPES[extensionOf(name)] ?? "";
}
