import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The server serves the built SPA under /app/ (see crates/server/src/routes),
// so assets must be referenced from that base. In dev, proxy the API to the
// local server so the SPA and backend share an origin.
export default defineConfig({
  base: "/app/",
  plugins: [react()],
  server: {
    proxy: {
      "/v1": "http://127.0.0.1:8099",
      "/health": "http://127.0.0.1:8099",
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
});
