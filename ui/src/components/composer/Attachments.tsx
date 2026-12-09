import { useEffect, useState } from "react";
import { FileCode2, FileImage, FileText, X } from "lucide-react";
import { useLocale } from "../../lib/locale";
import { FilePreview, extensionOf, isImageFile } from "../FilePreview";
import { ImageLightbox } from "../ImageLightbox";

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
  const [url, setUrl] = useState("");

  useEffect(() => {
    const next = URL.createObjectURL(file);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [file]);

  return (
    <div className="attachment-thumb">
      <button
        type="button"
        className="attachment-thumb-open"
        title={t("attachment.previewName", { name: file.name })}
        aria-label={t("attachment.previewName", { name: file.name })}
        disabled={!url}
        onClick={() => url && onPreview(file, url)}
      >
        {url ? <img src={url} alt={file.name} /> : null}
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
 * everything else becomes a compact chip. Clicking opens the same preview as
 * before; the remove control appears on hover.
 */
export function Attachments({
  files,
  onRemove,
}: {
  files: File[];
  onRemove: (file: File) => void;
}) {
  const { t } = useLocale();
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
              onPreview={(target, url) => setPreview({ file: target, url })}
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
            className="composer-chip-open"
            title={t("attachment.previewName", { name: file.name })}
            aria-label={t("attachment.previewName", { name: file.name })}
            onClick={() => setPreview({ file, url: "" })}
          >
            <FileGlyph file={file} />
            <span className="composer-chip-name">{file.name}</span>
          </button>
          <button
            type="button"
            className="composer-chip-remove"
            aria-label={t("attachment.removeName", { name: file.name })}
            title={t("common.remove")}
            onClick={() => onRemove(file)}
          >
            <X size={11} strokeWidth={2.2} aria-hidden="true" />
          </button>
        </span>
      ))}
      {active ? (
        active.url ? (
          <ImageLightbox
            src={active.url}
            alt={active.file.name}
            onClose={() => setPreview(null)}
          />
        ) : (
          <FilePreview
            name={active.file.name}
            size={active.file.size}
            file={active.file}
            mime={active.file.type}
            onClose={() => setPreview(null)}
          />
        )
      ) : null}
    </>
  );
}
