import { createContext, useContext } from "react";
import type { ReactNode } from "react";
import type { PreviewSource } from "./previewPane";

const PreviewPaneContext = createContext<((source: PreviewSource) => void) | null>(
  null,
);

/** Lets transcript tiles open a right-pane preview tab. */
export function PreviewPaneProvider({
  openPreview,
  children,
}: {
  openPreview: (source: PreviewSource) => void;
  children: ReactNode;
}) {
  return (
    <PreviewPaneContext.Provider value={openPreview}>
      {children}
    </PreviewPaneContext.Provider>
  );
}

/** Null outside the desktop shell (tests, screenshot overlay). */
export function useOpenPreview(): ((source: PreviewSource) => void) | null {
  return useContext(PreviewPaneContext);
}
