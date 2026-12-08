import { useCallback, useEffect, useRef, useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import { transport } from "../transport";
import { useLocale } from "../lib/locale";

interface TerminalInfo {
  id: string;
  title: string;
  cwd?: string;
  running?: boolean;
}

/** Drop ANSI/OSC control sequences so the raw PTY stream stays readable. */
function stripAnsi(value: string): string {
  return value
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/\x1b[@-Z\\-_]/g, "");
}

/**
 * User-owned sidebar terminals. The model can read these but never types into
 * them; the first keystroke here takes the terminal over, matching DSH's
 * terminal-panel contract. This panel is the user side of that channel.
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
  const [output, setOutput] = useState("");
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const scrollRef = useRef<HTMLPreElement>(null);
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

  const refreshOutput = useCallback(async () => {
    const id = activeRef.current;
    if (!id) {
      setOutput("");
      return;
    }
    try {
      const page = await transport.userTerminalRead(id, 500);
      setOutput(stripAnsi(page.text ?? ""));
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

  useEffect(() => {
    if (!open) return;
    void refreshOutput();
    const handle = setInterval(() => void refreshOutput(), 1000);
    return () => clearInterval(handle);
  }, [open, activeId, refreshOutput]);

  useEffect(() => {
    const node = scrollRef.current;
    if (node) node.scrollTop = node.scrollHeight;
  }, [output]);

  const createTerminal = async () => {
    setBusy(true);
    setError(null);
    try {
      const created = await transport.userTerminalCreate();
      setActiveId(created.id);
      await refreshList();
      await refreshOutput();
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
      setOutput("");
      await refreshList();
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  };

  const send = async () => {
    const id = activeRef.current;
    if (!id || !input) return;
    try {
      await transport.userTerminalInput(id, `${input}\r`);
      setInput("");
      window.setTimeout(() => void refreshOutput(), 120);
    } catch (cause) {
      setError(String(cause));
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
              onClick={() => setActiveId(term.id)}
            >
              <span className={`terminal-dot${term.running ? " on" : ""}`} />
              {term.title}
            </button>
          ))}
        </div>
      ) : null}
      {error ? <div className="terminal-error">{error}</div> : null}
      <pre className="terminal-output" ref={scrollRef}>
        {output || (terminals.length ? "" : t("terminal.empty"))}
      </pre>
      <form
        className="terminal-input"
        onSubmit={(event) => {
          event.preventDefault();
          void send();
        }}
      >
        <input
          value={input}
          placeholder={t("terminal.placeholder")}
          onChange={(event) => setInput(event.target.value)}
          disabled={!activeId || busy}
        />
        <button type="submit" disabled={!activeId || !input || busy}>
          {t("terminal.send")}
        </button>
      </form>
    </aside>
  );
}
