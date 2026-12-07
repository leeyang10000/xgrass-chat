import {
  Check,
  ChevronDown,
  Clock,
  Copy,
  FileText,
  List,
  Pencil,
  Settings,
  Sparkles,
  Terminal,
  TriangleAlert,
  Wrench,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";

export type IconName =
  | "chevron"
  | "terminal"
  | "read"
  | "edit"
  | "clock"
  | "think"
  | "list"
  | "check"
  | "wrench"
  | "copy"
  | "alert"
  | "settings";

const ICONS: Record<IconName, LucideIcon> = {
  chevron: ChevronDown,
  terminal: Terminal,
  read: FileText,
  edit: Pencil,
  clock: Clock,
  think: Sparkles,
  list: List,
  check: Check,
  wrench: Wrench,
  copy: Copy,
  alert: TriangleAlert,
  settings: Settings,
};

export function Icon({
  name,
  size = 14,
  className,
}: {
  name: IconName;
  size?: number;
  className?: string;
}) {
  const Glyph = ICONS[name];
  return (
    <Glyph
      size={size}
      strokeWidth={1.75}
      className={className}
      aria-hidden="true"
    />
  );
}

export function Chevron({ className }: { className?: string }) {
  return (
    <span className={`chevron ${className || ""}`}>
      <ChevronDown size={12} strokeWidth={1.75} aria-hidden="true" />
    </span>
  );
}
