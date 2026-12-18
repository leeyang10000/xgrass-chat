import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type MouseEvent,
} from "react";
import { createPortal } from "react-dom";
import {
  Download,
  ExternalLink,
  LayoutGrid,
  MoreHorizontal,
  Play,
  Puzzle,
  RefreshCw,
  Search,
  Square,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import type { AppDiagnostic, AppSummary } from "../types";
import {
  appCategories,
  appEmojiIcon,
  appExportable,
  appStatusKey,
  appUninstallable,
  filterApps,
  isDevApp,
} from "../apps";
import { useLocale } from "../lib/locale";
import { fileToBase64, transport } from "../transport";

export interface AppsLaunchpadProps {
  open: boolean;
  apps: AppSummary[];
  diagnostics: AppDiagnostic[];
  loading: boolean;
  /** Already localized list/load or open error. */
  error: string | null;
  /** Tasks known from this conversation; used for dev zip imports. */
  tasks: number[];
  onClose: () => void;
  onReload: () => Promise<void> | void;
  /** App closes the Launchpad before opening and restores it on failure. */
  onOpenApp: (key: string) => void;
}

interface PendingImport {
  data: string;
  fileName: string;
}

function appGlyph(app: AppSummary): string | null {
  return appEmojiIcon(app.icon);
}

function errorText(failure: unknown): string {
  return failure instanceof Error ? failure.message : String(failure ?? "");
}

/**
 * Portal + `.dialog-overlay` Launchpad: search, category chips, DEV badges,
 * import/export, start/stop, open and confirmed uninstall with explicit purge.
 */
export function AppsLaunchpad({
  open,
  apps,
  diagnostics,
  loading,
  error,
  tasks,
  onClose,
  onReload,
  onOpenApp,
}: AppsLaunchpadProps) {
  const { t } = useLocale();
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("");
  const [menuKey, setMenuKey] = useState<string | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [confirmApp, setConfirmApp] = useState<AppSummary | null>(null);
  const [purgeData, setPurgeData] = useState(false);
  const [importing, setImporting] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);
  const [pendingImport, setPendingImport] = useState<PendingImport | null>(
    null,
  );
  const [importTaskId, setImportTaskId] = useState("");
  const fileInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setCategory("");
    setMenuKey(null);
    setBusyKey(null);
    setActionError(null);
    setConfirmApp(null);
    setPurgeData(false);
    setImportError(null);
    setPendingImport(null);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const root = document.documentElement;
    root.classList.add("dialog-open");
    const dragged = [...document.querySelectorAll("[data-tauri-drag-region]")];
    for (const node of dragged) {
      node.removeAttribute("data-tauri-drag-region");
      (node as HTMLElement).style.setProperty("-webkit-app-region", "no-drag");
    }
    return () => {
      root.classList.remove("dialog-open");
      for (const node of dragged) {
        node.setAttribute("data-tauri-drag-region", "");
        (node as HTMLElement).style.removeProperty("-webkit-app-region");
      }
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const handleKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (confirmApp) {
        event.preventDefault();
        setConfirmApp(null);
      } else if (pendingImport) {
        event.preventDefault();
        setPendingImport(null);
        setImportError(null);
      } else if (menuKey) {
        event.preventDefault();
        setMenuKey(null);
      } else {
        event.preventDefault();
        onClose();
      }
    };
    document.addEventListener("keydown", handleKey);
    return () => document.removeEventListener("keydown", handleKey);
  }, [open, confirmApp, pendingImport, menuKey, onClose]);

  const categories = useMemo(() => appCategories(apps), [apps]);
  const filtered = useMemo(
    () => filterApps(apps, query, category),
    [apps, query, category],
  );

  if (!open) return null;

  const flashActionError = (message: string) => {
    setActionError(message);
  };

  const runStartStop = async (app: AppSummary) => {
    if (busyKey) return;
    setMenuKey(null);
    setActionError(null);
    setBusyKey(app.key);
    try {
      if (app.status === "running") {
        await transport.appsStop(app.key);
      } else {
        await transport.appsStart(app.key);
      }
      await onReload();
    } catch (failure) {
      flashActionError(
        t("apps.actionFailed", { message: errorText(failure) }),
      );
    } finally {
      setBusyKey(null);
    }
  };

  const runExport = async (app: AppSummary) => {
    if (busyKey) return;
    setMenuKey(null);
    setActionError(null);
    setBusyKey(app.key);
    try {
      await transport.appsExportZip(app.key);
    } catch (failure) {
      const message = errorText(failure);
      if (!/cancelled|cancel/i.test(message)) {
        flashActionError(t("apps.exportFailed", { message }));
      }
    } finally {
      setBusyKey(null);
    }
  };

  const confirmUninstall = async () => {
    const app = confirmApp;
    if (!app || busyKey) return;
    setBusyKey(app.key);
    setActionError(null);
    try {
      await transport.appsUninstall(app.key, purgeData);
      setConfirmApp(null);
      setPurgeData(false);
      await onReload();
    } catch (failure) {
      setConfirmApp(null);
      flashActionError(
        t("apps.uninstallFailed", { message: errorText(failure) }),
      );
    } finally {
      setBusyKey(null);
    }
  };

  const installWithTask = async (pending: PendingImport, taskId: number) => {
    setImporting(true);
    setImportError(null);
    try {
      await transport.appsInstallZip(pending.data, taskId);
      setPendingImport(null);
      setImportTaskId("");
      await onReload();
    } catch (failure) {
      setImportError(
        t("apps.importFailed", { message: errorText(failure) }),
      );
    } finally {
      setImporting(false);
    }
  };

  const onPickZip = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file || importing) return;
    setMenuKey(null);
    setActionError(null);
    setImportError(null);
    setImporting(true);
    try {
      const data = await fileToBase64(file);
      try {
        await transport.appsInstallZip(data);
        await onReload();
      } catch (failure) {
        const message = errorText(failure);
        if (message.includes("task_required")) {
          setPendingImport({ data, fileName: file.name });
          setImportTaskId(tasks.length > 0 ? String(tasks[0]) : "");
          setImportError(null);
        } else {
          setImportError(t("apps.importFailed", { message }));
        }
      }
    } catch (failure) {
      setImportError(
        t("apps.importFailed", { message: errorText(failure) }),
      );
    } finally {
      setImporting(false);
    }
  };

  const closeOnBackdrop = (event: MouseEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    closeMenus();
    onClose();
  };

  const closeMenus = () => {
    if (menuKey) setMenuKey(null);
  };

  const hasActiveFilter = query.trim() !== "" || category !== "";
  const glyphFor = (app: AppSummary) => appGlyph(app);

  return createPortal(
    <div
      className="dialog-overlay apps-launchpad-overlay"
      onMouseDown={closeOnBackdrop}
      onClick={(event) => {
        const target = event.target as HTMLElement | null;
        if (!target?.closest(".app-card-menu, .app-card-more")) {
          closeMenus();
        }
      }}
    >
      <div
        className="dialog-card apps-launchpad"
        role="dialog"
        aria-modal="true"
        aria-label={t("apps.title")}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <header className="dialog-head apps-launchpad-head">
          <span className="dialog-title apps-launchpad-title">
            <LayoutGrid size={16} strokeWidth={1.8} aria-hidden="true" />
            <span>{t("apps.title")}</span>
          </span>
          <div className="apps-launchpad-actions">
            <button
              type="button"
              className="apps-toolbar-btn"
              onClick={() => fileInputRef.current?.click()}
              disabled={importing}
              aria-busy={importing || undefined}
            >
              <Upload size={14} strokeWidth={1.8} aria-hidden="true" />
              <span>{t("apps.import")}</span>
            </button>
            <button
              type="button"
              className="apps-icon-btn"
              onClick={() => void onReload()}
              title={t("apps.refresh")}
              aria-label={t("apps.refresh")}
            >
              <RefreshCw size={15} strokeWidth={1.8} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="dialog-close"
              aria-label={t("apps.close")}
              title={t("apps.close")}
              onClick={onClose}
            >
              <X size={16} strokeWidth={1.8} aria-hidden="true" />
            </button>
          </div>
          <input
            ref={fileInputRef}
            type="file"
            accept=".zip,application/zip"
            hidden
            onChange={(event) => void onPickZip(event)}
          />
        </header>

        <div className="apps-launchpad-toolbar">
          <label className="apps-search">
            <Search size={14} strokeWidth={1.8} aria-hidden="true" />
            <input
              type="search"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={t("apps.search")}
              aria-label={t("apps.searchLabel")}
            />
          </label>
          <div
            className="apps-categories"
            role="group"
            aria-label={t("apps.categories")}
          >
            <button
              type="button"
              className="apps-category-chip"
              aria-pressed={category === ""}
              data-active={category === "" || undefined}
              onClick={() => setCategory("")}
            >
              {t("apps.allCategories")}
            </button>
            {categories.map((entry) => (
              <button
                key={entry}
                type="button"
                className="apps-category-chip"
                aria-pressed={category === entry}
                data-active={category === entry || undefined}
                onClick={() => setCategory(entry)}
              >
                {entry === "other" ? t("apps.categoryOther") : entry}
              </button>
            ))}
          </div>
        </div>

        <div className="apps-launchpad-body">
          {error ? (
            <div className="apps-error" role="alert">
              <span>{error}</span>
              <button
                type="button"
                className="apps-link-btn"
                onClick={() => void onReload()}
              >
                {t("apps.retry")}
              </button>
            </div>
          ) : null}
          {actionError ? (
            <div className="apps-error" role="alert">
              <span>{actionError}</span>
              <button
                type="button"
                className="apps-link-btn"
                onClick={() => setActionError(null)}
              >
                {t("apps.cancel")}
              </button>
            </div>
          ) : null}
          {importError ? (
            <div className="apps-error" role="alert">
              <span>{importError}</span>
            </div>
          ) : null}

          {diagnostics.length > 0 ? (
            <details className="apps-diagnostics">
              <summary>
                {t("apps.diagnostics", { count: diagnostics.length })}
              </summary>
              <ul>
                {diagnostics.map((diagnostic, index) => (
                  <li key={`${diagnostic.path}-${index}`}>
                    <code>{diagnostic.path}</code>
                    <span>{diagnostic.message}</span>
                  </li>
                ))}
              </ul>
            </details>
          ) : null}

          {pendingImport ? (
            <div className="apps-import-task" role="group">
              <div className="apps-import-task-title">
                {t("apps.importTaskRequired")}
              </div>
              <div className="apps-import-task-file">{pendingImport.fileName}</div>
              {tasks.length > 0 ? (
                <div className="apps-import-task-row">
                  <label>
                    <span>{t("apps.importPickTask")}</span>
                    <select
                      value={importTaskId}
                      onChange={(event) => setImportTaskId(event.target.value)}
                    >
                      {tasks.map((taskId) => (
                        <option key={taskId} value={String(taskId)}>
                          #{taskId}
                        </option>
                      ))}
                    </select>
                  </label>
                  <button
                    type="button"
                    className="apps-primary-btn"
                    disabled={importing || !importTaskId}
                    onClick={() =>
                      void installWithTask(pendingImport, Number(importTaskId))
                    }
                  >
                    {importing ? t("apps.importing") : t("apps.importConfirm")}
                  </button>
                  <button
                    type="button"
                    className="apps-toolbar-btn"
                    disabled={importing}
                    onClick={() => {
                      setPendingImport(null);
                      setImportError(null);
                    }}
                  >
                    {t("apps.cancel")}
                  </button>
                </div>
              ) : (
                <div className="apps-import-task-row">
                  <span className="apps-muted">{t("apps.importNoTasks")}</span>
                  <button
                    type="button"
                    className="apps-toolbar-btn"
                    onClick={() => setPendingImport(null)}
                  >
                    {t("apps.cancel")}
                  </button>
                </div>
              )}
            </div>
          ) : null}

          {loading && apps.length === 0 ? (
            <div className="apps-state">{t("apps.loading")}</div>
          ) : null}

          {!loading && apps.length === 0 && !error ? (
            <div className="apps-empty">
              <span className="apps-empty-icon" aria-hidden="true">
                <Puzzle size={28} strokeWidth={1.5} />
              </span>
              <div className="apps-empty-title">{t("apps.empty")}</div>
              <div className="apps-empty-hint">{t("apps.emptyHint")}</div>
            </div>
          ) : null}

          {!loading &&
          apps.length > 0 &&
          filtered.length === 0 &&
          hasActiveFilter ? (
            <div className="apps-state">{t("apps.noMatches")}</div>
          ) : null}

          {filtered.length > 0 ? (
            <div className="apps-grid">
              {filtered.map((app) => {
                const dev = isDevApp(app);
                const running = app.status === "running";
                const glyph = glyphFor(app);
                const menuOpen = menuKey === app.key;
                const busy = busyKey === app.key;
                return (
                  <article
                    key={app.key}
                    className="app-card"
                    data-channel={app.channel}
                    data-status={app.status}
                    onContextMenu={(event) => {
                      event.preventDefault();
                      setMenuKey(app.key);
                    }}
                  >
                    {dev ? (
                      <span
                        className="app-dev-badge app-card-dev"
                        title={t("apps.dev")}
                      >
                        {t("apps.dev")}
                      </span>
                    ) : null}
                    <button
                      type="button"
                      className="app-card-icon"
                      onClick={() => onOpenApp(app.key)}
                      aria-label={t("apps.openApp", { name: app.name })}
                      title={t("apps.openApp", { name: app.name })}
                    >
                      {glyph ?? <Puzzle size={22} strokeWidth={1.6} aria-hidden="true" />}
                    </button>
                    <div className="app-card-main">
                      <div className="app-card-name" title={app.name}>
                        {app.name}
                      </div>
                      <div className="app-card-desc" title={app.description}>
                        {app.description || t("apps.emptyDescription")}
                      </div>
                      <div className="app-card-meta">
                        <span
                          className="app-status-pill"
                          data-status={app.status}
                        >
                          {t(appStatusKey(app.status))}
                        </span>
                        {app.category ? (
                          <span className="app-category-pill">
                            {app.category === "other"
                              ? t("apps.categoryOther")
                              : app.category}
                          </span>
                        ) : null}
                      </div>
                      {app.error ? (
                        <div className="app-card-error" title={app.error}>
                          {app.error}
                        </div>
                      ) : null}
                    </div>
                    <div className="app-card-footer">
                      <button
                        type="button"
                        className="app-card-open"
                        onClick={() => onOpenApp(app.key)}
                        disabled={busy}
                      >
                        <ExternalLink
                          size={13}
                          strokeWidth={1.8}
                          aria-hidden="true"
                        />
                        <span>{t("apps.open")}</span>
                      </button>
                      <button
                        type="button"
                        className="app-card-more"
                        aria-label={t("apps.menuLabel", { name: app.name })}
                        aria-haspopup="menu"
                        aria-expanded={menuOpen}
                        onClick={(event) => {
                          event.stopPropagation();
                          setMenuKey(menuOpen ? null : app.key);
                        }}
                      >
                        <MoreHorizontal
                          size={16}
                          strokeWidth={1.8}
                          aria-hidden="true"
                        />
                      </button>
                    </div>
                    {menuOpen ? (
                      <div
                        className="app-card-menu"
                        role="menu"
                        onClick={(event) => event.stopPropagation()}
                      >
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setMenuKey(null);
                            onOpenApp(app.key);
                          }}
                        >
                          <ExternalLink size={13} aria-hidden="true" />
                          <span>{t("apps.open")}</span>
                        </button>
                        <button
                          type="button"
                          role="menuitem"
                          disabled={busy}
                          onClick={() => void runStartStop(app)}
                        >
                          {running ? (
                            <Square size={13} aria-hidden="true" />
                          ) : (
                            <Play size={13} aria-hidden="true" />
                          )}
                          <span>
                            {running ? t("apps.stop") : t("apps.start")}
                          </span>
                        </button>
                        {appExportable(app) ? (
                          <button
                            type="button"
                            role="menuitem"
                            disabled={busy}
                            onClick={() => void runExport(app)}
                          >
                            <Download size={13} aria-hidden="true" />
                            <span>{t("apps.export")}</span>
                          </button>
                        ) : null}
                        {appUninstallable(app) ? (
                          <button
                            type="button"
                            role="menuitem"
                            className="apps-menu-danger"
                            disabled={busy}
                            onClick={() => {
                              setMenuKey(null);
                              setPurgeData(false);
                              setConfirmApp(app);
                            }}
                          >
                            <Trash2 size={13} aria-hidden="true" />
                            <span>{t("apps.uninstall")}</span>
                          </button>
                        ) : null}
                      </div>
                    ) : null}
                  </article>
                );
              })}
            </div>
          ) : null}
        </div>

        {confirmApp ? (
          <div
            className="apps-subdialog"
            role="alertdialog"
            aria-modal="true"
            aria-label={t("apps.uninstallTitle")}
          >
            <div className="apps-subdialog-card">
              <div className="apps-subdialog-title">
                {t("apps.uninstallTitle")}
              </div>
              <p className="apps-subdialog-text">
                {t("apps.uninstallConfirm", { name: confirmApp.name })}
              </p>
              <label className="apps-purge-check">
                <input
                  type="checkbox"
                  checked={purgeData}
                  onChange={(event) => setPurgeData(event.target.checked)}
                />
                <span>{t("apps.uninstallPurge")}</span>
              </label>
              <div
                className="apps-uninstall-note"
                data-danger={purgeData || undefined}
              >
                {purgeData
                  ? t("apps.uninstallPurgeWarning")
                  : t("apps.uninstallKeepData")}
              </div>
              <div className="apps-subdialog-actions">
                <button
                  type="button"
                  className="apps-toolbar-btn"
                  disabled={busyKey === confirmApp.key}
                  onClick={() => {
                    setConfirmApp(null);
                    setPurgeData(false);
                  }}
                >
                  {t("apps.cancel")}
                </button>
                <button
                  type="button"
                  className="apps-danger-btn"
                  disabled={busyKey === confirmApp.key}
                  onClick={() => void confirmUninstall()}
                >
                  {t("apps.uninstallButton")}
                </button>
              </div>
            </div>
          </div>
        ) : null}
      </div>
    </div>,
    document.body,
  );
}
