import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const serverTarget = process.env.XGRASS_SERVER_PROXY_TARGET || "http://127.0.0.1:3100";

export default defineConfig({
  plugins: [react()],
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:3000",
        changeOrigin: true,
      },
      "/v1": {
        target: serverTarget,
        changeOrigin: true,
      },
      "/internal": {
        target: serverTarget,
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      input: {
        main: "index.html",
        // Lightweight overlay entry for the desktop screenshot hotkey.
        screenshot: "screenshot.html",
      },
    },
  },
});
