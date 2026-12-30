/** Path-backed composer files: desktop video stays on disk instead of in the File blob. */

import type { AttachmentRef } from "../types.ts";
import { isStreamMediaFile } from "../preview.ts";

export type LocalFileMeta = {
  path: string;
  size: number;
};

const localFiles = new WeakMap<File, LocalFileMeta>();

/** WebView2 sometimes exposes the OS path on a picked `File`. */
export function osFilePath(file: File): string | undefined {
  const marked = localFiles.get(file)?.path;
  if (marked) return marked;
  const path = (file as File & { path?: unknown }).path;
  return typeof path === "string" && path.trim() ? path : undefined;
}

export function markLocalFile(file: File, path: string, size: number): File {
  localFiles.set(file, { path, size });
  return file;
}

export function localFileMeta(file: File): LocalFileMeta | undefined {
  return localFiles.get(file);
}

export function localFileSize(file: File): number {
  return localFiles.get(file)?.size ?? file.size;
}

/** Empty blob File that still carries the OS path and the real size. */
export function fileFromLocalPath(
  path: string,
  name: string,
  size: number,
  type: string,
): File {
  const file = new File([], name, { type });
  return markLocalFile(file, path, size);
}

/** Transcript chip for a composer File. Stream media keep the OS path, not an empty blob URL. */
export function attachmentRefFromFile(file: File): AttachmentRef {
  const path = osFilePath(file) ?? "";
  const size = localFileSize(file);
  return {
    name: file.name,
    path,
    size: size > 0 ? size : undefined,
    previewUrl: isStreamMediaFile(file) ? undefined : URL.createObjectURL(file),
  };
}

export function attachmentRefsFromFiles(files: File[]): AttachmentRef[] | undefined {
  if (files.length === 0) return undefined;
  return files.map(attachmentRefFromFile);
}
