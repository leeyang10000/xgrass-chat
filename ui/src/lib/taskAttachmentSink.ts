/** Open task-preview composers register here so a desktop screenshot lands
 *  in the overlay instead of the main-agent draft. */

type AttachmentSink = (file: File) => void;

const sinks: AttachmentSink[] = [];

/** Register a task composer; last-mounted overlay wins. */
export function registerTaskAttachmentSink(sink: AttachmentSink): () => void {
  sinks.push(sink);
  return () => {
    const at = sinks.lastIndexOf(sink);
    if (at >= 0) sinks.splice(at, 1);
  };
}

/** True when a task overlay claimed the file. */
export function ingestTaskAttachment(file: File): boolean {
  const sink = sinks[sinks.length - 1];
  if (!sink) return false;
  sink(file);
  return true;
}

/** Skip attaching a capture that is already in the composer. */
export function appendUniqueAttachment(current: File[], file: File): File[] {
  return current.some(
    (item) => item.name === file.name && item.size === file.size,
  )
    ? current
    : [...current, file];
}
