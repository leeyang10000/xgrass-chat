import { useEffect } from "react";
import type { RefObject } from "react";

/**
 * Close a popover on an outside click or Escape while it is open.
 * `onEscape` can step back inside the popover instead of closing it.
 */
export function useDismiss(
  open: boolean,
  container: RefObject<HTMLElement | null>,
  onClose: () => void,
  onEscape?: () => void,
) {
  useEffect(() => {
    if (!open) return;

    const handlePointer = (event: MouseEvent) => {
      const node = container.current;
      if (!node) return;
      // Use the composed path so shadow-boundary retargeting cannot make an
      // inside click look external.
      const path = event.composedPath();
      if (!path.includes(node)) onClose();
    };
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") (onEscape ?? onClose)();
    };

    document.addEventListener("mousedown", handlePointer);
    document.addEventListener("keydown", handleKey);
    return () => {
      document.removeEventListener("mousedown", handlePointer);
      document.removeEventListener("keydown", handleKey);
    };
  }, [open, container, onClose, onEscape]);
}
