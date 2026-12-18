import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppExportBytes,
  AppExportResult,
  AppListPayload,
  AppMessageRecord,
  AppOpenRecord,
  AppSummary,
  AppearanceInput,
  AttachmentInput,
  ChatEvent,
  EnvStatus,
  HistoryPayload,
  KbPage,
  McpServerInput,
  Meta,
  PlanModeState,
  ProviderInput,
  ProviderModel,
  ProvidersPayload,
  QuestionAnswer,
  ScheduleRecord,
  SettingsInput,
  SettingsView,
  TaskPreviewPayload,
  WorkerModelRef,
  WorkspaceEntry,
  WorkspaceMention,
} from "./types";

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function request<T>(path: string, options?: RequestInit): Promise<T> {
  const response = await fetch(path, {
    headers: { "content-type": "application/json" },
    ...options,
  });
  const text = await response.text();
  let data: unknown = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = null;
  }
  if (!response.ok) {
    const message =
      data && typeof data === "object" && "error" in data
        ? String((data as { error: unknown }).error)
        : response.statusText || "请求失败";
    throw new Error(message);
  }
  return data as T;
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let index = 0; index < bytes.length; index += chunk) {
    binary += String.fromCharCode(...bytes.subarray(index, index + chunk));
  }
  return btoa(binary);
}

export function base64ToBytes(data: string): Uint8Array {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index);
  }
  return bytes;
}

/** Read picked files into the JSON-safe payload both shells accept. */
export async function toAttachmentInputs(files: File[]): Promise<AttachmentInput[]> {
  return Promise.all(
    files.map(async (file) => ({
      name: file.name,
      data: bytesToBase64(new Uint8Array(await file.arrayBuffer())),
    })),
  );
}

/** Base64 bytes for a shell-selected zip/app package file. */
export async function fileToBase64(file: File): Promise<string> {
  return bytesToBase64(new Uint8Array(await file.arrayBuffer()));
}

function downloadBase64Zip(fileName: string, data: string): void {
  if (typeof document === "undefined") return;
  const bytes = base64ToBytes(data);
  const blob = new Blob([bytes], { type: "application/zip" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = fileName || "app.zip";
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export const transport = {
  kind: isTauri ? "tauri" : "http",
  isTauri,
  isDesktop: isTauri,

  async send(
    text: string,
    files: File[] = [],
    mentions: WorkspaceMention[] = [],
    now = false,
    plan = false,
  ): Promise<void> {
    const attachments = await toAttachmentInputs(files);
    if (isTauri) {
      await invoke("chat_send", { text, attachments, mentions, now, plan });
      return;
    }
    const data = await request<{ ok?: boolean; error?: string }>("/api/chat", {
      method: "POST",
      body: JSON.stringify({ text, attachments, mentions, now, plan }),
    });
    if (data && data.ok === false) throw new Error(data.error || "发送失败");
  },

  /** Interject a message into the active run instead of waiting for it to stop. */
  async steer(
    text: string,
    files: File[] = [],
    mentions: WorkspaceMention[] = [],
    plan = false,
  ): Promise<void> {
    const attachments = await toAttachmentInputs(files);
    if (isTauri) {
      await invoke("chat_steer", { text, attachments, mentions, plan });
      return;
    }
    const data = await request<{ ok?: boolean; error?: string }>("/api/steer", {
      method: "POST",
      body: JSON.stringify({ text, attachments, mentions, plan }),
    });
    if (data && data.ok === false) throw new Error(data.error || "发送失败");
  },

  /** Read an OS-dropped absolute path into base64 for the webview. */
  async readLocalFile(path: string): Promise<{ name: string; data: string }> {
    if (!isTauri) throw new Error("Local file reads require the desktop app");
    return invoke("chat_read_file", { path });
  },

  /**
   * Open an `http(s)` link in the system browser. The web shell keeps the
   * in-browser tab because there is no external browser to hand off to.
   */
  async openUrl(url: string): Promise<void> {
    let parsed: URL;
    try {
      parsed = new URL(url);
    } catch {
      throw new Error("链接无效");
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      throw new Error("只支持 http 和 https 链接");
    }
    if (isTauri) {
      await invoke("chat_open_url", { url: parsed.href });
      return;
    }
    window.open(parsed.href, "_blank", "noopener,noreferrer");
  },

  /** Open a workspace or uploads file with the OS default handler. */
  async openPath(path: string): Promise<void> {
    if (!path) throw new Error("No file path");
    if (isTauri) {
      await invoke("chat_open_path", { path });
      return;
    }
    await request("/api/attachment/open", {
      method: "POST",
      body: JSON.stringify({ path }),
    });
  },

  /** Reveal a workspace or uploads file in the platform file manager. */
  async revealPath(path: string): Promise<void> {
    if (!path) throw new Error("No file path");
    if (isTauri) {
      await invoke("chat_reveal_path", { path });
      return;
    }
    await request("/api/attachment/reveal", {
      method: "POST",
      body: JSON.stringify({ path }),
    });
  },

  /** A URL the webview can load for an attachment path from history. */
  attachmentSrc(path: string): string {
    if (!path) return "";
    if (isTauri) return convertFileSrc(path);
    return `/api/attachment?path=${encodeURIComponent(path)}`;
  },

  /**
   * Read an attachment's bytes for PDF/Office parsing. The asset protocol
   * normally serves the file directly; a desktop install whose asset scope
   * cannot see the workspace falls back to the path-checked IPC command.
   */
  async attachmentBytes(path: string): Promise<ArrayBuffer> {
    const src = this.attachmentSrc(path);
    let failure: unknown = null;
    try {
      const response = await fetch(src);
      if (response.ok) return response.arrayBuffer();
      failure = new Error(`HTTP ${response.status}`);
    } catch (error) {
      failure = error;
    }
    if (isTauri) {
      const data = await invoke<string>("chat_preview_bytes", { path });
      return base64ToBytes(data).buffer as ArrayBuffer;
    }
    throw failure instanceof Error ? failure : new Error(String(failure));
  },

  async abort(): Promise<void> {
    if (isTauri) {
      await invoke("chat_abort");
      return;
    }
    await request("/api/abort", { method: "POST", body: "{}" });
  },

  /** Compact the current session now, outside the pressure threshold. */
  async compact(): Promise<void> {
    if (isTauri) {
      await invoke("chat_compact");
      return;
    }
    const data = await request<{ ok?: boolean; error?: string }>("/api/compact", {
      method: "POST",
      body: "{}",
    });
    if (data && data.ok === false) throw new Error(data.error || "压缩失败");
  },

  /** Resolve one pending approval from the composer overlay. */
  async answerApproval(
    requestId: string,
    allowed: boolean,
    always = false,
  ): Promise<void> {
    if (isTauri) {
      await invoke("chat_answer_approval", { requestId, allowed, always });
      return;
    }
    await request("/api/approval", {
      method: "POST",
      body: JSON.stringify({ requestId, allowed, always }),
    });
  },

  /** Resolve one pending `ask_user_question` card from the composer. */
  async answerQuestion(requestId: string, answers: QuestionAnswer[]): Promise<void> {
    if (isTauri) {
      await invoke("chat_answer_question", { requestId, answers });
      return;
    }
    await request("/api/question", {
      method: "POST",
      body: JSON.stringify({ requestId, answers }),
    });
  },

  /** Dismiss the question card; the tool call resumes as a cancellation error. */
  async cancelQuestion(requestId: string): Promise<void> {
    if (isTauri) {
      await invoke("chat_cancel_question", { requestId });
      return;
    }
    await request("/api/question", {
      method: "POST",
      body: JSON.stringify({ requestId, cancelled: true }),
    });
  },

  /** Switch the composer between Agent and Plan mode. */
  async setMode(active: boolean): Promise<PlanModeState> {
    if (isTauri) return invoke<PlanModeState>("chat_set_mode", { active });
    return request<PlanModeState>("/api/mode", {
      method: "POST",
      body: JSON.stringify({ active }),
    });
  },

  /** Approve or ask for revisions on a submitted plan. */
  async answerPlanReview(
    requestId: string,
    approved: boolean,
    feedback?: string,
  ): Promise<void> {
    if (isTauri) {
      await invoke("chat_answer_plan_review", { requestId, approved, feedback });
      return;
    }
    await request("/api/plan-review", {
      method: "POST",
      body: JSON.stringify({ requestId, approved, feedback }),
    });
  },

  /** List workspace files/folders for the composer's `@` menu. */
  async workspaceEntries(
    query = "",
    limit = 50,
  ): Promise<WorkspaceEntry[]> {
    const payload = isTauri
      ? await invoke<{ entries: WorkspaceEntry[] }>("chat_workspace_entries", {
          query,
          limit,
        })
      : await request<{ entries: WorkspaceEntry[] }>(
          `/api/workspace-entries?q=${encodeURIComponent(query)}&limit=${limit}`,
        );
    return payload.entries ?? [];
  },

  async history(): Promise<HistoryPayload> {
    if (isTauri) return invoke<HistoryPayload>("chat_history");
    return request<HistoryPayload>("/api/history");
  },

  /** One older segment before a compact checkpoint. */
  async historyOlder(beforeSeq: number): Promise<HistoryPayload> {
    if (isTauri) {
      return invoke<HistoryPayload>("chat_history_older", { beforeSeq });
    }
    return request<HistoryPayload>(`/api/history?beforeSeq=${beforeSeq}`);
  },

  /** Metadata plus the child transcript for one dispatched task overlay. */
  async taskPreview(taskId: number): Promise<TaskPreviewPayload> {
    if (isTauri) return invoke<TaskPreviewPayload>("chat_task_preview", { taskId });
    return request<TaskPreviewPayload>(`/api/tasks/${taskId}/preview`);
  },

  /** One knowledge-base page for the citation reader. */
  async kbPage(input: { docId: string; page: number }): Promise<KbPage> {
    if (isTauri) return invoke<KbPage>("chat_kb_page", input);
    return request<KbPage>(
      `/api/kb/page?docId=${encodeURIComponent(input.docId)}&page=${input.page}`,
    );
  },

  async meta(): Promise<Meta> {
    if (isTauri) return invoke<Meta>("chat_meta");
    return request<Meta>("/api/meta");
  },

  async schedules(): Promise<{ schedules: ScheduleRecord[] }> {
    if (isTauri) return invoke<{ schedules: ScheduleRecord[] }>("chat_schedules");
    return request<{ schedules: ScheduleRecord[] }>("/api/schedules");
  },

  async getSettings(): Promise<SettingsView> {
    if (isTauri) return invoke<SettingsView>("chat_settings");
    return request<SettingsView>("/api/settings");
  },

  async applySettings(settings: SettingsInput): Promise<SettingsView> {
    if (isTauri) return invoke<SettingsView>("chat_apply_settings", { settings });
    return request<SettingsView>("/api/settings", {
      method: "POST",
      body: JSON.stringify(settings),
    });
  },

  async checkCua(): Promise<SettingsView["cuaStatus"] | null> {
    if (isTauri) return invoke<SettingsView["cuaStatus"]>("chat_check_cua");
    const settings = await this.getSettings();
    return settings.cuaStatus ?? null;
  },

  async revokeCua(): Promise<SettingsView["cuaStatus"] | null> {
    if (isTauri) return invoke<SettingsView["cuaStatus"]>("chat_revoke_cua");
    return null;
  },

  async clearBrowserProfile(): Promise<SettingsView | null> {
    if (isTauri) return invoke<SettingsView>("chat_clear_browser_profile");
    return request<SettingsView>("/api/browser-profile/clear", {
      method: "POST",
    });
  },

  async providers(): Promise<ProvidersPayload> {
    if (isTauri) return invoke<ProvidersPayload>("chat_providers");
    return request<ProvidersPayload>("/api/providers");
  },

  async saveProvider(provider: ProviderInput): Promise<ProvidersPayload> {
    if (isTauri) return invoke<ProvidersPayload>("chat_save_provider", { provider });
    return request<ProvidersPayload>("/api/providers", {
      method: "POST",
      body: JSON.stringify(provider),
    });
  },

  async deleteProvider(id: string): Promise<ProvidersPayload> {
    if (isTauri) return invoke<ProvidersPayload>("chat_delete_provider", { id });
    return request<ProvidersPayload>(`/api/providers/${encodeURIComponent(id)}`, {
      method: "DELETE",
    });
  },

  async selectModel(provider: string, model: string): Promise<ProvidersPayload> {
    if (isTauri) return invoke<ProvidersPayload>("chat_select_model", { provider, model });
    return request<ProvidersPayload>("/api/providers/select", {
      method: "POST",
      body: JSON.stringify({ provider, model }),
    });
  },

  /**
   * Persist the worker-model list. The backend writes SQLite only: checking a
   * route never rebuilds the runtime or interrupts a running task.
   */
  async setWorkerModels(models: WorkerModelRef[]): Promise<ProvidersPayload> {
    if (isTauri) return invoke<ProvidersPayload>("chat_set_worker_models", { models });
    return request<ProvidersPayload>("/api/providers/worker-models", {
      method: "POST",
      body: JSON.stringify({ models }),
    });
  },

  /** Stop a live task according to the General interrupt setting. */
  async interruptSubagent(subAgentId: number): Promise<void> {
    if (isTauri) {
      await invoke("chat_interrupt_subagent", { subAgentId });
      return;
    }
    await request(`/api/sub-agents/${subAgentId}/interrupt`, {
      method: "POST",
      body: "{}",
    });
  },

  async saveMcp(server: McpServerInput): Promise<Meta> {
    if (isTauri) return invoke<Meta>("chat_save_mcp", { server });
    return request<Meta>("/api/mcp", {
      method: "POST",
      body: JSON.stringify(server),
    });
  },

  async toggleMcp(name: string, enabled: boolean): Promise<Meta> {
    if (isTauri) return invoke<Meta>("chat_toggle_mcp", { name, enabled });
    return request<Meta>("/api/mcp/toggle", {
      method: "POST",
      body: JSON.stringify({ name, enabled }),
    });
  },

  async deleteMcp(name: string): Promise<Meta> {
    if (isTauri) return invoke<Meta>("chat_delete_mcp", { name });
    return request<Meta>(`/api/mcp/${encodeURIComponent(name)}`, {
      method: "DELETE",
    });
  },

  async createSkill(name: string): Promise<Meta> {
    if (isTauri) return invoke<Meta>("chat_create_skill", { name });
    return request<Meta>("/api/skills", {
      method: "POST",
      body: JSON.stringify({ name }),
    });
  },

  async toggleSkill(name: string, disabled: boolean): Promise<Meta> {
    if (isTauri) return invoke<Meta>("chat_toggle_skill", { name, disabled });
    return request<Meta>("/api/skills/toggle", {
      method: "POST",
      body: JSON.stringify({ name, disabled }),
    });
  },

  async openSkillsDir(): Promise<{ path: string }> {
    if (isTauri) return invoke<{ path: string }>("chat_open_skills_dir");
    return request<{ path: string }>("/api/skills/open-dir", {
      method: "POST",
      body: "{}",
    });
  },

  /** Which environment variable names hold a non-empty value in the backend. */
  async envStatus(names: string[]): Promise<EnvStatus> {
    if (names.length === 0) return {};
    if (isTauri) return invoke<EnvStatus>("chat_env_status", { names });
    return request<EnvStatus>("/api/env-status", {
      method: "POST",
      body: JSON.stringify({ names }),
    });
  },

  /** Ask an OpenAI-compatible endpoint for its model list. */
  async listRemoteModels(input: {
    baseUrl: string;
    apiKey?: string;
    providerId?: string;
  }): Promise<ProviderModel[]> {
    const payload = isTauri
      ? await invoke<{ models: ProviderModel[] }>("chat_list_remote_models", input)
      : await request<{ models: ProviderModel[] }>("/api/models/list", {
          method: "POST",
          body: JSON.stringify(input),
        });
    return payload.models ?? [];
  },

  async saveAppearance(appearance: AppearanceInput): Promise<SettingsView> {
    if (isTauri) return invoke("chat_appearance", { ...appearance });
    return request("/api/appearance", {
      method: "POST",
      body: JSON.stringify(appearance),
    });
  },

  async appsList(): Promise<AppListPayload> {
    if (isTauri) return invoke<AppListPayload>("apps_list");
    return request<AppListPayload>("/api/apps");
  },

  async appsGet(key: string): Promise<AppSummary> {
    if (isTauri) return invoke<AppSummary>("apps_get", { key });
    return request<AppSummary>("/api/apps/get", {
      method: "POST",
      body: JSON.stringify({ key }),
    });
  },

  async appsStart(key: string): Promise<AppSummary> {
    if (isTauri) return invoke<AppSummary>("apps_start", { key });
    return request<AppSummary>("/api/apps/start", {
      method: "POST",
      body: JSON.stringify({ key }),
    });
  },

  async appsStop(key: string): Promise<AppSummary> {
    if (isTauri) return invoke<AppSummary>("apps_stop", { key });
    return request<AppSummary>("/api/apps/stop", {
      method: "POST",
      body: JSON.stringify({ key }),
    });
  },

  async appsOpen(key: string): Promise<AppOpenRecord> {
    if (isTauri) return invoke<AppOpenRecord>("apps_open", { key });
    return request<AppOpenRecord>("/api/apps/open", {
      method: "POST",
      body: JSON.stringify({ key }),
    });
  },

  /** Closing the right pane never stops the app runtime. */
  async appsClose(key: string): Promise<void> {
    if (isTauri) {
      await invoke("apps_close", { key });
      return;
    }
    await request("/api/apps/close", {
      method: "POST",
      body: JSON.stringify({ key }),
    });
  },

  async appsInstallZip(
    data: string,
    taskId?: number,
  ): Promise<AppSummary> {
    if (isTauri) {
      return invoke<AppSummary>("apps_install_zip", { data, taskId });
    }
    return request<AppSummary>("/api/apps/install-zip", {
      method: "POST",
      body: JSON.stringify({ data, taskId }),
    });
  },

  async appsExportZip(key: string): Promise<AppExportResult> {
    if (isTauri) {
      return invoke<AppExportResult>("apps_export_zip", { key });
    }
    const payload = await request<AppExportBytes>("/api/apps/export-zip", {
      method: "POST",
      body: JSON.stringify({ key }),
    });
    downloadBase64Zip(payload.fileName, payload.data);
    return { key, fileName: payload.fileName, destination: payload.fileName };
  },

  async appsUninstall(
    key: string,
    purgeData = false,
  ): Promise<AppSummary> {
    if (isTauri) {
      return invoke<AppSummary>("apps_uninstall", { key, purgeData });
    }
    return request<AppSummary>("/api/apps/uninstall", {
      method: "POST",
      body: JSON.stringify({ key, purgeData }),
    });
  },

  async appsSendMessage(
    key: string,
    text: string,
    markdown?: string,
    metadata?: Record<string, unknown>,
  ): Promise<AppMessageRecord> {
    if (isTauri) {
      return invoke<AppMessageRecord>("apps_send_message", {
        key,
        text,
        markdown,
        metadata,
      });
    }
    return request<AppMessageRecord>("/api/apps/send-message", {
      method: "POST",
      body: JSON.stringify({ key, text, markdown, metadata }),
    });
  },

  /** Whether the desktop app launches at OS login. False in the web shell. */
  async getAutostart(): Promise<boolean> {
    if (isTauri) return invoke<boolean>("chat_autostart_enabled");
    return false;
  },

  /** Toggle the OS login item; returns the state the OS reports. */
  async setAutostart(enabled: boolean): Promise<boolean> {
    if (isTauri) {
      return invoke<boolean>("chat_set_autostart", { enabled });
    }
    throw new Error("Autostart is only available in the desktop app");
  },

  /** The registered desktop screenshot accelerator; null in the web shell. */
  async getScreenshotShortcut(): Promise<string | null> {
    if (!isTauri) return null;
    try {
      return await invoke<string>("get_screenshot_shortcut");
    } catch {
      return null;
    }
  },

  /** Register and persist a new screenshot hotkey. Rejects a taken combo. */
  async setScreenshotShortcut(shortcut: string): Promise<string> {
    if (!isTauri) throw new Error("Screenshot shortcuts require the desktop app");
    return invoke<string>("set_screenshot_shortcut", { shortcut });
  },

  /** Stop listening while the settings row records a combination. */
  async suspendScreenshotShortcut(): Promise<void> {
    if (!isTauri) return;
    await invoke("suspend_screenshot_shortcut");
  },

  /** Re-arm the stored hotkey after recording ends. */
  async resumeScreenshotShortcut(): Promise<void> {
    if (!isTauri) return;
    await invoke("resume_screenshot_shortcut");
  },

  async subscribe(
    onEvent: (event: ChatEvent) => void,
    onStatus?: (status: "open" | "reconnecting") => void,
  ): Promise<() => void> {
    if (isTauri) {
      const unlisten = await listen<ChatEvent>("chat-event", (event) => {
        onEvent(event.payload);
      });
      onStatus?.("open");
      return unlisten;
    }

    let closed = false;
    let source: EventSource | null = null;

    const open = () => {
      if (closed) return;
      source = new EventSource("/api/events");
      source.onopen = () => onStatus?.("open");
      source.onerror = () => onStatus?.("reconnecting");
      source.onmessage = (message) => {
        if (!message.data) return;
        try {
          onEvent(JSON.parse(message.data) as ChatEvent);
        } catch {
          // Ignore malformed events.
        }
      };
    };

    open();
    return () => {
      closed = true;
      source?.close();
    };
  },
};
