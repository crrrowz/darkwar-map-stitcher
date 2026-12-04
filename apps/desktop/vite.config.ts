import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// `pnpm dev` is the Tauri dev server; `pnpm dev:web` (mode "web") forces the mock
// platform so every screen renders in a plain browser.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  test: {
    environment: "node",
  },
});
