import { createContext, useContext, useMemo } from "react";
import type { ReactNode } from "react";
import {
  DEFAULT_COLLAPSE_TIMING,
  DEFAULT_FOLDED_REPLIES,
  DEFAULT_TRANSCRIPT_VIEW_MODE,
  normalizeCodeBlockCollapsed,
  presentationPolicyFor,
} from "./presentation";
import type {
  CollapseTiming,
  FoldedReplies,
  PresentationPolicy,
  TranscriptViewMode,
} from "./presentation";

/** The General-settings preferences that drive transcript presentation. */
export interface TranscriptPreferences {
  transcriptView: TranscriptViewMode;
  collapseTiming: CollapseTiming;
  foldedReplies: FoldedReplies;
  /** Whether newly mounted code blocks start collapsed. */
  codeBlockCollapsed: boolean;
}

const DEFAULTS: TranscriptPreferences = {
  transcriptView: DEFAULT_TRANSCRIPT_VIEW_MODE,
  collapseTiming: DEFAULT_COLLAPSE_TIMING,
  foldedReplies: DEFAULT_FOLDED_REPLIES,
  codeBlockCollapsed: normalizeCodeBlockCollapsed(undefined),
};

const TranscriptPreferencesContext = createContext<TranscriptPreferences>(DEFAULTS);

/** Share one appearance snapshot with the whole transcript. */
export function TranscriptPreferencesProvider({
  value,
  children,
}: {
  value: TranscriptPreferences;
  children: ReactNode;
}) {
  const stable = useMemo(
    () => ({
      transcriptView: value.transcriptView,
      collapseTiming: value.collapseTiming,
      foldedReplies: value.foldedReplies,
      codeBlockCollapsed: value.codeBlockCollapsed,
    }),
    [
      value.transcriptView,
      value.collapseTiming,
      value.foldedReplies,
      value.codeBlockCollapsed,
    ],
  );
  return (
    <TranscriptPreferencesContext.Provider value={stable}>
      {children}
    </TranscriptPreferencesContext.Provider>
  );
}

/** The resolved policy for the active preferences. */
export function usePresentationPolicy(): PresentationPolicy {
  const value = useContext(TranscriptPreferencesContext);
  return useMemo(
    () =>
      presentationPolicyFor(
        value.transcriptView,
        value.collapseTiming,
        value.foldedReplies,
      ),
    [value.transcriptView, value.collapseTiming, value.foldedReplies],
  );
}

/** Whether code blocks mounted now should start collapsed. */
export function useCodeBlockCollapsedDefault(): boolean {
  return useContext(TranscriptPreferencesContext).codeBlockCollapsed;
}
