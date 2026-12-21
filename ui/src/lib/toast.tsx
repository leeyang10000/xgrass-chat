import { useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { toastStore } from "./toastStore";

export { toast } from "./toastStore";

/** Top-center transient notices, portaled above settings overlays. */
export function ToastHost() {
  const items = useSyncExternalStore(
    toastStore.subscribe,
    toastStore.getSnapshot,
    toastStore.getSnapshot,
  );
  if (items.length === 0) return null;
  return createPortal(
    <div className="xg-toast-host">
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          className={`xg-toast xg-toast-${item.kind}`}
          role="status"
          aria-live={item.kind === "error" ? "assertive" : "polite"}
          onClick={() => toastStore.dismiss(item.id)}
        >
          {item.text}
        </button>
      ))}
    </div>,
    document.body,
  );
}
