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
  LayoutGrid,
  MoreVertical,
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
  appCategoryText,
  appExportable,
  appStatusKey,
  appUninstallable,
  filterApps,
  isDevApp,
  localizedAppText,
} from "../apps";
import { BuiltInAppIcon } from "./BuiltInAppIcon";
import { useLocale } from "../lib/locale";
import { AppGridSkeleton } from "../lib/skeleton";
import { dialogPortalTarget, useDialogChrome, useDialogFocus } from "../lib/useDialogChrome";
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
  const { t, locale } = useLocale();
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("");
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
  const [menuKey, setMenuKey] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const busyRef = useRef(false);

  useEffect(() => {
    if (!open) return;
    busyRef.current = false;
    setQuery("");
    setCategory("");
    setBusyKey(null);
    setActionError(null);
    setConfirmApp(null);
    setPurgeData(false);
    setImportError(null);
    setPendingImport(null);
    setMenuKey(null);
  }, [open]);

  useDialogChrome(open);
  const dialogRef = useDialogFocus(open);
  const confirmRef = useDialogFocus(open && Boolean(confirmApp));

  useEffect(() => {
    if (!open) return;
    const handleKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (menuKey) {
        event.preventDefault();
        setMenuKey(null);
      } else if (confirmApp) {
        event.preventDefault();
        setConfirmApp(null);
      } else if (pendingImport) {
        event.preventDefault();
        setPendingImport(null);
        setImportError(null);
      } else {
        event.preventDefault();
        onClose();
      }
    };
    document.addEventListener("keydown", handleKey);
    return () => document.removeEventListener("keydown", handleKey);
  }, [open, menuKey, confirmApp, pendingImport, onClose]);

  useEffect(() => {
    if (!open) return;
    const id = window.requestAnimationFrame(() => {
      searchRef.current?.focus({ preventScroll: true });
    });
    return () => window.cancelAnimationFrame(id);
  }, [open]);

  useEffect(() => {
    if (!menuKey) return;
    const close = (event: globalThis.MouseEvent) => {
      const node = event.target;
      if (!(node instanceof Element)) return;
      if (node.closest(`[data-app-menu="${menuKey}"]`)) return;
      setMenuKey(null);
    };
    document.addEventListener("mousedown", close, true);
    return () => document.removeEventListener("mousedown", close, true);
  }, [menuKey]);

  const categories = useMemo(() => appCategories(apps), [apps]);
  const filtered = useMemo(
    () => filterApps(apps, query, category),
    [apps, query, category],
  );

  if (!open) return null;

  const beginBusy = (key: string): boolean => {
    if (busyRef.current) return false;
    busyRef.current = true;
    setBusyKey(key);
    return true;
  };

  const endBusy = () => {
    busyRef.current = false;
    setBusyKey(null);
  };

  const flashActionError = (message: string) => {
    setActionError(message);
  };

  const runStartStop = async (app: AppSummary) => {
    if (!beginBusy(app.key)) return;
    setActionError(null);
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
      endBusy();
    }
  };

  const runExport = async (app: AppSummary) => {
    if (!beginBusy(app.key)) return;
    setActionError(null);
    try {
      await transport.appsExportZip(app.key);
    } catch (failure) {
      const message = errorText(failure);
      if (!/cancelled|cancel/i.test(message)) {
        flashActionError(t("apps.exportFailed", { message }));
      }
    } finally {
      endBusy();
    }
  };

  const confirmUninstall = async () => {
    const app = confirmApp;
    if (!app || !beginBusy(app.key)) return;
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
      endBusy();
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
    onClose();
  };

  const hasActiveFilter = query.trim() !== "" || category !== "";
  const actionsBusy = busyKey !== null;

  return createPortal(
    <div
      className="dialog-overlay apps-launchpad-overlay"
      onMouseDown={closeOnBackdrop}
    >
      <div
        ref={dialogRef}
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
            <Search size={15} strokeWidth={1.8} aria-hidden="true" />
            <input
              ref={searchRef}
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
                {appCategoryText(entry, t)}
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
            <AppGridSkeleton label={t("apps.loading")} />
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
                const busy = busyKey === app.key;
                const localized = localizedAppText(app, locale);
                const name = localized.name;
                const description = localized.description || t("apps.emptyDescription");
                const canExport = appExportable(app);
                const canUninstall = appUninstallable(app);
                const hasMenu = canExport || canUninstall;
                const menuOpen = menuKey === app.key;
                return (
                  <article
                    key={app.key}
                    className="app-card"
                    data-channel={app.channel}
                    data-status={app.status}
                  >
                    <button
                      type="button"
                      className="app-card-hit"
                      onClick={() => onOpenApp(app.key)}
                      disabled={actionsBusy}
                      aria-label={t("apps.openApp", { name })}
                    >
                      <span className="app-card-icon" aria-hidden="true">
                        <BuiltInAppIcon
                          app={app}
                          appKey={app.key}
                          logo={app.logo}
                          variant="launcher"
                        />
                      </span>
                      <span className="app-card-main">
                        <span className="app-card-title-row">
                          <span className="app-card-name">{name}</span>
                          {dev ? (
                            <span className="app-dev-badge">{t("apps.dev")}</span>
                          ) : null}
                        </span>
                        <span className="app-card-meta">
                          <span
                            className="app-status"
                            data-status={app.status}
                          >
                            <span className="app-status-dot" aria-hidden="true" />
                            {t(appStatusKey(app.status))}
                          </span>
                          {app.category ? (
                            <span className="app-card-category">
                              {appCategoryText(app.category, t)}
                            </span>
                          ) : null}
                        </span>
                        <span className="app-card-desc">{description}</span>
                        {app.error ? (
                          <span className="app-card-error">{app.error}</span>
                        ) : null}
                      </span>
                    </button>
                    <div className="app-card-actions">
                      <button
                        type="button"
                        className="app-card-open"
                        onClick={() => onOpenApp(app.key)}
                        disabled={actionsBusy}
                      >
                        {t("apps.open")}
                      </button>
                      <button
                        type="button"
                        className="app-card-action"
                        data-kind={running ? "stop" : "start"}
                        title={running ? t("apps.stop") : t("apps.start")}
                        aria-label={running ? t("apps.stop") : t("apps.start")}
                        aria-busy={busy || undefined}
                        disabled={actionsBusy}
                        onClick={() => void runStartStop(app)}
                      >
                        {running ? (
                          <Square size={14} strokeWidth={2} aria-hidden="true" />
                        ) : (
                          <Play
                            size={14}
                            strokeWidth={2}
                            fill="currentColor"
                            aria-hidden="true"
                          />
                        )}
                      </button>
                      {hasMenu ? (
                        <div
                          className="app-card-menu-wrap"
                          data-app-menu={app.key}
                        >
                          <button
                            type="button"
                            className="app-card-action"
                            aria-label={t("apps.menuLabel", { name })}
                            aria-haspopup="menu"
                            aria-expanded={menuOpen}
                            disabled={actionsBusy}
                            onClick={() =>
                              setMenuKey((current) =>
                                current === app.key ? null : app.key,
                              )
                            }
                          >
                            <MoreVertical
                              size={14}
                              strokeWidth={1.8}
                              aria-hidden="true"
                            />
                          </button>
                          {menuOpen ? (
                            <div className="apps-card-menu" role="menu">
                              {canExport ? (
                                <button
                                  type="button"
                                  className="apps-card-menu-item"
                                  role="menuitem"
                                  disabled={actionsBusy}
                                  onClick={() => {
                                    setMenuKey(null);
                                    void runExport(app);
                                  }}
                                >
                                  <Download
                                    size={14}
                                    strokeWidth={1.8}
                                    aria-hidden="true"
                                  />
                                  <span>{t("apps.export")}</span>
                                </button>
                              ) : null}
                              {canUninstall ? (
                                <button
                                  type="button"
                                  className="apps-card-menu-item apps-card-menu-item-danger"
                                  role="menuitem"
                                  disabled={actionsBusy}
                                  onClick={() => {
                                    setMenuKey(null);
                                    setPurgeData(false);
                                    setConfirmApp(app);
                                  }}
                                >
                                  <Trash2
                                    size={14}
                                    strokeWidth={1.8}
                                    aria-hidden="true"
                                  />
                                  <span>{t("apps.uninstall")}</span>
                                </button>
                              ) : null}
                            </div>
                          ) : null}
                        </div>
                      ) : null}
                    </div>
                  </article>
                );
              })}
            </div>
          ) : null}
        </div>

        {confirmApp ? (
          <div
            ref={confirmRef}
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
    dialogPortalTarget(),
  );
}
