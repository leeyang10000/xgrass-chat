#!/usr/bin/env node
/**
 * Regenerate the provider/model directory from the harness sources.
 *
 * Provider-level facts (`env`, `defaultBaseURL`, `baseURLEnv`) come from
 * deepseek-harness `provider-data.generated.ts`; per-model facts (`baseUrl`,
 * `api`, `reasoning`) come from the same `@earendil-works/pi-ai` catalog that
 * harness resolves requests with. The two layers are what lets a route with no
 * provider-level URL (opencode-go, opencode, typesafe, …) still send to the
 * model's own endpoint.
 *
 * Outputs (all generated, never edited by hand):
 *   ui/src/components/models/providerCatalog.generated.ts
 *   ui/src/components/models/providerModels.generated.ts
 *   crates/xgrass-core/src/provider_catalog.json
 *   android/app/src/main/java/com/xgrass/chat/data/ProviderCatalog.generated.kt
 *   ios/XgrassChat/Data/ProviderCatalog.generated.swift
 *
 * Usage:
 *   node ui/scripts/sync-provider-catalog.mjs [--harness <dir>] [--pi-ai-data <dir>]
 *
 * `--harness` defaults to a sibling `deepseek-harness` checkout. `--pi-ai-data`
 * defaults to the pi-ai package inside the harness or this UI's node_modules;
 * set `XGRASS_PI_AI_DATA_DIR` or pass the flag when the package lives elsewhere
 * (for example an `npm pack` extraction).
 */

import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(SCRIPT_DIR, "..", "..");
const UI_DIR = join(REPO_ROOT, "ui");
const MODELS_DIR = join(UI_DIR, "src", "components", "models");
const CORE_SRC_DIR = join(REPO_ROOT, "crates", "xgrass-core", "src");

/** pi-ai thinking levels in escalation order; mirrors DSH `THINKING_LEVELS`. */
const THINKING_LEVELS = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/** Display names for the levels the picker offers. */
const THINKING_LEVEL_NAMES = {
  off: "Off",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "XHigh",
  max: "Max",
};

/**
 * Selectable reasoning levels, mirroring DSH `getSupportedThinkingLevels`.
 *
 * A `null` mapping marks a level unsupported; `xhigh`/`max` exist only when the
 * map names them, while the five base levels default to supported. A model
 * without reasoning offers none: omitting `reasoning` is how the catalog says
 * the effort control does not exist.
 * @param entry - one pi-ai chat model.
 * @returns the levels the picker offers, in escalation order.
 */
function supportedThinkingLevels(entry) {
  if (!entry.reasoning) return [];
  const map = entry.thinkingLevelMap ?? {};
  return THINKING_LEVELS.filter((level) => {
    const mapped = map[level];
    if (mapped === null) return false;
    if (level === "xhigh" || level === "max") return mapped !== undefined;
    return true;
  });
}

/**
 * The catalog `reasoning` field for one pi-ai entry, or undefined when the
 * model does not reason. `wire` keeps the protocol spelling the map names and
 * is omitted when it equals the id; a null `off` mapping declares the protocol's
 * own off state, which sends no value.
 * @param entry - one pi-ai chat model.
 * @returns the selectable efforts and the implied default, or undefined.
 */
function catalogReasoning(entry) {
  const levels = supportedThinkingLevels(entry);
  if (levels.length === 0) return undefined;
  const map = entry.thinkingLevelMap ?? {};
  const efforts = levels.map((level) => {
    const effort = { id: level, name: THINKING_LEVEL_NAMES[level] ?? level };
    const mapped = map[level];
    if (typeof mapped === "string" && mapped !== level) effort.wire = mapped;
    return effort;
  });
  return {
    efforts,
    ...(levels.includes("off") ? { defaultEffort: "off" } : {}),
  };
}

/** Chinese display names kept from the hand-aligned catalog. */
const DISPLAY_NAMES = {
  "amazon-bedrock": "Amazon Bedrock",
  "ant-ling": "Ant Ling",
  anthropic: "Anthropic",
  azure: "Azure OpenAI",
  baseten: "Baseten",
  cerebras: "Cerebras",
  "cloudflare-ai-gateway": "Cloudflare AI Gateway",
  "cloudflare-workers-ai": "Cloudflare Workers AI",
  deepseek: "DeepSeek",
  fireworks: "Fireworks AI",
  "github-copilot": "GitHub Copilot",
  google: "Google Gemini",
  "google-vertex": "Google Vertex AI",
  groq: "Groq",
  huggingface: "Hugging Face",
  "kimi-coding": "Kimi Coding",
  meta: "Meta",
  minimax: "MiniMax",
  "minimax-cn": "MiniMax（中国）",
  mistral: "Mistral",
  moonshotai: "Moonshot AI",
  "moonshotai-cn": "Moonshot AI（中国）",
  nvidia: "NVIDIA",
  openai: "OpenAI",
  "openai-codex": "OpenAI Codex",
  opencode: "opencode",
  "opencode-go": "opencode-go",
  openrouter: "OpenRouter",
  "qwen-token-plan": "Qwen Token Plan",
  "qwen-token-plan-cn": "Qwen Token Plan（中国）",
  "qwen-token-plan-individual": "Qwen Token Plan（个人）",
  "qwen-token-plan-individual-cn": "Qwen Token Plan（个人·中国）",
  radius: "Radius",
  together: "Together AI",
  typesafe: "Typesafe",
  "vercel-ai-gateway": "Vercel AI Gateway",
  xai: "xAI",
  xiaomi: "Xiaomi",
  "xiaomi-token-plan-ams": "Xiaomi Token Plan（AMS）",
  "xiaomi-token-plan-cn": "Xiaomi Token Plan（中国）",
  "xiaomi-token-plan-sgp": "Xiaomi Token Plan（SGP）",
  zai: "Z.ai",
  "zai-coding-cn": "Z.ai Coding（中国）",
};

function fail(message) {
  console.error(`sync-provider-catalog: ${message}`);
  process.exit(1);
}

function parseArgs(argv) {
  const options = { harness: null, piAiData: null };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    const value = argv[index + 1];
    if (flag === "--harness") {
      if (!value) fail("--harness needs a directory");
      options.harness = value;
      index += 1;
    } else if (flag === "--pi-ai-data") {
      if (!value) fail("--pi-ai-data needs a directory");
      options.piAiData = value;
      index += 1;
    } else {
      fail(`unknown argument: ${flag}`);
    }
  }
  return options;
}

function isDirectory(path) {
  return Boolean(path) && existsSync(path);
}

/**
 * Extract and evaluate the plain object literal of `PROVIDER_DATA`. The source
 * file is TypeScript, but the exported value itself is JSON-shaped.
 */
function readProviderData(path) {
  const source = readFileSync(path, "utf8");
  const marker = "export const PROVIDER_DATA";
  const markerAt = source.indexOf(marker);
  if (markerAt < 0) fail(`PROVIDER_DATA not found in ${path}`);
  const start = source.indexOf("{", source.indexOf("=", markerAt));
  if (start < 0) fail(`PROVIDER_DATA object not found in ${path}`);

  let depth = 0;
  let quote = "";
  let escaped = false;
  let end = -1;
  for (let index = start; index < source.length; index += 1) {
    const char = source[index];
    if (quote) {
      if (escaped) escaped = false;
      else if (char === "\\") escaped = true;
      else if (char === quote) quote = "";
      continue;
    }
    if (char === "'" || char === '"' || char === "`") {
      quote = char;
      continue;
    }
    if (char === "{") depth += 1;
    else if (char === "}") {
      depth -= 1;
      if (depth === 0) {
        end = index;
        break;
      }
    }
  }
  if (end < 0) fail(`unterminated PROVIDER_DATA object in ${path}`);

  const literal = source.slice(start, end + 1);
  // eslint-disable-next-line no-new-func
  const data = new Function(`"use strict"; return (${literal});`)();
  return data;
}

/** Read every `dist/providers/data/*.json` chat entry, keyed by model id. */
function readPiAiModels(dataDir) {
  const providers = {};
  for (const fileName of readdirSync(dataDir)) {
    if (!fileName.endsWith(".json") || fileName.startsWith(".")) continue;
    const providerId = fileName.slice(0, -".json".length);
    const payload = JSON.parse(readFileSync(join(dataDir, fileName), "utf8"));
    const models = new Map();
    for (const group of Object.values(payload)) {
      if (!group || typeof group !== "object") continue;
      for (const entry of Object.values(group)) {
        if (!entry || entry.type !== "chat") continue;
        const id = String(entry.id ?? "").trim();
        if (!id) continue;
        models.set(id, {
          id,
          name: String(entry.name ?? "").trim() || id,
          baseUrl: String(entry.baseUrl ?? "").trim(),
          api: String(entry.api ?? "").trim(),
          contextWindow: Number.isFinite(Number(entry.contextWindow))
            ? Number(entry.contextWindow)
            : undefined,
          maxTokens: Number.isFinite(Number(entry.maxTokens))
            ? Number(entry.maxTokens)
            : undefined,
          reasoning: catalogReasoning(entry),
        });
      }
    }
    providers[providerId] = [...models.values()].sort((left, right) =>
      left.id < right.id ? -1 : left.id > right.id ? 1 : 0,
    );
  }
  return providers;
}

function locatePiAiData(explicit, harnessDir) {
  const candidates = [
    explicit,
    process.env.XGRASS_PI_AI_DATA_DIR,
    join(UI_DIR, "node_modules", "@earendil-works", "pi-ai", "dist", "providers", "data"),
    join(harnessDir, "node_modules", "@earendil-works", "pi-ai", "dist", "providers", "data"),
    join(
      harnessDir,
      "packages",
      "llm",
      "llm-pi-ai",
      "node_modules",
      "@earendil-works",
      "pi-ai",
      "dist",
      "providers",
      "data",
    ),
  ];
  const found = candidates.find(isDirectory);
  if (!found) {
    fail(
      "pi-ai catalog data not found. Install dependencies in deepseek-harness, " +
        "or pass --pi-ai-data <path-to-@earendil-works/pi-ai/dist/providers/data>.",
    );
  }
  return found;
}

function quote(value) {
  return JSON.stringify(value);
}

function formatStringArray(values, indent) {
  if (values.length === 0) return "[]";
  const lines = values.map((value) => `${indent}  ${quote(value)},`);
  return `[\n${lines.join("\n")}\n${indent}]`;
}

function renderModelCapacity(model) {
  const parts = [];
  if (model.contextWindow !== undefined) parts.push(`contextWindow: ${model.contextWindow}`);
  if (model.maxTokens !== undefined) parts.push(`maxTokens: ${model.maxTokens}`);
  return parts.length === 0 ? "" : `, ${parts.join(", ")}`;
}

function renderReasoning(reasoning) {
  if (!reasoning) return "";
  const efforts = reasoning.efforts
    .map((effort) =>
      `{ id: ${quote(effort.id)}, name: ${quote(effort.name)}${effort.wire === undefined ? "" : `, wire: ${quote(effort.wire)}`} }`,
    )
    .join(", ");
  const defaultEffort =
    reasoning.defaultEffort === undefined
      ? ""
      : `, defaultEffort: ${quote(reasoning.defaultEffort)}`;
  return `, reasoning: { efforts: [${efforts}]${defaultEffort} }`;
}

function renderModelsFile(modelProviders) {
  const blocks = Object.entries(modelProviders).map(([providerId, models]) => {
    const rows = models.map(
      (model) =>
        `    { id: ${quote(model.id)}, name: ${quote(model.name)}, baseUrl: ${quote(
          model.baseUrl,
        )}, api: ${quote(model.api)}${renderModelCapacity(model)}${renderReasoning(model.reasoning)} },`,
    );
    return `  ${quote(providerId)}: [\n${rows.join("\n")}\n  ],`;
  });
  return `/**
 * Built-in chat models from the installed pi-ai catalog, including each
 * model's own endpoint (\`baseUrl\`), wire protocol (\`api\`) and, when the model
 * reasons, the effort levels its picker offers.
 *
 * Generated by \`ui/scripts/sync-provider-catalog.mjs\` from
 * \`@earendil-works/pi-ai\` \`dist/providers/data/*.json\` (entries whose \`type\`
 * is \`chat\`). Do not edit by hand; rerun the script after bumping pi-ai.
 */
export interface CatalogReasoningEffort {
  /** Picker id, one of \`off|minimal|low|medium|high|xhigh|max\`. */
  id: string;
  /** Display label. */
  name: string;
  /** Wire spelling; omitted when it equals \`id\` (a \`null\` map value sends none). */
  wire?: string;
}

export interface CatalogReasoning {
  /** Selectable levels in escalation order. */
  efforts: CatalogReasoningEffort[];
  /** The level a request naming none runs at; \`off\` when the model supports it. */
  defaultEffort?: string;
}

export interface CatalogModel {
  id: string;
  name: string;
  /** \`""\` means the model has no catalog endpoint of its own. */
  baseUrl: string;
  /** Wire protocol, such as \`openai-completions\` or \`anthropic-messages\`. */
  api: string;
  /** Maximum combined request and response context, when known. */
  contextWindow?: number;
  /** Maximum output tokens, when known. */
  maxTokens?: number;
  /** Absent means the model offers no reasoning effort. */
  reasoning?: CatalogReasoning;
}

export const BUILTIN_PROVIDER_MODELS: Record<string, CatalogModel[]> = {
${blocks.join("\n")}
};
`;
}

function renderProviderCatalogFile(providerRecords) {
  const blocks = providerRecords.map((provider) => {
    return `  {
    id: ${quote(provider.id)},
    displayName: ${quote(provider.displayName)},
    baseUrl: ${quote(provider.baseUrl)},
    env: ${formatStringArray(provider.env, "    ")},
    baseUrlEnv: ${formatStringArray(provider.baseUrlEnv, "    ")},
    models: BUILTIN_PROVIDER_MODELS[${quote(provider.id)}] ?? [],
  },`;
  });
  return `/**
 * Provider directory generated from deepseek-harness \`PROVIDER_DATA\` and the
 * installed pi-ai catalog.
 *
 * A provider-level \`baseUrl\` may be empty even when the route is sendable:
 * harness resolves the request URL per model (\`model.baseUrl\`), and the models
 * below carry those endpoints. Generated by
 * \`ui/scripts/sync-provider-catalog.mjs\`; do not edit by hand.
 */
import { BUILTIN_PROVIDER_MODELS } from "./providerModels.generated.ts";
import type { CatalogModel } from "./providerModels.generated.ts";

export interface CatalogProvider {
  id: string;
  displayName: string;
  /** \`""\` means no provider-level endpoint; see each model's \`baseUrl\`. */
  baseUrl: string;
  /** Environment variables checked for the API key, in lookup order. */
  env: string[];
  /** Environment variables the provider uses to build its endpoint. */
  baseUrlEnv: string[];
  /** Built-in chat models; empty means the catalog ships no chat model. */
  models: CatalogModel[];
}

export const PROVIDER_CATALOG: CatalogProvider[] = [
${blocks.join("\n")}
];
`;
}

function renderRustJson(providerRecords) {
  const providers = {};
  for (const provider of providerRecords) {
    const models = {};
    for (const model of provider.models) models[model.id] = model;
    providers[provider.id] = {
      id: provider.id,
      displayName: provider.displayName,
      baseUrl: provider.baseUrl,
      env: provider.env,
      baseUrlEnv: provider.baseUrlEnv,
      models,
    };
  }
  return `${JSON.stringify({ providers }, null, 2)}\n`;
}

function indexRows(providerRecords) {
  return [...providerRecords]
    .map((provider) => ({
      id: provider.id,
      displayName: provider.displayName,
      baseUrl: provider.baseUrl,
      env: provider.env,
      baseUrlEnv: provider.baseUrlEnv,
    }))
    .sort((left, right) => {
      const byName = left.displayName.localeCompare(right.displayName, "en");
      return byName !== 0 ? byName : left.id.localeCompare(right.id, "en");
    });
}

function ktString(value) {
  return JSON.stringify(String(value ?? "")).replaceAll("$", "\\$");
}

function ktList(items) {
  if (!items?.length) return "emptyList()";
  return `listOf(${items.map(ktString).join(", ")})`;
}

function swString(value) {
  return JSON.stringify(String(value ?? ""));
}

function swList(items) {
  if (!items?.length) return "[]";
  return `[${items.map(swString).join(", ")}]`;
}

function renderKotlinCatalog(providerRecords) {
  const entries = indexRows(providerRecords)
    .map(
      (row) => `        CatalogProviderEntry(
            id = ${ktString(row.id)},
            displayName = ${ktString(row.displayName)},
            baseUrl = ${ktString(row.baseUrl)},
            env = ${ktList(row.env)},
            baseUrlEnv = ${ktList(row.baseUrlEnv)},
        ),`,
    )
    .join("\n");
  return `package com.xgrass.chat.data

/**
 * Slim provider directory for the add-provider picker.
 * Generated from crates/xgrass-core/src/provider_catalog.json; do not edit by hand.
 * Regenerated by \`node ui/scripts/sync-provider-catalog.mjs\`.
 */
data class CatalogProviderEntry(
    val id: String,
    val displayName: String,
    val baseUrl: String = "",
    val env: List<String> = emptyList(),
    val baseUrlEnv: List<String> = emptyList(),
) {
    val fetchesRemote: Boolean get() = id == "opencode-go"
}

object ProviderCatalog {
    val all: List<CatalogProviderEntry> = listOf(
${entries}
    )

    fun byId(id: String): CatalogProviderEntry? = all.firstOrNull { it.id == id.trim() }

    fun available(taken: Collection<String>): List<CatalogProviderEntry> {
        val used = taken.toSet()
        return all.filter { it.id !in used }
    }
}
`;
}

function renderSwiftCatalog(providerRecords) {
  const entries = indexRows(providerRecords)
    .map(
      (row) => `        CatalogProviderEntry(
            id: ${swString(row.id)},
            displayName: ${swString(row.displayName)},
            baseUrl: ${swString(row.baseUrl)},
            env: ${swList(row.env)},
            baseUrlEnv: ${swList(row.baseUrlEnv)}
        ),`,
    )
    .join("\n");
  return `import Foundation

/// Slim provider directory for the add-provider picker.
/// Generated from crates/xgrass-core/src/provider_catalog.json; do not edit by hand.
/// Regenerated by \`node ui/scripts/sync-provider-catalog.mjs\`.
struct CatalogProviderEntry: Equatable, Identifiable, Sendable {
    let id: String
    let displayName: String
    let baseUrl: String
    let env: [String]
    let baseUrlEnv: [String]
    var fetchesRemote: Bool { id == "opencode-go" }
}

enum ProviderCatalog {
    static let all: [CatalogProviderEntry] = [
${entries}
    ]

    static func byId(_ id: String) -> CatalogProviderEntry? {
        let key = id.trimmingCharacters(in: .whitespacesAndNewlines)
        return all.first { $0.id == key }
    }

    static func available(taken: Set<String>) -> [CatalogProviderEntry] {
        all.filter { !taken.contains($0.id) }
    }
}
`;
}

function main() {
  const options = parseArgs(process.argv.slice(2));
  const harnessDir = resolve(options.harness ?? join(REPO_ROOT, "..", "deepseek-harness"));
  const providerDataSource = join(
    harnessDir,
    "packages",
    "llm",
    "llm-pi-ai",
    "src",
    "provider-data.generated.ts",
  );
  if (!existsSync(providerDataSource)) {
    fail(`harness provider data not found: ${providerDataSource}`);
  }
  const piAiData = locatePiAiData(options.piAiData, harnessDir);

  const providerData = readProviderData(providerDataSource);
  const modelProviders = readPiAiModels(piAiData);

  const providerRecords = Object.entries(providerData)
    .sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0))
    .map(([id, data]) => ({
      id,
      displayName: DISPLAY_NAMES[id] ?? id,
      baseUrl: String(data.defaultBaseURL ?? "").trim(),
      env: [...(data.env ?? [])],
      baseUrlEnv: [...(data.baseURLEnv ?? [])],
      models: modelProviders[id] ?? [],
    }));

  const unknownProviders = Object.keys(modelProviders).filter(
    (id) => !providerRecords.some((provider) => provider.id === id),
  );
  if (unknownProviders.length > 0) {
    fail(
      `pi-ai ships providers absent from harness PROVIDER_DATA: ${unknownProviders.join(", ")}`,
    );
  }

  writeFileSync(
    join(MODELS_DIR, "providerModels.generated.ts"),
    renderModelsFile(modelProviders),
  );
  writeFileSync(
    join(MODELS_DIR, "providerCatalog.generated.ts"),
    renderProviderCatalogFile(providerRecords),
  );
  writeFileSync(
    join(CORE_SRC_DIR, "provider_catalog.json"),
    renderRustJson(providerRecords),
  );
  writeFileSync(
    join(
      REPO_ROOT,
      "android",
      "app",
      "src",
      "main",
      "java",
      "com",
      "xgrass",
      "chat",
      "data",
      "ProviderCatalog.generated.kt",
    ),
    renderKotlinCatalog(providerRecords),
  );
  writeFileSync(
    join(REPO_ROOT, "ios", "XgrassChat", "Data", "ProviderCatalog.generated.swift"),
    renderSwiftCatalog(providerRecords),
  );

  const modelCount = providerRecords.reduce(
    (total, provider) => total + provider.models.length,
    0,
  );
  const withModelUrl = providerRecords.filter((provider) =>
    provider.models.some((model) => model.baseUrl),
  ).length;
  console.log(
    `synced ${providerRecords.length} providers, ${modelCount} chat models ` +
      `(${withModelUrl} routes with per-model endpoints) from ${piAiData}`,
  );
}

main();
