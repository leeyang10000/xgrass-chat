export function registerWebPwa(options: {
  isTauri: boolean;
  isProd: boolean;
  serviceWorker?: Pick<ServiceWorkerContainer, "register">;
}): Promise<unknown> | void {
  if (options.isTauri) return;
  if (!options.isProd) return;
  const container = options.serviceWorker;
  if (!container) return;
  try {
    return container
      .register("/sw.js", { scope: "/", updateViaCache: "none" })
      .catch((error: unknown) => {
      console.warn("Failed to register the web PWA service worker", error);
    });
  } catch (error) {
    console.warn("Failed to register the web PWA service worker", error);
  }
}
