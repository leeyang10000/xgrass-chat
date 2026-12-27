/**
 * Process-wide app logo store wired to the real transport.
 *
 * Logos are fetched through `nodeFetch`, i.e. with the same credentials and
 * relay access as the app list, then exposed as blob URLs (the node key never
 * appears in an `<img src>`). Cache/retry policy lives in `appLogoCore.ts`.
 */
import { addGenerationListener } from "../connection.ts";
import { nodeFetch } from "../harnessClient.ts";
import { createAppLogoStore } from "./appLogoCore.ts";

export const appLogoStore = createAppLogoStore({
  async fetchLogo(path, signal) {
    const response = await nodeFetch(path, { accept: "image/png", signal });
    return response.arrayBuffer();
  },
  createUrl(bytes) {
    return URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
  },
  revokeUrl(url) {
    try {
      URL.revokeObjectURL(url);
    } catch {
      // ignore
    }
  },
  setTimer(fn, ms) {
    return setTimeout(fn, ms);
  },
  clearTimer(handle) {
    clearTimeout(handle as ReturnType<typeof setTimeout>);
  },
  now() {
    return Date.now();
  },
});

// Switching node / account invalidates every cached byte.
addGenerationListener(() => {
  appLogoStore.reset();
});
