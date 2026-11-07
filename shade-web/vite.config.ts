import { resolve } from "node:path";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

export default defineConfig({
  plugins: [solid(), tailwindcss()],
  clearScreen: false,
  base: "/app/",
  server: {
    port: 4173,
    strictPort: true,
    fs: {
      allow: [
        resolve(__dirname, "."),
        // The default font (Noto Sans KR) is imported `?url` from here by the
        // worker and lazy-fetched at runtime instead of bundled into the wasm.
        resolve(__dirname, "../shade-lib"),
      ],
    },
    headers: {
      // Required for SharedArrayBuffer (used by wgpu/WASM threading)
      "Cross-Origin-Opener-Policy": "same-origin",
      "Cross-Origin-Embedder-Policy": "require-corp",
    },
  },
  build: {
    outDir: "dist/shade",
    target: ["es2021", "chrome100", "safari13"],
    minify: false,
  },
  worker: {
    format: "es",
  },
});
