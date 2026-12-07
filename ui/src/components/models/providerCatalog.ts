/**
 * Provider directory copied from the harness `PROVIDER_DATA` catalog. The app
 * still speaks only `openai-completions` at chat time, but the directory is
 * complete so every id (including `amazon-bedrock`) can be declared and its
 * environment fallbacks can be shown.
 */
import type { ProviderModel, ProviderView } from "../../types";
import { BUILTIN_PROVIDER_MODELS } from "./providerModels.generated";

export interface CatalogProvider {
  id: string;
  displayName: string;
  /** `""` means the provider is configured through its environment instead. */
  baseUrl: string;
  /** Environment variables checked for the API key, in lookup order. */
  env: string[];
  /** Environment variables the provider uses to build its endpoint. */
  baseUrlEnv: string[];
  /** Built-in chat model ids; empty means the catalog ships no chat model. */
  models: string[];
}

export const PROVIDER_CATALOG: CatalogProvider[] = [
  {
    id: "amazon-bedrock",
    displayName: "Amazon Bedrock",
    baseUrl: "",
    env: [
      "AWS_BEARER_TOKEN_BEDROCK",
      "AWS_PROFILE",
      "AWS_ACCESS_KEY_ID",
      "AWS_SECRET_ACCESS_KEY",
      "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
      "AWS_CONTAINER_CREDENTIALS_FULL_URI",
      "AWS_WEB_IDENTITY_TOKEN_FILE",
    ],
    baseUrlEnv: ["AWS_REGION", "AWS_DEFAULT_REGION"],
    models: BUILTIN_PROVIDER_MODELS["amazon-bedrock"] ?? [],
  },
  {
    id: "ant-ling",
    displayName: "Ant Ling",
    baseUrl: "https://api.ant-ling.com/v1",
    env: ["ANT_LING_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["ant-ling"] ?? [],
  },
  {
    id: "anthropic",
    displayName: "Anthropic",
    baseUrl: "https://api.anthropic.com",
    env: [
      "ANTHROPIC_AUTH_TOKEN",
      "ANTHROPIC_OAUTH_TOKEN",
      "ANTHROPIC_API_KEY",
      "ANTHROPIC_FEDERATION_RULE_ID",
      "ANTHROPIC_ORGANIZATION_ID",
      "ANTHROPIC_IDENTITY_TOKEN_FILE",
      "ANTHROPIC_SERVICE_ACCOUNT_ID",
      "ANTHROPIC_WORKSPACE_ID",
    ],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["anthropic"] ?? [],
  },
  {
    id: "azure",
    displayName: "Azure OpenAI",
    baseUrl: "",
    env: ["AZURE_OPENAI_API_KEY"],
    baseUrlEnv: ["AZURE_OPENAI_BASE_URL", "AZURE_OPENAI_RESOURCE_NAME"],
    models: BUILTIN_PROVIDER_MODELS["azure"] ?? [],
  },
  {
    id: "baseten",
    displayName: "Baseten",
    baseUrl: "https://inference.baseten.co/v1",
    env: ["BASETEN_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["baseten"] ?? [],
  },
  {
    id: "cerebras",
    displayName: "Cerebras",
    baseUrl: "https://api.cerebras.ai/v1",
    env: ["CEREBRAS_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["cerebras"] ?? [],
  },
  {
    id: "cloudflare-ai-gateway",
    displayName: "Cloudflare AI Gateway",
    baseUrl: "",
    env: ["CLOUDFLARE_API_KEY", "CLOUDFLARE_ACCOUNT_ID", "CLOUDFLARE_GATEWAY_ID"],
    baseUrlEnv: ["CLOUDFLARE_ACCOUNT_ID", "CLOUDFLARE_GATEWAY_ID"],
    models: BUILTIN_PROVIDER_MODELS["cloudflare-ai-gateway"] ?? [],
  },
  {
    id: "cloudflare-workers-ai",
    displayName: "Cloudflare Workers AI",
    baseUrl: "",
    env: ["CLOUDFLARE_API_KEY", "CLOUDFLARE_ACCOUNT_ID"],
    baseUrlEnv: ["CLOUDFLARE_ACCOUNT_ID"],
    models: BUILTIN_PROVIDER_MODELS["cloudflare-workers-ai"] ?? [],
  },
  {
    id: "deepseek",
    displayName: "DeepSeek",
    baseUrl: "https://api.deepseek.com",
    env: ["DEEPSEEK_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["deepseek"] ?? [],
  },
  {
    id: "fireworks",
    displayName: "Fireworks AI",
    baseUrl: "https://api.fireworks.ai/inference",
    env: ["FIREWORKS_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["fireworks"] ?? [],
  },
  {
    id: "github-copilot",
    displayName: "GitHub Copilot",
    baseUrl: "https://api.individual.githubcopilot.com",
    env: ["COPILOT_GITHUB_TOKEN"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["github-copilot"] ?? [],
  },
  {
    id: "google",
    displayName: "Google Gemini",
    baseUrl: "https://generativelanguage.googleapis.com/v1beta",
    env: ["GEMINI_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["google"] ?? [],
  },
  {
    id: "google-vertex",
    displayName: "Google Vertex AI",
    baseUrl: "",
    env: [
      "GOOGLE_CLOUD_API_KEY",
      "GOOGLE_APPLICATION_CREDENTIALS",
      "GOOGLE_CLOUD_PROJECT",
      "GCLOUD_PROJECT",
      "GOOGLE_CLOUD_LOCATION",
    ],
    baseUrlEnv: ["GOOGLE_CLOUD_PROJECT", "GCLOUD_PROJECT", "GOOGLE_CLOUD_LOCATION"],
    models: BUILTIN_PROVIDER_MODELS["google-vertex"] ?? [],
  },
  {
    id: "groq",
    displayName: "Groq",
    baseUrl: "https://api.groq.com/openai/v1",
    env: ["GROQ_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["groq"] ?? [],
  },
  {
    id: "huggingface",
    displayName: "Hugging Face",
    baseUrl: "https://router.huggingface.co/v1",
    env: ["HF_TOKEN"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["huggingface"] ?? [],
  },
  {
    id: "kimi-coding",
    displayName: "Kimi Coding",
    baseUrl: "https://api.kimi.com/coding/v1",
    env: ["KIMI_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["kimi-coding"] ?? [],
  },
  {
    id: "meta",
    displayName: "Meta",
    baseUrl: "https://api.meta.ai/v1",
    env: ["META_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["meta"] ?? [],
  },
  {
    id: "minimax",
    displayName: "MiniMax",
    baseUrl: "https://api.minimax.io/anthropic",
    env: ["MINIMAX_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["minimax"] ?? [],
  },
  {
    id: "minimax-cn",
    displayName: "MiniMax（中国）",
    baseUrl: "https://api.minimaxi.com/anthropic",
    env: ["MINIMAX_CN_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["minimax-cn"] ?? [],
  },
  {
    id: "mistral",
    displayName: "Mistral",
    baseUrl: "https://api.mistral.ai",
    env: ["MISTRAL_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["mistral"] ?? [],
  },
  {
    id: "moonshotai",
    displayName: "Moonshot AI",
    baseUrl: "https://api.moonshot.ai/v1",
    env: ["MOONSHOT_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["moonshotai"] ?? [],
  },
  {
    id: "moonshotai-cn",
    displayName: "Moonshot AI（中国）",
    baseUrl: "https://api.moonshot.cn/v1",
    env: ["MOONSHOT_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["moonshotai-cn"] ?? [],
  },
  {
    id: "nvidia",
    displayName: "NVIDIA",
    baseUrl: "https://integrate.api.nvidia.com/v1",
    env: ["NVIDIA_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["nvidia"] ?? [],
  },
  {
    id: "openai",
    displayName: "OpenAI",
    baseUrl: "https://api.openai.com/v1",
    env: ["OPENAI_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["openai"] ?? [],
  },
  {
    id: "openai-codex",
    displayName: "OpenAI Codex",
    baseUrl: "https://chatgpt.com/backend-api",
    env: [],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["openai-codex"] ?? [],
  },
  {
    id: "opencode",
    displayName: "opencode",
    baseUrl: "",
    env: ["OPENCODE_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["opencode"] ?? [],
  },
  {
    id: "opencode-go",
    displayName: "opencode-go",
    baseUrl: "",
    env: ["OPENCODE_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["opencode-go"] ?? [],
  },
  {
    id: "openrouter",
    displayName: "OpenRouter",
    baseUrl: "https://openrouter.ai/api/v1",
    env: ["OPENROUTER_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["openrouter"] ?? [],
  },
  {
    id: "qwen-token-plan",
    displayName: "Qwen Token Plan",
    baseUrl: "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
    env: ["QWEN_TOKEN_PLAN_TEAM_API_KEY", "QWEN_TOKEN_PLAN_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["qwen-token-plan"] ?? [],
  },
  {
    id: "qwen-token-plan-cn",
    displayName: "Qwen Token Plan（中国）",
    baseUrl: "https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1",
    env: ["QWEN_TOKEN_PLAN_TEAM_CN_API_KEY", "QWEN_TOKEN_PLAN_CN_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["qwen-token-plan-cn"] ?? [],
  },
  {
    id: "qwen-token-plan-individual",
    displayName: "Qwen Token Plan（个人）",
    baseUrl: "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
    env: ["QWEN_TOKEN_PLAN_INDIVIDUAL_API_KEY", "QWEN_TOKEN_PLAN_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["qwen-token-plan-individual"] ?? [],
  },
  {
    id: "qwen-token-plan-individual-cn",
    displayName: "Qwen Token Plan（个人·中国）",
    baseUrl: "https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1",
    env: ["QWEN_TOKEN_PLAN_INDIVIDUAL_CN_API_KEY", "QWEN_TOKEN_PLAN_CN_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["qwen-token-plan-individual-cn"] ?? [],
  },
  {
    id: "radius",
    displayName: "Radius",
    baseUrl: "https://radius.pi.dev/v1",
    env: ["RADIUS_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["radius"] ?? [],
  },
  {
    id: "together",
    displayName: "Together AI",
    baseUrl: "https://api.together.ai/v1",
    env: ["TOGETHER_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["together"] ?? [],
  },
  {
    id: "typesafe",
    displayName: "Typesafe",
    baseUrl: "",
    env: ["TYPESAFE_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["typesafe"] ?? [],
  },
  {
    id: "vercel-ai-gateway",
    displayName: "Vercel AI Gateway",
    baseUrl: "https://ai-gateway.vercel.sh",
    env: ["AI_GATEWAY_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["vercel-ai-gateway"] ?? [],
  },
  {
    id: "xai",
    displayName: "xAI",
    baseUrl: "https://api.x.ai/v1",
    env: ["XAI_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["xai"] ?? [],
  },
  {
    id: "xiaomi",
    displayName: "Xiaomi",
    baseUrl: "https://api.xiaomimimo.com/v1",
    env: ["XIAOMI_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["xiaomi"] ?? [],
  },
  {
    id: "xiaomi-token-plan-ams",
    displayName: "Xiaomi Token Plan（AMS）",
    baseUrl: "https://token-plan-ams.xiaomimimo.com/v1",
    env: ["XIAOMI_TOKEN_PLAN_AMS_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["xiaomi-token-plan-ams"] ?? [],
  },
  {
    id: "xiaomi-token-plan-cn",
    displayName: "Xiaomi Token Plan（中国）",
    baseUrl: "https://token-plan-cn.xiaomimimo.com/v1",
    env: ["XIAOMI_TOKEN_PLAN_CN_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["xiaomi-token-plan-cn"] ?? [],
  },
  {
    id: "xiaomi-token-plan-sgp",
    displayName: "Xiaomi Token Plan（SGP）",
    baseUrl: "https://token-plan-sgp.xiaomimimo.com/v1",
    env: ["XIAOMI_TOKEN_PLAN_SGP_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["xiaomi-token-plan-sgp"] ?? [],
  },
  {
    id: "zai",
    displayName: "Z.ai",
    baseUrl: "https://api.z.ai/api/coding/paas/v4",
    env: ["ZAI_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["zai"] ?? [],
  },
  {
    id: "zai-coding-cn",
    displayName: "Z.ai Coding（中国）",
    baseUrl: "https://open.bigmodel.cn/api/coding/paas/v4",
    env: ["ZAI_CODING_CN_API_KEY"],
    baseUrlEnv: [],
    models: BUILTIN_PROVIDER_MODELS["zai-coding-cn"] ?? [],
  },
];

/**
 * One directory entry by id, when the installed catalog ships that route.
 * @param id - provider route id.
 * @returns the catalog row, or undefined for a custom route.
 */
export function catalogProvider(id: string): CatalogProvider | undefined {
  const key = id.trim();
  return PROVIDER_CATALOG.find((provider) => provider.id === key);
}

/**
 * The built-in models of one catalog route, shaped as provider model rows.
 * @param id - provider route id.
 * @returns the catalog's chat models; empty when the route is not installed or ships none.
 */
export function catalogModels(id: string): ProviderModel[] {
  return (catalogProvider(id)?.models ?? []).map((model) => ({
    id: model,
    name: model,
  }));
}

/**
 * Whether a stored route serves the installed catalog because it names no
 * models of its own. A custom API always names its own list, so an empty one
 * means an empty picker there.
 * @param provider - stored provider identity, source and models.
 * @returns whether the route inherits the built-in catalog.
 */
export function inheritsCatalogModels(
  provider: Pick<ProviderView, "id" | "source" | "models">,
): boolean {
  return provider.source !== "custom" && provider.models.length === 0;
}

/**
 * The models a route actually serves: its own list, or the built-in catalog
 * when a catalog route stores no list. Nothing is written back to storage.
 * @param provider - stored provider identity, source and models.
 * @returns the rows the pickers and the editor should show.
 */
export function resolveProviderModels(
  provider: Pick<ProviderView, "id" | "source" | "models">,
): ProviderModel[] {
  return inheritsCatalogModels(provider)
    ? catalogModels(provider.id)
    : provider.models;
}
