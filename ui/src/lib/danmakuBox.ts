export type DanmakuHit = {
  id: string;
  name: string;
  from: string;
  size: number;
  score: number;
  package: boolean;
  repo: string;
  file: string;
};

export type DanmakuSearchResponse = {
  query: string;
  results: DanmakuHit[];
  suggested?: DanmakuHit | null;
};

const REPO = /^repo\d{3}$/;
const FILE = /^\d{2}\/[a-f0-9]{32}$/i;

export function validDanmakuTarget(repo: string, file: string): boolean {
  return REPO.test(repo) && FILE.test(file);
}

function asHit(raw: unknown): DanmakuHit | null {
  if (!raw || typeof raw !== "object") return null;
  const row = raw as Record<string, unknown>;
  const name = typeof row.name === "string" ? row.name.trim() : "";
  const repo = typeof row.repo === "string" ? row.repo : "";
  const file = typeof row.file === "string" ? row.file : "";
  if (!name || !validDanmakuTarget(repo, file)) return null;
  const size = typeof row.size === "number" && Number.isFinite(row.size) ? Math.max(0, row.size) : 0;
  const score = typeof row.score === "number" && Number.isFinite(row.score) ? Math.max(0, row.score) : 0;
  return {
    id: typeof row.id === "string" && row.id ? row.id : `${repo}/${file}`,
    name,
    from: typeof row.from === "string" && row.from ? row.from : "未知",
    size,
    score,
    package: row.package === true,
    repo,
    file,
  };
}

export function parseDanmakuSearch(raw: unknown): DanmakuSearchResponse {
  const body = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const results = Array.isArray(body.results)
    ? body.results.map(asHit).filter((hit): hit is DanmakuHit => hit !== null)
    : [];
  return {
    query: typeof body.query === "string" ? body.query : "",
    results,
    suggested: asHit(body.suggested),
  };
}

export function formatDanmakuSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "";
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${Math.round(bytes)} B`;
}
