import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppearanceInput,
  AttachmentInput,
  ChatEvent,
  EnvStatus,
  HistoryPayload,
  McpServerInput,
  Meta,
  ProviderInput,
  ProviderModel,
  ProvidersPayload,
  QuestionAnswer,
  ScheduleRecord,
  SettingsInput,
  SettingsView,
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

/** Read picked files into the JSON-safe payload both shells accept. */
export async function toAttachmentInputs(files: File[]): Promise<AttachmentInput[]> {
  return Promise.all(
    files.map(async (file) => ({
      name: file.name,
      data: bytesToBase64(new Uint8Array(await file.arrayBuffer())),
    })),
  );
}

export const transport = {
  kind: isTauri ? "tauri" : "http",
  isTauri,

  async send(text: string, files: File[] = [], now = false): Promise<void> {
    const attachments = await toAttachmentInputs(files);
    if (isTauri) {
      await invoke("chat_send", { text, attachments, now });
      return;
    }
    const data = await request<{ ok?: boolean; error?: string }>("/api/chat", {
      method: "POST",
      body: JSON.stringify({ text, attachments, now }),
    });
    if (data && data.ok === false) throw new Error(data.error || "发送失败");
  },

  /** Interject a message into the active run instead of waiting for it to stop. */
  async steer(text: string, files: File[] = []): Promise<void> {
    const attachments = await toAttachmentInputs(files);
    if (isTauri) {
      await invoke("chat_steer", { text, attachments });
      return;
    }
    const data = await request<{ ok?: boolean; error?: string }>("/api/steer", {
      method: "POST",
      body: JSON.stringify({ text, attachments }),
    });
    if (data && data.ok === false) throw new Error(data.error || "发送失败");
  },

  /** Read an OS-dropped absolute path into base64 for the webview. */
  async readLocalFile(path: string): Promise<{ name: string; data: string }> {
    if (!isTauri) throw new Error("Local file reads require the desktop app");
    return invoke("chat_read_file", { path });
  },

  /** A URL the webview can load for an attachment path from history. */
  attachmentSrc(path: string): string {
    if (!path) return "";
    if (isTauri) return convertFileSrc(path);
    return `/api/attachment?path=${encodeURIComponent(path)}`;
  },

  async abort(): Promise<void> {
    if (isTauri) {
      await invoke("chat_abort");
      return;
    }
    await request("/api/abort", { method: "POST", body: "{}" });
  },

  /** Resolve one pending sandbox escalation from the composer overlay. */
  async answerApproval(requestId: string, allowed: boolean): Promise<void> {
    if (isTauri) {
      await invoke("chat_answer_approval", { requestId, allowed });
      return;
    }
    await request("/api/approval", {
      method: "POST",
      body: JSON.stringify({ requestId, allowed }),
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

  async history(): Promise<HistoryPayload> {
    if (isTauri) return invoke<HistoryPayload>("chat_history");
    return request<HistoryPayload>("/api/history");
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
