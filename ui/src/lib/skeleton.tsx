import type { HTMLAttributes, ReactNode } from "react";
import clsx from "clsx";

/** Host-token placeholder while content is loading. Pulse follows reduced-motion. */
export function Skeleton({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return <div className={clsx("xg-skeleton", className)} aria-hidden="true" {...props} />;
}

function Status({
  label,
  className,
  fill,
  children,
}: {
  label: string;
  className?: string;
  fill?: boolean;
  children: ReactNode;
}) {
  return (
    <div
      className={clsx("xg-skeleton-status", fill && "xg-skeleton-status-fill", className)}
      role="status"
      aria-busy="true"
      aria-live="polite"
    >
      <span className="sr-only">{label}</span>
      {children}
    </div>
  );
}

function range(count: number) {
  return Array.from({ length: count }, (_, index) => index);
}

export function TranscriptSkeleton({ label }: { label: string }) {
  return (
    <Status label={label} className="xg-skeleton-transcript">
      <div className="xg-skeleton-bubble xg-skeleton-bubble-user">
        <Skeleton className="xg-skeleton-line xg-skeleton-w-80" />
        <Skeleton className="xg-skeleton-line xg-skeleton-w-52" />
      </div>
      <div className="xg-skeleton-bubble">
        <Skeleton className="xg-skeleton-line xg-skeleton-w-88" />
        <Skeleton className="xg-skeleton-line xg-skeleton-w-72" />
        <Skeleton className="xg-skeleton-line xg-skeleton-w-64" />
      </div>
      <div className="xg-skeleton-bubble xg-skeleton-bubble-user">
        <Skeleton className="xg-skeleton-line xg-skeleton-w-44" />
      </div>
      <div className="xg-skeleton-bubble">
        <Skeleton className="xg-skeleton-line xg-skeleton-w-92" />
        <Skeleton className="xg-skeleton-line xg-skeleton-w-70" />
      </div>
    </Status>
  );
}

export function SettingsSkeleton({ label }: { label: string }) {
  return (
    <Status label={label} className="xg-skeleton-settings">
      {range(4).map((index) => (
        <div key={index} className="xg-skeleton-field">
          <Skeleton className="xg-skeleton-line xg-skeleton-w-28" />
          <Skeleton className="xg-skeleton-input" />
        </div>
      ))}
    </Status>
  );
}

export function TaskListSkeleton({
  label,
  rows = 6,
  compact = false,
}: {
  label: string;
  rows?: number;
  compact?: boolean;
}) {
  return (
    <Status label={label} className={compact ? "xg-skeleton-list-compact" : "xg-skeleton-list"}>
      {range(rows).map((index) => (
        <div key={index} className="xg-skeleton-row">
          <Skeleton className="xg-skeleton-mark" />
          <div className="xg-skeleton-copy">
            <Skeleton className="xg-skeleton-line xg-skeleton-w-72" />
            <Skeleton className="xg-skeleton-line xg-skeleton-line-sm xg-skeleton-w-44" />
          </div>
        </div>
      ))}
    </Status>
  );
}

export function AppGridSkeleton({ label, cards = 6 }: { label: string; cards?: number }) {
  return (
    <Status label={label} className="xg-skeleton-grid">
      {range(cards).map((index) => (
        <div key={index} className="xg-skeleton-card">
          <Skeleton className="xg-skeleton-icon-lg" />
          <div className="xg-skeleton-copy">
            <Skeleton className="xg-skeleton-line xg-skeleton-w-52" />
            <Skeleton className="xg-skeleton-line xg-skeleton-line-sm xg-skeleton-w-36" />
            <Skeleton className="xg-skeleton-line xg-skeleton-w-88" />
          </div>
        </div>
      ))}
    </Status>
  );
}

export function PreviewSkeleton({ label }: { label: string }) {
  return (
    <Status label={label} fill className="xg-skeleton-preview">
      <Skeleton className="xg-skeleton-line xg-skeleton-w-44" />
      <Skeleton className="xg-skeleton-block" />
      <Skeleton className="xg-skeleton-line xg-skeleton-w-80" />
      <Skeleton className="xg-skeleton-line xg-skeleton-w-64" />
      <Skeleton className="xg-skeleton-line xg-skeleton-w-72" />
    </Status>
  );
}

export function ProcessSkeleton({ label }: { label: string }) {
  return (
    <Status label={label} className="xg-skeleton-process">
      {range(3).map((index) => (
        <div key={index} className="xg-skeleton-row">
          <Skeleton className="xg-skeleton-mark" />
          <Skeleton className="xg-skeleton-line xg-skeleton-w-64" />
        </div>
      ))}
    </Status>
  );
}

export function AppPaneSkeleton({ label }: { label: string }) {
  return (
    <Status label={label} fill className="xg-skeleton-pane">
      <div className="xg-skeleton-pane-bar">
        <Skeleton className="xg-skeleton-icon-sm" />
        <Skeleton className="xg-skeleton-line xg-skeleton-w-36" />
      </div>
      <Skeleton className="xg-skeleton-pane-body" />
    </Status>
  );
}

export function CuaPreviewSkeleton({ label }: { label: string }) {
  return (
    <Status label={label} fill className="xg-skeleton-cua">
      <Skeleton className="xg-skeleton-cua-frame" />
    </Status>
  );
}

export function RailSkeleton({ label }: { label: string }) {
  return (
    <Status label={label} className="xg-skeleton-rail">
      <Skeleton className="xg-skeleton-line xg-skeleton-w-80" />
      <Skeleton className="xg-skeleton-line xg-skeleton-w-64" />
    </Status>
  );
}

export function LinesSkeleton({
  label,
  lines = 4,
}: {
  label: string;
  lines?: number;
}) {
  const widths = ["xg-skeleton-w-88", "xg-skeleton-w-72", "xg-skeleton-w-80", "xg-skeleton-w-52"];
  return (
    <Status label={label} className="xg-skeleton-lines">
      {range(lines).map((index) => (
        <Skeleton
          key={index}
          className={clsx("xg-skeleton-line", widths[index % widths.length])}
        />
      ))}
    </Status>
  );
}
