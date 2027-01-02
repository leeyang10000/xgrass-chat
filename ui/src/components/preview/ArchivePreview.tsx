import { useEffect, useState } from "react";
import { File, Folder, Link2 } from "lucide-react";
import { useLocale } from "../../lib/locale";
import { PreviewSkeleton } from "../../lib/skeleton";
import { HarnessError } from "../../harnessClient";
import { archiveFormat } from "../../preview";
import { transport } from "../../transport";
import type { ArchiveEntry, ArchiveListing } from "../../types";

const MAX_ARCHIVE_ENTRIES = 2048;
const MAX_ARCHIVE_BYTES = 64 * 1024 * 1024;

interface ZipObjectLike {
  name: string;
  dir: boolean;
  unsafeOriginalName?: string;
  _data?: {
    uncompressedSize?: number;
    compressedSize?: number;
  };
}

interface ZipLike {
  files: Record<string, ZipObjectLike>;
}

interface ZipModule {
  loadAsync: (data: ArrayBuffer) => Promise<ZipLike>;
  default?: ZipModule;
}

function sanitizeName(raw: string): string {
  return raw
    .replace(/\\/gu, "/")
    .replace(/[\u0000-\u001f\u007f-\u009f]/gu, "_");
}

function isUnsafeName(raw: string): boolean {
  if (raw.includes("\0")) return true;
  const normalized = raw.replace(/\\/gu, "/");
  if (normalized.startsWith("/")) return true;
  if (/^[A-Za-z]:/u.test(normalized)) return true;
  return normalized.split("/").includes("..");
}

function formatArchiveSize(size: number): string {
  if (!Number.isFinite(size) || size <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let value = size;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = value >= 10 || unit === 0 ? 0 : 1;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

/**
 * Archive directory listing. Historical/presented archives ask the Host for
 * central-directory metadata; a pending composer zip stays in the browser and
 * is listed with JSZip because it has no upload path yet. Tar/tgz pending files
 * wait until sent, when the Host can scan them.
 */
export function ArchivePreview({
  name,
  file,
  path,
}: {
  name: string;
  file?: File | undefined;
  path?: string | undefined;
}) {
  const { t } = useLocale();
  const format = archiveFormat(name);
  const pendingTar = Boolean(!path && file && (format === "tar" || format === "tgz"));
  const [listing, setListing] = useState<ArchiveListing | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    setListing(null);
    setError("");
    if (pendingTar) return;
    const pendingZip = file && format === "zip" ? file : null;
    if (!pendingZip && !path) return;
    void (async () => {
      try {
        if (pendingZip) {
          if (pendingZip.size > MAX_ARCHIVE_BYTES) {
            throw new Error(
              t("attachment.tooLarge", { size: formatArchiveSize(MAX_ARCHIVE_BYTES) }),
            );
          }
          const module = (await import("jszip")) as unknown as ZipModule;
          const JSZip = module.default ?? module;
          const zip = await JSZip.loadAsync(await pendingZip.arrayBuffer());
          const all = Object.values(zip.files);
          const truncated = all.length > MAX_ARCHIVE_ENTRIES;
          const entries: ArchiveEntry[] = all.slice(0, MAX_ARCHIVE_ENTRIES).map((entry) => {
            const raw = entry.unsafeOriginalName ?? entry.name;
            return {
              name: sanitizeName(raw),
              size: entry.dir ? 0 : Number(entry._data?.uncompressedSize ?? 0),
              compressedSize: entry._data?.compressedSize ?? null,
              directory: entry.dir,
              unsafe: isUnsafeName(raw),
            };
          });
          if (!cancelled) {
            setListing({ format: "zip", entries, truncated, encrypted: false });
          }
          return;
        }
        if (path) {
          const next = await transport.archiveList(path);
          if (!cancelled) setListing(next);
        }
      } catch (reason) {
        if (cancelled) return;
        if (reason instanceof HarnessError) {
          if (reason.code === "unsupported_archive") {
            setError(t("attachment.archiveUnsupported"));
          } else if (reason.code === "encrypted_archive") {
            setError(t("attachment.archiveEncrypted"));
          } else if (reason.status === 413) {
            setError(
              t("attachment.tooLarge", { size: formatArchiveSize(MAX_ARCHIVE_BYTES) }),
            );
          } else {
            setError(reason.message || t("attachment.unreadable"));
          }
        } else {
          setError((reason as Error)?.message || t("attachment.unreadable"));
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [file, path, format, pendingTar, t]);

  if (pendingTar) {
    return <div className="attachment-preview-note">{t("attachment.archivePendingTar")}</div>;
  }
  if (error) return <div className="attachment-preview-note">{error}</div>;
  if (!listing) {
    if (!path && !file) {
      return <div className="attachment-preview-note">{t("attachment.noSource")}</div>;
    }
    return <PreviewSkeleton label={t("attachment.loading")} />;
  }
  if (listing.entries.length === 0) {
    return <div className="attachment-preview-note">{t("attachment.archiveEmpty")}</div>;
  }

  return (
    <div className="attachment-preview-archive">
      <div className="attachment-preview-archive-scroll">
        <table className="attachment-preview-archive-table">
          <thead>
            <tr>
              <th>{t("attachment.archiveName")}</th>
              <th className="attachment-preview-archive-size">
                {t("attachment.archiveSize")}
              </th>
            </tr>
          </thead>
          <tbody>
            {listing.entries.map((entry, index) => (
              <tr key={`${index}-${entry.name}`} data-unsafe={entry.unsafe || undefined}>
                <td className="attachment-preview-archive-name" title={entry.name}>
                  <span className="attachment-preview-archive-icon" aria-hidden="true">
                    {entry.directory ? (
                      <Folder size={14} strokeWidth={1.7} />
                    ) : entry.symlink ? (
                      <Link2 size={14} strokeWidth={1.7} />
                    ) : (
                      <File size={14} strokeWidth={1.7} />
                    )}
                  </span>
                  <span className="attachment-preview-archive-label">{entry.name}</span>
                  {entry.unsafe ? (
                    <span className="attachment-preview-archive-unsafe">!</span>
                  ) : null}
                </td>
                <td className="attachment-preview-archive-size">
                  {entry.directory ? "—" : formatArchiveSize(entry.size)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <footer className="attachment-preview-archive-foot">
        <span>{t("attachment.archiveCount", { count: listing.entries.length })}</span>
        {listing.truncated ? <span>{t("attachment.archiveTruncated")}</span> : null}
        {listing.encrypted ? <span>{t("attachment.archiveEncrypted")}</span> : null}
      </footer>
    </div>
  );
}
