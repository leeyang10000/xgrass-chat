/** Open task-preview composers register here so a document-wide quote
 *  action can land in the overlay instead of the main-agent draft. */
type QuoteSink = (text: string) => void;

const sinks: QuoteSink[] = [];

export function registerTaskQuoteSink(sink: QuoteSink): () => void {
  sinks.push(sink);
  return () => {
    const at = sinks.lastIndexOf(sink);
    if (at >= 0) sinks.splice(at, 1);
  };
}

export function ingestTaskQuote(text: string): boolean {
  const sink = sinks[sinks.length - 1];
  if (!sink) return false;
  sink(text);
  return true;
}
