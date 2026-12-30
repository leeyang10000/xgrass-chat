import { CircleAlert, CircleCheck, Info } from "lucide-react";
import { useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { toastStore, type ToastKind } from "./toastStore";

export { toast } from "./toastStore";

function ToastIcon({ kind }: { kind: ToastKind }) {
  const Icon = kind === "error" ? CircleAlert : kind === "success" ? CircleCheck : Info;
  return <Icon className="xg-toast-icon" size={16} aria-hidden="true" />;
}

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
          <ToastIcon kind={item.kind} />
          <span>{item.text}</span>
        </button>
      ))}
    </div>,
    document.body,
  );
}
