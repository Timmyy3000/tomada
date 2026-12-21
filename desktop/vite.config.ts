import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// Tauri expects a fixed port and no screen clearing so Rust errors stay visible.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 5173, strictPort: true, host: "127.0.0.1" },
  build: { target: "es2022", sourcemap: true },
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["src/test/setup.ts"],
    css: { modules: { classNameStrategy: "non-scoped" } },
    // Above CI's 5 s waitFor (src/test/setup.ts): a failing wait reports its matcher's diff, not a test timeout.
    testTimeout: (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env.CI ? 15_000 : 5_000,
  },
});
