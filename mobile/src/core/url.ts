export interface ParsedBaseUrl {
  scheme: 'http' | 'https';
  host: string;
  hostLower: string;
  port: number;
  /** Path prefix without trailing slash, empty for root. */
  pathPrefix: string;
  origin: string;
  /** Origin + path prefix, without trailing slash. */
  base: string;
}

const BASE_RE = /^(https?):\/\/([^/?#]+)(\/[^?#]*)?(\?[^#]*)?(#.*)?$/i;

export function isLoopbackHost(host: string | null | undefined): boolean {
  const value = (host ?? '').trim().toLowerCase().replace(/^\[|\]$/g, '');
  return (
    value === 'localhost' ||
    value === '127.0.0.1' ||
    value === '::1' ||
    value === '[::1]' ||
    value === '10.0.2.2'
  );
}

export function parseBaseUrl(
  raw: string,
  options: { allowHttp?: boolean; allowPathPrefix?: boolean } = {},
): ParsedBaseUrl {
  const trimmed = raw.trim().replace(/\/+$/, '');
  if (!trimmed) throw new Error('invalid_url');
  if (trimmed.includes('@')) throw new Error('invalid_credentials_in_url');
  const match = BASE_RE.exec(trimmed);
  if (!match) throw new Error('invalid_url');
  const scheme = match[1].toLowerCase() as 'http' | 'https';
  const authority = match[2];
  const pathname = match[3] ?? '';
  const query = match[4];
  const hash = match[5];
  if (query || hash) throw new Error('invalid_url_query_or_fragment');
  let host = authority;
  let port: number;
  const ipv6 = /^\[([^\]]+)\](?::(\d+))?$/.exec(authority);
  if (ipv6) {
    host = ipv6[1];
    port = ipv6[2] ? Number(ipv6[2]) : scheme === 'https' ? 443 : 80;
  } else {
    const colon = authority.lastIndexOf(':');
    if (colon >= 0) {
      host = authority.slice(0, colon);
      const portText = authority.slice(colon + 1);
      if (!/^\d+$/.test(portText)) throw new Error('invalid_port');
      port = Number(portText);
    } else {
      port = scheme === 'https' ? 443 : 80;
    }
  }
  if (!host || /\s/.test(host)) throw new Error('invalid_host');
  if (!Number.isInteger(port) || port <= 0 || port > 65535) {
    throw new Error('invalid_port');
  }
  if (scheme === 'http') {
    if (!(options.allowHttp && isLoopbackHost(host))) {
      throw new Error('insecure_origin');
    }
  }
  const pathPrefix = pathname.replace(/\/+$/, '');
  if (pathPrefix) {
    if (!options.allowPathPrefix) throw new Error('invalid_url_path');
    if (!/^\/(?:[A-Za-z0-9._~!$&'()*+,;=:@%-]+\/?)+$/.test(pathPrefix)) {
      throw new Error('invalid_url_path');
    }
  }
  const hostForUrl =
    host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  const defaultPort = scheme === 'https' ? 443 : 80;
  const portPart = port === defaultPort ? '' : `:${port}`;
  const origin = `${scheme}://${hostForUrl}${portPart}`;
  return {
    scheme,
    host,
    hostLower: host.toLowerCase(),
    port,
    pathPrefix,
    origin,
    base: `${origin}${pathPrefix}`,
  };
}

export function tryParseBaseUrl(
  raw: string,
  options?: { allowHttp?: boolean; allowPathPrefix?: boolean },
): ParsedBaseUrl | null {
  try {
    return parseBaseUrl(raw, options);
  } catch {
    return null;
  }
}

export function normalizeServerUrl(
  raw: string,
  options: { allowHttp?: boolean } = {},
): string {
  return parseBaseUrl(raw, { allowHttp: Boolean(options.allowHttp) }).origin;
}

/**
 * Relay endpoints are restricted to https://chat-nodes.example.com/n/<label>
 * with no query, fragment or userinfo; a path prefix is preserved on every
 * request.
 */
export function validateRelayEndpoint(raw: string | null | undefined): ParsedBaseUrl | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed.toLowerCase().startsWith('https://')) return null;
  if (trimmed.includes('?') || trimmed.includes('#')) return null;
  let parsed: ParsedBaseUrl;
  try {
    parsed = parseBaseUrl(trimmed, { allowPathPrefix: true });
  } catch {
    return null;
  }
  if (
    parsed.scheme !== 'https' ||
    parsed.hostLower !== 'chat-nodes.example.com' ||
    parsed.port !== 443 ||
    !/^\/n\/[A-Za-z0-9._~-]+$/.test(parsed.pathPrefix)
  ) {
    return null;
  }
  return parsed;
}

export function sameOrigin(a: string, b: string): boolean {
  const pa = tryParseBaseUrl(a, { allowPathPrefix: true, allowHttp: true });
  const pb = tryParseBaseUrl(b, { allowPathPrefix: true, allowHttp: true });
  if (!pa || !pb) return false;
  return pa.scheme === pb.scheme && pa.hostLower === pb.hostLower && pa.port === pb.port;
}

export function joinUrl(base: string, path: string): string {
  if (!path.startsWith('/')) return `${base.replace(/\/+$/, '')}/${path}`;
  return `${base.replace(/\/+$/, '')}${path}`;
}

export function encodeQueryComponent(value: string): string {
  return encodeURIComponent(value).replace(/%20/g, '%20');
}

export function appPathPrefixFor(appKey: string): string {
  const [channel, ...rest] = appKey.split(':');
  const id = rest.join(':');
  if (!channel || !id) return '';
  return `/apps/${encodeURIComponent(channel)}/${encodeURIComponent(id)}`;
}
