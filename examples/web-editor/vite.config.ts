import { defineConfig } from "vite";

export default defineConfig({
  // Keep Vite from pre-bundling the WASM package so `new URL("libshade_bg.wasm", import.meta.url)` resolves.
  optimizeDeps: {
    exclude: ["libshade"],
  },
});
