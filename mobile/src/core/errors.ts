import { JsonObject, strOrNull } from './json';

export type ErrorSource = 'NODE' | 'RELAY_TICKET' | 'NETWORK' | 'TLS' | 'CLIENT' | 'SERVER';
export type RequestPhase =
  | 'DISCOVERY'
  | 'TLS'
  | 'AUTH'
  | 'BUSINESS'
  | 'SSE'
  | 'ATTACHMENT';

export class HarnessError extends Error {
  status: number | null;
  code: string;
  network: boolean;
  aborted: boolean;
  stale: boolean;
  certificate: boolean;
  certificatePem: string | null;
  source: ErrorSource;
  phase: RequestPhase;
  upstreamStatus: number | null;
  upstreamCode: string | null;

  constructor(
    message: string,
    init: Partial<{
      status: number | null;
      code: string;
      network: boolean;
      aborted: boolean;
      stale: boolean;
      certificate: boolean;
      certificatePem: string | null;
      source: ErrorSource;
      phase: RequestPhase;
      upstreamStatus: number | null;
      upstreamCode: string | null;
    }> = {},
  ) {
    super(message);
    this.name = 'HarnessError';
    this.status = init.status ?? null;
    this.code = init.code ?? 'error';
    this.network = init.network ?? false;
    this.aborted = init.aborted ?? false;
    this.stale = init.stale ?? false;
    this.certificate = init.certificate ?? false;
    this.certificatePem = init.certificatePem ?? null;
    this.source = init.source ?? 'NODE';
    this.phase = init.phase ?? 'BUSINESS';
    this.upstreamStatus = init.upstreamStatus ?? null;
    this.upstreamCode = init.upstreamCode ?? null;
  }

  get isNodeAuthRejected(): boolean {
    return (
      this.status === 401 &&
      this.source === 'NODE' &&
      this.code !== 'relay_ticket_failed'
    );
  }

  get isNodeForbidden(): boolean {
    return this.status === 403 && this.source === 'NODE';
  }
}

export class ServerError extends Error {
  status: number | null;
  code: string;
  network: boolean;
  source: string;
  phase: string;

  constructor(
    message: string,
    init: Partial<{
      status: number | null;
      code: string;
      network: boolean;
      source: string;
      phase: string;
    }> = {},
  ) {
    super(message);
    this.name = 'ServerError';
    this.status = init.status ?? null;
    this.code = init.code ?? 'error';
    this.network = init.network ?? false;
    this.source = init.source ?? 'server';
    this.phase = init.phase ?? 'server';
  }
}

export function errorFromPayload(
  status: number,
  statusText: string,
  text: string,
  rawPayload?: unknown,
  phase: RequestPhase = 'BUSINESS',
): HarnessError {
  let payload: JsonObject | null = null;
  if (rawPayload && typeof rawPayload === 'object' && !Array.isArray(rawPayload)) {
    payload = rawPayload as JsonObject;
  } else {
    try {
      const parsed = text ? JSON.parse(text) : null;
      payload = parsed && typeof parsed === 'object' ? (parsed as JsonObject) : null;
    } catch {
      payload = null;
    }
  }
  if (payload) {
    const explicit = strOrNull(payload, 'message');
    if (explicit) {
      return new HarnessError(explicit, {
        status,
        code: strOrNull(payload, 'code') ?? `http_${status}`,
        source: 'NODE',
        phase,
      });
    }
    const legacy = strOrNull(payload, 'error');
    if (legacy) {
      const colon = legacy.indexOf(':');
      const code = colon > 0 ? legacy.slice(0, colon).trim() : `http_${status}`;
      return new HarnessError(legacy, {
        status,
        code: code || `http_${status}`,
        source: 'NODE',
        phase,
      });
    }
  }
  return new HarnessError(text.trim() || statusText || `HTTP ${status}`, {
    status,
    code: `http_${status}`,
    source: 'NODE',
    phase,
  });
}

export function serverErrorFromPayload(
  status: number,
  statusText: string,
  text: string,
  rawPayload?: unknown,
): ServerError {
  let payload: JsonObject | null = null;
  if (rawPayload && typeof rawPayload === 'object' && !Array.isArray(rawPayload)) {
    payload = rawPayload as JsonObject;
  } else {
    try {
      const parsed = text ? JSON.parse(text) : null;
      payload = parsed && typeof parsed === 'object' ? (parsed as JsonObject) : null;
    } catch {
      payload = null;
    }
  }
  const message =
    strOrNull(payload, 'message') ??
    strOrNull(payload, 'error') ??
    (text.trim() || statusText || `HTTP ${status}`);
  const code = strOrNull(payload, 'code') ?? `http_${status}`;
  return new ServerError(message, { status, code });
}

export class AbortedError extends Error {
  constructor(message = 'aborted') {
    super(message);
    this.name = 'AbortedError';
  }
}

export function friendlyError(
  error: unknown,
  t: (key: string, vars?: Record<string, string | number>) => string,
): string {
  if (error instanceof HarnessError) {
    if (error.status === 401) return t('common.unauthorized');
    if (error.status === 403) return t('common.forbidden');
    if (error.status === 404) return t('common.notFound');
    if (error.certificate) return t('apps.certificateFailed');
    if (error.network || error.code === 'network_error') return t('common.networkError');
    return error.message || t('common.unknownError');
  }
  if (error instanceof ServerError) {
    if (error.status === 401) return t('common.unauthorized');
    if (error.status === 403) return t('common.forbidden');
    if (error.network || error.code === 'network_error') return t('common.networkError');
    return error.message || t('common.unknownError');
  }
  if (error instanceof Error) return error.message || t('common.unknownError');
  return t('common.unknownError');
}

export function isAbortError(error: unknown): boolean {
  return (
    error instanceof AbortedError ||
    (error instanceof Error && (error.name === 'AbortError' || error.message === 'aborted')) ||
    (error instanceof HarnessError && error.aborted)
  );
}

