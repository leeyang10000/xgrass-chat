import { HarnessError } from './errors';
import { HarnessClient } from './harnessClient';
import { JsonObject } from './json';
import {
  NodeMeta,
  ProviderModel,
  providerModelFromJson,
  providerModelToJson,
  ProvidersPayload,
  providersFromJson,
} from './models';
import { NodeSession } from './session';

export interface SettingsCallbacks {
  onAuthFailure: (session: NodeSession, error: HarnessError) => void;
  onMetaChanged?: (session: NodeSession, meta: NodeMeta) => void;
}

/**
 * Node settings / providers / capabilities API facade. Each call is bound to
 * the current session generation; stale responses throw `stale_connection`
 * and never write another node's values.
 */
export class SettingsRepository {
  private readonly currentSession: () => NodeSession | null;
  private readonly isCurrent: (session: NodeSession) => boolean;
  private readonly callbacks: SettingsCallbacks;

  constructor(deps: {
    currentSession: () => NodeSession | null;
    isSessionCurrent: (session: NodeSession) => boolean;
    onAuthFailure: (session: NodeSession, error: HarnessError) => void;
    onMetaChanged?: (session: NodeSession, meta: NodeMeta) => void;
  }) {
    this.currentSession = deps.currentSession;
    this.isCurrent = deps.isSessionCurrent;
    this.callbacks = {
      onAuthFailure: deps.onAuthFailure,
      onMetaChanged: deps.onMetaChanged,
    };
  }

  private async call<T>(
    block: (session: NodeSession, client: HarnessClient) => Promise<T>,
  ): Promise<T> {
    const session = this.currentSession();
    if (!session) {
      throw new HarnessError('尚未连接节点', { code: 'not_connected', source: 'CLIENT' });
    }
    const gen = session.ref.generation;
    try {
      const result = await block(session, session.client);
      if (!this.isCurrent(session) || session.ref.generation !== gen) {
        throw new HarnessError('节点已切换，响应已丢弃', {
          code: 'stale_connection',
          stale: true,
          aborted: true,
          source: 'CLIENT',
        });
      }
      return result;
    } catch (error) {
      if (error instanceof HarnessError && error.isNodeAuthRejected && this.isCurrent(session)) {
        this.callbacks.onAuthFailure(session, error);
      }
      throw error;
    }
  }

  async getSettings(): Promise<JsonObject> {
    return this.call(async (_, client) => (await client.getJson('/api/settings')) ?? {});
  }

  async getMetaPayload(): Promise<JsonObject> {
    return this.call(async (_, client) => {
      const payload = await client.getJson('/api/meta');
      if (!payload) throw new HarnessError('节点 meta 响应为空', { code: 'invalid_meta' });
      return payload;
    });
  }

  async getMeta(): Promise<NodeMeta> {
    return this.call(async (session, client) => validateMetaForSession(await client.fetchMeta(), session));
  }

  async getProviders(): Promise<ProvidersPayload> {
    return this.call(async (_, client) => providersFromJson((await client.getJson('/api/providers')) ?? {}));
  }

  async saveProvider(provider: JsonObject): Promise<ProvidersPayload> {
    return this.call(async (_, client) => providersFromJson((await client.postJson('/api/providers', provider)) ?? {}));
  }

  async deleteProvider(id: string): Promise<ProvidersPayload> {
    return this.call(async (_, client) =>
      providersFromJson((await client.deleteJson(`/api/providers/${encodeURIComponent(id)}`)) ?? {}),
    );
  }

  async selectModel(provider: string, model: string): Promise<ProvidersPayload> {
    return this.call(async (_, client) =>
      providersFromJson((await client.postJson('/api/providers/select', { provider, model })) ?? {}),
    );
  }

  async setWorkerModels(models: unknown[]): Promise<ProvidersPayload> {
    return this.call(async (_, client) =>
      providersFromJson((await client.postJson('/api/providers/worker-models', { models })) ?? {}),
    );
  }

  async listRemoteModels(
    baseUrl: string,
    apiKey: string | null,
    providerId: string | null,
  ): Promise<ProviderModel[]> {
    return this.call(async (_, client) => {
      const body: JsonObject = { baseUrl };
      if (apiKey && apiKey.trim()) body.apiKey = apiKey.trim();
      if (providerId) body.providerId = providerId;
      const payload = (await client.postJson('/api/models/list', body)) ?? {};
      const models = Array.isArray(payload.models) ? payload.models : [];
      return models
        .filter((item): item is JsonObject => Boolean(item) && typeof item === 'object')
        .map(providerModelFromJson);
    });
  }

  async envStatus(names: string[]): Promise<Record<string, boolean>> {
    return this.call(async (_, client) => {
      if (!names.length) return {};
      const payload = (await client.postJson('/api/env-status', { names })) ?? {};
      const out: Record<string, boolean> = {};
      for (const [key, value] of Object.entries(payload)) {
        out[key] = value === true || value === 'true';
      }
      return out;
    });
  }

  async applyAppearance(body: JsonObject): Promise<JsonObject> {
    return this.call(async (_, client) =>
      (await client.postJson('/api/appearance', body)) ?? {},
    );
  }

  async applySettings(body: JsonObject): Promise<JsonObject> {
    return this.call(async (_, client) =>
      (await client.postJson('/api/settings', body)) ?? {},
    );
  }

  async clearBrowserProfile(): Promise<JsonObject> {
    return this.call(async (_, client) =>
      (await client.postJson('/api/browser-profile/clear', {})) ?? {},
    );
  }

  async checkCua(): Promise<JsonObject | null> {
    return this.call(async (_, client) => client.postJson('/api/cua/check', {}));
  }

  async revokeCua(): Promise<JsonObject | null> {
    return this.call(async (_, client) => client.postJson('/api/cua/revoke', {}));
  }

  async saveMcp(server: JsonObject): Promise<NodeMeta> {
    return this.call(async (session, client) => {
      const payload = await client.postJson('/api/mcp', server);
      if (!payload) throw new HarnessError('MCP 响应为空', { code: 'invalid_response' });
      const meta = validateMetaForSession(validateMetaPayload(payload), session);
      this.callbacks.onMetaChanged?.(session, meta);
      return meta;
    });
  }

  async toggleMcp(name: string, enabled: boolean): Promise<NodeMeta> {
    return this.call(async (session, client) => {
      const payload = await client.postJson('/api/mcp/toggle', { name, enabled });
      if (!payload) throw new HarnessError('MCP 响应为空', { code: 'invalid_response' });
      const meta = validateMetaForSession(validateMetaPayload(payload), session);
      this.callbacks.onMetaChanged?.(session, meta);
      return meta;
    });
  }

  async deleteMcp(name: string): Promise<NodeMeta> {
    return this.call(async (session, client) => {
      const payload = await client.deleteJson(`/api/mcp/${encodeURIComponent(name)}`);
      if (!payload) throw new HarnessError('MCP 响应为空', { code: 'invalid_response' });
      const meta = validateMetaForSession(validateMetaPayload(payload), session);
      this.callbacks.onMetaChanged?.(session, meta);
      return meta;
    });
  }

  async createSkill(
    name: string,
    description?: string | null,
    content?: string | null,
  ): Promise<NodeMeta> {
    return this.call(async (session, client) => {
      const body: JsonObject = { name };
      if (description && description.trim()) body.description = description.trim();
      if (content && content.trim()) body.content = content;
      const payload = await client.postJson('/api/skills', body);
      if (!payload) throw new HarnessError('技能响应为空', { code: 'invalid_response' });
      const meta = validateMetaForSession(validateMetaPayload(payload), session);
      this.callbacks.onMetaChanged?.(session, meta);
      return meta;
    });
  }

  async toggleSkill(name: string, disabled: boolean): Promise<NodeMeta> {
    return this.call(async (session, client) => {
      const payload = await client.postJson('/api/skills/toggle', { name, disabled });
      if (!payload) throw new HarnessError('技能响应为空', { code: 'invalid_response' });
      const meta = validateMetaForSession(validateMetaPayload(payload), session);
      this.callbacks.onMetaChanged?.(session, meta);
      return meta;
    });
  }
}

export function validateMetaPayload(payload: JsonObject): NodeMeta {
  const protocol = payload.protocol_version;
  if (protocol !== 1) {
    throw new HarnessError(`节点协议版本不兼容：需要 1，节点返回 ${String(protocol ?? '')}`, {
      code: 'protocol_mismatch',
    });
  }
  const harnessId = typeof payload.harness_id === 'string' ? payload.harness_id : '';
  if (!harnessId) throw new HarnessError('节点 meta 缺少 harness_id', { code: 'invalid_meta' });
  const capsObj =
    payload.capabilities && typeof payload.capabilities === 'object' && !Array.isArray(payload.capabilities)
      ? (payload.capabilities as JsonObject)
      : {};
  const capabilities: Record<string, boolean> = {};
  for (const [key, value] of Object.entries(capsObj)) {
    capabilities[key] = value === true || value === 'true';
  }
  const strVal = (key: string) => (typeof payload[key] === 'string' ? (payload[key] as string) : '');
  return {
    harnessId,
    protocolVersion: 1,
    capabilities,
    provider: strVal('provider'),
    model: strVal('model'),
    workdir: strVal('workdir'),
    thinking: strVal('thinking'),
    permission: strVal('permission'),
    schedules: typeof payload.schedules === 'number' ? payload.schedules : 0,
    raw: payload,
  };
}

function validateMetaForSession(meta: NodeMeta, session: NodeSession): NodeMeta {
  if (meta.harnessId !== session.ref.harnessId) {
    throw new HarnessError('节点响应身份与当前会话不匹配', { code: 'identity_mismatch' });
  }
  return meta;
}
