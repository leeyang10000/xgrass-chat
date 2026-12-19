import { useEffect, useState } from "react";
import {
  ensureAttachmentUrl,
  getAttachmentUrl,
  subscribeAttachmentUrls,
} from "../attachments.ts";
import { isNodeConfigured } from "../connection.ts";

/**
 * Resolve a node attachment path to a renderable URL. Legacy/unconfigured
 * environments get the relative route synchronously; configured remote nodes
 * fetch with auth into a generation-scoped Blob URL.
 */
export function useAttachmentUrl(path: string | undefined): string {
  const [url, setUrl] = useState(() => getAttachmentUrl(path));

  useEffect(() => {
    let disposed = false;
    const sync = () => {
      if (!disposed) setUrl(getAttachmentUrl(path));
    };
    const unsubscribe = subscribeAttachmentUrls(sync);
    sync();
    if (path && isNodeConfigured()) {
      void ensureAttachmentUrl(path)
        .then((resolved) => {
          if (!disposed) setUrl(resolved);
        })
        .catch(() => {
          if (!disposed) setUrl("");
        });
    }
    return () => {
      disposed = true;
      unsubscribe();
    };
  }, [path]);

  return url;
}
