import process from "node:process";
import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import { configDefaults } from "vitest/config";

// `tauri dev` sets this variable when the dev server must listen on a network address.
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(({ mode }) => {
  const browserOnly = mode === "browser-only";
  const pagesBasePath = process.env.KUBESMITH_BASE_PATH;
  const base = browserOnly && pagesBasePath ? `${pagesBasePath.replace(/\/+$/, "")}/` : "/";

  return {
    plugins: [react(), tailwindcss()],
    base,
    define: {
      "import.meta.env.VITE_BROWSER_ONLY": JSON.stringify(browserOnly ? "true" : "false"),
      "import.meta.env.VITE_KUBESMITH_VERSION": JSON.stringify(process.env.KUBESMITH_VERSION ?? "0.0.0"),
    },
    resolve: {
      alias: {
        "@": fileURLToPath(new URL("./src", import.meta.url)),
      },
    },
    // Keep the terminal output, so that Rust errors stay visible.
    clearScreen: false,
    server: {
      // Tauri expects a fixed port. Stop when the port is not available.
      port: 1420,
      strictPort: true,
      host: host ?? false,
      hmr: host
        ? {
            protocol: "ws",
            host,
            port: 1421,
          }
        : undefined,
      watch: {
        // Do not watch the Rust shell. Cargo rebuilds it.
        ignored: ["**/src-tauri/**"],
      },
    },
    build: {
      outDir: browserOnly ? "../dist/browser-only" : "dist",
      emptyOutDir: true,
    },
    test: {
      environment: "jsdom",
      // Testing Library removes the rendered DOM after each test only when `afterEach` is global.
      globals: true,
      setupFiles: ["./src/test/setup.ts"],
      // Playwright runs the end-to-end tests in `e2e/`. Vitest must not load them.
      exclude: [...configDefaults.exclude, "e2e/**"],
    },
  };
});
