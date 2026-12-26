import { ServerClient } from './serverClient';
import { validateRelayEndpoint } from './url';
import { ServerError } from './errors';

export interface RelayBinding {
  server: ServerClient;
  harnessId: string;
  keyId: string;
  endpoint: string;
}

interface RelayState {
  sessionId: string;
  token: string;
  renewAtMs: number;
  expiresAtMs: number;
}

/**
 * In-memory remote relay access ticket with single-flight creation/renewal.
 * A failed ticket request never downgrades into a ticket-less request.
 */
export class RelayAccess {
  private readonly binding: RelayBinding;
  private state: RelayState | null = null;
  private inFlight: Promise<string> | null = null;
  private disposed = false;

  constructor(binding: RelayBinding) {
    validateRelayEndpoint(binding.endpoint);
    this.binding = binding;
  }

  get endpoint(): string {
    return this.binding.endpoint;
  }

  get sessionId(): string | null {
    return this.state?.sessionId ?? null;
  }

  private parseTime(raw: string | null | undefined, fallbackMs: number): number {
    if (raw) {
      const parsed = Date.parse(raw);
      if (Number.isFinite(parsed)) return parsed;
    }
    return Date.now() + fallbackMs;
  }

  async ensureToken(now = Date.now()): Promise<string> {
    if (this.disposed) {
      throw new ServerError('中继会话已关闭', { code: 'relay_disposed' });
    }
    const state = this.state;
    if (state && now < state.renewAtMs && now < state.expiresAtMs) {
      return state.token;
    }
    if (this.inFlight) return this.inFlight;
    this.inFlight = this.refresh(state, now).finally(() => {
      this.inFlight = null;
    });
    return this.inFlight;
  }

  private async refresh(existing: RelayState | null, now: number): Promise<string> {
    try {
      if (existing && now < existing.expiresAtMs) {
        const renewed = await this.binding.server.renewRelaySession(existing.sessionId);
        if (this.disposed) {
          await this.binding.server.endRelaySession(renewed.id).catch(() => undefined);
          throw new ServerError('中继会话已关闭', { code: 'relay_disposed' });
        }
        this.state = {
          sessionId: renewed.id || existing.sessionId,
          token: renewed.accessToken,
          renewAtMs: this.parseTime(renewed.renewAfter, 60_000),
          expiresAtMs: this.parseTime(renewed.expiresAt, 300_000),
        };
        return this.state.token;
      }
      const created = await this.binding.server.createRelaySession(
        this.binding.harnessId,
        this.binding.keyId,
      );
      if (this.disposed) {
        await this.binding.server.endRelaySession(created.id).catch(() => undefined);
        throw new ServerError('中继会话已关闭', { code: 'relay_disposed' });
      }
      this.state = {
        sessionId: created.id,
        token: created.accessToken,
        renewAtMs: this.parseTime(created.renewAfter, 60_000),
        expiresAtMs: this.parseTime(created.expiresAt, 300_000),
      };
      return this.state.token;
    } catch (error) {
      if (error instanceof ServerError) throw error;
      throw new ServerError(
        `无法获取远程访问票据：${error instanceof Error ? error.message : String(error)}`,
        { code: 'relay_ticket_failed', network: true },
      );
    }
  }

  /** Invalidate the local ticket after an upstream 401/permission failure. */
  invalidate(): void {
    this.state = null;
  }

  async dispose(): Promise<void> {
    this.disposed = true;
    const state = this.state;
    this.state = null;
    if (state) {
      await this.binding.server.endRelaySession(state.sessionId).catch(() => undefined);
    }
  }
}

export function relayEndpointUsable(endpoint: string | null | undefined): boolean {
  return validateRelayEndpoint(endpoint) != null;
}
