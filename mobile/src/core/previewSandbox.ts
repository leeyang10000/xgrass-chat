/** Isolated HTML/SVG preview helpers ported from PreviewSandbox.kt. */
export const PREVIEW_SANDBOX_BASE_URL = 'https://xgrass-html-preview.invalid/';

export function isAllowedPreviewUrl(url: string | null | undefined): boolean {
  const value = (url ?? '').trim();
  if (!value) return false;
  const lower = value.toLowerCase();
  if (lower.startsWith('about:') || lower.startsWith('data:')) return true;
  const withoutHash = value.split('#')[0].replace(/\/+$/, '');
  return withoutHash.toLowerCase() === PREVIEW_SANDBOX_BASE_URL.replace(/\/+$/, '').toLowerCase();
}

export function isBlockedPreviewUrl(url: string | null | undefined): boolean {
  return !isAllowedPreviewUrl(url);
}

export const STORAGE_SHIM =
  "<style>:where(html,body){margin:0}</style><script>(function(){function make(){var d={};return{getItem:function(k){return Object.prototype.hasOwnProperty.call(d,k)?d[k]:null},setItem:function(k,v){d[k]=String(v)},removeItem:function(k){delete d[k]},clear:function(){d={}},key:function(i){return Object.keys(d)[i]||null},get length(){return Object.keys(d).length}}}['localStorage','sessionStorage'].forEach(function(n){try{void window[n].getItem('x')}catch(e){try{Object.defineProperty(window,n,{value:make(),configurable:true})}catch(_){}}})})();</script>";

const HEAD_TAG = /<head[^>]*>/i;

export function withStorageShim(html: string): string {
  const match = HEAD_TAG.exec(html);
  if (match) {
    const at = match.index + match[0].length;
    return html.slice(0, at) + STORAGE_SHIM + html.slice(at);
  }
  return STORAGE_SHIM + html;
}

export interface SandboxDocument {
  html: string;
  /** JavaScript may only run when the isolated local sandbox is verified. */
  allowScripts: boolean;
  baseUrl: string;
}

/**
 * Build a self-contained document for the preview WebView. All network
 * requests are blocked by the host component; relative URLs resolve to the
 * fixed non-resolvable origin. SVG pages never run scripts.
 */
export function buildSandboxDocument(
  source: string,
  kind: 'html' | 'svg',
  options: { allowHtmlScripts?: boolean } = {},
): SandboxDocument {
  const csp = `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:; media-src data:; script-src 'none'; connect-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'">`;
  if (kind === 'svg') {
    const trimmed = source.trim();
    const svg =
      /^<svg[\s>]/i.test(trimmed) || /<svg[\s>]/i.test(trimmed)
        ? source
        : `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="120"><text x="12" y="32" font-size="14">Invalid SVG</text></svg>`;
    return {
      html: `<!doctype html><html><head><meta charset="utf-8">${csp}<meta name="viewport" content="width=device-width,initial-scale=1"><style>html,body{margin:0;background:transparent}svg{max-width:100%;height:auto;display:block;margin:0 auto}</style></head><body>${svg}</body></html>`,
      allowScripts: false,
      baseUrl: PREVIEW_SANDBOX_BASE_URL,
    };
  }
  const cleaned = stripRemoteResourceLoads(source);
  const html = withStorageShim(cleaned);
  const withCsp = HEAD_TAG.test(html)
    ? html.replace(HEAD_TAG, match => `${match}${csp}`)
    : `<!doctype html><html><head>${csp}</head><body>${html}</body></html>`;
  return {
    html: withCsp,
    allowScripts: false,
    baseUrl: PREVIEW_SANDBOX_BASE_URL,
  };
}

/**
 * Remove script tags, inline event handlers, and external resource references
 * when scripts cannot be safely isolated. This is defense in depth alongside
 * WebView network blocking and shared-cookie isolation.
 */
export function stripRemoteResourceLoads(html: string): string {
  return html
    .replace(/<script\b[\s\S]*?<\/script>/gi, '')
    .replace(/\son[a-z]+\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, '')
    .replace(/<meta[^>]+http-equiv\s*=\s*["']?refresh["']?[^>]*>/gi, '')
    .replace(/<(iframe|object|embed|link|base)\b[^>]*>/gi, '')
    .replace(/\s(?:src|href|poster)\s*=\s*(["'])\s*(?:https?:)?\/\/[^"']*\1/gi, ' $1$1');
}

export function buildMarkdownPreviewHtml(markdownHtml: string): string {
  return `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>html,body{margin:0;padding:16px;font-family:-apple-system,sans-serif;line-height:1.55;color:#17241E;background:#FFFFFF}pre{overflow:auto;background:#F1F4F2;padding:12px;border-radius:12px}code{font-family:Menlo,monospace}table{border-collapse:collapse;width:100%}td,th{border:1px solid #DCE4DF;padding:6px}blockquote{margin:0;padding-left:12px;border-left:3px solid #DCE4DF;color:#52635A}img{max-width:100%}</style></head><body>${markdownHtml}</body></html>`;
}
