// @ts-check
import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import { defineConfig } from "eslint/config";
import tseslint from "typescript-eslint";

export default defineConfig(
  {
    // ESLint does not read .gitignore. These folders hold build output and the Rust shell.
    ignores: ["dist/**", "coverage/**", "src-tauri/**", "src/generated/browser-core/**"],
  },
  {
    files: ["**/*.{js,ts,tsx}"],
    extends: [js.configs.recommended, tseslint.configs.recommendedTypeChecked],
    languageOptions: {
      parserOptions: {
        // The type information comes from the same projects that `pnpm typecheck` checks.
        project: ["./tsconfig.json", "./tsconfig.node.json", "./tsconfig.e2e.json"],
        tsconfigRootDir: import.meta.dirname,
      },
    },
  },
  {
    files: ["src/**/*.{ts,tsx}"],
    extends: [reactHooks.configs.flat.recommended],
    rules: {
      // `verbatimModuleSyntax` keeps `import { type X } from "m"` as `import {} from "m"`.
      // This rule requires `import type { X }`, so that no runtime import stays.
      // A runtime import from `@bindings/*` would load a file outside `gui/`.
      "@typescript-eslint/no-import-type-side-effects": "error",
    },
  },
  {
    // No TypeScript project includes the JavaScript config files.
    files: ["**/*.js"],
    extends: [tseslint.configs.disableTypeChecked],
  },
);
