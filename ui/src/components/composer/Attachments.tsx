import { useState } from "react";
import { FileCode2, FileImage, FileText, X } from "lucide-react";
import { useLocale } from "../../lib/locale";
import { FilePreview, extensionOf, isImageFile } from "../FilePreview";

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

/**
 * Pending files as inline chips in the composer's chip row. Clicking the name
 * opens the same preview as before; the remove control appears on hover.
 */
export function Attachments({
  files,
  onRemove,
}: {
  files: File[];
  onRemove: (file: File) => void;
}) {
  const { t } = useLocale();
  const [preview, setPreview] = useState<File | null>(null);
  // A removed file must not leave a broken preview behind.
  const active = preview && files.includes(preview) ? preview : null;

  return (
    <>
      {files.map((file, index) => (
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
            onClick={() => setPreview(file)}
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
        <FilePreview
          name={active.name}
          size={active.size}
          file={active}
          mime={active.type}
          onClose={() => setPreview(null)}
        />
      ) : null}
    </>
  );
}
