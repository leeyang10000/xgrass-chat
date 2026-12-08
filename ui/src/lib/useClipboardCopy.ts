import { useCallback, useEffect, useRef, useState } from "react";
import { copyText } from "../clipboard";

export interface ClipboardCopyState {
  /** True for one second after the host accepted the write. */
  copied: boolean;
  /** Write the bound text unless a write or feedback is already active. */
  onCopy: () => void;
}

/**
 * Clipboard writes with local success feedback, mirroring the harness copy
 * control: the check mark stays for one second and a second click is ignored
 * while a write is in flight or the feedback is showing.
 */
export function useClipboardCopy(text: string): ClipboardCopyState {
  const [copied, setCopied] = useState(false);
  const pending = useRef(false);
  const timer = useRef<number | null>(null);
  const epoch = useRef(0);

  useEffect(
    () => () => {
      epoch.current += 1;
      pending.current = false;
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );

  const onCopy = useCallback(() => {
    if (copied || pending.current) return;
    const current = epoch.current;
    pending.current = true;
    void copyText(text).then((ok) => {
      // The control unmounted while the write was in flight.
      if (current !== epoch.current) return;
      pending.current = false;
      if (!ok) return;
      setCopied(true);
      timer.current = window.setTimeout(() => {
        timer.current = null;
        setCopied(false);
      }, 1000);
    });
  }, [copied, text]);

  return { copied, onCopy };
}
