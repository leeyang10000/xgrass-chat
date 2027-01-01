import { useEffect, useMemo, useState } from "react";
import { FileCode2, FileImage, FileText, X } from "lucide-react";
import { localFileMeta, localFileSize } from "../../lib/localAttachment";
import { useLocale } from "../../lib/locale";
import { extensionOf, isImageFile } from "../../preview";
import { useOpenPreview } from "../../lib/previewPaneContext";
import { FilePreview } from "../FilePreview";

/** The code extensions that earn a code glyph instead of a generic file one. */
const CODE_EXTENSIONS = new Set([
  "ts", "tsx", "js", "jsx", "rs", "py", "go", "java", "c", "cc", "cpp", "h", "hpp",
  "cs", "rb", "php", "swift", "kt", "sh", "ps1", "css", "scss", "html", "json",
  "toml", "yaml", "yml", "md",
]);

function FileGlyph({ file, size = 12 }: { file: File; size?: number }) {
  if (isImageFile(file)) return <FileImage size={size} strokeWidth={1.7} aria-hidden="true" />;
  if (CODE_EXTENSIONS.has(extensionOf(file.name))) {
    return <FileCode2 size={size} strokeWidth={1.7} aria-hidden="true" />;
  }
  return <FileText size={size} strokeWidth={1.7} aria-hidden="true" />;
}

/** One blob URL per File, so StrictMode's double render never creates two. */
const thumbUrlCache = new WeakMap<File, string>();
/** Mount count per URL; StrictMode cleans up before setting up again. */
const liveThumbUrls = new Map<string, number>();

/** Blob URL that is stable for the lifetime of `file` instead of per render. */
function useStableThumbUrl(file: File): string {
  const url = useMemo(() => {
    const cached = thumbUrlCache.get(file);
    if (cached !== undefined) return cached;
    const created = URL.createObjectURL(file);
    thumbUrlCache.set(file, created);
    return created;
  }, [file]);

  useEffect(() => {
    liveThumbUrls.set(url, (liveThumbUrls.get(url) ?? 0) + 1);
    return () => {
      const remaining = (liveThumbUrls.get(url) ?? 1) - 1;
      if (remaining > 0) liveThumbUrls.set(url, remaining);
      else liveThumbUrls.delete(url);
      // Revoke only if no instance re-claimed the URL in the same commit
      // (StrictMode) and none still mounts it.
      queueMicrotask(() => {
        if ((liveThumbUrls.get(url) ?? 0) > 0) return;
        thumbUrlCache.delete(file);
        URL.revokeObjectURL(url);
      });
    };
  }, [file, url]);

  return url;
}

/** One image tile with a translucent remove button over its top-right corner. */
function ImageAttachment({
  file,
  onPreview,
  onRemove,
}: {
  file: File;
  onPreview: (file: File, url: string) => void;
  onRemove: (file: File) => void;
}) {
  const { t } = useLocale();
  const url = useStableThumbUrl(file);

  return (
    <div className="attachment-thumb">
      <button
        type="button"
        className="attachment-thumb-open"
        title={t("attachment.previewName", { name: file.name })}
        aria-label={t("attachment.previewName", { name: file.name })}
        onClick={() => onPreview(file, url)}
      >
        <img src={url} alt={file.name} />
      </button>
      <button
        type="button"
        className="attachment-thumb-remove"
        aria-label={t("attachment.removeName", { name: file.name })}
        title={t("common.remove")}
        onClick={() => onRemove(file)}
      >
        <X size={12} strokeWidth={2.2} aria-hidden="true" />
      </button>
    </div>
  );
}

/**
 * Pending files on the composer's chip row: images keep their thumbnail tiles,
 * everything else becomes a compact chip. Clicking the name opens preview;
 * hovering the chip morphs the file glyph into a remove control.
 */
export function Attachments({
  files,
  onRemove,
}: {
  files: File[];
  onRemove: (file: File) => void;
}) {
  const { t } = useLocale();
  const openPane = useOpenPreview();
  const [preview, setPreview] = useState<{ file: File; url: string } | null>(null);
  // A removed file must not leave a broken preview behind.
  const active = preview && files.includes(preview.file) ? preview : null;
  const images = files.filter(isImageFile);
  const documents = files.filter((file) => !isImageFile(file));

  return (
    <>
      {images.length > 0 ? (
        <div className="attachment-list" aria-label={t("attachment.pending")}>
          {images.map((file, index) => (
            <ImageAttachment
              key={`${file.name}-${file.size}-${file.lastModified}-${index}`}
              file={file}
              onPreview={(target, url) => {
                if (openPane) {
                  openPane({
                    name: target.name,
                    file: localFileMeta(target) ? undefined : target,
                    path: localFileMeta(target)?.path,
                    size: localFileSize(target),
                    mime: target.type,
                    src: url,
                  });
                  return;
                }
                setPreview({ file: target, url });
              }}
              onRemove={onRemove}
            />
          ))}
        </div>
      ) : null}
      {documents.map((file, index) => (
        <span
          key={`${file.name}-${file.size}-${file.lastModified}-${index}`}
          className="composer-chip composer-chip-file"
          title={file.name}
        >
          <button
            type="button"
            className="composer-chip-icon-btn"
            aria-label={t("attachment.removeName", { name: file.name })}
            title={t("common.remove")}
            onClick={() => onRemove(file)}
          >
            <span className="composer-chip-glyph" aria-hidden="true">
              <span className="composer-chip-glyph-rest">
                <FileGlyph file={file} />
              </span>
              <X
                className="composer-chip-glyph-close"
                size={12}
                strokeWidth={2.2}
              />
            </span>
          </button>
          <button
            type="button"
            className="composer-chip-open"
            title={t("attachment.previewName", { name: file.name })}
            aria-label={t("attachment.previewName", { name: file.name })}
            onClick={() => {
              if (openPane) {
                openPane({
                  name: file.name,
                  file: localFileMeta(file) ? undefined : file,
                  path: localFileMeta(file)?.path,
                  size: localFileSize(file),
                  mime: file.type,
                });
                return;
              }
              setPreview({ file, url: "" });
            }}
          >
            <span className="composer-chip-name">{file.name}</span>
          </button>
        </span>
      ))}
      {active ? (
        <FilePreview
          name={active.file.name}
          size={localFileSize(active.file)}
          src={active.url || undefined}
          file={localFileMeta(active.file) ? undefined : active.file}
          path={localFileMeta(active.file)?.path}
          mime={active.file.type}
          onClose={() => setPreview(null)}
        />
      ) : null}
    </>
  );
}
