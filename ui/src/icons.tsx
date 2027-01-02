import {
  Brain,
  Check,
  ChevronDown,
  CircleHelp,
  Clock,
  Copy,
  Database,
  FileText,
  Gauge,
  History,
  List,
  Loader2,
  Pencil,
  Settings,
  Square,
  Terminal,
  TriangleAlert,
  Volume2,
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
  | "context"
  | "list"
  | "check"
  | "wrench"
  | "copy"
  | "speak"
  | "stopSpeak"
  | "loader"
  | "alert"
  | "settings"
  | "help"
  | "gauge"
  | "database";

const ICONS: Record<IconName, LucideIcon> = {
  chevron: ChevronDown,
  terminal: Terminal,
  read: FileText,
  edit: Pencil,
  clock: Clock,
  think: Brain,
  context: History,
  list: List,
  check: Check,
  wrench: Wrench,
  copy: Copy,
  speak: Volume2,
  stopSpeak: Square,
  loader: Loader2,
  alert: TriangleAlert,
  settings: Settings,
  help: CircleHelp,
  gauge: Gauge,
  database: Database,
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
