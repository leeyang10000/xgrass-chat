export type LinkOpenMode = "external" | "app";

export const DEFAULT_LINK_OPEN: LinkOpenMode = "app";

export function normalizeLinkOpen(value: string | null | undefined): LinkOpenMode {
  return value === "external" ? "external" : "app";
}
