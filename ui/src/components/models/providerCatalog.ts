/**
 * Access to the generated provider/model directory.
 *
 * The data itself comes from deepseek-harness `PROVIDER_DATA` plus the
 * installed pi-ai catalog; see `providerCatalog.generated.ts` and
 * `providerModels.generated.ts`. The app still speaks only
 * `openai-completions` at chat time, but the directory is complete so every id
 * (including `amazon-bedrock`) can be declared and the per-model endpoints
 * (`model.baseUrl`) can be shown or resolved.
 */
import type { ProviderModel, ProviderView } from "../../types";
import {
  PROVIDER_CATALOG,
  type CatalogProvider,
} from "./providerCatalog.generated.ts";
import type { CatalogModel } from "./providerModels.generated.ts";

export type { CatalogModel, CatalogProvider };
export { PROVIDER_CATALOG };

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
 * One model's catalog entry, which carries its own endpoint and wire protocol.
 * @param providerId - provider route id.
 * @param modelId - model id.
 * @returns the model row, or undefined when the catalog does not describe it.
 */
export function catalogModel(
  providerId: string,
  modelId: string,
): CatalogModel | undefined {
  const provider = catalogProvider(providerId);
  const key = modelId.trim();
  return provider?.models.find((model) => model.id === key);
}

/**
 * The built-in models of one catalog route, shaped as provider model rows.
 * @param id - provider route id.
 * @returns the catalog's chat models; empty when the route is not installed or ships none.
 */
export function catalogModels(id: string): ProviderModel[] {
  return (catalogProvider(id)?.models ?? []).map((model) => ({
    id: model.id,
    name: model.name,
    ...(model.contextWindow === undefined
      ? {}
      : { detectedContextWindow: model.contextWindow }),
  }));
}

/**
 * The built-in model a freshly added route should select.
 *
 * The catalog interleaves protocols (opencode-go ships Anthropic, Google and
 * Responses models beside its Completions ones), so the first row would often
 * be a model this shell cannot send. Prefer a Completions model and fall back
 * to the first row when the route ships none.
 * @param id - provider route id.
 * @returns the preferred model row, or undefined for an empty catalog.
 */
export function catalogDefaultModel(id: string): ProviderModel | undefined {
  const models = catalogProvider(id)?.models ?? [];
  const model =
    models.find((entry) => entry.api === "openai-completions") ?? models[0];
  return model ? { id: model.id, name: model.name } : undefined;
}

/**
 * The provider-level endpoint from harness `PROVIDER_DATA`.
 * @param id - provider route id.
 * @returns the `defaultBaseURL`, or `""` when the provider has none.
 */
export function catalogDefaultBaseUrl(id: string): string {
  return catalogProvider(id)?.baseUrl.trim() ?? "";
}

/**
 * Whether the directory can produce an absolute endpoint for this route
 * without a user-typed URL. A provider-level default alone is enough; a route
 * such as opencode-go instead resolves the endpoint of the models it will
 * serve.
 * @param id - provider route id.
 * @param models - the route's configured models; empty means the whole catalog.
 * @returns whether a per-model or provider-level URL exists.
 */
/**
 * Catalog routes whose "Fetch available models" button interrogates the live
 * `/models` listing instead of returning the installed snapshot. `opencode-go`
 * has no provider-level URL; the user's key decides which models answer.
 * @param id - provider route id.
 * @returns whether fetch should go to the network with an empty typed URL.
 */
export function catalogFetchesRemote(id: string): boolean {
  return id.trim() === "opencode-go";
}

export function catalogCanResolveUrl(
  id: string,
  models: ProviderModel[] = [],
): boolean {
  const provider = catalogProvider(id);
  if (!provider) return false;
  if (provider.baseUrl.trim()) return true;
  const ids =
    models.length > 0
      ? models.map((model) => model.id.trim()).filter(Boolean)
      : provider.models.map((model) => model.id);
  return ids.some((modelId) => Boolean(catalogModel(id, modelId)?.baseUrl.trim()));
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
