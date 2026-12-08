import { useCallback, useEffect, useRef, useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import { transport } from "../transport";
import { useLocale } from "../lib/locale";
import { XTermView } from "./XTermView";

interface TerminalInfo {
  id: string;
  title: string;
  cwd?: string;
  running?: boolean;
  owner?: "user" | "agent";
}

/**
 * User-owned sidebar terminals plus agent `terminal_*` sessions, rendered with
 * xterm.js off the raw PTY stream. The model can read these but never types
 * into a user terminal; the first keypress here takes an agent terminal over.
 */
export function UserTerminalPanel({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const { t } = useLocale();
  const [terminals, setTerminals] = useState<TerminalInfo[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const activeRef = useRef<string | null>(null);
  activeRef.current = activeId;

  const refreshList = useCallback(async () => {
    try {
      const result = await transport.userTerminalList();
      const list = (result.terminals ?? []) as unknown as TerminalInfo[];
      setTerminals(list);
      if (!activeRef.current && list.length) {
        setActiveId(list[0].id);
      } else if (
        activeRef.current &&
        !list.some((term) => term.id === activeRef.current)
      ) {
        setActiveId(list.length ? list[0].id : null);
      }
      setError(null);
    } catch (cause) {
      setError(String(cause));
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    void refreshList();
    const handle = setInterval(() => void refreshList(), 3000);
    return () => clearInterval(handle);
  }, [open, refreshList]);

  const createTerminal = async () => {
    setBusy(true);
    setError(null);
    try {
      const created = await transport.userTerminalCreate();
      setActiveId(created.id);
      await refreshList();
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };

  const closeTerminal = async () => {
    const id = activeRef.current;
    if (!id) return;
    setBusy(true);
    try {
      await transport.userTerminalClose(id);
      setActiveId(null);
      await refreshList();
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };

  if (!open) return null;

  return (
    <aside className="terminal-panel" aria-label={t("terminal.open")}>
      <div className="terminal-head">
        <span className="terminal-title">{t("terminal.open")}</span>
        <div className="terminal-actions">
          <button
            type="button"
            className="terminal-icon"
            title={t("terminal.new")}
            aria-label={t("terminal.new")}
            disabled={busy}
            onClick={() => void createTerminal()}
          >
            <Plus size={14} strokeWidth={1.5} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="terminal-icon"
            title={t("terminal.close")}
            aria-label={t("terminal.close")}
            disabled={busy || !activeId}
            onClick={() => void closeTerminal()}
          >
            <Trash2 size={14} strokeWidth={1.5} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="terminal-icon"
            title={t("window.close")}
            aria-label={t("window.close")}
            onClick={onClose}
          >
            <span aria-hidden="true">×</span>
          </button>
        </div>
      </div>
      {terminals.length ? (
        <div className="terminal-tabs" role="tablist">
          {terminals.map((term) => (
            <button
              key={term.id}
              type="button"
              role="tab"
              aria-selected={term.id === activeId}
              className={`terminal-tab${term.id === activeId ? " active" : ""}`}
              title={
                term.owner === "agent"
                  ? `${term.title} · ${t("terminal.agent")}`
                  : term.title
              }
              onClick={() => setActiveId(term.id)}
            >
              <span className={`terminal-dot${term.running ? " on" : ""}`} />
              {term.owner === "agent" ? (
                <span className="terminal-owner">{t("terminal.agent")}</span>
              ) : null}
              {term.title}
            </button>
          ))}
        </div>
      ) : null}
      {error ? <div className="terminal-error">{error}</div> : null}
      <div className="terminal-body">
        {activeId ? (
          <XTermView
            key={activeId}
            sessionId={activeId}
            active
          />
        ) : (
          <div className="terminal-empty">{t("terminal.empty")}</div>
        )}
      </div>
    </aside>
  );
}
