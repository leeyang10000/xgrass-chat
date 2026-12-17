import { X } from "lucide-react";

function QuoteMarkIcon({ className }: { className?: string }) {
  return (
    <svg
      width={16}
      height={16}
      className={className}
      viewBox="0 0 16 16"
      fill="none"
      aria-hidden="true"
    >
      <g transform="translate(6.8 2.4)">
        <path
          d="M2.8125 0.583008L3.2002 1.16602C2.43912 1.6713 1.88491 2.41238 1.60547 3.25684H2.98926V6.70605H0V4.52148C1.96593e-05 2.70313 0.9109 1.00575 2.42578 0L2.8125 0.583008Z"
          fill="currentColor"
        />
        <path
          d="M7.50781 0.583008L7.89551 1.16602C7.13443 1.6713 6.58022 2.41238 6.30078 3.25684H7.68457V6.70605H4.69531V4.52148C4.69533 2.70313 5.60621 1.00575 7.12109 0L7.50781 0.583008Z"
          fill="currentColor"
        />
      </g>
    </svg>
  );
}

/** Optional whole-quote removal control supplied by an editable owner. */
export interface QuotePreviewRemoval {
  label: string;
  onRemove: () => void;
}

/**
 * Compact shared presentation for draft and sent text quotes. The inline line
 * is ellipsized; hovering or focusing the removable mark morphs it into X.
 */
export function QuotePreview({
  text,
  removal,
}: {
  text: string;
  removal?: QuotePreviewRemoval;
}) {
  return (
    <span
      className="quote-preview"
      data-quote-preview=""
      data-removable={removal === undefined ? undefined : ""}
      title={text}
    >
      {removal === undefined ? (
        <span className="quote-preview-marker" aria-hidden="true">
          <QuoteMarkIcon className="quote-preview-mark" />
        </span>
      ) : (
        <button
          type="button"
          className="quote-preview-remove"
          aria-label={removal.label}
          title={removal.label}
          onPointerDown={(event) => {
            event.preventDefault();
            event.stopPropagation();
          }}
          onKeyDown={(event) => event.stopPropagation()}
          onClick={(event) => {
            event.preventDefault();
            event.stopPropagation();
            removal.onRemove();
          }}
        >
          <QuoteMarkIcon className="quote-preview-mark" />
          <X
            className="quote-preview-close"
            size={12}
            strokeWidth={2.2}
            aria-hidden="true"
          />
        </button>
      )}
      <span className="quote-preview-text">{text}</span>
    </span>
  );
}
