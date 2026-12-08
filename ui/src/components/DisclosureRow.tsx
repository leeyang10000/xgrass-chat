import { memo, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import clsx from "clsx";
import { Chevron } from "../icons";
import { TextShimmer } from "./TextShimmer";
import css from "./DisclosureRow.module.css";

/** Shared 24px process row: tertiary text and icons, secondary on hover. */
export interface DisclosureRowProps {
  icon: ReactNode;
  title: string;
  open: boolean;
  expandable: boolean;
  onToggle: () => void;
  /** Animate the complete header while its owning operation is running. */
  running?: boolean | undefined;
  /** Semantic row state; colors running and failed operations. */
  state?: "running" | "done" | "error" | undefined;
  /** Makes the title row the disclosure target. */
  expandOnRowClick?: boolean | undefined;
  collapsedContent?: ReactNode;
  children?: ReactNode;
  className?: string | undefined;
  rowClassName?: string | undefined;
  contentClassName?: string | undefined;
  leadingClassName?: string | undefined;
  titleClassName?: string | undefined;
}

/**
 * Render one disclosure header and its controlled expanded content. The
 * leading glyph swaps to a chevron on hover and while expanded; the header
 * keeps a single fixed line so streaming never reflows the transcript.
 */
export const DisclosureRow = memo(function DisclosureRow({
  icon,
  title,
  open,
  expandable,
  onToggle,
  running = false,
  state,
  expandOnRowClick = false,
  collapsedContent,
  children,
  className,
  rowClassName,
  contentClassName,
  leadingClassName,
  titleClassName,
}: DisclosureRowProps) {
  const rowExpands = expandable && expandOnRowClick;
  const toggleFromLeading = (event: MouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    onToggle();
  };
  const toggleFromKeyboard = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!rowExpands || (event.key !== "Enter" && event.key !== " ")) return;
    event.preventDefault();
    onToggle();
  };
  const leading = (
    <>
      <span className={css.iconIdle}>{icon}</span>
      {expandable ? (
        <span className={css.chevronHover}>
          <Chevron />
        </span>
      ) : null}
    </>
  );

  return (
    <div className={clsx(css.root, className)} data-open={open || undefined}>
      <div className={css.header} data-disclosure-header>
        <div
          className={clsx(css.row, rowClassName)}
          data-disclosure-row
          data-state={state}
          data-expandable={rowExpands || undefined}
          role={rowExpands ? "button" : undefined}
          tabIndex={rowExpands ? 0 : undefined}
          aria-expanded={rowExpands ? open : undefined}
          onClick={rowExpands ? onToggle : undefined}
          onKeyDown={rowExpands ? toggleFromKeyboard : undefined}
        >
          {expandable && !rowExpands ? (
            <button
              type="button"
              className={clsx(css.leading, leadingClassName)}
              aria-label={title}
              aria-expanded={open}
              onClick={toggleFromLeading}
            >
              {leading}
            </button>
          ) : (
            <span className={clsx(css.leading, leadingClassName)}>{leading}</span>
          )}
          <TextShimmer active={running} className={contentClassName}>
            <TextShimmer className={clsx(css.title, titleClassName)}>{title}</TextShimmer>
            {!open && collapsedContent}
          </TextShimmer>
        </div>
      </div>
      {open && children}
    </div>
  );
});
