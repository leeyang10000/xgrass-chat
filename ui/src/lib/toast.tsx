import { CircleAlert, CircleCheck, Info, Loader2, TriangleAlert, X } from "lucide-react";
import { useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { useLocale } from "./locale";
import { toastStore, type ToastKind } from "./toastStore";

export { toast } from "./toastStore";
export { Skeleton } from "./skeleton";

function ToastIcon({ kind }: { kind: ToastKind }) {
  if (kind === "loading") {
    return <Loader2 className="xg-toast-icon xg-toast-spinner" size={16} aria-hidden="true" />;
  }
  const Icon =
    kind === "error"
      ? CircleAlert
      : kind === "success"
        ? CircleCheck
        : kind === "warning"
          ? TriangleAlert
          : Info;
  return <Icon className="xg-toast-icon" size={16} aria-hidden="true" />;
}

/** Top-center transient notices, portaled above settings overlays. */
export function ToastHost() {
  const { t } = useLocale();
  const items = useSyncExternalStore(
    toastStore.subscribe,
    toastStore.getSnapshot,
    toastStore.getSnapshot,
  );
  if (items.length === 0) return null;
  return createPortal(
    <div className="xg-toast-host">
      {items.map((item) => (
        <div
          key={item.id}
          className={`xg-toast xg-toast-${item.kind}`}
          role="status"
          aria-live={item.kind === "error" ? "assertive" : "polite"}
          aria-busy={item.kind === "loading" || undefined}
        >
          <ToastIcon kind={item.kind} />
          <div className="xg-toast-body">
            <p className="xg-toast-title">{item.text}</p>
          </div>
          <button
            type="button"
            className="xg-toast-close"
            aria-label={t("toast.close")}
            onClick={() => toastStore.dismiss(item.id)}
          >
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      ))}
    </div>,
    document.body,
  );
}
