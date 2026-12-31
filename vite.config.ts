/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import path from "node:path";
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react(), tailwindcss()],
  // Vendor split: every group below is imported statically by the entry, so all chunks
  // load in parallel at startup (better caching / parse). The only code loaded on demand is the CS2 preview's
  // WebGL module (src/previa/viewmodel.ts with ogl).
  // Higher priority wins, so react is claimed before groups that depend on it.
  build: {
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            { name: "react", test: /node_modules[\\/](react|react-dom|scheduler)[\\/]/, priority: 40 },
            { name: "tanstack", test: /node_modules[\\/]@tanstack[\\/]/, priority: 30 },
            {
              name: "radix",
              test: /node_modules[\\/](radix-ui|@radix-ui|@floating-ui|react-remove-scroll|react-remove-scroll-bar|react-style-singleton|use-callback-ref|use-sidecar|aria-hidden|get-nonce|tslib)[\\/]/,
              priority: 30,
            },
            { name: "lucide", test: /node_modules[\\/]lucide-react[\\/]/, priority: 30 },
            { name: "tauri", test: /node_modules[\\/]@tauri-apps[\\/]/, priority: 30 },
            // ogl fica de fora: só a prévia do CS2 usa, e é importado quando a tela abre.
            { name: "vendor", test: /node_modules[\\/](?!ogl[\\/])/, priority: 10 },
          ],
        },
      },
    },
  },
  resolve: {
    alias: {
      "@": path.resolve(import.meta.dirname, "./src"),
    },
  },

  // Frontend tests (Vitest, `npm run test`): same plugins and `@/` alias as the app. Guide: docs/testing.md.
  // Test files are never imported by src/main.tsx, so they stay out of the production bundle.
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    setupFiles: ["./src/test/setup.ts"],
    // vi.spyOn/vi.fn/vi.stubGlobal never leak from one test into the next.
    restoreMocks: true,
    unstubGlobals: true,
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
